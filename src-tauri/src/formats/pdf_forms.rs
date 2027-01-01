//! Text a page draws through a form XObject (TRD 1.4 sections 29 and 69).
//!
//! A form is a content stream of its own, which a page (or another form) draws
//! by name, so its text is in no page stream. Each form that holds text is
//! drawn straight into the page instead, on opening. Matching, tags, regions,
//! restoration and verification then treat its text like any other page text.
//! A form with no text is left alone.
//!
//! shortcut: a form that is a transparency group is drawn without the group,
//! so overlapping see-through parts of one can look different; keep the group
//! and rewrite the form in place if a real document shows it.

use std::collections::{BTreeMap, BTreeSet};

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use super::pdf::string_end;
use super::pdf_filters::{self, name_str};

/// How deep forms may draw forms.
const MAX_DEPTH: usize = 16;
/// The most content one page may grow to; forms that draw forms can multiply.
const MAX_PAGE_BYTES: usize = 64 << 20;
/// The most forms written out for one page, for the same reason.
const MAX_FORMS: usize = 10_000;

/// Draw the text-holding forms of every page into the page. Returns the pages
/// (numbered from 1) whose forms could not be, which are left as they were.
pub(super) fn draw_into_pages(document: &mut Document, pages: &[ObjectId]) -> Vec<u32> {
    let mut left = Vec::new();
    let mut drawn = BTreeSet::new();
    let mut kept = BTreeSet::new();
    for (index, page_id) in pages.iter().enumerate() {
        let resources = page_resources(document, *page_id);
        let forms = forms_in(document, &resources);
        if forms.is_empty() {
            continue;
        }
        let Ok(content) =
            document.get_page_content_with_limit(*page_id, super::MAX_MEMBER_BYTES as usize)
        else {
            continue; // `open` refuses the document for this.
        };
        let mut page = Page {
            document,
            resources,
            renamed: BTreeSet::new(),
            drawn: BTreeSet::new(),
            with_text: BTreeMap::new(),
            count: 0,
        };
        match page.expand(&content, 0) {
            Some(content) => {
                // F19: a text form the page names but never draws is not
                // shown; left in the resources, its text would ship unread.
                // `forget` below removes it everywhere, inherited entries too.
                drawn.extend(
                    forms
                        .values()
                        .filter(|id| !page.drawn.contains(id))
                        .filter(|id| holds_text(document, **id, &page.resources)),
                );
                if page.drawn.is_empty() {
                    continue;
                }
                let (resources, ids) = (page.resources, page.drawn);
                drawn.extend(ids);
                // A stream of its own: pages can share one.
                let id = document.add_object(Stream::new(Dictionary::new(), content));
                if let Ok(node) = document.get_dictionary_mut(*page_id) {
                    node.set("Resources", resources);
                    node.set("Contents", Object::Reference(id));
                }
            }
            None => {
                left.push(index as u32 + 1);
                reachable(document, forms.into_values(), &page.resources, &mut kept);
            }
        }
    }
    drawn.retain(|id| !kept.contains(id));
    if !drawn.is_empty() {
        forget(document, &drawn);
    }
    left
}

struct Page<'a> {
    document: &'a Document,
    /// The page's own resources, which each form's are added to.
    resources: Dictionary,
    /// The forms whose resources are in `resources`.
    renamed: BTreeSet<ObjectId>,
    drawn: BTreeSet<ObjectId>,
    /// Whether each form met so far holds text.
    with_text: BTreeMap<ObjectId, bool>,
    /// How many forms have been written out.
    count: usize,
}

impl Page<'_> {
    /// `content` with each text-holding form it draws written out. `None` when
    /// a form cannot be read or the limits above are passed.
    fn expand(&mut self, content: &[u8], depth: usize) -> Option<Vec<u8>> {
        if depth > MAX_DEPTH {
            return None;
        }
        let forms = forms_in(self.document, &self.resources);
        let mut out = Vec::with_capacity(content.len());
        let mut copied = 0;
        for (name, start, end) in draws(content) {
            let Some(&id) = forms.get(&name) else {
                continue;
            };
            let (document, resources) = (self.document, &self.resources);
            if !*self
                .with_text
                .entry(id)
                .or_insert_with(|| holds_text(document, id, resources))
            {
                continue;
            }
            self.count += 1;
            if self.count > MAX_FORMS {
                return None;
            }
            let form = self.document.get_object(id).ok()?.as_stream().ok()?;
            let inner = plain(form)?;
            let inner = self.adopt(id, &form.dict, &inner)?;
            let inner = self.expand(&inner, depth + 1)?;
            self.drawn.insert(id);
            out.extend_from_slice(&content[copied..start]);
            out.extend_from_slice(&self.opening(id, &form.dict)?);
            out.extend_from_slice(&inner);
            out.extend_from_slice(b"\nQ\n");
            if form.dict.has(b"OC") {
                out.extend_from_slice(b"EMC\n");
            }
            copied = end;
            if out.len() > MAX_PAGE_BYTES {
                return None;
            }
        }
        out.extend_from_slice(&content[copied..]);
        Some(out)
    }

    /// The operators that place a form: its layer, its matrix and its box.
    fn opening(&mut self, id: ObjectId, form: &Dictionary) -> Option<Vec<u8>> {
        let mut text = String::from("\n");
        if let Ok(layer) = form.get(b"OC") {
            let name = format!("RdxOC{}", id.0);
            category(self.document, &mut self.resources, b"Properties")
                .set(name.as_str(), layer.clone());
            text.push_str(&format!("/OC /{name} BDC\n"));
        }
        text.push_str("q\n");
        if let Ok(matrix) = form.get(b"Matrix") {
            let [a, b, c, d, e, f] = numbers::<6>(self.document, matrix)?;
            text.push_str(&format!("{a} {b} {c} {d} {e} {f} cm\n"));
        }
        if let Ok(bounds) = form.get(b"BBox") {
            let [x0, y0, x1, y1] = numbers::<4>(self.document, bounds)?;
            text.push_str(&format!("{x0} {y0} {} {} re W n\n", x1 - x0, y1 - y0));
        }
        Some(text.into_bytes())
    }

    /// Add a form's resources to the page's under names of their own, and
    /// return its content using those names. `None` for a form that leaves the
    /// graphics state other than it found it.
    fn adopt(&mut self, id: ObjectId, form: &Dictionary, content: &[u8]) -> Option<Vec<u8>> {
        let mut open = 0i32;
        for (start, end) in tokens(content) {
            match &content[start..end] {
                b"q" => open += 1,
                b"Q" => open -= 1,
                _ => {}
            }
            if open < 0 {
                return None;
            }
        }
        // With no resources of its own a form uses the page's names.
        let own = form
            .get(b"Resources")
            .ok()
            .and_then(|object| dictionary(self.document, object));
        let mut names = BTreeSet::new();
        for (kind, entries) in own.into_iter().flat_map(Dictionary::iter) {
            let Some(entries) = dictionary(self.document, entries) else {
                continue;
            };
            names.extend(entries.iter().map(|(name, _)| name.clone()));
            if !self.renamed.contains(&id) {
                let target = category(self.document, &mut self.resources, kind);
                for (name, object) in entries.iter() {
                    target.set(renamed(id, name), object.clone());
                }
            }
        }
        self.renamed.insert(id);
        let mut out = Vec::with_capacity(content.len());
        let mut copied = 0;
        for (start, end) in tokens(content) {
            if content[start] == b'/' && names.contains(&name_of(&content[start + 1..end])) {
                out.extend_from_slice(&content[copied..=start]);
                out.extend_from_slice(&renamed(id, b""));
                copied = start + 1;
            }
        }
        out.extend_from_slice(&content[copied..]);
        out.extend_from_slice("\nQ".repeat(open as usize).as_bytes());
        Some(out)
    }
}

fn renamed(id: ObjectId, name: &[u8]) -> Vec<u8> {
    [format!("Rdx{}_", id.0).as_bytes(), name].concat()
}

/// A name as resources hold it: `#xx` is one byte.
fn name_of(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut index = 0;
    while index < raw.len() {
        let code = (raw[index] == b'#')
            .then(|| raw.get(index + 1..index + 3))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        out.push(code.unwrap_or(raw[index]));
        index += if code.is_some() { 3 } else { 1 };
    }
    out
}

fn plain(stream: &Stream) -> Option<Vec<u8>> {
    let decoded = pdf_filters::decode(stream, super::MAX_MEMBER_BYTES).ok()?;
    decoded.complete.then_some(decoded.bytes)
}

fn dictionary<'a>(document: &'a Document, object: &'a Object) -> Option<&'a Dictionary> {
    document.dereference(object).ok()?.1.as_dict().ok()
}

fn numbers<const N: usize>(document: &Document, object: &Object) -> Option<[f32; N]> {
    let values: Vec<f32> = document
        .dereference(object)
        .ok()?
        .1
        .as_array()
        .ok()?
        .iter()
        .filter_map(|value| document.dereference(value).ok()?.1.as_float().ok())
        .collect();
    values.try_into().ok()
}

/// The page's resources with the inherited ones; the nearest name wins.
fn page_resources(document: &Document, page_id: ObjectId) -> Dictionary {
    let mut merged = Dictionary::new();
    let mut current = page_id;
    // Bounded: a malformed page tree can name itself as its own parent.
    for _ in 0..64 {
        let Ok(node) = document.get_dictionary(current) else {
            break;
        };
        let found = node
            .get(b"Resources")
            .ok()
            .and_then(|object| dictionary(document, object));
        for (kind, object) in found.into_iter().flat_map(Dictionary::iter) {
            match dictionary(document, object) {
                Some(entries) => {
                    let target = category(document, &mut merged, kind);
                    for (name, entry) in entries.iter() {
                        if !target.has(name) {
                            target.set(name.clone(), entry.clone());
                        }
                    }
                }
                None if !merged.has(kind) => merged.set(kind.clone(), object.clone()),
                None => {}
            }
        }
        match node.get(b"Parent").and_then(Object::as_reference) {
            Ok(parent) => current = parent,
            Err(_) => break,
        }
    }
    merged
}

/// One category (`Font`, `XObject`, ...) of `resources`, as a dictionary of its
/// own that can be changed.
fn category<'a>(
    document: &Document,
    resources: &'a mut Dictionary,
    kind: &[u8],
) -> &'a mut Dictionary {
    let own = resources
        .get(kind)
        .ok()
        .and_then(|object| dictionary(document, object))
        .cloned()
        .unwrap_or_default();
    resources.set(kind.to_vec(), own);
    resources
        .get_mut(kind)
        .and_then(Object::as_dict_mut)
        .expect("set just above")
}

/// The form XObjects `resources` names.
fn forms_in(document: &Document, resources: &Dictionary) -> BTreeMap<Vec<u8>, ObjectId> {
    resources
        .get(b"XObject")
        .ok()
        .and_then(|object| dictionary(document, object))
        .into_iter()
        .flat_map(Dictionary::iter)
        .filter_map(|(name, object)| {
            let id = object.as_reference().ok()?;
            let form = document.get_object(id).ok()?.as_stream().ok()?;
            // F40: an indirect `/Subtype` is read through its reference.
            let kind = form
                .dict
                .get(b"Subtype")
                .ok()
                .and_then(|subtype| document.dereference(subtype).ok())
                .and_then(|(_, subtype)| name_str(subtype));
            (kind == Some("Form")).then(|| (name.clone(), id))
        })
        .collect()
}

/// Whether a form shows text, itself or through a form it draws. One that
/// cannot be read is taken to.
fn holds_text(document: &Document, id: ObjectId, page: &Dictionary) -> bool {
    let mut forms = BTreeSet::new();
    reachable(document, std::iter::once(id), page, &mut forms);
    forms.into_iter().any(|id| {
        let form = document
            .get_object(id)
            .ok()
            .and_then(|o| o.as_stream().ok());
        form.is_some_and(|form| {
            plain(form).is_none_or(|content| {
                tokens(&content).into_iter().any(|(start, end)| {
                    matches!(&content[start..end], b"Tj" | b"TJ" | b"'" | b"\"")
                })
            })
        })
    })
}

/// Every form that `from` leads to. A form with no resources of its own uses
/// the page's.
fn reachable(
    document: &Document,
    from: impl Iterator<Item = ObjectId>,
    page: &Dictionary,
    found: &mut BTreeSet<ObjectId>,
) {
    let mut queue: Vec<ObjectId> = from.collect();
    while let Some(id) = queue.pop() {
        if !found.insert(id) {
            continue;
        }
        let own = document
            .get_object(id)
            .ok()
            .and_then(|object| object.as_stream().ok())
            .and_then(|form| form.dict.get(b"Resources").ok())
            .and_then(|object| dictionary(document, object));
        // F39: a name missing from the form's own resources is looked up in
        // the page's, as PDFium does.
        if let Some(own) = own {
            queue.extend(forms_in(document, own).into_values());
        }
        queue.extend(forms_in(document, page).into_values());
    }
}

/// Drop every resource entry that names one of `forms`, then the forms: a copy
/// left in the file would still hold the text that is removed from the page.
fn forget(document: &mut Document, forms: &BTreeSet<ObjectId>) {
    fn visit(object: &mut Object, forms: &BTreeSet<ObjectId>, shared: &mut Vec<ObjectId>) {
        let entries = match object {
            Object::Dictionary(entries) => entries,
            Object::Stream(stream) => &mut stream.dict,
            Object::Array(items) => {
                return items.iter_mut().for_each(|item| visit(item, forms, shared))
            }
            _ => return,
        };
        match entries.get_mut(b"XObject") {
            Ok(Object::Dictionary(named)) => without(named, forms),
            Ok(Object::Reference(id)) => shared.push(*id),
            _ => {}
        }
        entries
            .iter_mut()
            .for_each(|(_, value)| visit(value, forms, shared));
    }
    fn without(named: &mut Dictionary, forms: &BTreeSet<ObjectId>) {
        let gone: Vec<Vec<u8>> = named
            .iter()
            .filter(|(_, object)| object.as_reference().is_ok_and(|id| forms.contains(&id)))
            .map(|(name, _)| name.clone())
            .collect();
        for name in gone {
            named.remove(&name);
        }
    }
    let mut shared = Vec::new();
    for object in document.objects.values_mut() {
        visit(object, forms, &mut shared);
    }
    for id in shared {
        if let Ok(named) = document.get_dictionary_mut(id) {
            without(named, forms);
        }
    }
    document.prune_objects();
}

/// Each `/Name Do` of a content stream: the name, and the bytes it takes up.
fn draws(content: &[u8]) -> Vec<(Vec<u8>, usize, usize)> {
    tokens(content)
        .windows(2)
        .filter(|pair| {
            content[pair[0].0] == b'/' && &content[pair[1].0..pair[1].1] == b"Do".as_slice()
        })
        .map(|pair| {
            let (start, end) = pair[0];
            (name_of(&content[start + 1..end]), start, pair[1].1)
        })
        .collect()
}

/// The names, numbers and operators of a content stream, as byte spans.
/// Strings, dictionaries, comments and the data of inline images are skipped:
/// their bytes can spell an operator.
fn tokens(content: &[u8]) -> Vec<(usize, usize)> {
    let ends = |byte: u8| byte.is_ascii_whitespace() || byte == 0 || b"()<>[]{}/%".contains(&byte);
    let mut found: Vec<(usize, usize)> = Vec::new();
    let mut open = 0usize;
    let mut index = 0;
    while index < content.len() {
        let pair = content.get(index..index + 2).unwrap_or_default();
        match content[index] {
            _ if pair == b"<<" => {
                open += 1;
                index += 2;
            }
            _ if pair == b">>" => {
                open = open.saturating_sub(1);
                index += 2;
            }
            // C53: an unterminated string runs to the end; no later byte can close it.
            b'(' | b'<' => index = string_end(content, index).unwrap_or(content.len()),
            b'%' => {
                index += content[index..]
                    .iter()
                    .position(|byte| matches!(byte, b'\n' | b'\r'))
                    .unwrap_or(content.len() - index);
            }
            byte if byte != b'/' && ends(byte) => index += 1,
            _ => {
                let start = index;
                index += 1;
                while index < content.len() && !ends(content[index]) {
                    index += 1;
                }
                if open == 0 {
                    found.push((start, index));
                }
                if &content[start..index] == b"ID" {
                    index = content[index..]
                        .windows(4)
                        .position(|w| {
                            w[0].is_ascii_whitespace()
                                && &w[1..3] == b"EI"
                                && w[3].is_ascii_whitespace()
                        })
                        .map_or(content.len(), |offset| index + offset + 1);
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C53: unterminated strings and inline images must not make the
    /// tokenizer quadratic.
    #[test]
    fn unterminated_tokens_scan_in_linear_time() {
        for input in [b"(".repeat(80_000), b" ID x".repeat(40_000)] {
            let started = std::time::Instant::now();
            let _ = tokens(&input);
            assert!(
                started.elapsed().as_secs() < 3,
                "took {:?}",
                started.elapsed()
            );
        }
    }

    #[test]
    fn only_real_operators_and_names_are_tokens() {
        let content = b"/P <</MCID 0 /X /Fm0>> BDC (/Fm0 Do) Tj % /Fm0 Do\n\
                        BI /W 1 ID /Fm0 Do EI /F#6d1 Do<2f>Tj";
        assert_eq!(draws(content).len(), 1);
        assert_eq!(draws(content)[0].0, b"Fm1");
        let shown = tokens(content)
            .iter()
            .filter(|(start, end)| &content[*start..*end] == b"Tj")
            .count();
        assert_eq!(shown, 2);
    }
}
