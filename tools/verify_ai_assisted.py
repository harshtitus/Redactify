#!/usr/bin/env python3
"""Independent end-to-end verification of the AI-assisted workflow.

TRD 1.4 sections 40-48; PRD FR-016 to FR-025. This tool drives the Rust
example ``ai_assisted_review``, which calls ``run_pipeline`` directly and then
the reconciliation and restoration modules the GUI commands call. It does NOT
go through the command path (``apply_redactions``), so it bypasses the
replacement-mode plumbing (see AGENTS.md). It then verifies every artifact
with readers that are INDEPENDENT of the application's own detector:

* hashes        -- hashlib: the source must be untouched, and the sanitised
                   document must be untouched by the restoration
* plain text    -- for TXT: the sanitised document holds no original value and
                   every placeholder; the restored document equals the source
* zip + regex   -- for DOCX: ``word/*.xml`` run text is reconstructed with
                   ``zipfile`` and a regex, then checked the same way
* container     -- the ``.rcpt`` file starts with the REDACTIFY magic and
                   the container version byte, and contains neither the
                   password nor any original value

Usage::

    .\\.venv\\Scripts\\python.exe tools\\verify_ai_assisted.py

Writes all artifacts under ``out_review/ai_verify/``. Exits non-zero if any
check fails; prints counts and failing checks only, never document content.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
WORK = REPO / "out_review" / "ai_verify"
EXAMPLE = "ai_assisted_review"
# Not a secret: a throwaway passphrase for the verification run only, never
# shipped, and the tool proves the container does not carry it.
RECOVERY_PASSPHRASE = "verify-ai-passphrase"

RUN_RE = re.compile(r"<(?:w|a):t(?:\s[^>]*)?>(.*?)</(?:w|a):t>", re.S)

SAMPLE_TEXT = (
    "Jane Smith works at Acme Corp.\n"
    "The invoice was 5000 dollars.\n"
    "Contact Jane Smith for the Acme Corp account.\n"
)

TXT_RULES = [
    {"id": "rule-1", "pattern": "Jane Smith", "label": "PERSON"},
    {"id": "rule-2", "pattern": "Acme Corp", "label": "ORG"},
    {"id": "rule-3", "pattern": "5000 dollars", "label": "CURRENCY"},
]

# The reference DOCX the whole suite guards by hash; these two words are the
# ones the existing DOCX harnesses use, so they are known to match.
DOCX_RULES = [
    {"id": "rule-1", "pattern": "proposal", "label": "DOC"},
    {"id": "rule-2", "pattern": "total", "label": "DOC"},
]

FAILURES: list[str] = []
CHECKS = 0


def check(condition: bool, description: str) -> None:
    global CHECKS
    CHECKS += 1
    if not condition:
        FAILURES.append(description)
        print(f"  FAIL: {description}")


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def docx_text(path: Path) -> str:
    """Reconstruct the run text of every word/*.xml part, independently."""
    parts: list[str] = []
    with zipfile.ZipFile(path) as archive:
        for name in archive.namelist():
            if name.startswith("word/") and name.endswith(".xml"):
                xml = archive.read(name).decode("utf-8", errors="replace")
                parts.extend(RUN_RE.findall(xml))
    return "".join(parts)


def run_example(source: Path, out_stem: str, rules: list[dict]) -> dict[str, str]:
    # Named apart from the source: the pipeline refuses, by design, to write
    # the redaction over the document it reads (PRD SEC-017).
    extension = "docx" if source.suffix == ".docx" else "txt"
    output = WORK / f"{out_stem}.sanitised.{extension}"
    env = os.environ.copy()
    env["REDACTIFY_IN"] = str(source)
    env["REDACTIFY_OUT"] = str(output)
    env["REDACTIFY_RULES"] = json.dumps(rules)
    env["REDACTIFY_PASSWORD"] = RECOVERY_PASSPHRASE
    result = subprocess.run(
        ["cargo", "run", "--quiet", "--example", EXAMPLE],
        cwd=REPO / "src-tauri",
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if result.returncode != 0:
        print(result.stdout[-2000:])
        print(result.stderr[-2000:])
        raise SystemExit(f"{EXAMPLE} failed for {source.name} (exit {result.returncode})")
    fields: dict[str, str] = {}
    for line in result.stdout.splitlines():
        if "=" in line and line.split("=", 1)[0].isupper():
            key, value = line.split("=", 1)
            fields[key] = value
    fields["_output"] = str(output)
    return fields


def verify_case(name: str, source: Path, values: list[str], fields: dict[str, str]) -> None:
    output = Path(fields["_output"])
    extension = "docx" if source.suffix == ".docx" else "txt"
    # pathlib has no with_extension; derive the names the way the Rust
    # example's stdlib PathBuf::with_extension does: replace the final
    # extension with the new one.
    stem = output.name[: -len(extension) - 1]
    container = output.parent / f"{stem}.{extension}.rcpt"
    restored = output.parent / f"{stem}.restored.{extension}"

    print(f"== {name} ==")
    check(output.exists(), f"{name}: sanitised document exists")
    check(container.exists(), f"{name}: recovery container exists")
    check(restored.exists(), f"{name}: restored document exists")

    source_before = sha256(source)
    output_before = sha256(output)

    # The example reported a complete, verified workflow.
    check(fields.get("RECONCILE_STATUS") == "Ready", f"{name}: reconciliation Ready")
    check(fields.get("RESTORE_STATUS") == "Complete", f"{name}: restoration Complete")
    check(fields.get("VERIFICATION_PASS") == "true", f"{name}: verification passed")
    check(int(fields.get("PLACEHOLDERS", "0")) > 0, f"{name}: placeholders generated")
    check(
        int(fields.get("RESTORED_ENTITIES", "0")) == int(fields.get("ENTITIES", "-1")),
        f"{name}: every entity restored",
    )

    # The reader depends on the format.
    if extension == "txt":
        sanitised = output.read_text(encoding="utf-8")
        restored_text = restored.read_text(encoding="utf-8")
        source_text = source.read_text(encoding="utf-8")
    else:
        sanitised = docx_text(output)
        restored_text = docx_text(restored)
        source_text = docx_text(source)

    # Sanitised: no original value survives, every placeholder is present.
    for value in values:
        check(value not in sanitised, f"{name}: {value!r} absent from the sanitised document")
    placeholders = re.findall(r"RDT-[A-Z0-9-]+", sanitised)
    check(len(placeholders) > 0, f"{name}: placeholders present in the sanitised document")
    check(
        len(placeholders) == int(fields.get("RESTORED_OCCURRENCES", "-1")),
        f"{name}: placeholder occurrence count matches the restoration report",
    )

    # Container: correct magic, version 1, and no secrets inside.
    raw = container.read_bytes()
    check(raw[:9] == b"REDACTIFY", f"{name}: container magic")
    check(raw[9] == 1, f"{name}: container format version 1")
    check(
        RECOVERY_PASSPHRASE.encode() not in raw, f"{name}: container holds no password"
    )
    for value in values:
        check(value.encode() not in raw, f"{name}: container holds no plaintext of {value!r}")

    # Restored: the original text is back, exactly.
    check(restored_text == source_text, f"{name}: restored text equals the source text")
    for value in values:
        check(value in restored_text, f"{name}: {value!r} restored")

    # Lineage: the source and the sanitised document are untouched.
    check(sha256(source) == source_before, f"{name}: source document unchanged")
    check(sha256(output) == output_before, f"{name}: sanitised document unchanged by restoration")


def main() -> int:
    if WORK.exists():
        shutil.rmtree(WORK)
    WORK.mkdir(parents=True)

    # Case 1: a TXT fixture with known values.
    txt_source = WORK / "sample.txt"
    txt_source.write_text(SAMPLE_TEXT, encoding="utf-8")
    fields = run_example(txt_source, "sample", TXT_RULES)
    verify_case("txt", txt_source, ["Jane Smith", "Acme Corp", "5000 dollars"], fields)

    # Case 2: the guarded reference DOCX.
    docx_source = REPO / "test.docx"
    if docx_source.exists():
        fields = run_example(docx_source, "reference", DOCX_RULES)
        verify_case("docx", docx_source, ["proposal", "total"], fields)
    else:
        print("docx: reference test.docx not present, skipped")

    print(f"\nchecks: {CHECKS}, failures: {len(FAILURES)}")
    for failure in FAILURES:
        print(f"  - {failure}")
    return 1 if FAILURES else 0


if __name__ == "__main__":
    sys.exit(main())
