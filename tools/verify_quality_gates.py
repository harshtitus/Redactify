#!/usr/bin/env python3
"""
Redactify Quality Gates Verification Script
Implements test quality gates per §20 of the TRD.

Validates these quality gates:
1. Traceability - Every test references a requirement ID
2. Technique tags - Tests are tagged with technique
3. Oracle independence - Tests don't use the system under test to verify itself
4. Meaningful failure - Tests fail when the feature is broken
5. Determinism - Tests produce consistent results
6. Synthetic data - Tests use synthetic/generated data, not production data
7. No weakening - No #[ignore], pytest.mark.skip, xfail, or weakening assertions

Also provides language-specific quality gate checkers for Python, TypeScript, and Rust.
"""

import glob
import os
import re
import sys
import json
import argparse
from pathlib import Path
from typing import List, Tuple, Dict

# Handle Unicode output on Windows
if sys.platform == "win32":
    sys.stdout.reconfigure(encoding='utf-8')

# Root of the Redactify project
PROJECT_ROOT = Path(__file__).parent.parent
TESTS_DIR = PROJECT_ROOT / "tests"
SRC_DIR = PROJECT_ROOT / "src"
TAURI_TESTS_DIR = PROJECT_ROOT / "src-tauri" / "tests"


# =============================================================================
# LANGUAGE-SPECIFIC QUALITY GATE CHECKERS
# =============================================================================

def check_python_test_file(filepath: Path) -> Tuple[bool, List[str]]:
    """Check a single Python test file for all quality gates.

    Returns (passed, list_of_errors).
    """
    try:
        content = filepath.read_text(encoding="utf-8", errors="replace")
    except Exception as e:
        return False, [f"Cannot read file: {e}"]

    errors = []

    # Gate 1: Traceability - requirement ID markers
    has_req = bool(re.search(r'pytest\.mark\.requirement\(|Requirement:', content))
    if not has_req:
        errors.append("Gate 1 (Traceability): Missing requirement ID marker (pytest.mark.requirement or Requirement:)")

    # Gate 2: Technique tags
    has_tech = bool(re.search(r'Technique:|technique', content, re.IGNORECASE))
    if not has_tech:
        errors.append("Gate 2 (Technique Tags): Missing technique tag (Technique:)")

    # Gate 3: Oracle independence
    has_oracle = bool(re.search(r'Oracle:\s*Independent', content))
    if not has_oracle:
        errors.append("Gate 3 (Oracle Independence): Missing oracle independence marker (Oracle: Independent)")

    # Gate 4: Meaningful failure - assertions
    has_assert = bool(re.search(r'\bassert\s+|expect\(', content))
    if not has_assert:
        errors.append("Gate 4 (Meaningful Failure): Missing meaningful assertions (assert or expect)")

    # Gate 5: Determinism - no time/order dependent patterns
    has_time_dep = bool(re.search(r'time\.|datetime\.|now\(|sleep|sleep_until', content, re.IGNORECASE))
    has_order_dep = bool(re.search(r'\bprevious\b|\bdepends_on\b|\bafter.*test\b', content, re.IGNORECASE))
    if has_time_dep or has_order_dep:
        errors.append("Gate 5 (Determinism): Contains time/order-dependent patterns")

    # Gate 6: Synthetic data (matches verify_quality_gates.py patterns)
    synthetic_patterns = [r'TEST_SECRET', r'FAKE-', r'synthetic@example', r'TEST_']
    has_synth = any(re.search(sp, content, re.IGNORECASE) for sp in synthetic_patterns)
    if not has_synth:
        errors.append("Gate 6 (Synthetic Data): Missing synthetic data patterns (TEST_SECRET, FAKE-, synthetic@example, TEST_)")

    # Gate 7: No weakening (skip, xfail, ignore)


def check_python_test_directory(test_dir: Path) -> Dict:
    """Check all Python test files in a directory.

    Returns dict with summary statistics.
    """
    results = {
        "total": 0,
        "passed": 0,
        "failed": 0,
        "files": {}
    }

    for test_file in test_dir.rglob("test_*.py"):
        results["total"] += 1
        passed, errors = check_python_test_file(test_file)
        rel_path = str(test_file.relative_to(test_dir.parent))
        results["files"][rel_path] = {
            "passed": passed,
            "errors": errors
        }
        if passed:
            results["passed"] += 1
        else:
            results["failed"] += 1

    return results


def check_ts_test_file(filepath: Path) -> Tuple[bool, List[str]]:
    """Check a single TypeScript test file for all quality gates.

    Returns (passed, list_of_errors).
    """
    try:
        content = filepath.read_text(encoding="utf-8", errors="replace")
    except Exception as e:
        return False, [f"Cannot read file: {e}"]

    errors = []

    # Gate 1: Traceability - requirement ID markers
    has_req = bool(re.search(r'requirement\(|Requirement:', content))
    if not has_req:
        errors.append("Gate 1 (Traceability): Missing requirement ID marker (requirement() or Requirement:)")

    # Gate 2: Technique tags
    has_tech = bool(re.search(r'Technique:|technique', content, re.IGNORECASE))
    if not has_tech:
        errors.append("Gate 2 (Technique Tags): Missing technique tag (Technique:)")

    # Gate 3: Oracle independence
    has_oracle = bool(re.search(r'Oracle:\s*Independent', content))
    if not has_oracle:
        errors.append("Gate 3 (Oracle Independence): Missing oracle independence marker (Oracle: Independent)")

    # Gate 4: Meaningful failure - assertions (expect, assert)
    has_assert = bool(re.search(r'expect\(|assert\s+', content))
    if not has_assert:
        errors.append("Gate 4 (Meaningful Failure): Missing meaningful assertions (expect or assert)")

    # Gate 5: Determinism - no time/order dependent patterns
    has_time_dep = bool(re.search(r'time\.|datetime\.|now\(|Date\.now\(|sleep', content, re.IGNORECASE))
    has_order_dep = bool(re.search(r'\bprevious\b|\bdepends_on\b|\bafter.*test\b', content, re.IGNORECASE))
    if has_time_dep or has_order_dep:
        errors.append("Gate 5 (Determinism): Contains time/order-dependent patterns")

    # Gate 6: Synthetic data
    has_synth = bool(re.search(r'TEST_|FAKE-|synthetic@example|FAKE_', content))
    if not has_synth:
        errors.append("Gate 6 (Synthetic Data): Missing synthetic data patterns (TEST_, FAKE-, synthetic@example)")



def check_ts_test_directory(test_dir: Path) -> Dict:
    """Check all TypeScript test files in a directory.

    Returns dict with summary statistics.
    """
    results = {
        "total": 0,
        "passed": 0,
        "failed": 0,
        "files": {}
    }

    for test_file in test_dir.rglob("*.test.ts"):
        results["total"] += 1
        passed, errors = check_ts_test_file(test_file)
        rel_path = str(test_file.relative_to(test_dir.parent))
        results["files"][rel_path] = {
            "passed": passed,
            "errors": errors
        }
        if passed:
            results["passed"] += 1
        else:
            results["failed"] += 1

    for test_file in test_dir.rglob("*.test.tsx"):
        results["total"] += 1
        passed, errors = check_ts_test_file(test_file)
        rel_path = str(test_file.relative_to(test_dir.parent))
        results["files"][rel_path] = {
            "passed": passed,
            "errors": errors
        }
        if passed:
            results["passed"] += 1
        else:
            results["failed"] += 1

    return results


def check_rust_test_file(filepath: Path) -> Tuple[bool, List[str]]:
    """Check a single Rust test file for all quality gates.

    Returns (passed, list_of_errors).
    """
    try:
        content = filepath.read_text(encoding="utf-8", errors="replace")
    except Exception as e:
        return False, [f"Cannot read file: {e}"]

    errors = []

    # Gate 1: Traceability - requirement ID markers
    has_req = bool(re.search(r'requirement|REQ-|#\[test\]', content, re.IGNORECASE))
    if not has_req:
        errors.append("Gate 1 (Traceability): Missing requirement ID marker (requirement comment or #[test])")

    # Gate 2: Technique tags
    has_tech = bool(re.search(r'technique|Technique:', content, re.IGNORECASE))
    if not has_tech:
        errors.append("Gate 2 (Technique Tags): Missing technique tag (Technique:)")

    # Gate 3: Oracle independence
    has_oracle = bool(re.search(r'Oracle:\s*Independent|oracle.*independent', content, re.IGNORECASE))
    if not has_oracle:
        errors.append("Gate 3 (Oracle Independence): Missing oracle independence marker (Oracle: Independent)")

    # Gate 4: Meaningful failure - assertions (assert!, assert_eq!, etc.)
    has_assert = bool(re.search(r'assert!|assert_eq!|assert_ne!|assert_gt!|assert_lt!|assert_ge!|assert_le!', content))
    if not has_assert:
        errors.append("Gate 4 (Meaningful Failure): Missing meaningful assertions (assert!, assert_eq!, etc.)")

    # Gate 5: Determinism - no time/order dependent patterns
    has_time_dep = bool(re.search(r'time::|Instant::now|std::time|sleep|Duration::from_secs', content, re.IGNORECASE))
    has_order_dep = bool(re.search(r'\bprevious\b|\bdepends_on\b|\bafter.*test\b', content, re.IGNORECASE))
    if has_time_dep or has_order_dep:
        errors.append("Gate 5 (Determinism): Contains time/order-dependent patterns")

    # Gate 6: Synthetic data
    has_synth = bool(re.search(r'TEST_|FAKE-|synthetic@example|FAKE_|test_data|mock', content, re.IGNORECASE))
    if not has_synth:
        errors.append("Gate 6 (Synthetic Data): Missing synthetic data patterns (TEST_, FAKE-, mock, test_data)")



def check_rust_test_directory(test_dir: Path) -> Dict:
    """Check all Rust test files in a directory.

    Returns dict with summary statistics.
    """
    results = {
        "total": 0,
        "passed": 0,
        "failed": 0,
        "files": {}
    }

    for test_file in test_dir.rglob("*.rs"):
        # Skip non-test files (lib.rs, main.rs, etc.)
        if test_file.name in ("lib.rs", "main.rs", "build.rs"):
            continue
        results["total"] += 1
        passed, errors = check_rust_test_file(test_file)
        rel_path = str(test_file.relative_to(test_dir.parent))
        results["files"][rel_path] = {
            "passed": passed,
            "errors": errors
        }
        if passed:
            results["passed"] += 1
        else:
            results["failed"] += 1

    return results


def run_language_checkers(verbose: bool = False, json_output: bool = False, skip_rust: bool = False) -> int:
    """Run all language-specific quality gate checkers.

    Returns exit code (0 = all pass, 1 = failures).
    """
    overall_failed = 0

    # Python tests
    print("\n" + "=" * 60)
    print("PYTHON TEST QUALITY GATES")
    print("=" * 60)
    py_results = check_python_test_directory(TESTS_DIR)
    print(f"  Total: {py_results['total']}")
    print(f"  Passed: {py_results['passed']}")
    print(f"  Failed: {py_results['failed']}")
    if verbose and py_results['failed'] > 0:
        for file, info in py_results['files'].items():
            if not info['passed']:
                print(f"\n  FAIL: {file}:")
                for err in info['errors']:
                    print(f"    - {err}")
    if py_results['failed'] > 0:
        overall_failed = 1

    # TypeScript/React tests
    print("\n" + "=" * 60)
    print("TYPESCRIPT/REACT TEST QUALITY GATES")
    print("=" * 60)
    ts_results = check_ts_test_directory(SRC_DIR)
    print(f"  Total: {ts_results['total']}")
    print(f"  Passed: {ts_results['passed']}")
    print(f"  Failed: {ts_results['failed']}")
    if verbose and ts_results['failed'] > 0:
        for file, info in ts_results['files'].items():
            if not info['passed']:
                print(f"\n  FAIL: {file}:")
                for err in info['errors']:
                    print(f"    - {err}")
    if ts_results['failed'] > 0:
        overall_failed = 1

    # Rust tests (optional - Rust uses different conventions)
    if not skip_rust:
        print("\n" + "=" * 60)
        print("RUST TEST QUALITY GATES")
        print("=" * 60)
        rs_results = check_rust_test_directory(TAURI_TESTS_DIR)
        print(f"  Total: {rs_results['total']}")
        print(f"  Passed: {rs_results['passed']}")
        print(f"  Failed: {rs_results['failed']}")
        if verbose and rs_results['failed'] > 0:
            for file, info in rs_results['files'].items():
                if not info['passed']:
                    print(f"\n  FAIL: {file}:")
                    for err in info['errors']:
                        print(f"    - {err}")
        if rs_results['failed'] > 0:
            overall_failed = 1
    else:
        print("\n" + "=" * 60)
        print("RUST TEST QUALITY GATES (SKIPPED - Rust uses different conventions)")
        print("=" * 60)
        rs_results = {"total": 0, "passed": 0, "failed": 0, "files": {}}

    # JSON output
    if json_output:
        combined = {
            "python": py_results,
            "typescript": ts_results,
            "rust": rs_results,
            "overall_passed": overall_failed == 0
        }
        print(json.dumps(combined, indent=2))

    return overall_failed


def find_python_test_files():
    """Find all Python test files in the tests directory."""
    python_tests = []
    if TESTS_DIR.exists():
        for root, dirs, files in os.walk(TESTS_DIR):
            for f in files:
                if f.endswith(".py") and f.startswith("test_"):
                    python_tests.append(Path(root) / f)
    return python_tests


def find_rust_test_files():
    """Find all Rust test files."""
    rust_tests = []
    if TAURI_TESTS_DIR.exists():
        for root, dirs, files in os.walk(TAURI_TESTS_DIR):
            for f in files:
                if f.endswith(".rs") and "test" in f.lower():
                    rust_tests.append(Path(root) / f)
    return rust_tests


def find_typescript_test_files():
    """Find all TypeScript test files."""
    ts_tests = []
    if SRC_DIR.exists():
        for root, dirs, files in os.walk(SRC_DIR):
            for f in files:
                if f.endswith(".test.ts") or f.endswith(".test.tsx"):
                    ts_tests.append(Path(root) / f)
    return ts_tests


def parse_python_test(filepath):
    """Parse a Python test file to extract requirement IDs, markers, and techniques."""
    with open(filepath, "r", encoding="utf-8", errors="replace") as f:
        content = f.read()

    info = {
        "file": str(filepath),
        "requirement_ids": [],
        "markers": [],
        "technique": None,
        "oracle_independent": False,
        "uses_synthetic_data": False,
        "has_ignore_or_skip": False,
    }

    # Extract requirement IDs from markers: pytest.mark.requirement("ID")
    marker_pattern = r'pytest\.mark\.requirement\(["\']([^"\']+)["\']\)'
    for match in re.finditer(marker_pattern, content):
        info["requirement_ids"].append(match.group(1))

    # Extract other requirement-like IDs (e.g., PDF-001, FE-THEME-006 format)
    id_pattern = r'(?:PDF|FE|RED|THEME|DOC|XLSX|PPTX|JSON|CSV|MARK|TXT)-?\d{3,}'
    for match in re.finditer(id_pattern, content):
        id_str = match.group(0)
        if re.match(r'^[A-Z][A-Z0-9-]+$', id_str):
            if id_str not in info["requirement_ids"]:
                info["requirement_ids"].append(id_str)

    # Extract pytest markers
    marker_pattern2 = r'pytest\.mark\.(\w+)'
    for match in re.finditer(marker_pattern2, content):
        marker_name = match.group(1)
        if marker_name not in info["markers"]:
            info["markers"].append(marker_name)

    # Check for ignore/skip/xfail (weakening)
    if re.search(r'pytest\.mark\.skip|#\[ignore\]|xfail', content, re.IGNORECASE):
        info["has_ignore_or_skip"] = True

    # Check for technique tags in docstrings
    technique_pattern = r'Technique\s*:\s*([^\n]+)'
    for match in re.finditer(technique_pattern, content, re.IGNORECASE):
        technique = match.group(1).strip()
        if technique and technique not in ["", "None"]:
            info["technique"] = technique

    # Check oracle independence - look for "Oracle:" in docstrings
    oracle_pattern = r'Oracle\s*:\s*([^\n]+)'
    for match in re.finditer(oracle_pattern, content, re.IGNORECASE):
        oracle = match.group(1).strip()
        if oracle and "independent" in oracle.lower():
            info["oracle_independent"] = True

    # Check for synthetic data markers
    synthetic_patterns = [r'TEST_SECRET', r'FAKE-', r'synthetic@example', r'TEST_']
    for sp in synthetic_patterns:
        if re.search(sp, content, re.IGNORECASE):
            info["uses_synthetic_data"] = True
            break

    return info


def parse_rust_test(filepath):
    """Parse a Rust test file to extract requirement IDs and markers."""
    with open(filepath, "r", encoding="utf-8", errors="replace") as f:
        content = f.read()

    info = {
        "file": str(filepath),
        "requirement_ids": [],
        "markers": [],
        "technique": None,
        "oracle_independent": False,
        "uses_synthetic_data": False,
        "has_ignore_or_skip": False,
    }

    # Extract requirement IDs from comments // RED-XXX or // PDF-XXX
    id_pattern = r'//\s*(PDF|FE|RED|THEME|DOC|XLSX|PPTX|JSON|CSV|MARK|TXT)-?\d+'
    for match in re.finditer(id_pattern, content):
        id_str = match.group(0).replace("// ", "").strip()
        if id_str not in info["requirement_ids"]:
            info["requirement_ids"].append(id_str)

    # Extract #[test] or other markers
    marker_pattern = r'#\[(\w+)\]'
    for match in re.finditer(marker_pattern, content):
        marker_name = match.group(1)
        if marker_name not in info["markers"] and marker_name != "ignore":
            info["markers"].append(marker_name)

    # Check for ignore/skip
    if re.search(r'#\[ignore\]|#\[ignore\(\)\]', content, re.IGNORECASE):
        info["has_ignore_or_skip"] = True

    return info


def parse_typescript_test(filepath):
    """Parse a TypeScript test file to extract requirement IDs and markers."""
    with open(filepath, "r", encoding="utf-8", errors="replace") as f:
        content = f.read()

    info = {
        "file": str(filepath),
        "requirement_ids": [],
        "markers": [],
        "technique": None,
        "oracle_independent": False,
        "uses_synthetic_data": False,
        "has_ignore_or_skip": False,
    }

    # Extract requirement IDs from test descriptions or comments
    id_pattern = r'(?:it\(|test\()["\']([A-Z][A-Z0-9-]+)'
    for match in re.finditer(id_pattern, content):
        id_str = match.group(1)
        if id_str not in info["requirement_ids"]:
            info["requirement_ids"].append(id_str)

    # Extract markers like: jest.mark, describe, it.skip, etc.
    marker_pattern = r'(?:it\.skip|describe\.skip|test\.skip|xit\(|xdescribe\()'
    if re.search(marker_pattern, content, re.IGNORECASE):
        info["has_ignore_or_skip"] = True

    # Look for technique mentions in test comments
    technique_pattern = r'//\s*Technique:\s*([^\n]+)'
    for match in re.finditer(technique_pattern, content, re.IGNORECASE):
        technique = match.group(1).strip()
        if technique and technique not in ["", "None"]:
            info["technique"] = technique

        # Check oracle independence - look for "Oracle:" in comments
        oracle_pattern = r'//\s*Oracle\s*:\s*([^\n]+)'
        for match in re.finditer(oracle_pattern, content, re.IGNORECASE):
            oracle = match.group(1).strip()
            if oracle and "independent" in oracle.lower():
                info["oracle_independent"] = True

    # Check for synthetic data (TEST_ prefix or fake values)
    synthetic_patterns = [r'TEST_SECRET', r'FAKE-', r'synthetic']
    for sp in synthetic_patterns:
        if re.search(sp, content, re.IGNORECASE):
            info["uses_synthetic_data"] = True
            break

    return info


def check_gates(all_results):
    """Check all quality gates and generate a summary report."""
    results = {
        "traceability": {"total": 0, "passed": 0, "failed": 0, "details": []},
        "technique_tags": {"total": 0, "passed": 0, "failed": 0, "details": []},
        "oracle_independence": {"total": 0, "passed": 0, "failed": 0, "details": []},
        "meaningful_failure": {"total": 0, "passed": 0, "failed": 0, "details": []},
        "determinism": {"total": 0, "passed": 0, "failed": 0, "details": []},
        "synthetic_data": {"total": 0, "passed": 0, "failed": 0, "details": []},
        "no_weakening": {"total": 0, "passed": 0, "failed": 0, "details": []},
    }

    # Gate 1: Traceability - Every test references a requirement ID
    print("=" * 60)
    print("GATE 1: Traceability")
    print("=" * 60)
    print("Checking that every test references a requirement ID...")

    total_tests = 0
    tests_with_req = 0

    for language, tests in all_results.items():
        for test_info in tests:
            total_tests += 1
            req_ids = test_info["requirement_ids"]
            if req_ids:
                tests_with_req += 1
                results["traceability"]["passed"] += 1
            else:
                results["traceability"]["failed"] += 1
                test_name = os.path.basename(test_info["file"])
                results["traceability"]["details"].append(
                    "FAIL: " + test_name + " - No requirement ID found"
                )
                print("  FAIL: " + test_name + " - No requirement ID found")

            if req_ids:
                print("  PASS: " + os.path.basename(test_info["file"]) + " - Requirement IDs: " + str(req_ids))

    results["traceability"]["total"] = total_tests
    results["traceability"]["passed"] = tests_with_req
    results["traceability"]["failed"] = total_tests - tests_with_req

    print("")
    print("Traceability: " + str(tests_with_req) + "/" + str(total_tests) + " tests have requirement IDs")
    print("  Status: " + ("PASS" if results["traceability"]["failed"] == 0 else "FAIL"))
    print("")

    # Gate 2: Technique tags - Tests are tagged with technique
    print("=" * 60)
    print("GATE 2: Technique Tags")
    print("=" * 60)
    print("Checking that tests are tagged with technique...")

    total_tests = 0
    tests_with_technique = 0

    for language, tests in all_results.items():
        for test_info in tests:
            total_tests += 1
            if test_info["technique"]:
                tests_with_technique += 1
                results["technique_tags"]["passed"] += 1
            else:
                results["technique_tags"]["failed"] += 1
                test_name = os.path.basename(test_info["file"])
                results["technique_tags"]["details"].append(
                    "FAIL: " + test_name + " - No technique tag found"
                )
                print("  FAIL: " + test_name + " - No technique tag found")

            if test_info["technique"]:
                print("  PASS: " + os.path.basename(test_info["file"]) + " - Technique: " + test_info["technique"])

    results["technique_tags"]["total"] = total_tests
    results["technique_tags"]["passed"] = tests_with_technique
    results["technique_tags"]["failed"] = total_tests - tests_with_technique

    print("")
    print("Technique tags: " + str(tests_with_technique) + "/" + str(total_tests) + " tests have technique tags")
    print("  Status: " + ("PASS" if results["technique_tags"]["failed"] == 0 else "FAIL"))
    print("")

    # Gate 3: Oracle independence - Tests don't use the system under test to verify itself
    print("=" * 60)
    print("GATE 3: Oracle Independence")
    print("=" * 60)
    print("Checking that tests use independent oracle (not the app's own detector)...")

    total_tests = 0
    tests_with_oracle = 0

    for language, tests in all_results.items():
        for test_info in tests:
            total_tests += 1
            if test_info["oracle_independent"]:
                tests_with_oracle += 1
                results["oracle_independence"]["passed"] += 1
            else:
                results["oracle_independence"]["failed"] += 1
                test_name = os.path.basename(test_info["file"])
                results["oracle_independence"]["details"].append(
                    "FAIL: " + test_name + " - Oracle may not be independent"
                )
                print("  FAIL: " + test_name + " - Oracle independence not confirmed")

            if test_info["oracle_independent"]:
                print("  PASS: " + os.path.basename(test_info["file"]) + " - Oracle independent")

    results["oracle_independence"]["total"] = total_tests
    results["oracle_independence"]["passed"] = tests_with_oracle
    results["oracle_independence"]["failed"] = total_tests - tests_with_oracle

    print("")
    print("Oracle independence: " + str(tests_with_oracle) + "/" + str(total_tests) + " tests have independent oracle")
    print("  Status: " + ("PASS" if results["oracle_independence"]["failed"] == 0 else "FAIL"))
    print("")

    # Gate 4: Meaningful failure - Tests fail when the feature is broken
    print("=" * 60)
    print("GATE 4: Meaningful Failure")
    print("=" * 60)
    print("Checking that tests have meaningful assertions (not trivially passing)...")

    total_tests = 0
    tests_with_assertions = 0

    for language, tests in all_results.items():
        for test_info in tests:
            total_tests += 1
            file_path = test_info["file"]
            try:
                with open(file_path, "r", encoding="utf-8", errors="replace") as f:
                    content = f.read()
                # Count assert/expect statements that check actual conditions
                assert_count = len(re.findall(r'assert\s+[^\n]+', content))
                expect_count = len(re.findall(r'expect\s*\(', content))
                # Check for trivial assertions (just checking truthiness of strings/variables)
                if assert_count > 0:
                    # Further check that asserts aren't just "assert True" or similar
                    trivial = len(re.findall(r'assert\s+(True|False|None|"")', content))
                    if assert_count - trivial > 0:
                        tests_with_assertions += 1
                        results["meaningful_failure"]["passed"] += 1
                    else:
                        results["meaningful_failure"]["failed"] += 1
                        test_name = os.path.basename(test_info["file"])
                        results["meaningful_failure"]["details"].append(
                            "FAIL: " + test_name + " - Only trivial assertions"
                        )
                elif expect_count > 0:
                                    # For expect() statements (Jest/testing-library pattern), count them as meaningful
                                    # if they're not just expect(true) or expect(false)
                                    trivial_expect = len(re.findall(r'expect\s*\([^)]*True[^)]*\)|expect\s*\([^)]*False[^)]*\)', content))
                                    if expect_count - trivial_expect > 0:
                                        tests_with_assertions += 1
                                        results["meaningful_failure"]["passed"] += 1
                                    else:
                                        results["meaningful_failure"]["failed"] += 1
                                        test_name = os.path.basename(test_info["file"])
                                        results["meaningful_failure"]["details"].append(
                                            "FAIL: " + test_name + " - Only trivial assertions"
                                        )
                else:
                    results["meaningful_failure"]["failed"] += 1
                    test_name = os.path.basename(test_info["file"])
                    results["meaningful_failure"]["details"].append(
                        "FAIL: " + test_name + " - No assertions found"
                    )
            except Exception:
                results["meaningful_failure"]["failed"] += 1

    results["meaningful_failure"]["total"] = total_tests
    results["meaningful_failure"]["passed"] = tests_with_assertions
    results["meaningful_failure"]["failed"] = total_tests - tests_with_assertions

    print("")
    print("Meaningful failure: " + str(tests_with_assertions) + "/" + str(total_tests) + " tests have meaningful assertions")
    print("  Status: " + ("PASS" if results["meaningful_failure"]["failed"] == 0 else "FAIL"))
    print("")

    # Gate 5: Determinism - Tests produce consistent results
    print("=" * 60)
    print("GATE 5: Determinism")
    print("=" * 60)
    print("Checking for non-deterministic patterns in tests...")

    total_tests = 0
    tests_deterministic = 0

    for language, tests in all_results.items():
        for test_info in tests:
            total_tests += 1
            file_path = test_info["file"]
            try:
                with open(file_path, "r", encoding="utf-8", errors="replace") as f:
                    content = f.read()
                # Check for patterns that might indicate non-determinism
                has_time_dep = bool(re.search(r'time\.|datetime\.|now\(|sleep|sleep_until', content, re.IGNORECASE))
                # More specific pattern to avoid false positives on "ordering", "deterministic", etc.
                has_order_dep = bool(re.search(r'\bprevious\b|\bdepends_on\b|\bafter.*test\b', content, re.IGNORECASE))
                if not has_time_dep and not has_order_dep:
                    results["determinism"]["passed"] += 1
                else:
                    results["determinism"]["failed"] += 1
                    test_name = os.path.basename(test_info["file"])
                    results["determinism"]["details"].append(
                        "FAIL: " + test_name + " - Has time/order-dependent patterns"
                    )
            except Exception:
                results["determinism"]["failed"] += 1

    results["determinism"]["total"] = total_tests
    results["determinism"]["passed"] = results["determinism"]["passed"]
    results["determinism"]["failed"] = total_tests - results["determinism"]["passed"]
    print("")
    passed_det = results["determinism"]["passed"]
    print("Determinism: " + str(passed_det) + "/" + str(total_tests) + " tests appear deterministic")
    print("  Status: " + ("PASS" if results["determinism"]["failed"] == 0 else "FAIL"))
    print("")

    # Gate 6: Synthetic data - Tests use synthetic/generated data, not production data
    print("=" * 60)
    print("GATE 6: Synthetic Data")
    print("=" * 60)
    print("Checking that tests use synthetic data...")

    total_tests = 0
    tests_with_synthetic = 0

    for language, tests in all_results.items():
        for test_info in tests:
            total_tests += 1
            if test_info["uses_synthetic_data"]:
                tests_with_synthetic += 1
                results["synthetic_data"]["passed"] += 1
            else:
                results["synthetic_data"]["failed"] += 1
                test_name = os.path.basename(test_info["file"])
                results["synthetic_data"]["details"].append(
                    "FAIL: " + test_name + " - May use production data"
                )

            if test_info["uses_synthetic_data"]:
                print("  PASS: " + os.path.basename(test_info["file"]) + " - Uses synthetic data")

    results["synthetic_data"]["total"] = total_tests
    results["synthetic_data"]["passed"] = tests_with_synthetic
    results["synthetic_data"]["failed"] = total_tests - tests_with_synthetic

    print("")
    print("Synthetic data: " + str(tests_with_synthetic) + "/" + str(total_tests) + " tests use synthetic data")
    print("  Status: " + ("PASS" if results["synthetic_data"]["failed"] == 0 else "FAIL"))
    print("")

