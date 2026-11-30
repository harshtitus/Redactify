#!/usr/bin/env python3
"""Redactify file-purpose audit.

Decides, for every file in the repository, whether it serves a purpose in
building, running or testing the shipped application, or is a historical,
scratch or duplicate artifact that can be deleted.

A file is *referenced* when its name (or path) appears in another text file in
the repository -- an import, a `mod` declaration, a test path, a script call or
a documentation link. Build manifests and conventional entry points count as
essential even when nothing references them by name.

Enhancements in this version:
- The protected list is parsed from ``tools/verify_all.ps1`` at run time (the
  single source named by AGENTS.md) so it cannot drift from the gate.
- SHA-256 digests for duplicate detection.
- Per-file size reporting in bytes.
- A ``Decision`` column (KEEP / REVIEW / DELETE) alongside each category
  verdict, and per-category rationale so the report stands on its own.
- ``--json`` emits a machine-readable summary alongside the markdown report.
- Robust walk: unreadable and symlinked directories are skipped, and a missing
  or unparseable protected array falls back to the built-in list.

Usage (from the repo root):
    .\\.venv\\Scripts\\python.exe tools\\file_purpose_audit.py [--out FILE] [--json]

Options:
    --out FILE       Write the report to this file as well as stdout
    --json           Output machine-readable JSON summary (in addition to human-readable)

Read-only: it opens files but writes only the report it prints.
"""

import argparse
import hashlib
import json
import os
import re
import sys

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

SKIP_DIRS = {
    "node_modules", "target", ".venv", ".git", "dist", "build",
    "__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache",
    "out_review",  # designated generated-output dir (AGENTS.md: never delete)
}

# Generated audit outputs must never be treated as reference sources: they
# enumerate every path in the repository, so a single match inside one would
# mark every file "referenced" and defeat the heuristic. Prefer writing reports
# outside the repository (a temp path); this set is the safety net.
CORPUS_SKIP_NAMES = {
    "audit_json_summary.json",
    "file_audit_report.md",
}

# Text files whose contents are searched for references.
TEXT_EXTS = {
    ".py", ".rs", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs",
    ".json", ".json5", ".toml", ".md", ".txt", ".yaml", ".yml",
    ".ps1", ".cmd", ".bat", ".sh", ".html", ".css", ".ini", ".cfg",
    ".xml", ".gitignore", ".prettierignore", ".sha256", "",
}

# The single source of protected paths is the $protected array in
# tools/verify_all.ps1.  We parse it here so the audit labels never drift
# from the gate; a fallback tuple is kept in case the file cannot be read.
def load_protected():
    """Parse the ``$protected`` array from ``tools/verify_all.ps1``.

    AGENTS.md names that array as the single source of truth.  Returns
    ``(list_of_paths, source_tag)`` where *source_tag* is either
    ``"verify_all.ps1 $protected"`` or ``"fallback"``.
    """
    script = os.path.join(REPO_ROOT, "tools", "verify_all.ps1")
    try:
        with open(script, "r", encoding="utf-8", errors="ignore") as handle:
            text = handle.read()
    except OSError:
        return list(PROTECTED_FALLBACK), "fallback"
    match = re.search(r"\$protected\s*=\s*@\((.*?)\)", text, re.S)
    if not match:
        return list(PROTECTED_FALLBACK), "fallback"
    paths = re.findall(r"'([^']+)'", match.group(1))
    if not paths:
        return list(PROTECTED_FALLBACK), "fallback"
    return paths, "verify_all.ps1 $protected"

# Fallback list — mirrors the $protected array in tools/verify_all.ps1, used
# only when the parser cannot read it. Keep it in step with that array.
PROTECTED_FALLBACK = (
    "AGENTS.md",
    "Archive/",
    "tests/fixtures/**",
    "Agents/tests/fixtures/**",
    "Agents/config/default-presets.json",
    "Agents/PROTECTED.sha256",
    "docs/REDACTIFY_TRD_1_4.md",
    "docs/REDACTIFY_CONOPS.md",
    ".github/hooks/**",
    ".github/agents/**",
)

PROTECTED, PROTECTED_SOURCE = load_protected()

# Build/runtime manifests and conventional entry points: essential whatever
# references them, because the toolchain loads them by name or convention.
ESSENTIAL_NAMES = {
    "Cargo.toml", "Cargo.lock", "package.json", "package-lock.json",
    "tauri.conf.json", "build.rs", "main.rs", "lib.rs", "main.tsx",
    "App.tsx", "index.html", "vite.config.ts", "vitest.config.ts",
    "tsconfig.json", "tsconfig.node.json", "eslint.config.js",
    "pytest.ini", "requirements.txt", "conftest.py", ".gitignore",
    "default.json",  # src-tauri/capabilities/default.json
}

# Conventional entry points that nothing imports by name.
ENTRYPOINT_STEMS = {"main", "lib", "build", "cli", "__main__", "index", "setup"}

# Stems that are always loaded by convention in their directory.
CONVENTIONAL_STEMS = {"mod", "__init__", "base"}


def rel_of(path):
    return os.path.relpath(path, REPO_ROOT).replace("\\", "/")


def is_protected(rel):
    if rel in PROTECTED:
        return True
    return any(rel == p or rel.startswith(p + "/") for p in PROTECTED)


def walk_files():
    out = []
    for dirpath, dirnames, filenames in os.walk(REPO_ROOT, onerror=lambda e: None):
        # Skip system dirs and symlinked directories that could cause loops.
        dirnames[:] = sorted(
            d for d in dirnames
            if d not in SKIP_DIRS
            and not os.path.islink(os.path.join(dirpath, d))
        )
        for name in sorted(filenames):
            full = os.path.join(dirpath, name)
            rel = rel_of(full)
            if any(part in SKIP_DIRS for part in rel.split("/")):
                continue
            out.append((full, rel))
    return out


def read_text(full, limit=400_000):
    ext = os.path.splitext(full)[1].lower()
    if ext not in TEXT_EXTS:
        return None
    try:
        if os.path.getsize(full) > limit:
            return None
        with open(full, "r", encoding="utf-8", errors="ignore") as handle:
            return handle.read()
    except OSError:
        return None


def build_corpus(files):
    corpus = {}
    for full, rel in files:
        if os.path.basename(rel) in CORPUS_SKIP_NAMES:
            continue
        text = read_text(full)
        if text is not None:
            corpus[rel] = text
    return corpus


def referenced(rel, corpus):
    """Whether another text file names this file or its stem."""
    base = os.path.basename(rel)
    stem = os.path.splitext(base)[0]
    keys = {base}
    if len(stem) >= 3:  # avoid matching every "a" or "io"
        keys.add(stem)
    for other_rel, text in corpus.items():
        if other_rel == rel:
            continue
        for key in keys:
            if key in text:
                return True, other_rel
    return False, None


def is_test_file(rel):
    base = os.path.basename(rel)
    return (
        ".test." in base
        or ".spec." in base
        or base.startswith("test_")
        or base.endswith("_test.rs")
        or "/tests/" in rel
        or rel.startswith("tests/")
    )


def classify(rel, corpus, dup_of):
    base = os.path.basename(rel)
    stem = os.path.splitext(base)[0]
    ext = os.path.splitext(base)[1].lower()

    if base in CORPUS_SKIP_NAMES:
        return "scratch", "Generated audit report artifact (regenerable)"
    if is_protected(rel):
        return "protected", "Protected: never edit (verify_all.ps1 $protected)"
    if base in ESSENTIAL_NAMES:
        return "essential", "Build/runtime manifest or entry point"
    if stem in ENTRYPOINT_STEMS and ext in {".py", ".rs", ".ts", ".tsx", ".js"}:
        return "essential", f"Conventional entry point ({stem}{ext})"

    ref, via = referenced(rel, corpus)

    if dup_of and not ref:
        return "duplicate", f"Byte-identical to {dup_of}"

    if rel.startswith("tests/fixtures/") or rel.startswith("Agents/tests/fixtures/"):
        return "fixture", "Test fixture (protected tree)" if rel.startswith("tests/fixtures/") else "Test fixture (historical)"

    # Cargo integration tests and examples are compiled by `cargo test` even
    # though no source file names them.
    if ext == ".rs" and rel.startswith(("src-tauri/tests/", "src-tauri/examples/")):
        return "used", "Cargo test/example target (built by cargo)"

    if ext in {".py", ".rs", ".ts", ".tsx"} and "/" in rel and (
        rel.startswith(("redactify/", "src/", "src-tauri/src/"))
    ):
        if is_test_file(rel):
            return "used", "Test file (run by the test runner)"
        if stem in CONVENTIONAL_STEMS:
            return "used", f"Conventional module ({base})"
        if ref:
            return "used", f"Referenced by {via}"
        return "unused", "Source file with no reference found"

    if ext in {".ps1", ".cmd", ".bat", ".sh"}:
        if ref:
            return "used", f"Script referenced by {via}"
        return "scripts", "Standalone script"

    if rel.startswith("tools/"):
        return ("used", f"Tool referenced by {via}") if ref else ("tools", "One-off tool script")
    if rel.startswith("scripts/"):
        return ("used", f"Release script referenced by {via}") if ref else ("scripts", "Release script")

    if rel.startswith("presets/"):
        return "config", "Built-in preset data (loaded at runtime)"
    if ext in {".json", ".toml", ".json5", ".yaml", ".yml"}:
        return "config", "Configuration data"

    if rel.startswith("skills/") or rel.startswith(".github/"):
        return "agent-skill", "Agent/skill definition (workflow, not app runtime)"
    if rel.startswith("Agents/"):
        return "historical", "Historical build pack (AGENTS.md: not the shipped product)"
    if rel.startswith("Archive/"):
        return "historical", "Archived requirements"
    if rel.startswith("docs/"):
        return "documentation", "Project documentation"
    if rel.startswith("_media/") or rel.startswith("_rt/"):
        return "scratch", "Stray media/roundtrip artifact"

    if ext in {".png", ".jpg", ".jpeg", ".svg", ".ico", ".webp"}:
        return ("asset", f"Image referenced by {via}") if ref else ("scratch", "Unreferenced image")

    if "/" not in rel:  # repository root
        if base in {"README.md", "LICENSE", "SECURITY.md"}:
            return "documentation", "Root document"
        if ext in {".log", ".txt", ".docx", ".pdf", ".xml", ".redactify", ".PNG"} or base.startswith("_"):
            return ("used", f"Root artifact referenced by {via}") if ref else (
                "scratch", "Root scratch/output artifact")
        if ext == ".md":
            return "documentation", "Root document"

    if ext in {".md", ".txt"}:
        return ("documentation", f"Documentation referenced by {via}") if ref else (
            "documentation", "Unreferenced documentation")
    if ext in {".docx", ".pdf", ".xlsx", ".pptx", ".csv", ".redactify"}:
        return ("used", f"Document artifact referenced by {via}") if ref else (
            "scratch", "Unreferenced document artifact")
    return ("used", f"Referenced by {via}") if ref else ("other", f"Unclassified ({ext or 'no extension'})")


def sha256_of(full):
    digest = hashlib.sha256()
    try:
        with open(full, "rb") as handle:
            for chunk in iter(lambda: handle.read(65536), b""):
                digest.update(chunk)
    except OSError:
        return None
    return digest.hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", help="write the report to this file as well as stdout")
    parser.add_argument("--json", action="store_true", help="output machine-readable JSON summary in addition to human-readable")
    args = parser.parse_args()

    # The Windows console defaults to a legacy code page that cannot encode the
    # verdict emoji; fall back to UTF-8 so the report prints instead of raising.
    try:
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    except (AttributeError, ValueError):
        pass

    files = walk_files()
    corpus = build_corpus(files)

    by_hash = {}
    for full, rel in files:
        digest = sha256_of(full)
        if digest:
            by_hash.setdefault(digest, []).append(rel)
    dup_of = {}
    for digest, members in by_hash.items():
        if len(members) > 1:
            for member in members[1:]:
                dup_of[member] = members[0]

    rows = []
    for full, rel in files:
        category, note = classify(rel, corpus, dup_of.get(rel))
        rows.append((category, rel, note, os.path.getsize(full)))

    groups = {}
    for category, rel, note, size in rows:
        groups.setdefault(category, []).append((rel, note, size))

    order = [
        "protected", "essential", "used", "fixture", "config", "documentation",
        "agent-skill", "tools", "scripts", "asset", "duplicate", "historical",
        "scratch", "unused", "other",
    ]
    verdict = {
        "protected": "🔒 keep (protected)",
        "essential": "🟢 keep (essential)",
        "used": "🟢 keep (referenced)",
        "fixture": "🟢 keep (test fixture)",
        "config": "🟢 keep (runtime data)",
        "documentation": "🟡 keep (docs)",
        "agent-skill": "🟡 review (workflow files)",
        "tools": "🟡 review (dev tools)",
        "scripts": "🟡 review (release scripts)",
        "asset": "🟡 review (assets)",
        "duplicate": "🔴 candidate to delete (duplicate)",
        "historical": "🔴 candidate to delete (historical)",
        "scratch": "🔴 candidate to delete (scratch/output)",
        "unused": "🔴 candidate to delete (unreferenced source)",
        "other": "⚪ review",
    }

    # Decision for the summary table: KEEP / REVIEW / DELETE.
    DECISION = {
        "protected": "KEEP",
        "essential": "KEEP",
        "used": "KEEP",
        "fixture": "KEEP",
        "config": "KEEP",
        "documentation": "REVIEW",
        "agent-skill": "REVIEW",
        "tools": "REVIEW",
        "scripts": "REVIEW",
        "asset": "REVIEW",
        "duplicate": "DELETE",
        "historical": "DELETE",
        "scratch": "DELETE",
        "unused": "DELETE",
        "other": "REVIEW",
    }

    # Human-readable rationale for each category — appears in the summary table.
    CATEGORY_RATIONALE = {
        "protected": "Never edit; the gate compares these against HEAD.",
        "essential": "Manifests and conventional entry points the toolchain loads by name.",
        "used": "Named by another text file, or run by the test runner.",
        "fixture": "Test fixture tree loaded by the suite.",
        "config": "Runtime data loaded by the app or tests.",
        "documentation": "Project documentation and design specs.",
        "agent-skill": "Agent/skill workflow files; not app runtime.",
        "tools": "Development/verification scripts.",
        "scripts": "Release and fixture-generation scripts.",
        "asset": "Images; some referenced by docs or tauri.conf.json.",
        "duplicate": "Byte-identical to another file.",
        "historical": "Historical build pack or archived requirements.",
        "scratch": "Unreferenced output or scratch artifact.",
        "unused": "Source file with no reference found.",
        "other": "Unclassified.",
    }

    lines = []
    lines.append("# Redactify file-purpose audit\n")
    lines.append(f"Repository: `{REPO_ROOT}`  ")
    lines.append(f"Files assessed: {len(files)} (excluding {', '.join(sorted(SKIP_DIRS))})  ")
    lines.append(f"Protected list source: {PROTECTED_SOURCE} ({len(PROTECTED)} paths)\n")

    lines.append("## Verdict summary\n")
    lines.append("| Decision | Verdict | Category | Files | Bytes | Rationale |")
    lines.append("|---|---|---|---:|---:|---|")
    for category in order:
        if category not in groups:
            continue
        total = sum(size for _, _, size in groups[category])
        lines.append(
            f"| {DECISION[category]} | {verdict[category]} | {category} | "
            f"{len(groups[category])} | {total:,} | {CATEGORY_RATIONALE[category]} |"
        )
    lines.append("")

    for category in order:
        if category not in groups:
            continue
        lines.append(f"## {category} ({len(groups[category])}) — {verdict[category]}\n")
        lines.append(f"*{CATEGORY_RATIONALE[category]}*\n")
        for rel, note, size in sorted(groups[category]):
            lines.append(f"- `{rel}` — {note} ({size:,} B)")
        lines.append("")

    deletable = [rel for cat in ("duplicate", "historical", "scratch", "unused")
                 for rel, _, _ in groups.get(cat, [])]
    lines.append(f"## Deletion candidates ({len(deletable)})\n")
    for rel in sorted(deletable):
        lines.append(f"- `{rel}`")
    lines.append("")
    lines.append(
        "*`used` means the file's name or path appears in another text file, or the "
        "file is a test run by the runner. `essential` means a manifest or "
        "conventional entry point. Deletion candidates are unreferenced source, "
        "duplicated content, historical packs and scratch/output artifacts; review "
        "each before deleting, and never delete a `protected` file.*"
    )

    report = "\n".join(lines)
    print(report)

    # JSON output for machine-readable summary.
    if args.json:
        json_summary = {
            "repository": REPO_ROOT,
            "files_assessed": len(files),
            "skip_dirs": sorted(SKIP_DIRS),
            "protected_source": PROTECTED_SOURCE,
            "protected_paths": list(PROTECTED),
            "categories": {},
            "deletable_count": len(deletable),
            "deletable": sorted(deletable),
        }
        for category in order:
            if category in groups:
                json_summary["categories"][category] = {
                    "decision": DECISION[category],
                    "verdict": verdict[category],
                    "rationale": CATEGORY_RATIONALE[category],
                    "files": len(groups[category]),
                    "bytes": sum(size for _, _, size in groups[category]),
                }
        print(json.dumps(json_summary, indent=2))

    if args.out:
        with open(args.out, "w", encoding="utf-8") as handle:
            handle.write(report)
            if args.json:
                handle.write("\n\n# JSON Summary\n")
                handle.write(json.dumps(json_summary, indent=2))

    return 0


if __name__ == "__main__":
    sys.exit(main())
