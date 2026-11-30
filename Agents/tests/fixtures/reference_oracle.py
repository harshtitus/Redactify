#!/usr/bin/env python3
"""
Redactify reference oracle (HUMAN-OWNED, agents must not edit).

Independent Python implementation of the matching, overlap, replacement and
numbering rules in docs/REDACTIFY_TRD.md sections 5-6. It generates
`input/`, `expected/`, `rules/` and `manifest.json`, plus CHECKSUMS.sha256.

    python3 reference_oracle.py            # regenerate everything
    python3 reference_oracle.py --check    # regenerate in memory, fail on any diff

The Rust implementation is correct when it reproduces `expected/` and the
spans in `manifest.json`. Offsets are UTF-8 BYTE offsets within a segment.
"""
import csv, hashlib, io, json, pathlib, re, shutil, sys

ROOT = pathlib.Path(__file__).resolve().parent
PRESETS = ROOT.parent.parent / "config" / "default-presets.json"
FIXED_TAG = "[REDACTED]"
SPECIFICITY = {"literal": 3, "phrase": 2, "preset": 1, "regex": 0}


# ---------- validators ----------
def _digits(s): return [int(c) for c in s if c.isdigit()]

def luhn(s):
    d = _digits(s)
    if not 13 <= len(d) <= 19: return False
    t = 0
    for i, x in enumerate(reversed(d)):
        if i % 2: x = x * 2 - 9 if x * 2 > 9 else x * 2
        t += x
    return t % 10 == 0

def tfn(s):
    d = _digits(s)
    return len(d) == 9 and sum(a * b for a, b in zip(d, [1, 4, 3, 7, 5, 8, 6, 9, 10])) % 11 == 0

def abn(s):
    d = _digits(s)
    if len(d) != 11: return False
    d[0] -= 1
    return sum(a * b for a, b in zip(d, [10, 1, 3, 5, 7, 9, 11, 13, 15, 17, 19])) % 89 == 0

def iban(s):
    s = s.replace(" ", "").upper()
    if not 15 <= len(s) <= 34 or not s.isalnum(): return False
    r = s[4:] + s[:4]
    n = "".join(str(int(c, 36)) for c in r)
    return int(n) % 97 == 1

VALIDATORS = {None: lambda s: True, "luhn": luhn, "tfn": tfn, "abn": abn, "iban": iban}


# ---------- rules ----------
def preset_rule(rule_id, **over):
    for p in json.load(open(PRESETS))["presets"]:
        for r in p["rules"]:
            if r["id"] == rule_id:
                r = dict(r); r.update(over); return r
    raise KeyError(rule_id)

def custom(rid, pattern, match_type, label, **kw):
    r = {"id": rid, "name": rid, "pattern": pattern, "match_type": match_type,
         "case_sensitive": True, "whole_word": False, "category": "custom",
         "label": label, "priority": 100, "enabled": True}
    r.update(kw)
    return r

def fixture_rules():
    return [
        preset_rule("preset:pii-au:email"),
        preset_rule("preset:pii-au:au-mobile"),
        preset_rule("preset:pii-au:card"),
        preset_rule("preset:pii-au:au-tfn"),
        custom("custom:john", "John", "literal", "NAME", whole_word=True),
        custom("custom:john-smith", "John Smith", "phrase", "NAME", whole_word=True),
        custom("custom:falcon", "Project Falcon", "phrase", "PROJECT",
               case_sensitive=False, whole_word=True),
        custom("custom:acme", "Acme Pty Ltd", "literal", None),  # no label: falls back to fixed tag
    ]

def compile_rule(r):
    mt = r["match_type"]
    if mt == "literal": pat = re.escape(r["pattern"])
    elif mt == "phrase": pat = r"\s+".join(re.escape(w) for w in r["pattern"].split())
    else: pat = r["pattern"]
    return re.compile(pat, 0 if r["case_sensitive"] else re.I)


# ---------- engine ----------
def find_spans(text, rules):
    """Return resolved spans [(rule, start_b, end_b, matched_text)] in byte offsets."""
    boff = [0]
    for ch in text: boff.append(boff[-1] + len(ch.encode("utf-8")))
    cands = []
    for r in rules:
        if not r["enabled"]: continue
        for m in compile_rule(r).finditer(text):
            s, e = m.span()
            if s == e: continue
            if r["whole_word"]:
                if s > 0 and (text[s - 1].isalnum() or text[s - 1] == "_"): continue
                if e < len(text) and (text[e].isalnum() or text[e] == "_"): continue
            if not VALIDATORS[r.get("validator")](m.group(0)): continue
            cands.append((r, boff[s], boff[e], m.group(0)))
    order = sorted(cands, key=lambda c: (-c[0]["priority"], -(c[2] - c[1]),
                                         -SPECIFICITY[c[0]["match_type"]], c[1], c[0]["id"]))
    chosen = []
    for c in order:
        if all(c[2] <= o[1] or c[1] >= o[2] for o in chosen): chosen.append(c)
    return sorted(chosen, key=lambda c: c[1])


class Numberer:
    def __init__(self): self.seen, self.n = {}, 0
    def number(self, label, value):
        k = (label, value)
        if k not in self.seen:
            self.n += 1; self.seen[k] = self.n
        return self.seen[k]


def placeholder(rule, matched, mode, numberer):
    if mode == "blank":
        return "".join(c if c in "\r\n" else " " for c in matched)
    if mode == "labelled" and rule.get("label"):
        return f"[REDACTED-{rule['label']}-{numberer.number(rule['label'], matched):04d}]"
    return FIXED_TAG


def redact_segment(text, rules, mode, numberer):
    spans = find_spans(text, rules)
    src = text.encode("utf-8")
    out, cursor, info, rep = bytearray(), 0, [], []
    for rule, s, e, matched in spans:
        out += src[cursor:s]
        ph = placeholder(rule, matched, mode, numberer)
        rs = len(out); out += ph.encode("utf-8")
        info.append({"rule_id": rule["id"], "start": s, "end": e})
        rep.append({"redacted_start": rs, "redacted_end": len(out), "replacement": ph})
        cursor = e
    out += src[cursor:]
    return out.decode("utf-8"), info, rep


# ---------- formats ----------
def run_txt(raw, rules, mode):
    text = raw.decode("utf-8")
    n = Numberer()
    out, info, rep = redact_segment(text, rules, mode, n)
    for i in info: i["segment_id"] = "text"
    for i in rep: i["segment_id"] = "text"
    return out.encode("utf-8"), info, rep

def csv_term(text): return "\r\n" if "\r\n" in text else "\n"

def csv_write(rows, term):
    buf = io.StringIO()
    csv.writer(buf, lineterminator=term, quoting=csv.QUOTE_MINIMAL).writerows(rows)
    return buf.getvalue()

def run_csv(raw, rules, mode):
    text = raw.decode("utf-8"); term = csv_term(text)
    rows = list(csv.reader(io.StringIO(text, newline="")))
    n = Numberer(); info, rep = [], []
    for ri, row in enumerate(rows):
        for ci, cell in enumerate(row):
            out, i, r = redact_segment(cell, rules, mode, n)
            row[ci] = out
            sid = f"csv:r{ri}:c{ci}"
            for x in i: x["segment_id"] = sid
            for x in r: x["segment_id"] = sid
            info += i; rep += r
    return csv_write(rows, term).encode("utf-8"), info, rep

def ptr_escape(k): return k.replace("~", "~0").replace("/", "~1")

def run_json(raw, rules, mode):
    obj = json.loads(raw.decode("utf-8"))
    n = Numberer(); info, rep = [], []
    def walk(v, path):
        if isinstance(v, str):
            out, i, r = redact_segment(v, rules, mode, n)
            for x in i: x["segment_id"] = path
            for x in r: x["segment_id"] = path
            info.extend(i); rep.extend(r)
            return out
        if isinstance(v, list): return [walk(x, f"{path}/{k}") for k, x in enumerate(v)]
        if isinstance(v, dict): return {k: walk(x, f"{path}/{ptr_escape(k)}") for k, x in v.items()}
        return v
    res = walk(obj, "")
    return (json.dumps(res, indent=2, ensure_ascii=False) + "\n").encode("utf-8"), info, rep

RUNNERS = {"txt": run_txt, "md": run_txt, "csv": run_csv, "json": run_json}

def canonical(fmt, raw):
    try:
        text = raw.decode("utf-8")
        if fmt == "csv":
            return csv_write(list(csv.reader(io.StringIO(text, newline=""))), csv_term(text)).encode() == raw
        if fmt == "json":
            return (json.dumps(json.loads(text), indent=2, ensure_ascii=False) + "\n").encode() == raw
    except Exception:
        return False
    return True


# ---------- fixture inputs ----------
U = "Zo\u00eb M\u00fcller"
BASIC = (
    f"Customer: {U}\n"
    "Email: zoe.mueller@example.com (again: zoe.mueller@example.com)\n"
    "Backup email: ZOE.MUELLER@EXAMPLE.COM\n"
    "Mobile: 0412 345 678, alt +61 498 765 432\n"
    "Card: 4111 1111 1111 1111 (valid), 4111 1111 1111 1112 (fails Luhn: must NOT match)\n"
    "TFN: 123 456 782 (valid) and 123 456 789 (bad checksum: must NOT match)\n"
    "John Smith met John at Acme Pty Ltd about Project\nFalcon and project falcon.\n"
    "Johnson is not John (whole word).\n"
)
CSV_IN = (
    "id,name,email,note\n"
    f"1,{U},zoe.mueller@example.com,\"Call 0412 345 678, then email\"\n"
    "2,John Smith,js@example.org,\"line one\nProject Falcon line two\"\n"
    "3,Acme Pty Ltd,zoe.mueller@example.com,plain\n"
)
JSON_OBJ = {
    "id": 1, "name": U,
    "contact": {"email": "zoe.mueller@example.com", "phones": ["0412 345 678", "none"]},
    "notes": "Card 4111 1111 1111 1111 on file; Project Falcon",
    "Project Falcon": "key names are not redacted",
    "tags": [], "active": True, "score": 1.5, "nothing": None,
}
MD_IN = (
    "# Notes for Project Falcon\n\n"
    f"Contact: [{U}](mailto:zoe.mueller@example.com)\n\n"
    "```text\ncard 4111 1111 1111 1111\n```\n\n"
    "John Smith and John.\n"
)

def inputs():
    return {
        "basic.txt": BASIC.encode(),
        "basic_crlf.txt": BASIC.replace("\n", "\r\n").encode(),
        "people.csv": CSV_IN.encode(),
        "record.json": (json.dumps(JSON_OBJ, indent=2, ensure_ascii=False) + "\n").encode(),
        "notes.md": MD_IN.encode(),
        "empty.txt": b"",
        # canonical-form guard cases
        "non_canonical.json": b'{"a":"zoe.mueller@example.com"}',
        "no_final_newline.csv": b"id,email\n1,zoe.mueller@example.com",
        # error cases
        "invalid_utf8.txt": b"abc \xff\xfe def",
        "broken.json": b'{"a": ',
    }

CASES = [  # name, format
    ("basic.txt", "txt"), ("basic_crlf.txt", "txt"), ("people.csv", "csv"),
    ("record.json", "json"), ("notes.md", "md"), ("empty.txt", "txt"),
]
MODES = ["fixed", "labelled", "blank"]


def build():
    """Return {relative_path: bytes} for every generated file."""
    files, rules = {}, fixture_rules()
    files["rules/fixture-rules.json"] = (json.dumps(rules, indent=2) + "\n").encode()
    ins = inputs()
    for name, data in ins.items(): files[f"input/{name}"] = data
    manifest = {"schema_version": 1, "fixed_tag": FIXED_TAG, "blank_char": " ",
                "rules_file": "rules/fixture-rules.json",
                "offsets": "UTF-8 byte offsets within the segment",
                "cases": [], "guard_cases": [], "error_cases": []}
    for name, fmt in CASES:
        case = {"name": name, "format": fmt, "input": f"input/{name}",
                "compare": "json-semantic" if fmt == "json" else "csv-semantic" if fmt == "csv" else "bytes",
                "roundtrip_compare": "bytes" if fmt in ("txt", "md") else "bytes",
                "modes": {}}
        assert canonical(fmt, ins[name]), name
        for mode in MODES:
            out, info, rep = RUNNERS[fmt](ins[name], rules, mode)
            files[f"expected/{mode}/{name}"] = out
            case["spans"] = info
            case["modes"][mode] = {"file": f"expected/{mode}/{name}", "replacements": rep}
        manifest["cases"].append(case)
    for name, fmt in [("non_canonical.json", "json"), ("no_final_newline.csv", "csv")]:
        assert not canonical(fmt, ins[name])
        out, info, rep = RUNNERS[fmt](ins[name], rules, "fixed")
        files[f"expected/fixed/{name}"] = out
        manifest["guard_cases"].append({
            "name": name, "format": fmt, "input": f"input/{name}",
            "irreversible_expected": f"expected/fixed/{name}",
            "compare": "json-semantic" if fmt == "json" else "csv-semantic",
            "reversible_error": "NOT_ROUND_TRIP_SAFE"})
    manifest["error_cases"] = [
        {"input": "input/invalid_utf8.txt", "error": "INVALID_ENCODING"},
        {"input": "input/broken.json", "error": "INVALID_DOCUMENT"}]
    files["manifest.json"] = (json.dumps(manifest, indent=2) + "\n").encode()
    return files


def sanity():
    """Self-checks that the oracle encodes what the TRD says."""
    ins = inputs(); rules = fixture_rules()
    fixed = RUNNERS["txt"](ins["basic.txt"], rules, "fixed")[0].decode()
    lab = RUNNERS["txt"](ins["basic.txt"], rules, "labelled")[0].decode()
    assert "4111 1111 1111 1112" in fixed and "123 456 789" in fixed          # validators reject
    assert "[REDACTED-EMAIL-0001] (again: [REDACTED-EMAIL-0001])" in lab      # same value, same number
    assert "[REDACTED-EMAIL-0002]" in lab                                     # case-sensitive distinct
    assert "Johnson" in lab                                                   # whole word
    assert "[REDACTED-NAME-" in lab and "[REDACTED]" in lab                   # label + no-label fallback
    assert lab.count("[REDACTED-PROJECT-") == 2                               # distinct case variants
    nums = re.findall(r"\[REDACTED-[A-Z-]+-(\d{4})\]", lab)
    assert len(set(nums)) == len(set(re.findall(r"\[REDACTED-[A-Z-]+-\d{4}\]", lab)))  # global counter


def write_all(files):
    for sub in ("input", "expected", "rules"):
        shutil.rmtree(ROOT / sub, ignore_errors=True)
    for rel, data in files.items():
        p = ROOT / rel; p.parent.mkdir(parents=True, exist_ok=True); p.write_bytes(data)
    lines = []
    for p in sorted(ROOT.rglob("*")):
        if p.is_file() and p.name != "CHECKSUMS.sha256" and "__pycache__" not in p.parts:
            lines.append(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.relative_to(ROOT).as_posix()}")
    (ROOT / "CHECKSUMS.sha256").write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    sanity()
    files = build()
    if "--check" in sys.argv:
        bad = [r for r, d in files.items() if not (ROOT / r).exists() or (ROOT / r).read_bytes() != d]
        if bad: sys.exit("MISMATCH: " + ", ".join(bad))
        print("fixtures match oracle")
    else:
        write_all(files); print(f"wrote {len(files)} files")
