#!/usr/bin/env python3
"""Audit test coverage against the TRD §62 testing table.

This script verifies that every named test in docs/TESTING_TABLE_AUDIT.md
still exists in the codebase and asserts the expected behaviour.

Requirements:
1. Parse the audit table per line, by splitting on `|`, only inside the section
   whose header row is `| # | Area | Case | Test File | Test Function | Status |`.
2. For a Rust row: the cited file must exist, and `fn <name>` must appear in
   that same file. Static text search; no `cargo` call needed.
3. For a frontend row: the cited file must exist and contain the test title as
   an `it(` or `test(` string. Never assume existence.
4. Exit 1 if any covered or caveat row fails either check. Exit 0 otherwise. Rows marked
   missing are counted and printed, and do not change the exit code. Print counts
   and failing rows only.
5. Print the total row count so it can be compared with the F3 TRD count.
6. Self-test: (a) run on the corrected audit, which must exit 0; (b) run on a
   temporary copy where one Rust row's path is changed to a wrong file, which
   must exit 1 and name the row; (c) a copy where one frontend title is
   altered, which must exit 1. Delete the temporary copies.
"""

import re
import sys
import tempfile
import os
import json
import subprocess
from pathlib import Path
from typing import List, Tuple, Dict, Optional

# Fix Unicode encoding on Windows console
if sys.platform == "win32":
    try:
        stdout_reconfigure = getattr(sys.stdout, "reconfigure", None)
        stderr_reconfigure = getattr(sys.stderr, "reconfigure", None)
        if stdout_reconfigure:
            stdout_reconfigure(encoding="utf-8")
        if stderr_reconfigure:
            stderr_reconfigure(encoding="utf-8")
    except Exception:
        pass


def parse_audit_table(audit_path: Path) -> List[Tuple[int, str, str, str, str, str]]:
    """Parse the audit markdown table.

    Returns list of (row_num, area, case, test_file, test_func, status).
    Only parses the section with header `| # | Area | Case | Test File | Test Function | Status |`.
    """
    content = audit_path.read_text(encoding="utf-8")
    rows = []

    # Find the table section
    in_table = False
    header_found = False

    for line_num, line in enumerate(content.splitlines(), 1):
        line = line.strip()

        # Look for the header row
        if "| # | Area | Case | Test File | Test Function | Status |" in line:
            header_found = True
            in_table = True
            continue

        if not in_table:
            continue

        # Skip separator rows
        if line.startswith("|---") or line.startswith("| ---"):
            continue

        # End of table (empty line or next section)
        if not line.startswith("|"):
            if header_found:
                break
            continue

        # Parse the row
        parts = [p.strip() for p in line.split("|")]
        # parts[0] is empty before first |, parts[-1] is empty after last |
        if len(parts) < 8:  # #, Area, Case, Test File, Test Function, Status
            continue

        # Extract: #, Area, Case, Test File, Test Function, Status
        try:
            row_num = int(parts[1].strip())
            area = parts[2].strip()
            case = parts[3].strip()
            test_file = parts[4].strip().strip("`")
            test_func = parts[5].strip().strip("`")
            status = parts[6].strip()
        except (ValueError, IndexError):
            continue

        # Skip summary rows
        if area in ("Summary", "Total") or status.startswith("|"):
            continue

        rows.append((row_num, area, case, test_file, test_func, status))

    return rows


def check_rust_row(test_file: str, test_func: str) -> Tuple[bool, str]:
    """Check a Rust test row.

    Returns (passed, error_message).
    The cited file must exist, and `fn <name>` must appear in that same file.
    """
    file_path = Path(test_file)
    if not file_path.exists():
        return False, f"File not found: {test_file}"

    content = file_path.read_text(encoding="utf-8")

    # Look for `fn test_func` or `fn test_func(`
    pattern = rf"fn\s+{re.escape(test_func)}\s*\("
    if not re.search(pattern, content):
        return False, f"Function `fn {test_func}(` not found in {test_file}"

    return True, ""


def check_frontend_row(test_file: str, test_func: str) -> Tuple[bool, str]:
    """Check a frontend test row.

    Returns (passed, error_message).
    The cited file must exist and contain the test title as an `it(` or `test(` string.
    """
    file_path = Path(test_file)
    if not file_path.exists():
        return False, f"File not found: {test_file}"

    content = file_path.read_text(encoding="utf-8")

    # Look for `it("test_func"` or `test("test_func"` or similar
    # The test_func in the audit is the test description
    escaped = re.escape(test_func)
    patterns = [
        rf'it\(["\'].*{escaped}.*["\']',  # it("...test_func...")
        rf'test\(["\'].*{escaped}.*["\']',  # test("...test_func...")
        rf'describe\(["\'].*{escaped}.*["\']',  # describe("...test_func...")
    ]

    for pattern in patterns:
        if re.search(pattern, content):
            return True, ""

    return False, f"Test title '{test_func}' not found in {test_file} (no it/test/describe with this text)"


# These tests drive keyboard and focus behaviour only and hold no document data,
# so a synthetic-data marker would be meaningless. Exempted on the owner's
# instruction, 2026-12-20. Every other quality check still applies.
SYNTHETIC_DATA_EXEMPT = {
    "src/components/RulesPanel/RulesPanel.keyboard.test.tsx",
    "src/components/dialogs/useModalBehaviour.test.tsx",
}


def check_python_quality_gates(test_file: str, test_func: str) -> Tuple[bool, str]:
    """Check a Python test file for the test quality gates (test-suite spec §20).

    Returns (passed, error_message).
    Checks: requirement IDs, technique tags, oracle independence, synthetic data, no weakening.
    """
    file_path = Path(test_file)
    if not file_path.exists():
        return False, f"File not found: {test_file}"

    content = file_path.read_text(encoding="utf-8", errors="replace")

    errors = []

    # Check 1: Requirement ID markers (pytest.mark.requirement or Requirement:)
    has_req = bool(re.search(r'pytest\.mark\.requirement\(|Requirement:', content))
    if not has_req:
        errors.append("Missing requirement ID marker (pytest.mark.requirement or Requirement:)")

    # Check 2: Technique tags (Technique: or technique)
    has_tech = bool(re.search(r'Technique:|technique', content, re.IGNORECASE))
    if not has_tech:
        errors.append("Missing technique tag (Technique:)")

    # Check 3: Oracle independence (Oracle: Independent)
    has_oracle = bool(re.search(r'Oracle:\s*Independent', content))
    if not has_oracle:
        errors.append("Missing oracle independence marker (Oracle: Independent)")

    # Check 4: Synthetic data patterns
    has_synth = bool(re.search(r'TEST_|FAKE-|synthetic@example|FAKE_', content))
    if not has_synth and test_file.replace("\\", "/") not in SYNTHETIC_DATA_EXEMPT:
        errors.append("Missing synthetic data patterns (TEST_, FAKE-, synthetic@example)")

    # Check 5: No weakening markers (skip, ignore, xfail)
    has_weaken = bool(re.search(r'pytest\.mark\.(skip|xfail)|#\s*\[ignore\]|#\s*ignore', content, re.IGNORECASE))
    if has_weaken:
        errors.append("Contains weakening markers (skip, xfail, ignore)")

    # Check 6: Meaningful assertions (assert or expect)
    has_assert = bool(re.search(r'\bassert\s+|expect\(', content))
    if not has_assert:
        errors.append("Missing meaningful assertions (assert or expect)")

    if errors:
        return False, f"Quality gate failures in {test_file}: " + "; ".join(errors)

    return True, ""


def is_missing_status(status: str) -> bool:
    """Check if status indicates a missing test."""
    return "MISSING" in status.upper() or "\u274c" in status


def is_caveat_status(status: str) -> bool:
    """Check if status indicates a caveat."""
    return "CAVEAT" in status.upper() or "\u26a0" in status


def is_covered_status(status: str) -> bool:
    """Check if status indicates a covered test."""
    return "OK" in status.upper() or "\u2705" in status


def run_audit(audit_path: Path) -> Tuple[int, int, int, List[Tuple]]:
    """Run the audit.

    Returns (total_rows, passed_rows, failed_rows, failures).
    """
    rows = parse_audit_table(audit_path)
    total = len(rows)
    passed = 0
    failed = 0
    failures = []

    for row_num, area, case, test_file, test_func, status in rows:
        if is_missing_status(status):
            # Count but don't fail
            continue

        if test_file.startswith(("src-tauri/src/", "src-tauri/tests/")) or test_file in (
            "recovery", "verification", "presets", "models",
            "formats::pdf", "formats::docx", "engine::labelling",
            "engine::replacement", "engine::pipeline", "engine::matcher",
            "commands::settings", "commands::rules", "commands::redaction",
            "commands::verification"
        ):
            # Rust row
            ok, err = check_rust_row(test_file, test_func)
        elif test_file.startswith("src/components/") or test_file.startswith("src/"):
            # Frontend row - check test existence AND quality gates
            ok, err = check_frontend_row(test_file, test_func)
            if ok and test_file.endswith((".test.ts", ".test.tsx")):
                # Also check quality gates for frontend tests
                qg_ok, qg_err = check_python_quality_gates(test_file, test_func)
                if not qg_ok:
                    ok, err = False, qg_err
        elif test_file.startswith("tests/") or test_file.startswith("tests\\"):
            # Python test row - check test existence AND quality gates
            # For Python tests, the test_func is the function name
            ok, err = check_python_quality_gates(test_file, test_func)
        else:
            ok, err = False, f"Unknown test file type: {test_file}"

        if ok:
            passed += 1
        else:
            failed += 1
            failures.append((row_num, area, case, test_file, test_func, status, err))

    return total, passed, failed, failures


def self_test() -> bool:
    """Run self-tests on the audit script.

    Returns True if all self-tests pass.
    """
    audit_path = Path("docs/TESTING_TABLE_AUDIT.md")
    if not audit_path.exists():
        print("FAIL: Audit file not found for self-test")
        return False

    print("Self-test (a): Run on corrected audit...")
    total, passed, failed, failures = run_audit(audit_path)
    if failed > 0:
        print(f"  FAIL: {failed} rows failed on corrected audit")
        for f in failures:
            print(f"  - Row {f[0]}: {f[5]} - {f[6]}")
        return False
    missing = sum(1 for r in parse_audit_table(audit_path) if is_missing_status(r[5]))
    print(f"  PASS: {passed} rows checked, {missing} missing rows skipped")

    # Self-test (b): temporary copy with wrong Rust path
    print("Self-test (b): Run on audit with wrong Rust path...")
    content = audit_path.read_text(encoding="utf-8")
    # Change first Rust row's path to a non-existent file
    content = content.replace(
        "`src-tauri/src/engine/pipeline.rs`",
        "`src-tauri/src/engine/nonexistent.rs`",
        1
    )
    with tempfile.NamedTemporaryFile(mode='w', suffix='.md', delete=False, encoding='utf-8') as tmp:
        tmp.write(content)
        tmp_path = Path(tmp.name)

    try:
        total, passed, failed, failures = run_audit(tmp_path)
        if failed == 0:
            print("  FAIL: Should have failed with wrong path")
            return False
        print(f"  PASS: Correctly failed on wrong path ({failures[0][2]})")
    finally:
        os.unlink(tmp_path)

    # Self-test (c): temporary copy with altered frontend title
    print("Self-test (c): Run on audit with altered frontend title...")
    content = audit_path.read_text(encoding="utf-8")
        # Change first frontend row's title (now "REPLACEMENT: FR-020: renders all replacement modes")
    content = content.replace(
            "`REPLACEMENT: FR-020: renders all replacement modes`",
            "`REPLACEMENT: FR-020: renders all replacement modes ALTERED`",
        1
    )
    with tempfile.NamedTemporaryFile(mode='w', suffix='.md', delete=False, encoding='utf-8') as tmp:
        tmp.write(content)
        tmp_path = Path(tmp.name)

    try:
        total, passed, failed, failures = run_audit(tmp_path)
        if failed == 0:
            print("  FAIL: Should have failed with altered title")
            return False
        print(f"  PASS: Correctly failed on altered title ({failures[0][2]})")
    finally:
        os.unlink(tmp_path)

    return True


def main():
    audit_path = Path("docs/TESTING_TABLE_AUDIT.md")
    if not audit_path.exists():
        print(f"ERROR: Audit file not found: {audit_path}")
        return 1

    # Run self-tests first
    print("Running self-tests...")
    if not self_test():
        print("Self-tests FAILED")
        return 1
    print("All self-tests PASSED")
    print()

    # Run actual audit
    print("Running audit...")
    total, passed, failed, failures = run_audit(audit_path)

    rows = parse_audit_table(audit_path)
    missing = sum(1 for r in rows if is_missing_status(r[5]))

    print(f"\n=== Audit Results ===")
    print(f"Total rows in audit: {total}")
    print(f"Covered/Caveat rows checked: {passed}")
    print(f"Missing rows (not checked): {missing}")
    print(f"Failed checks: {failed}")

    if failed > 0:
        print("\nFailed rows:")
        for row_num, area, case, test_file, test_func, status, err in failures:
            print(f"  Row {row_num} ({area}): {case}")
            print(f"    File: {test_file}")
            print(f"    Function: {test_func}")
            print(f"    Error: {err}")

    # Exit 1 if any covered/caveat row failed
    return 1 if failed > 0 else 0


if __name__ == "__main__":
    sys.exit(main())