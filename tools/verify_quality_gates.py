#!/usr/bin/env python3
"""Test quality gates of the test-suite specification (spec 1.2 section 20).

Scans the Python (tests/), TypeScript (src/**/*.test.ts[x]) and Rust
(src-tauri/tests/) test files. Owner decision 2026-12-19: Gates 1 and 7 are
ENFORCED (a failure exits 1); the others are REPORTED only.

  Gate 1  Traceability     ENFORCED  each test file cites a requirement,
                                     contract or assessment item
  Gate 2  Technique        reported  files carrying a "Technique:" tag
  Gate 3  Oracle           reported  files carrying an "Oracle:" tag; whether
                                     an expected value comes from a requirement
                                     needs manual review
  Gate 4  Meaningful fail  manual    needs a broken implementation to run
                                     against (spec section 20, item 4)
  Gate 5  Determinism      manual    not decidable from the source text
  Gate 6  Synthetic data   reported  files carrying a synthetic-data marker
  Gate 7  No weakening     ENFORCED  no skip/ignore/only markers; an xfail is
                                     allowed only with strict=True and a reason
                                     citing DEF-n (AGENTS.md hard rule 2). A
                                     runtime pytest.skip() call is a warning.

Static text checks only: no test is run. Usage:

    python tools/verify_quality_gates.py                    all languages
    python tools/verify_quality_gates.py --skip-rust        Python and TypeScript
    python tools/verify_quality_gates.py --language-checkers  per-language table
    python tools/verify_quality_gates.py --verbose          list report-only gaps
    python tools/verify_quality_gates.py --json             machine-readable

Exit 0 when Gates 1 and 7 hold for every file, 1 otherwise.
"""

import argparse
import ast
import json
import re
import sys
from pathlib import Path
from typing import Dict, List, Optional

PROJECT_ROOT = Path(__file__).resolve().parent.parent

# A citation of a requirement, contract or assessment item (spec section 9):
# a requirement marker, a TRD or spec section, a deferred item (DEF-n), an
# owner decision (D-n) or a PRD requirement ID.
TRACE = re.compile(
    r"pytest\.mark\.requirement\("
    r"|Requirement:"
    r"|\bTRD\s*(?:1\.\d\s*)?(?:§|section\s*)?\d"
    r"|\bDEF-\d+"
    r"|\bD-\d+\b"
    r"|\bPRD\b"
    r"|\b(?:FR|NFR|SEC|REQ|RFV)-\d+"
    r"|\bspec(?:ification)?\s*(?:§|section)\s*\d",
    re.IGNORECASE,
)
TECHNIQUE = re.compile(r"Technique\s*:")
ORACLE = re.compile(r"Oracle\s*:")
SYNTHETIC = re.compile(r"TEST_|FAKE[-_]|synthetic|example\.(?:com|org)|tempfile|tmp_path", re.IGNORECASE)

TS_WEAKENING = re.compile(r"\b(?:it|test|describe)\.(?:skip|only|todo)\s*\(|\bx(?:it|describe|test)\s*\(")
RUST_WEAKENING = re.compile(r"#\[\s*ignore\b")
DEF_ITEM = re.compile(r"\bDEF-\d+")


def _dotted(node: ast.AST) -> str:
    """'pytest.mark.xfail' for the expression pytest.mark.xfail."""
    parts = []
    while isinstance(node, ast.Attribute):
        parts.append(node.attr)
        node = node.value
    if isinstance(node, ast.Name):
        parts.append(node.id)
    return ".".join(reversed(parts))


def _string_args(call: ast.Call) -> str:
    texts = [a.value for a in call.args if isinstance(a, ast.Constant) and isinstance(a.value, str)]
    texts += [
        k.value.value
        for k in call.keywords
        if isinstance(k.value, ast.Constant) and isinstance(k.value.value, str)
    ]
    return " ".join(texts)


def python_weakening(source: str, path: Path) -> tuple:
    """(failures, warnings) for Gate 7 in one Python file, found with ast."""
    failures: List[str] = []
    warnings: List[str] = []
    try:
        tree = ast.parse(source, filename=str(path))
    except SyntaxError as error:
        # Unparsed means unchecked: fail rather than pass a file nobody read.
        return [f"not checked, cannot parse: {error.msg} (line {error.lineno})"], []
    # The callee of a call is visited on its own too; judge it through the call.
    callees = {id(n.func) for n in ast.walk(tree) if isinstance(n, ast.Call)}
    for node in ast.walk(tree):
        if id(node) in callees:
            continue
        target = node.func if isinstance(node, ast.Call) else node
        name = _dotted(target) if isinstance(target, ast.Attribute) else ""
        line = getattr(node, "lineno", 0)
        if name in ("pytest.mark.skip", "pytest.mark.skipif"):
            failures.append(f"line {line}: {name}")
        elif name == "pytest.xfail":
            failures.append(f"line {line}: runtime pytest.xfail()")
        elif name == "pytest.mark.xfail":
            call = node if isinstance(node, ast.Call) else None
            strict = call is not None and any(
                k.arg == "strict" and isinstance(k.value, ast.Constant) and k.value.value is True
                for k in call.keywords
            )
            cites_def = call is not None and bool(DEF_ITEM.search(_string_args(call)))
            if not (strict and cites_def):
                failures.append(f"line {line}: xfail without strict=True and a DEF-n reason")
        elif name == "pytest.skip" and isinstance(node, ast.Call):
            warnings.append(f"line {line}: runtime pytest.skip()")
    return sorted(set(failures)), sorted(set(warnings))


def regex_weakening(source: str, pattern: re.Pattern) -> List[str]:
    return [
        f"line {source.count(chr(10), 0, m.start()) + 1}: {m.group(0).strip()}"
        for m in pattern.finditer(source)
    ]


def check_file(path: Path, language: str) -> Dict:
    # utf-8-sig: a byte order mark would otherwise stop ast from parsing.
    source = path.read_text(encoding="utf-8-sig", errors="replace")
    if language == "python":
        weakening, warnings = python_weakening(source, path)
    elif language == "typescript":
        weakening, warnings = regex_weakening(source, TS_WEAKENING), []
    else:
        weakening, warnings = regex_weakening(source, RUST_WEAKENING), []
    return {
        "file": path.relative_to(PROJECT_ROOT).as_posix(),
        "traced": bool(TRACE.search(source)),
        "technique": bool(TECHNIQUE.search(source)),
        "oracle": bool(ORACLE.search(source)),
        "synthetic": bool(SYNTHETIC.search(source)),
        "weakening": weakening,
        "warnings": warnings,
    }


def collect(skip_rust: bool, root: Path = PROJECT_ROOT) -> Dict[str, List[Path]]:
    files = {
        "python": sorted((root / "tests").rglob("test_*.py")),
        "typescript": sorted(
            p for p in (root / "src").rglob("*.test.ts*") if p.suffix in (".ts", ".tsx")
        ),
    }
    if not skip_rust:
        files["rust"] = sorted((root / "src-tauri" / "tests").rglob("*.rs"))
    return {
        lang: [p for p in paths if "node_modules" not in p.parts and "__pycache__" not in p.parts]
        for lang, paths in files.items()
    }


def run(skip_rust: bool = False, root: Optional[Path] = None) -> Dict:
    global PROJECT_ROOT
    if root is not None:
        PROJECT_ROOT = root
    results = {
        lang: [check_file(p, lang) for p in paths]
        for lang, paths in collect(skip_rust, PROJECT_ROOT).items()
    }
    every = [r for rs in results.values() for r in rs]
    return {
        "languages": results,
        "untraced": [r["file"] for r in every if not r["traced"]],
        "weakened": {r["file"]: r["weakening"] for r in every if r["weakening"]},
        "warnings": {r["file"]: r["warnings"] for r in every if r["warnings"]},
        "passed": all(r["traced"] and not r["weakening"] for r in every),
    }


def print_report(report: Dict, verbose: bool, per_language: bool) -> None:
    langs = report["languages"]
    every = [r for rs in langs.values() for r in rs]
    total = len(every)

    def count(key: str) -> int:
        return sum(1 for r in every if r[key])

    print(f"Test quality gates (spec 1.2 section 20): {total} test files")
    if per_language:
        for lang, rs in langs.items():
            print(
                f"  {lang:<11} {len(rs):>4} files  traced {sum(r['traced'] for r in rs):>4}"
                f"  technique {sum(r['technique'] for r in rs):>4}"
                f"  oracle {sum(r['oracle'] for r in rs):>4}"
                f"  synthetic {sum(r['synthetic'] for r in rs):>4}"
            )
    g1 = "PASS" if not report["untraced"] else "FAIL"
    g7 = "PASS" if not report["weakened"] else "FAIL"
    print(f"Gate 1 Traceability    {g1}  {total - len(report['untraced'])}/{total} files cite a requirement")
    for f in report["untraced"]:
        print(f"    untraced: {f}")
    print(f"Gate 2 Technique       report  {count('technique')}/{total} files tagged")
    print(f"Gate 3 Oracle          report  {count('oracle')}/{total} files tagged; provenance needs manual review")
    print("Gate 4 Meaningful fail manual  needs a run against a broken implementation")
    print("Gate 5 Determinism     manual  not decidable from the source")
    print(f"Gate 6 Synthetic data  report  {count('synthetic')}/{total} files carry a synthetic-data marker")
    print(f"Gate 7 No weakening    {g7}  {len(report['weakened'])} files with a skip/ignore/only marker")
    for f, items in report["weakened"].items():
        for item in items:
            print(f"    weakened: {f} {item}")
    for f, items in report["warnings"].items():
        for item in items:
            print(f"    warning:  {f} {item}")
    if verbose:
        for key, label in (("technique", "no Technique:"), ("oracle", "no Oracle:"), ("synthetic", "no synthetic marker")):
            for r in every:
                if not r[key]:
                    print(f"    {label}: {r['file']}")
    print("RESULT: " + ("PASS" if report["passed"] else "FAIL") + " (Gates 1 and 7 enforced)")


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--language-checkers", action="store_true", help="add a per-language table")
    parser.add_argument("--skip-rust", action="store_true", help="leave out src-tauri/tests")
    parser.add_argument("--verbose", action="store_true", help="list every report-only gap")
    parser.add_argument("--json", action="store_true", help="print the report as JSON")
    args = parser.parse_args(argv)

    if sys.platform == "win32":
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    report = run(skip_rust=args.skip_rust)
    if args.json:
        print(json.dumps(report, indent=2))
    else:
        print_report(report, args.verbose, args.language_checkers)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
