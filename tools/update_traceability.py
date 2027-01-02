"""Regenerate ``tests/traceability.json`` from the suite as it is now.

Test-suite spec section 9: every test maps to the requirements it verifies,
with evidence from a real run. This runs pytest once, in process, and takes
each test's ``@pytest.mark.requirement`` ids and its outcome from that run, so
the matrix follows the suite: a new test is added, a removed one drops out.

An id a test cites that ``tests/requirements.json`` does not define is listed
under ``metadata.cited_without_requirement``; no requirement is invented for it
(spec section 4). A requirement no test cites is listed under
``metadata.requirements_without_mapping``.

Usage (repository root):
    .venv/Scripts/python.exe tools/update_traceability.py [extra pytest args]

The earlier version, which only refreshed existing rows from a JUnit report,
is kept in ``Archive/update_traceability.py``.
"""

import json
import platform
import sys
from datetime import date
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
TESTS_DIR = REPO_ROOT / "tests"
MATRIX = TESTS_DIR / "traceability.json"
REQUIREMENTS = TESTS_DIR / "requirements.json"
LEVELS = ("unit", "integration", "security", "source_review")

STATUS = {
    "passed": "IMPLEMENTED",
    "skipped": "IMPLEMENTED_ASSESSMENT_ONLY",
    "xfailed": "EXPECTED_FAILURE",
    "failed": "FAILED_IN_RECORDED_RUN",
}


class _Recorder:
    """A pytest plugin that keeps each test's requirement ids and outcome."""

    def __init__(self) -> None:
        self.items = {}
        self.outcomes = {}

    def pytest_collection_modifyitems(self, items):
        for item in items:
            ids = []
            for marker in item.iter_markers("requirement"):
                for arg in marker.args:
                    ids.extend(arg if isinstance(arg, (list, tuple)) else [arg])
            level = next((name for name in LEVELS if item.get_closest_marker(name)), "unmarked")
            self.items[item.nodeid] = (sorted(set(map(str, ids))), level)

    def pytest_runtest_logreport(self, report):
        if hasattr(report, "wasxfail"):
            outcome = "xfailed" if report.skipped else "failed"
        elif report.failed:
            outcome = "failed"
        elif report.skipped:
            outcome = "skipped"
        elif report.when == "call":
            outcome = "passed"
        else:
            return
        # A failure in any phase wins over a later pass.
        if self.outcomes.get(report.nodeid, (None,))[0] != "failed":
            self.outcomes[report.nodeid] = (outcome, str(report.longrepr or "")[-300:] if outcome != "passed" else "")


def build(recorder, requirements, today, runner):
    """The matrix document from the recorded run."""
    severity = {req["id"]: req.get("severity", "NOT_RECORDED") for req in requirements}
    rows = []
    counts = {}
    for nodeid, (ids, level) in sorted(recorder.items.items()):
        outcome, message = recorder.outcomes.get(nodeid, ("not_run", ""))
        status = STATUS.get(outcome, "NOT_RUN")
        counts[status] = counts.get(status, 0) + 1
        for requirement_id in ids:
            rows.append(
                {
                    "requirement_id": requirement_id,
                    "test_id": nodeid.rsplit("::", 1)[-1],
                    "test_path": nodeid,
                    "verification_type": level,
                    "severity": severity.get(requirement_id, "NOT_RECORDED"),
                    "requirement_defined": requirement_id in severity,
                    "implementation_status": status,
                    "evidence": f"{outcome} in the recorded run {today} ({runner})",
                    "limitations": message or "None recorded",
                }
            )
    cited = {row["requirement_id"] for row in rows}
    return {
        "metadata": {
            "generated": today,
            "tool": "tools/update_traceability.py",
            "evidence_source": f"pytest, in process, {runner}",
            "status_vocabulary": {
                "IMPLEMENTED": "the test passed in the recorded run",
                "IMPLEMENTED_ASSESSMENT_ONLY": "the test was skipped; its reason is in limitations",
                "EXPECTED_FAILURE": "xfail(strict=True) citing an open DEF-n item",
                "FAILED_IN_RECORDED_RUN": "the test failed; release blocking",
                "NOT_RUN": "collected but produced no result",
            },
            "total_tests": len(recorder.items),
            "total_mappings": len(rows),
            "tests_by_status": counts,
            "tests_without_requirement": sorted(n for n, (ids, _) in recorder.items.items() if not ids),
            "requirements_without_mapping": sorted(set(severity) - cited),
            "cited_without_requirement": sorted(cited - set(severity)),
            "cited_without_requirement_note": (
                "Cited by tests, no requirement source in the repository: the "
                "source document (REDACTIFY_TEST_REQUIREMENTS.md 1.1) is not "
                "available, so no record is written for these ids."
            ),
        },
        "traceability_matrix": rows,
    }


def main(argv):
    import pytest

    sys.path.insert(0, str(REPO_ROOT / "tools"))
    from verify_all import ensure_ocr_env

    ensure_ocr_env()
    recorder = _Recorder()
    code = pytest.main(["-q", "-p", "no:cacheprovider", str(TESTS_DIR), *argv], plugins=[recorder])
    requirements = json.loads(REQUIREMENTS.read_text(encoding="utf-8"))["requirements"]
    runner = f"Python {platform.python_version()} on {platform.system()}"
    document = build(recorder, requirements, date.today().isoformat(), runner)
    # LF on every platform, as the file is stored.
    MATRIX.write_bytes((json.dumps(document, indent=2, ensure_ascii=False) + "\n").encode("utf-8"))
    meta = document["metadata"]
    print(f"tests: {meta['total_tests']}, mappings: {meta['total_mappings']}, by status: {meta['tests_by_status']}")
    print(f"tests without a requirement: {len(meta['tests_without_requirement'])}")
    print(f"requirements without a test: {meta['requirements_without_mapping']}")
    print(f"ids cited with no requirement record: {len(meta['cited_without_requirement'])}")
    # pytest's own status: a failing suite is reported, and the matrix records it.
    return int(code)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
