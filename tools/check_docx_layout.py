"""Check a redacted or restored DOCX against its source: content, then layout.

Content (all that `--content-only` runs):

*   every XML part still parses, so Word can open the file;
*   the count of non-empty runs in each part, because text written into one run
    keeps the words and loses the bold, italic and size;
*   the tags written, and any `--term` that survives in any part, headers and
    properties included, with tags and markup removed first;
*   the text: a restored document must equal its source, and a redacted one must
    be its source with values cut out and nothing else touched.

Layout:

The redaction keeps every run's formatting and re-flows only the text, but a
tag is longer than the value it replaced, and a document with fixed geometry
(exact line heights, text boxes, fixed cell widths) can grow pages or refuse
to open in LibreOffice. This script separates that layout risk from content:

1.  Every part except the redacted text parts and `docProps/core.xml` must be
    byte-identical, so nothing but the intended parts changed. The job marker the
    app adds (src-tauri/src/recovery/marker.rs) is the one allowed addition.
2.  `word/document.xml` must carry the same runs and the same markup outside
    them, once the fit is undone: every run keeps its open tag and its
    properties, and a fitted tag run is merged back with the fragments the
    fitter split out of it. What may differ is exactly the fit's fingerprints --
    the tag run's `w:sz`, the `w:szCs` record of the size it replaced, and the
    run boundaries the split inserted -- because a tag wider than the value it
    replaced is written in its own, smaller run so the paragraph does not
    re-wrap. A lost run property, a changed open tag, a run moved or an
    inserted/removed run boundary still fails. Text inside `<w:t>` is not
    compared: that is the redaction itself.
3.  Both documents are rendered with LibreOffice headless and their page
    counts compared: a positive delta or a failed conversion is a failure.

It also prints the longest unbreakable token in the output (the crash trigger
in the assessment: a long tag with no break opportunity) and the count of
`w:lineRule="exact"` paragraphs (fixed geometry that cannot absorb growth).

Exit codes: 0 pass, 1 any check failed (part mismatch, structure, failed
conversion or page-count growth), 2 any check failed AND rendering was
skipped, 3 rendering skipped because neither LibreOffice nor Word COM is
available and no other check failed.

With `--content-only` the exit code is 0 or 1.

Usage:
    .\\.venv\\Scripts\\python.exe tools\\check_docx_layout.py source.docx output.docx
    .\\.venv\\Scripts\\python.exe tools\\check_docx_layout.py src.docx out.docx --content-only --term proposal --term total
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
import zipfile
from collections import Counter
from pathlib import Path

# The parts a redaction is allowed to change: text parts it rewrites and the
# properties it blanks. Everything else must be byte-identical.
EDITABLE_RE = re.compile(
    r"^word/(document|header\d*|footer\d*)\.xml$|^docProps/core\.xml$"
)
# The app's job marker: one part holding a hex nonce and nothing else, and the
# entry it needs in each of two index files.
MARKER_PART = "docProps/custom.xml"
MARKER_RE = re.compile(
    rb'<\?xml [^>]*\?>\s*<Properties [^>]*><property [^>]* name="redactify-job">'
    rb"<vt:lpwstr>[0-9a-fA-F]{1,128}</vt:lpwstr></property></Properties>\s*"
)
MARKER_ENTRIES = {
    "[Content_Types].xml": b'<Override PartName="/docProps/custom.xml" ContentType="application/vnd.openxmlformats-officedocument.custom-properties+xml"/>',
    "_rels/.rels": b'<Relationship Id="rIdRedactifyJob" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties" Target="docProps/custom.xml"/>',
}
# The body of a `<w:t>` run, entities and all, in any part.
TEXT_RUN_RE = re.compile(r"<(?:w|a):t(?:\s[^>]*)?>(.*?)</(?:w|a):t>", re.S)
RUN_BODY_RE = re.compile(r"<w:t(?: [^>]*)?>([^<]*)</w:t>")
LINE_RULE_RE = re.compile(r'w:lineRule="exact"')
# Whole `<w:r>` runs, with their open tag, for the per-run structure check.
WRAPPER_RE = re.compile(r"(<w:r(?:\s[^>]*)?>)(.*?)</w:r>", re.S)
# A run's properties, with or without a body.
RPR_RE = re.compile(r"<w:rPr(?:\s[^>]*)?>.*?</w:rPr>|<w:rPr(?:\s[^>]*)?/>", re.S)
# A tag this job writes; a run whose text is one is a tag run.
TAG_RE = re.compile(r"\[(?:RDT|REDACTED)[A-Za-z0-9_-]*\]|\[NOUN-\d+\]")
# The size a fitted run is written at, and the record of the size it replaced.
SIZE_RE = re.compile(r'<w:sz w:val="(\d+)"/>')
SIZE_RECORD_RE = re.compile(r'<w:szCs w:val="(\d+)"/>')
# Markup that ends a paragraph, line, text box or table cell: a fit never
# merges runs across one, so neither may this check.
BOUNDARY_MARKERS = ("</w:p>", "<w:br", "<w:cr", "<w:tab", "</w:tc>", "</w:tr>")

SOFFICE_CANDIDATES = (
    r"C:\Program Files\LibreOffice\program\soffice.exe",
    r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
)

WORD_CANDIDATES = (
    r"C:\Program Files\Microsoft Office\root\Office16\WINWORD.EXE",
    r"C:\Program Files (x86)\Microsoft Office\root\Office16\WINWORD.EXE",
    r"C:\Program Files\Microsoft Office\Office16\WINWORD.EXE",
    r"C:\Program Files (x86)\Microsoft Office\Office16\WINWORD.EXE",
)


def members(path: Path) -> list[tuple[str, bytes]]:
    with zipfile.ZipFile(path) as archive:
        return [(name, archive.read(name)) for name in archive.namelist()]


def run_bodies(xml: str) -> list[str]:
    """Every run body in a part, in document order."""
    return TEXT_RUN_RE.findall(xml)


def logical_text(xml: str) -> str:
    """The reconstructed text of a part: its run bodies concatenated."""
    return "".join(run_bodies(xml))


def report_malformed(path: Path) -> int:
    print(f"--- XML well-formedness: {path}")
    broken = 0
    for name, raw in members(path):
        if not name.endswith((".xml", ".rels")):
            continue
        try:
            ET.fromstring(raw)
        except ET.ParseError as error:
            print(f"    MALFORMED  {name}: {error}")
            broken += 1
    print(f"    {broken} malformed member(s)")
    return broken


def report_runs(source: Path, output: Path) -> None:
    print(f"--- run and formatting preservation: {output}")
    print(f"    {'member':26} {'src runs':>9} {'out runs':>9} {'src text':>9} {'out text':>9}")
    with zipfile.ZipFile(source) as a, zipfile.ZipFile(output) as b:
        for name in a.namelist():
            if not name.endswith(".xml") or name not in b.namelist():
                continue
            src = a.read(name).decode("utf-8", "replace")
            out = b.read(name).decode("utf-8", "replace")
            src_runs, out_runs = run_bodies(src), run_bodies(out)
            if not src_runs:
                continue
            print(
                f"    {name:26} {sum(1 for r in src_runs if r.strip()):9}"
                f" {sum(1 for r in out_runs if r.strip()):9}"
                f" {len(logical_text(src)):9} {len(logical_text(out)):9}"
            )


def report_tags(output: Path) -> Counter[str]:
    print(f"--- tags written: {output}")
    per_member: Counter[str] = Counter()
    with zipfile.ZipFile(output) as archive:
        for name in archive.namelist():
            if not name.endswith((".xml", ".rels")):
                continue
            found = TAG_RE.findall(archive.read(name).decode("utf-8", "replace"))
            if found:
                print(f"    {name:26} {len(found):4}  {dict(Counter(found))}")
                per_member.update(found)
    print(f"    total {sum(per_member.values())} tag(s)")
    return per_member


def report_residuals(output: Path, terms: list[str], expect_tags: bool) -> int:
    """Count surviving occurrences of each term, attributed to their member.

    Markup is stripped first, because a term that matches an XML element name
    (`total` inside `<TotalTime>`) is not a value in the document. Attribute
    values and text nodes are kept, so a value hiding in a part no text
    extraction reaches is still found.

    The scan only applies to a **redacted** artefact. A restored document is
    supposed to contain the values again, so finding them there is the point,
    not a failure — the text comparison is what judges a restore.
    """
    print(f"--- surviving occurrences in {output} (markup stripped)")
    if not expect_tags:
        print("    no tags written: this is a restored document, so the terms are")
        print("    expected back; the text comparison below is the check that matters")
        return 0
    total = 0
    with zipfile.ZipFile(output) as archive:
        for name in archive.namelist():
            raw = archive.read(name)
            if name.endswith((".xml", ".rels")):
                text = re.sub(r"<[^>]*>", "", raw.decode("utf-8", "replace"))
            else:
                text = raw.decode("utf-8", "replace")
            text = TAG_RE.sub("", text)
            hits = [(term, len(re.findall(term, text, re.I))) for term in terms]
            hits = [(term, count) for term, count in hits if count]
            if hits:
                print(f"    {name:26} {hits}")
                total += sum(count for _, count in hits)
    print(f"    {total} surviving occurrence(s)")
    return total


def package_text(path: Path) -> str:
    """The reconstructed text of every XML member, in package order."""
    with zipfile.ZipFile(path) as archive:
        return "".join(
            logical_text(archive.read(name).decode("utf-8", "replace"))
            for name in archive.namelist()
            if name.endswith(".xml")
        )


def is_subsequence(needle: str, haystack: str) -> bool:
    """Whether every character of `needle` occurs in `haystack`, in order."""
    walk = iter(haystack)
    return all(character in walk for character in needle)


def report_text(source: Path, output: Path) -> int:
    """Compare the reconstructed text, with every tag removed.

    A tag is a different length to the value it replaced, so the comparison is
    on the text as a reader sees it, whitespace ignored. Two cases, because the
    two artefacts make different claims:

    * a **restored** document (no tags left) must be identical to the source;
    * a **redacted** document (tags present) must be the source with the
      replaced values cut out and nothing else touched. That is a subsequence
      test: every surviving character must appear in the source in the same
      order. Equality would fail by design, and a plain length check would pass
      for a document whose text had been reordered or duplicated.
    """
    print("--- reconstructed text, tags removed")
    src = package_text(source)
    out = package_text(output)
    src_chars = re.sub(r"\s+", "", src)
    tagged = len(TAG_RE.findall(out))
    out_chars = re.sub(r"\s+", "", TAG_RE.sub("", out))

    if tagged == 0:
        if src_chars == out_chars:
            print("    restored: identical to the source")
            return 0
        at = next(
            (i for i, (x, y) in enumerate(zip(src_chars, out_chars)) if x != y),
            min(len(src_chars), len(out_chars)),
        )
        print(f"    restored: DIFFERS at character {at} "
              f"(source {len(src_chars)}, output {len(out_chars)})")
        print(f"      source: ...{src_chars[max(0, at - 40):at + 40]!r}")
        print(f"      output: ...{out_chars[max(0, at - 40):at + 40]!r}")
        return 1

    removed = len(src_chars) - len(out_chars)
    print(f"    redacted: {tagged} tag(s), {removed} character(s) replaced")
    if is_subsequence(out_chars, src_chars):
        print("    redacted: every surviving character matches the source, in order")
        return 0
    at = next(
        (i for i, (x, y) in enumerate(zip(src_chars, out_chars)) if x != y),
        min(len(src_chars), len(out_chars)),
    )
    print(f"    redacted: NOT a clean cut of the source (first mismatch at {at})")
    print(f"      source: ...{src_chars[max(0, at - 40):at + 40]!r}")
    print(f"      output: ...{out_chars[max(0, at - 40):at + 40]!r}")
    return 1


def content_failures(source: Path, output: Path, terms: list[str]) -> list[str]:
    """Run the content checks and name the ones that failed."""
    malformed = report_malformed(output)
    report_runs(source, output)
    tagged = sum(report_tags(output).values()) > 0
    surviving = report_residuals(output, terms, expect_tags=tagged)
    text_differs = report_text(source, output)
    checks = {
        f"{malformed} malformed part(s)": malformed,
        f"{surviving} surviving occurrence(s)": surviving,
        "text differs from the source": text_differs,
    }
    return [message for message, failed in checks.items() if failed]


def without_marker(source: dict[str, bytes], output: dict[str, bytes]) -> dict[str, bytes]:
    """The output's parts with the app's job marker taken out, if it is exactly that."""
    if MARKER_PART in source or not MARKER_RE.fullmatch(output.get(MARKER_PART, b"")):
        return output
    parts = {name: raw for name, raw in output.items() if name != MARKER_PART}
    for name, entry in MARKER_ENTRIES.items():
        if name in parts:
            parts[name] = parts[name].replace(entry, b"", 1)
    return parts


def find_soffice() -> str | None:
    import shutil

    found = shutil.which("soffice")
    if found:
        return found
    return next((c for c in SOFFICE_CANDIDATES if Path(c).is_file()), None)

def find_word() -> str | None:
    import shutil

    found = shutil.which("WINWORD.EXE")
    if found:
        return found
    return next((c for c in WORD_CANDIDATES if Path(c).is_file()), None)


def pdf_page_count(pdf: Path) -> int:
    data = pdf.read_bytes()
    # Every page object carries `/Type /Page`; the trailing-s guard keeps
    # `/Type /Pages` (the tree node) out of the count.
    return len(re.findall(rb"/Type\s*/Page[^s]", data))


def render_page_count(soffice: str, docx: Path, out_dir: Path) -> tuple[int, str]:
    result = subprocess.run(
        [soffice, "--headless", "--convert-to", "pdf", "--outdir", str(out_dir), str(docx)],
        capture_output=True,
        timeout=300,
        creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
    )
    pdf = out_dir / (docx.stem + ".pdf")
    if result.returncode != 0 or not pdf.is_file():
        detail = (result.stderr or result.stdout).decode("utf-8", "replace").strip()
        return -1, f"convert FAILED: {detail[:200] or 'no PDF written'}"
    return pdf_page_count(pdf), ""


def word_page_count(docx: Path) -> tuple[int, str]:
    """The document's page count from Word itself, via COM automation.

    Mirrors the repo's `_word_page_probe.ps1`: open read-only, repaginate, and
    read `ComputeStatistics(wdStatisticPages)`. Word is the layout engine that
    produced the document, so its count is the authoritative answer when
    LibreOffice is not installed. Returns (-1, detail) when Word cannot be
    automated (not installed, COM blocked), so the caller can distinguish
    "cannot render" from "not available".

    The automation talks to Word through `IDispatch` straight from `ctypes`:
    no shell is spawned, and no dependency beyond the standard library is
    added -- the source-review gate refuses shell invocations in first-party
    source, and pywin32 is deliberately absent from the offline dependency
    set.
    """
    import ctypes
    import platform

    if platform.system() != "Windows":
        return -1, "Word COM is only available on Windows"

    from ctypes import (POINTER, Structure, Union, byref, c_byte, c_long,
                        c_short, c_uint, c_void_p, c_wchar_p)

    class _VariantBody(Union):
        _fields_ = [
            ("lVal", c_long),
            ("boolVal", c_short),
            ("bstrVal", c_void_p),
            ("pdispVal", c_void_p),
            ("decVal", c_byte * 16),  # widest member, keeps the union 16 bytes
        ]

    class VARIANT(Structure):
        _anonymous_ = ("body",)
        _fields_ = [
            ("vt", c_short),
            ("reserved1", c_short),
            ("reserved2", c_short),
            ("reserved3", c_short),
            ("body", _VariantBody),
        ]

    class DISPPARAMS(Structure):
        _fields_ = [
            ("rgvarg", POINTER(VARIANT)),
            ("rgdispidNamedArgs", c_void_p),
            ("cArgs", c_long),
            ("cNamedArgs", c_long),
        ]

    class GUID(Structure):
        _fields_ = [
            ("d1", c_long),
            ("d2", c_short),
            ("d3", c_short),
            ("d4", c_byte * 8),
        ]

    ole32 = ctypes.oledll.ole32
    # `SysAllocStringLen` returns a BSTR, not an HRESULT: `oledll`'s
    # HRESULT-shaped result handling mangles such returns, so this library is
    # loaded through `windll` (no error check) and the pointer is kept as an
    # unsigned value.
    oleaut32 = ctypes.windll.oleaut32
    # Without argtypes, ctypes would pass a Python str as ANSI, and every
    # OLE string parameter here is wide.
    ole32.CLSIDFromProgID.argtypes = [c_wchar_p, POINTER(GUID)]
    ole32.CoCreateInstance.argtypes = [
        POINTER(GUID), c_void_p, c_long, POINTER(GUID), POINTER(c_void_p),
    ]
    ole32.CoInitialize.argtypes = [c_void_p]
    oleaut32.SysAllocStringLen.argtypes = [c_wchar_p, c_uint]
    oleaut32.SysAllocStringLen.restype = c_void_p
    oleaut32.VariantClear.argtypes = [POINTER(VARIANT)]

    VT_EMPTY, VT_I4, VT_BSTR, VT_BOOL, VT_DISPATCH = 0, 3, 8, 11, 9
    DISPATCH_METHOD, DISPATCH_PROPERTYGET = 1, 2
    CLSCTX_LOCAL_SERVER = 4
    WD_STATISTIC_PAGES = 2
    WD_DO_NOT_SAVE_CHANGES = 0

    iid_null = GUID()
    # IID_IDispatch {00020400-0000-0000-C000-000000000046}: the interface
    # CoCreateInstance must hand back for late-bound calls.
    iid_dispatch = GUID(0x00020400, 0, 0,
                        (c_byte * 8)(0xC0, 0, 0, 0, 0, 0, 0, 0x46))

    def _vtable_entry(interface: c_void_p, index: int):
        """The raw function pointer at `index` of `interface`'s vtable."""
        table = ctypes.cast(interface, POINTER(POINTER(c_void_p * 11)))
        return table.contents.contents[index]

    _invoke_type = ctypes.WINFUNCTYPE(
        ctypes.HRESULT, c_void_p, c_long, POINTER(GUID), c_long, c_short,
        POINTER(DISPPARAMS), POINTER(VARIANT), c_void_p, POINTER(c_uint),
    )
    _get_ids_type = ctypes.WINFUNCTYPE(
        ctypes.HRESULT, c_void_p, POINTER(GUID), POINTER(c_wchar_p),
        c_long, c_long, POINTER(c_long),
    )
    _release_type = ctypes.WINFUNCTYPE(c_uint, c_void_p)

    def _release(interface: c_void_p) -> None:
        if interface:
            _release_type(_vtable_entry(interface, 2))(interface)

    def _variant_str(text: str) -> VARIANT:
        value = VARIANT()
        value.vt = VT_BSTR
        value.bstrVal = ctypes.c_void_p(oleaut32.SysAllocStringLen(text, len(text)))
        return value

    def _dispatch_call(interface: c_void_p, member: str, flags: int,
                       args: list = (), want_result: bool = True) -> VARIANT:
        """One late-bound `IDispatch::Invoke` on `interface`."""
        dispid = c_long()
        names = (c_wchar_p * 1)(member)
        _get_ids_type(_vtable_entry(interface, 5))(
            interface, byref(iid_null), ctypes.cast(names, POINTER(c_wchar_p)),
            1, 0, byref(dispid),
        )
        # rgvarg is right-to-left: the first parameter sits last.
        reversed_args = list(reversed(args))
        arg_array = (VARIANT * len(reversed_args))()
        for index, arg in enumerate(reversed_args):
            if isinstance(arg, bool):
                arg_array[index].vt = VT_BOOL
                arg_array[index].boolVal = -1 if arg else 0
            elif isinstance(arg, int):
                arg_array[index].vt = VT_I4
                arg_array[index].lVal = arg
            else:
                arg_array[index] = _variant_str(str(arg))
        params = DISPPARAMS()
        params.cArgs = len(reversed_args)
        if reversed_args:
            params.rgvarg = arg_array
        result = VARIANT()
        try:
            _invoke_type(_vtable_entry(interface, 6))(
                interface, dispid, byref(iid_null), 0, flags, byref(params),
                byref(result) if want_result else None, None, None,
            )
        finally:
            # The string variants the call took by reference own their BSTRs.
            for variant in arg_array:
                oleaut32.VariantClear(byref(variant))
        return result

    def _dispatch_value(result: VARIANT):
        """A returned variant as a Python value, freeing what it holds.

        A VT_DISPATCH result is NOT cleared: `VariantClear` would release the
        interface the caller is about to use, and the caller owns it from here
        (it releases it through `IUnknown::Release` itself).
        """
        try:
            if result.vt == VT_I4:
                return result.lVal
            if result.vt == VT_DISPATCH:
                return result.pdispVal
            return None
        finally:
            if result.vt != VT_DISPATCH:
                oleaut32.VariantClear(byref(result))

    app = docs = None
    document = None
    try:
        ole32.CoInitialize(None)
        clsid = GUID()
        ole32.CLSIDFromProgID("Word.Application", byref(clsid))
        app = c_void_p()
        ole32.CoCreateInstance(
            byref(clsid), None, CLSCTX_LOCAL_SERVER,
            byref(iid_dispatch), byref(app),
        )
        documents_variant = _dispatch_call(app, "Documents", DISPATCH_PROPERTYGET)
        docs_value = _dispatch_value(documents_variant)
        if not docs_value:
            return -1, "Word COM returned no Documents collection"
        docs = c_void_p(docs_value)

        # Word's Open refuses a relative path, so pass the absolute one; the
        # second argument is ConfirmConversions (off: no dialogs), the third
        # is ReadOnly.
        document_value = _dispatch_value(
            _dispatch_call(docs, "Open", DISPATCH_METHOD,
                           [str(docx.resolve()), False, True])
        )
        if not document_value:
            return -1, "Word COM could not open the document"
        document = c_void_p(document_value)

        _dispatch_call(document, "Repaginate", DISPATCH_METHOD, want_result=False)
        pages_variant = _dispatch_call(
            document, "ComputeStatistics", DISPATCH_METHOD, [WD_STATISTIC_PAGES]
        )
        pages = _dispatch_value(pages_variant)
        if not isinstance(pages, int) or pages < 0:
            return -1, "Word COM produced no page count"
        return pages, ""
    except OSError as error:
        return -1, f"Word COM FAILED: {str(error)[:200]}"
    finally:
        # Close and quit even on a mid-flight failure, so no WINWORD.EXE is
        # left holding the file open.
        if document:
            try:
                _dispatch_call(document, "Close", DISPATCH_METHOD,
                               [WD_DO_NOT_SAVE_CHANGES], want_result=False)
            except OSError:
                pass
            _release(document)
        if docs:
            _release(docs)
        if app:
            try:
                _dispatch_call(app, "Quit", DISPATCH_METHOD, want_result=False)
            except OSError:
                pass
            _release(app)
        try:
            ole32.CoUninitialize()
        except OSError:
            pass


def runs_of(xml: str) -> tuple[str, list[tuple[str, str, str, str]]]:
    """The markup outside the runs, and each run as `(open, props, text, gap)`.

    `gap` is the markup between the run before it and this one, so a merge can
    see whether the two are separated by a paragraph, line or table-cell
    boundary.
    """
    outside: list[str] = []
    runs: list[tuple[str, str, str, str]] = []
    cursor = 0
    gap = ""
    for match in WRAPPER_RE.finditer(xml):
        gap = xml[cursor : match.start()]
        outside.append(gap)
        body = match.group(2)
        props = RPR_RE.search(body)
        text = "".join(RUN_BODY_RE.findall(body))
        runs.append((match.group(1), props.group(0) if props else "", text, gap))
        cursor = match.end()
    outside.append(xml[cursor:])
    return "".join(outside), runs


# The marker comment the fit writes into a run's properties when it did not
# replace a size the run declared (fit_marker in src-tauri/src/formats/docx.rs):
# what the fit did, the size it replaced when the run's own `w:szCs` held the
# document's complex-script size, and which fragments the split wrote beside
# the tag's run.
FIT_MARKER_RE = re.compile(
    r"<!--redactify:fit (added|created)((?: original=\d+)?(?: prefix| suffix)*)-->"
)


def fitted_run(props: str) -> tuple[str, tuple[bool, bool]] | None:
    """A fitted tag run's original properties and which neighbours are its
    fragments, or `None` when no fit is recorded.

    Mirrors `RunFit::unfit_props` in src-tauri/src/formats/docx.rs, which the
    restore uses to undo the fit:

    * a `<!--redactify:fit added ...-->` marker says the fit ADDED a `w:sz` to
      properties that declared none: the added element and the marker go;
    * a `<!--redactify:fit added original=N ...-->` marker says the fit
      REPLACED the `w:sz` of a run whose own `w:szCs` could not hold the
      record: the size `N` goes back into `w:sz` and the marker goes;
    * a `<!--redactify:fit created ...-->` marker says the fit wrote the whole
      properties element for a run that declared none at all: the original run
      had no properties, so the original is the empty string;
    * a `w:szCs` record says the fit REPLACED a size the run declared: the
      recorded size goes back into `w:sz` and the record is dropped.

    The marker also names the fragments the split wrote beside the tag's run;
    the `w:szCs` record cannot, so that scheme merges both neighbours, exactly
    as the restore does.
    """
    marker = FIT_MARKER_RE.search(props)
    if marker:
        fragments = marker.group(2)
        split = (" prefix" in fragments, " suffix" in fragments)
        without_marker = props[: marker.start()] + props[marker.end():]
        original = re.search(r"original=(\d+)", fragments)
        if marker.group(1) == "created":
            return "", split
        # The fit added a size to properties the run declared, or replaced the
        # size of a run whose own `w:szCs` held the document's record.
        size = SIZE_RE.search(without_marker)
        if not size:
            return None
        replacement = (
            f'<w:sz w:val="{original.group(1)}"/>'
            if original
            else ""
        )
        original_props = without_marker[: size.start()] + replacement + without_marker[size.end():]
        return original_props, split
    record = SIZE_RECORD_RE.search(props)
    size = SIZE_RE.search(props)
    if not record or not size or int(size.group(1)) >= int(record.group(1)):
        return None
    restored = SIZE_RE.sub(f'<w:sz w:val="{record.group(1)}"/>', props, count=1)
    return SIZE_RECORD_RE.sub("", restored, count=1), (True, True)


def structure_of(xml: str) -> tuple[str, list[tuple[str, str]]]:
    """A document part as `(markup outside runs, runs)`, with every fit undone.

    Mirrors `restore_fitted_runs` in src-tauri/src/formats/mod.rs: a fitted tag
    run is merged back with exactly the fragments the splitter wrote beside it
    -- the run immediately before it when the fit recorded a prefix, the run
    immediately after it when the fit recorded a suffix, and only when that
    run is not itself fitted, its open tag and properties are identical to the
    tag run's original ones, and no paragraph, line or table-cell boundary
    separates them. The result is the run list the source had, so a run
    property that was lost, an open tag that changed, a run that moved or a
    boundary inserted anywhere else all still differ.
    """
    outside, runs = runs_of(xml)
    # Only a run whose WHOLE text is one tag can be one the fitter wrote: the
    # fitter gives a tag a run of its own. A run that merely contains a tag
    # among other text is an ordinary run the splice wrote into.
    fits = [
        fitted_run(props) if TAG_RE.fullmatch(text) else None
        for _, props, text, _ in runs
    ]
    merged: list[tuple[str, str]] = []
    folded: set[int] = set()
    for index, (open_tag, props, text, gap) in enumerate(runs):
        if index in folded:
            continue
        fit = fits[index]
        if fit is None:
            merged.append((open_tag, props))
            continue
        original, (prefix, suffix) = fit
        # The prefix fragment was processed BEFORE this run, so it is already
        # the last entry: take it back when it is byte-identical to the tag
        # run's original ones and nothing separates the two.
        if (
            prefix
            and merged
            and merged[-1] == (open_tag, original)
            and not crosses_boundary(gap)
        ):
            merged.pop()
        # The suffix fragment comes after this run and has not been emitted
        # yet: mark it folded when it is byte-identical to the tag run's
        # original ones and nothing separates the two.
        if (
            suffix
            and index + 1 < len(runs)
            and fits[index + 1] is None
            and runs[index + 1][:2] == (open_tag, original)
            and not crosses_boundary(runs[index + 1][3])
        ):
            folded.add(index + 1)
        merged.append((open_tag, original))
    return outside, merged


def first_structure_diff(
    source: list[tuple[str, str]], output: list[tuple[str, str]]
) -> str:
    """The first run where two structures differ: at most 25 lines."""
    lines: list[str] = []
    if len(source) != len(output):
        lines.append(f"run counts: source {len(source)}, output {len(output)}")
    for index in range(max(len(source), len(output))):
        src_run = source[index] if index < len(source) else None
        out_run = output[index] if index < len(output) else None
        if src_run == out_run:
            continue
        lines.append(f"first mismatching run: {index}")
        lines.append(f"  source: {src_run!r}")
        lines.append(f"  output: {out_run!r}")
        break
    return chr(10).join(lines[:25])


def crosses_boundary(markup: str) -> bool:
    """Whether markup ends a paragraph, line, text box or table cell."""
    return any(marker in markup for marker in BOUNDARY_MARKERS)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--term", action="append", help="a rule pattern to scan for (default: proposal, total)")
    parser.add_argument("--content-only", action="store_true", help="skip the layout checks and rendering")
    args = parser.parse_args()

    failures = content_failures(args.source, args.output, args.term or ["proposal", "total"])
    if args.content_only:
        for line in failures:
            print(f"FAIL: {line}")
        print("RESULT:", "FAIL" if failures else "PASS")
        return 1 if failures else 0

    source, output = members(args.source), members(args.output)
    out_map = without_marker(dict(source), dict(output))
    out_names = set(out_map)

    # 1. Part-level byte identity outside the editable set.
    different = sorted(
        name
        for name, raw in source
        if name in out_names
        and not EDITABLE_RE.match(name)
        and out_map.get(name) != raw
    )
    if different:
        failures.append(f"byte-differs: {', '.join(different)}")
    missing = sorted(name for name, _ in source if name not in out_names)
    if missing:
        failures.append(f"missing: {', '.join(missing)}")
    added = sorted(out_names - {name for name, _ in source})
    if added:
        failures.append(f"added: {', '.join(added)}")
    print(f"parts: {len(source)} -> {len(output)}; unchanged outside editable set: "
          f"{'OK' if not (different or missing or added) else 'FAIL'}")

    # 2. document.xml carries the same runs, with the fit undone.
    def document_xml(document: list[tuple[str, bytes]]) -> str:
        return next(
            (
                raw.decode("utf-8", "replace")
                for name, raw in document
                if name == "word/document.xml"
            ),
            "",
        )

    structure_src = structure_of(document_xml(source))
    structure_out = structure_of(document_xml(output))
    structure_ok = structure_src == structure_out
    print(f"document.xml structure (runs, fit undone): {'OK' if structure_ok else 'FAIL'}")
    if not structure_ok:
        failures.append("document.xml changed beyond the fit")
        print(first_structure_diff(structure_src[1], structure_out[1]))

    # 4. Layout-pressure numbers, from the output.
    doc_xml = document_xml(output)
    tokens = [token for body in RUN_BODY_RE.findall(doc_xml) for token in body.split()]
    longest = max((len(token), token) for token in tokens) if tokens else (0, "")
    exact = len(LINE_RULE_RE.findall(doc_xml))
    print(f"longest unbreakable token: {longest[0]} chars {longest[1]!r}")
    print(f"w:lineRule=\"exact\" occurrences: {exact}")

    # 3. Render both and compare page counts. LibreOffice is the primary
    # renderer; Word COM is the fallback when it is not installed. Neither
    # available is exit code 3.
    soffice = find_soffice()
    render_pages = render_page_count
    if soffice:
        engine = f"LibreOffice ({soffice})"
    else:
        print("render: LibreOffice not found, trying Word COM")
        # Word COM needs no executable path: the probe asks COM for Word.
        count, detail = word_page_count(args.source)
        if count < 0:
            print(f"render: SKIPPED (Word COM unavailable: {detail})")
            return 3 if not failures else 2
        engine = "Word COM"
        render_pages = lambda docx, out_dir: word_page_count(docx)
    print(f"render engine: {engine}")
    pages = []
    for label, path in (("source", args.source), ("output", args.output)):
        if soffice:
            with tempfile.TemporaryDirectory() as tmp:
                count, detail = render_page_count(soffice, path, Path(tmp))
        else:
            count, detail = word_page_count(path)
        pages.append(count)
        print(f"render {label}: {'FAILED' if count < 0 else count} pages {detail}")
    if pages[0] >= 0 and pages[1] < 0:
        failures.append("output failed to convert")
    elif pages[0] >= 0:
        delta = pages[1] - pages[0]
        print(f"page-count delta: {delta:+d}")
        if delta > 0:
            failures.append(f"page count grew by {delta}")

    for line in failures:
        print(f"FAIL: {line}")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
