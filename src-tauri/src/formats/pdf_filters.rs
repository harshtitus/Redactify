//! Decoding PDF stream filters for the verification raw scan (TRD 1.4
//! section 70.1).
//!
//! `lopdf` decodes only Flate and LZW, reports an error for a stream with no
//! filter, and returns whatever it managed to read when compressed data is
//! damaged. A stream skipped or half-read that way was never searched. This
//! decoder handles no filter, ASCIIHex, ASCII85, Flate and LZW, in any chain,
//! says when it could not read a stream completely, and stops at a size limit
//! while decoding rather than after it.

use std::io::Read;

use lopdf::{Dictionary, Object, Stream};

use crate::error::{RedactifyError, Result};

/// The longest filter chain followed.
const MAX_FILTERS: usize = 8;

/// What one stream decoded to.
#[derive(Debug)]
pub(crate) struct Decoded {
    /// The bytes read: all of them when `complete`, otherwise as far as
    /// decoding got, so they can still be searched.
    pub bytes: Vec<u8>,
    pub complete: bool,
}

/// An image stream. Its pixels are covered by the OCR checks, not by the raw
/// scan.
pub(crate) fn is_image(stream: &Stream) -> bool {
    stream.dict.get(b"Subtype").ok().and_then(name_str) == Some("Image")
}

/// A name object as text, or `None` when it is not a name or not UTF-8.
pub(crate) fn name_str(object: &Object) -> Option<&str> {
    object
        .as_name()
        .ok()
        .and_then(|name| std::str::from_utf8(name).ok())
}

/// Decode `stream` through its whole filter chain, never beyond `limit` bytes
/// at any step.
pub(crate) fn decode(stream: &Stream, limit: u64) -> Result<Decoded> {
    let mut data = stream.content.clone();
    let filters = match stream.dict.get(b"Filter") {
        // No filter: the content is already the data.
        Err(_) => Vec::new(),
        Ok(_) => match stream.filters() {
            Ok(filters) => filters,
            // An indirect or malformed filter entry cannot be followed.
            Err(_) => {
                return Ok(Decoded {
                    bytes: data,
                    complete: false,
                })
            }
        },
    };
    check_size(data.len(), limit)?;
    if filters.len() > MAX_FILTERS {
        return Ok(Decoded {
            bytes: data,
            complete: false,
        });
    }
    for (index, filter) in filters.iter().enumerate() {
        if indirect_parameters(stream, index) {
            return Ok(Decoded {
                bytes: data,
                complete: false,
            });
        }
        let (next, complete) = match *filter {
            b"ASCIIHexDecode" | b"AHx" => ascii_hex(&data),
            b"ASCII85Decode" | b"A85" => ascii_85(&data, limit)?,
            b"FlateDecode" | b"Fl" => flate(&data, limit)?,
            b"LZWDecode" | b"LZW" => lzw(&data, parameters(stream, index), limit)?,
            _ => {
                return Ok(Decoded {
                    bytes: data,
                    complete: false,
                })
            }
        };
        check_size(next.len(), limit)?;
        if !complete {
            return Ok(Decoded {
                bytes: next,
                complete: false,
            });
        }
        data = next;
        // A predictor rearranges the decompressed bytes.
        if matches!(*filter, b"FlateDecode" | b"Fl" | b"LZWDecode" | b"LZW") {
            if let Some(params) = parameters(stream, index) {
                if params
                    .get(b"Predictor")
                    .and_then(Object::as_i64)
                    .unwrap_or(1)
                    > 1
                {
                    match unpredict(&data, params) {
                        Some(plain) => data = plain,
                        None => {
                            return Ok(Decoded {
                                bytes: data,
                                complete: false,
                            })
                        }
                    }
                }
            }
        }
    }
    Ok(Decoded {
        bytes: data,
        complete: true,
    })
}

fn check_size(length: usize, limit: u64) -> Result<()> {
    if length as u64 > limit {
        return Err(RedactifyError::ResourceLimitExceeded);
    }
    Ok(())
}

/// The `DecodeParms` of filter `index`: one dictionary, or an array aligned
/// with the filters.
fn parameters(stream: &Stream, index: usize) -> Option<&Dictionary> {
    match stream.dict.get(b"DecodeParms").ok()? {
        Object::Dictionary(dictionary) => Some(dictionary),
        Object::Array(items) => items.get(index)?.as_dict().ok(),
        _ => None,
    }
}

/// Whether filter `index` takes any parameter by indirect reference, which
/// `decode` cannot follow: such a stream is reported incomplete, not guessed.
fn indirect_parameters(stream: &Stream, index: usize) -> bool {
    let Ok(params) = stream.dict.get(b"DecodeParms") else {
        return false;
    };
    let params = match params {
        Object::Array(items) => match items.get(index) {
            Some(item) => item,
            None => return false,
        },
        other => other,
    };
    match params {
        Object::Reference(_) => true,
        Object::Dictionary(dictionary) => dictionary
            .iter()
            .any(|(_, value)| matches!(value, Object::Reference(_))),
        _ => false,
    }
}

/// PNG predictors (10 to 15). Any other predictor is not undone.
fn unpredict(data: &[u8], params: &Dictionary) -> Option<Vec<u8>> {
    let number = |key: &[u8], default: i64| {
        params
            .get(key)
            .and_then(Object::as_i64)
            .unwrap_or(default)
            .max(1) as usize
    };
    if !(10..=15).contains(&number(b"Predictor", 1)) {
        return None;
    }
    let (columns, colors, bits) = (
        number(b"Columns", 1),
        number(b"Colors", 1),
        number(b"BitsPerComponent", 8),
    );
    let row_bits = columns.checked_mul(colors)?.checked_mul(bits)?;
    let row = row_bits.checked_add(7)? / 8;
    let pixel = (colors.checked_mul(bits)?.checked_add(7)? / 8).max(1);
    if row == 0 || row > data.len() {
        return None;
    }
    let mut out = Vec::with_capacity(data.len());
    let mut previous = vec![0u8; row];
    for line in data.chunks(row + 1) {
        if line.len() != row + 1 {
            return None;
        }
        let kind = line[0];
        let mut current = line[1..].to_vec();
        for i in 0..row {
            let left = if i >= pixel { current[i - pixel] } else { 0 };
            let up = previous[i];
            let corner = if i >= pixel { previous[i - pixel] } else { 0 };
            let add = match kind {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => paeth(left, up, corner),
                _ => return None,
            };
            current[i] = current[i].wrapping_add(add);
        }
        out.extend_from_slice(&current);
        previous = current;
    }
    Some(out)
}

fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let estimate = i16::from(left) + i16::from(up) - i16::from(corner);
    let distance = |value: u8| (estimate - i16::from(value)).abs();
    if distance(left) <= distance(up) && distance(left) <= distance(corner) {
        left
    } else if distance(up) <= distance(corner) {
        up
    } else {
        corner
    }
}

fn is_pdf_space(byte: u8) -> bool {
    matches!(byte, 0 | b'\t' | b'\n' | 12 | b'\r' | b' ')
}

/// ASCIIHexDecode: hex pairs, white space ignored, `>` ends the data, and a
/// final single digit is followed by an implied zero.
fn ascii_hex(data: &[u8]) -> (Vec<u8>, bool) {
    let mut out = Vec::with_capacity(data.len() / 2);
    let mut high: Option<u8> = None;
    let mut complete = true;
    for &byte in data {
        if byte == b'>' {
            break;
        }
        if is_pdf_space(byte) {
            continue;
        }
        let Some(digit) = (byte as char).to_digit(16) else {
            complete = false;
            break;
        };
        match high.take() {
            Some(first) => out.push((first << 4) | digit as u8),
            None => high = Some(digit as u8),
        }
    }
    if let Some(first) = high {
        out.push(first << 4);
    }
    (out, complete)
}

/// ASCII85Decode: groups of five base-85 digits, `z` for four zero bytes,
/// `~>` ends the data; an optional `<~` prefix is ignored.
fn ascii_85(data: &[u8], limit: u64) -> Result<(Vec<u8>, bool)> {
    let start = data
        .iter()
        .position(|b| !is_pdf_space(*b))
        .unwrap_or(data.len());
    let body = data[start..].strip_prefix(b"<~").unwrap_or(&data[start..]);
    let mut out = Vec::new();
    let mut group = [0u8; 5];
    let mut filled = 0usize;
    let push = |group: &[u8; 5], keep: usize, out: &mut Vec<u8>| -> bool {
        let value = group
            .iter()
            .fold(0u64, |total, digit| total * 85 + u64::from(*digit));
        match u32::try_from(value) {
            Ok(value) => {
                out.extend_from_slice(&value.to_be_bytes()[..keep]);
                true
            }
            Err(_) => false,
        }
    };
    for &byte in body {
        if byte == b'~' {
            break;
        }
        if is_pdf_space(byte) {
            continue;
        }
        if byte == b'z' && filled == 0 {
            out.extend_from_slice(&[0; 4]);
        } else if (b'!'..=b'u').contains(&byte) {
            group[filled] = byte - b'!';
            filled += 1;
            if filled == 5 {
                if !push(&group, 4, &mut out) {
                    return Ok((out, false));
                }
                filled = 0;
            }
        } else {
            return Ok((out, false));
        }
        check_size(out.len(), limit)?;
    }
    if filled == 1 {
        return Ok((out, false));
    }
    if filled > 1 {
        group[filled..].fill(84);
        if !push(&group, filled - 1, &mut out) {
            return Ok((out, false));
        }
    }
    Ok((out, true))
}

fn flate(data: &[u8], limit: u64) -> Result<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    if data.is_empty() {
        return Ok((out, true));
    }
    let complete = flate2::read::ZlibDecoder::new(data)
        .take(limit + 1)
        .read_to_end(&mut out)
        .is_ok();
    check_size(out.len(), limit)?;
    Ok((out, complete))
}

fn lzw(data: &[u8], params: Option<&Dictionary>, limit: u64) -> Result<(Vec<u8>, bool)> {
    use weezl::{decode::Decoder, BitOrder, LzwStatus};
    let early = params
        .and_then(|p| p.get(b"EarlyChange").and_then(Object::as_i64).ok())
        .is_none_or(|value| value != 0);
    let mut decoder = if early {
        Decoder::with_tiff_size_switch(BitOrder::Msb, 8)
    } else {
        Decoder::new(BitOrder::Msb, 8)
    };
    let mut out = Vec::new();
    let mut buffer = [0u8; 16 * 1024];
    let mut rest = data;
    loop {
        let result = decoder.decode_bytes(rest, &mut buffer);
        out.extend_from_slice(&buffer[..result.consumed_out]);
        rest = &rest[result.consumed_in..];
        check_size(out.len(), limit)?;
        match result.status {
            Ok(LzwStatus::Done) => return Ok((out, true)),
            Ok(LzwStatus::Ok) => {}
            // Out of input without the end code, or corrupt data.
            Ok(LzwStatus::NoProgress) | Err(_) => return Ok((out, false)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: u64 = 1 << 20;

    fn stream(filters: &[&str], content: Vec<u8>) -> Stream {
        let mut dictionary = Dictionary::new();
        if !filters.is_empty() {
            let names = filters
                .iter()
                .map(|name| Object::Name(name.as_bytes().to_vec()))
                .collect();
            dictionary.set("Filter", Object::Array(names));
        }
        Stream::new(dictionary, content)
    }

    fn zlib(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn hex(data: &[u8]) -> Vec<u8> {
        let mut text: String = data.iter().map(|b| format!("{b:02x} ")).collect();
        text.push('>');
        text.into_bytes()
    }

    fn read(filters: &[&str], content: Vec<u8>) -> Decoded {
        decode(&stream(filters, content), LIMIT).unwrap()
    }

    #[test]
    fn no_filter_hex_and_ascii85_are_read_completely() {
        assert_eq!(read(&[], b"plain".to_vec()).bytes, b"plain");
        assert_eq!(
            read(&["ASCIIHexDecode"], b"48 65 6C6c 6F>".to_vec()).bytes,
            b"Hello"
        );
        assert_eq!(read(&["ASCIIHexDecode"], b"7>".to_vec()).bytes, [0x70]);
        // "Man " is the textbook ASCII85 group; "sure." exercises a short tail.
        assert_eq!(
            read(&["ASCII85Decode"], b"<~9jqo^~>".to_vec()).bytes,
            b"Man "
        );
        assert_eq!(
            read(&["ASCII85Decode"], b"F*2M7/c~>".to_vec()).bytes,
            b"sure."
        );
        assert_eq!(read(&["ASCII85Decode"], b"z~>".to_vec()).bytes, [0; 4]);
    }

    #[test]
    fn a_chain_is_decoded_in_order() {
        let decoded = read(
            &["ASCIIHexDecode", "FlateDecode"],
            hex(&zlib(b"chained secret")),
        );
        assert!(decoded.complete);
        assert_eq!(decoded.bytes, b"chained secret");
    }

    #[test]
    fn lzw_is_read_and_a_png_predictor_is_undone() {
        let packed = weezl::encode::Encoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8)
            .encode(b"lzw lzw lzw")
            .unwrap();
        assert_eq!(read(&["LZWDecode"], packed).bytes, b"lzw lzw lzw");
        // Two rows of three columns, "Up" predictor (type 2).
        let mut predicted = stream(&["FlateDecode"], zlib(&[2, 1, 2, 3, 2, 1, 1, 1]));
        let mut params = Dictionary::new();
        params.set("Predictor", 12);
        params.set("Columns", 3);
        predicted
            .dict
            .set("DecodeParms", Object::Dictionary(params));
        assert_eq!(decode(&predicted, LIMIT).unwrap().bytes, [1, 2, 3, 2, 3, 4]);
    }

    /// `decode` cannot follow a reference, so predictor parameters given
    /// indirectly must not be skipped while claiming a complete decode.
    #[test]
    fn indirect_decode_parameters_are_reported_incomplete() {
        let data = zlib(&[2, 1, 2, 3, 2, 1, 1, 1]);
        let mut whole = stream(&["FlateDecode"], data.clone());
        whole.dict.set("DecodeParms", Object::Reference((12, 0)));
        assert!(!decode(&whole, LIMIT).unwrap().complete);
        let mut item = stream(&["FlateDecode"], data.clone());
        item.dict.set(
            "DecodeParms",
            Object::Array(vec![Object::Reference((12, 0))]),
        );
        assert!(!decode(&item, LIMIT).unwrap().complete);
        let mut value = stream(&["FlateDecode"], data);
        let mut params = Dictionary::new();
        params.set("Predictor", Object::Reference((12, 0)));
        value.dict.set("DecodeParms", Object::Dictionary(params));
        assert!(!decode(&value, LIMIT).unwrap().complete);
    }

    #[test]
    fn unknown_and_damaged_data_is_reported_incomplete() {
        assert!(!read(&["JBIG2Decode"], b"x".to_vec()).complete);
        assert!(!read(&["ASCIIHexDecode"], b"zz>".to_vec()).complete);
        assert!(!read(&["ASCII85Decode"], b"{{{{{~>".to_vec()).complete);
        assert!(
            !read(&["ASCII85Decode"], b"uuuuu~>".to_vec()).complete,
            "overflows 32 bits"
        );
        let mut cut = zlib(b"truncated data truncated data");
        cut.truncate(cut.len() / 2);
        assert!(!read(&["FlateDecode"], cut).complete);
        assert!(!read(&["LZWDecode"], vec![0xff; 6]).complete);
        assert!(
            !read(&["ASCIIHexDecode"; 9], b">".to_vec()).complete,
            "too long a chain"
        );
    }

    #[test]
    fn the_size_limit_stops_decoding() {
        let bomb = zlib(&vec![0u8; 100_000]);
        let error = decode(&stream(&["FlateDecode"], bomb), 1_000).unwrap_err();
        assert!(matches!(error, RedactifyError::ResourceLimitExceeded));
        let zeros = decode(&stream(&["ASCII85Decode"], b"zzzzzzzzzz~>".to_vec()), 16).unwrap_err();
        assert!(matches!(zeros, RedactifyError::ResourceLimitExceeded));
    }
}
