"""Tests for the persisted synthetic fixture tree.

Spec section 7 requires a committed ``tests/fixtures/`` tree and section 8
specifies its required coverage. This module verifies the tree itself, because a
fixture set that is malformed, non-deterministic or contains real data would
silently corrupt every test that consumes it.

Scope is deliberately the fixture corpus, not the application. The application
is exercised through the ``RedactionEngine`` adapter by the behavioural tests
elsewhere in the suite.

Requirement coverage:
- FIXTURE        : fixture security and hygiene (spec section 8)
- ISOLATION-TEST : fixtures must not leak state between tests
- COVERAGE       : the corpus must cover the categories section 8 enumerates
"""
# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning

import json
import zipfile

import pytest

from tests.conftest import detect_signature_format, file_is_well_formed

# The persisted fixture tree lives in tests/fixtures/, which contains no test
# modules. Pytest only auto-loads a conftest.py from directories it collects, so
# the fixture plugin there is registered here. It is declared in tests/conftest.py
# rather than via pytest_plugins in this module, because a non-root conftest
# cannot declare pytest_plugins and doing so double-registers the plugin.

pytestmark = [pytest.mark.unit]


# =============================================================================
# Manifest integrity
# =============================================================================

@pytest.mark.requirement("FIXTURE")
@pytest.mark.critical
def test_fixture_manifest_verifies_committed_tree(fixture_manifest):
    """
    FIXTURE (spec 7) - Every committed fixture must match its recorded SHA-256.

    The ``fixture_manifest`` fixture performs the verification and fails on
    mismatch, so reaching this assertion means the tree is intact.
    """
    # Assert
    assert fixture_manifest["total_fixtures"] == len(fixture_manifest["fixtures"]), (
        "manifest total_fixtures disagrees with the number of entries"
    )
    assert fixture_manifest["total_fixtures"] >= 90, (
        f"Only {fixture_manifest['total_fixtures']} fixtures recorded; the tree "
        f"looks incomplete"
    )


@pytest.mark.requirement("FIXTURE")
def test_fixture_manifest_entries_are_complete(fixture_manifest):
    """
    FIXTURE (spec 7) - Each entry must carry the metadata tests rely on.

    A fixture with no requirement mapping cannot be traced, and one with no
    recorded checksum cannot be integrity-checked.
    """
    # Arrange
    required_keys = {"path", "category", "purpose", "requirements",
                     "size_bytes", "sha256"}

    # Act
    incomplete = [
        entry.get("path", "<no path>")
        for entry in fixture_manifest["fixtures"]
        if not required_keys.issubset(entry.keys())
    ]
    unmapped = [
        entry["path"] for entry in fixture_manifest["fixtures"]
        if not entry.get("requirements")
    ]

    # Assert
    assert not incomplete, (
        f"Manifest entries missing required keys {sorted(required_keys)}: "
        f"{incomplete}"
    )
    assert not unmapped, (
        f"Fixtures with no requirement mapping (untraceable): {unmapped}"
    )


@pytest.mark.requirement("FIXTURE")
def test_fixture_tree_has_all_required_subtrees(fixture_root, fixture_manifest):
    """
    FIXTURE (spec 7) - The tree must contain text/, pdf/, office/ and malicious/.
    """
    # Arrange
    required = {"text", "pdf", "office", "malicious"}

    # Act
    present = {
        entry["category"] for entry in fixture_manifest["fixtures"]
    }

    # Assert
    assert required.issubset(present), (
        f"Missing fixture categories: {sorted(required - present)}"
    )
    for category in required:
        assert (fixture_root / category).is_dir(), (
            f"Category directory is missing: {category}/"
        )


@pytest.mark.requirement("FIXTURE")
def test_fixture_paths_match_their_category_directory(fixture_manifest):
    """
    FIXTURE (spec 7) - A fixture's recorded category must match its directory.

    A mismatch means category-based selection silently returns the wrong set.
    """
    # Act
    mismatched = [
        f"{entry['path']} claims category {entry['category']!r}"
        for entry in fixture_manifest["fixtures"]
        if not entry["path"].startswith(entry["category"] + "/")
    ]

    # Assert
    assert not mismatched, (
        f"Fixture category/path mismatches:\n  " + "\n  ".join(mismatched)
    )


# =============================================================================
# Synthetic-only policy (spec section 8)
# =============================================================================

@pytest.mark.requirement("FIXTURE")
@pytest.mark.critical
def test_fixtures_contain_no_real_sensitive_values(assert_synthetic_fixtures):
    """
    FIXTURE (spec 8) - Fixtures must contain fake values only.

    Spec section 8 forbids real personal information, passwords, API keys, bank
    details and government identifiers.
    """
    # Act
    scanned = assert_synthetic_fixtures()

    # Assert - the helper already asserts; this proves it was not vacuous.
    assert scanned > 0, "Synthetic-value scan examined no fixtures"


@pytest.mark.requirement("FIXTURE")
def test_fixtures_use_the_mandated_synthetic_markers(fixture_manifest, fixture_root):
    """
    FIXTURE (spec 8) - Fixtures should use the mandated marker values.

    Spec section 8 names ``TEST_SECRET_ALPHA``, ``FAKE-ACCOUNT-0001`` and
    ``synthetic@example.invalid``. Text-bearing fixtures must actually use them,
    otherwise the corpus is not recognisably synthetic.
    """
    # Arrange
    markers = ["TEST_SECRET_ALPHA", "FAKE-ACCOUNT-0001", "synthetic@example.invalid"]

    # Act
    corpus = ""
    for entry in fixture_manifest["fixtures"]:
        if entry["category"] == "text" or entry["path"].endswith(".json"):
            try:
                corpus += (fixture_root / entry["path"]).read_text(
                    encoding="utf-8", errors="ignore")
            except OSError:
                continue

    missing = [marker for marker in markers if marker not in corpus]

    # Assert
    assert not missing, (
        f"Mandated synthetic markers absent from the fixture corpus: {missing}"
    )


@pytest.mark.requirement("FIXTURE")
def test_fixture_synthetic_markers_are_declared(fixture_manifest):
    """
    FIXTURE (spec 8) - The manifest must declare which markers it uses.

    Makes the synthetic-value policy auditable without reading every fixture.
    """
    # Assert
    declared = fixture_manifest.get("synthetic_markers", [])
    assert "TEST_SECRET_ALPHA" in declared, (
        "Manifest does not declare the TEST_SECRET_ALPHA marker"
    )
    assert fixture_manifest.get("policy"), "Manifest states no data policy"


# =============================================================================
# Format validity - a malformed fixture is worse than none
# =============================================================================

@pytest.mark.requirement("FIXTURE")
@pytest.mark.critical
def test_wellformed_ooxml_fixtures_open_as_valid_containers(fixture_manifest, fixture_root):
    """
    FIXTURE (spec 7) - Well-formed OOXML fixtures must be valid OPC packages.

    A DOCX/XLSX/PPTX that does not open cannot exercise the format handler, so
    the test using it would fail for the wrong reason.
    """
    # Arrange
    skip_markers = ("malformed", "lookalike", "zip_slip", "zip_bomb")

    # Act
    failures = []
    checked = 0
    for entry in fixture_manifest["fixtures"]:
        path = fixture_root / entry["path"]
        if path.suffix not in {".docx", ".xlsx", ".pptx"}:
            continue
        if any(marker in path.name for marker in skip_markers):
            continue
        checked += 1
        try:
            with zipfile.ZipFile(path) as archive:
                names = archive.namelist()
                if "[Content_Types].xml" not in names:
                    failures.append(f"{entry['path']}: no [Content_Types].xml")
                if archive.testzip() is not None:
                    failures.append(f"{entry['path']}: corrupt member")
        except zipfile.BadZipFile as exc:
            failures.append(f"{entry['path']}: not a ZIP ({exc})")

    # Assert
    assert checked > 0, "No well-formed OOXML fixtures were checked"
    assert not failures, (
        f"Invalid OOXML fixtures:\n  " + "\n  ".join(failures)
    )


@pytest.mark.requirement("FIXTURE")
def test_wellformed_pdf_fixtures_reopen_in_independent_parser(fixture_manifest, fixture_root):
    """
    FIXTURE (spec 7) - Well-formed PDF fixtures must reopen in pypdf.

    Uses an independent parser, not the application, so a broken fixture cannot
    be mistaken for an application defect.
    """
    # Arrange
    skip_markers = ("corrupt", "disguised")

    # Act
    failures = []
    checked = 0
    for entry in fixture_manifest["fixtures"]:
        path = fixture_root / entry["path"]
        if path.suffix != ".pdf" or entry["category"] != "pdf":
            continue
        if any(marker in path.name for marker in skip_markers):
            continue
        checked += 1
        ok, detail = file_is_well_formed(path, "pdf")
        if not ok:
            failures.append(f"{entry['path']}: {detail}")

    # Assert
    assert checked > 0, "No well-formed PDF fixtures were checked"
    assert not failures, (
        f"PDF fixtures failed independent validation:\n  " + "\n  ".join(failures)
    )


@pytest.mark.requirement("FIXTURE")
def test_malformed_fixtures_carry_the_signature_of_their_claimed_format(
    fixture_manifest, fixture_root
):
    """
    FIXTURE (spec 7) - Malformed fixtures must fail *inside* the right parser.

    A malformed PDF must still start with ``%PDF-``. Otherwise it exercises the
    wrong-format rejection path (INPUT_VALIDATION) instead of the malformed-body
    path (MALFORMED_DOCUMENT), and the test proves nothing about the latter.
    """
    # Arrange
    expected = {
        "corrupt_truncated.pdf": "pdf",
        "corrupt_no_eof.pdf": "pdf",
        "corrupt_bad_xref.pdf": "pdf",
        "corrupt_png.png": "png",
        "corrupt_jpeg.jpg": "jpeg",
        "corrupt_gif.gif": "gif",
        "corrupt_bmp.bmp": "bmp",
        "corrupt_tiff.tiff": "tiff",
    }

    # Act
    wrong = []
    for name, fmt in expected.items():
        matches = [e for e in fixture_manifest["fixtures"] if e["path"].endswith(name)]
        if not matches:
            wrong.append(f"{name}: fixture not found")
            continue
        path = fixture_root / matches[0]["path"]
        detected = detect_signature_format(path)
        if detected != fmt:
            wrong.append(f"{name}: expected {fmt!r} signature, detected {detected!r}")

    # Assert
    assert not wrong, (
        f"Malformed fixtures do not carry their claimed format signature:\n  "
        + "\n  ".join(wrong)
    )


@pytest.mark.requirement("FIXTURE")
def test_empty_fixture_is_actually_zero_bytes(fixture_manifest, fixture_root):
    """
    FIXTURE (spec 8) - The empty-input fixture must be genuinely empty.

    A stray newline would make an "empty input" test exercise a one-byte file.
    """
    # Act
    matches = [e for e in fixture_manifest["fixtures"] if e["path"] == "text/empty.txt"]

    # Assert
    assert matches, "text/empty.txt is missing from the manifest"
    path = fixture_root / "text/empty.txt"
    assert path.read_bytes() == b"", (
        f"empty.txt is {path.stat().st_size} bytes, not zero"
    )
    assert matches[0]["size_bytes"] == 0, "manifest records a non-zero size"


# =============================================================================
# Determinism and isolation
# =============================================================================

@pytest.mark.requirement("FIXTURE")
def test_zip_fixtures_have_pinned_timestamps(fixture_manifest, fixture_root):
    """
    FIXTURE (spec 7) - ZIP-based fixtures must not embed the build timestamp.

    zipfile stamps each entry with the current time by default, which makes
    regeneration produce different bytes and breaks the manifest checksums.
    """
    # Arrange
    pinned = (1980, 1, 1, 0, 0, 0)

    # Act
    stamps = set()
    checked = 0
    for entry in fixture_manifest["fixtures"]:
        path = fixture_root / entry["path"]
        if path.suffix not in {".docx", ".xlsx", ".pptx"}:
            continue
        try:
            with zipfile.ZipFile(path) as archive:
                for info in archive.infolist():
                    stamps.add(info.date_time)
                    checked += 1
        except zipfile.BadZipFile:
            continue

    # Assert
    assert checked > 0, "No ZIP entries were inspected"
    unexpected = {s for s in stamps if s != pinned}
    assert not unexpected, (
        f"ZIP fixtures embed non-pinned timestamps {sorted(unexpected)}; "
        f"regeneration would be non-deterministic"
    )


@pytest.mark.requirement("ISOLATION-TEST")
def test_fixture_copy_does_not_mutate_the_committed_tree(fixture_copy, fixture_file):
    """
    ISOLATION-TEST (spec 11) - Tests must not write outside temporary dirs.

    ``fixture_copy`` must hand back a copy, leaving the committed file intact.
    """
    # Arrange
    source = fixture_file("text/positive_basic.txt")
    original = source.read_bytes()

    # Act
    copy = fixture_copy("text/positive_basic.txt")
    copy.write_bytes(b"mutated by the test")

    # Assert
    assert copy != source, "fixture_copy returned the committed file itself"
    assert source.read_bytes() == original, (
        "The committed fixture was modified through the copy"
    )


@pytest.mark.requirement("ISOLATION-TEST")
def test_isolation_fixtures_carry_distinct_markers(fixture_manifest, fixture_root):
    """
    ISOLATION-TEST (req 111) - The isolation pair must hold different secrets.

    If both documents held the same marker, a cross-document leak test could not
    distinguish a leak from correct behaviour.
    """
    # Act
    content_a = (fixture_root / "text/isolation_a.txt").read_text(encoding="utf-8")
    content_b = (fixture_root / "text/isolation_b.txt").read_text(encoding="utf-8")

    # Assert
    assert "TEST_SECRET_ALPHA" in content_a, "Document A lacks its marker"
    assert "TEST_SECRET_BETA" in content_b, "Document B lacks its marker"
    assert "TEST_SECRET_BETA" not in content_a, (
        "Document A contains B's marker; a leak would be undetectable"
    )
    assert "TEST_SECRET_ALPHA" not in content_b, (
        "Document B contains A's marker; a leak would be undetectable"
    )


# =============================================================================
# Coverage of the spec section 8 category list
# =============================================================================

@pytest.mark.requirement("COVERAGE")
@pytest.mark.critical
def test_fixtures_cover_every_required_category(fixtures_by_requirement):
    """
    COVERAGE (spec 8) - The corpus must cover every category section 8 lists.

    Each entry below maps a spec-8 category to the requirement ID that fixtures
    for it are tagged with. A gap means that category has no fixture at all.
    """
    # Arrange
    required = {
        "ordinary positive cases": "RED-001",
        "negative / false positives": "FALSE_POSITIVE",
        "empty inputs": "MALFORMED_DOCUMENT",
        "unicode and encoding": "UNICODE",
        "CRLF and LF": "TXT",
        "multiple occurrences": "RED-002",
        "overlapping and adjacent": "OVERLAP",
        "invalid regex": "RED-REGEX-002",
        "pathological regex": "RED-REGEX-003",
        "malformed documents": "MALFORMED_DOCUMENT",
        "hidden structures": "PRESERVE",
        "metadata": "META",
        "annotations and forms": "PDF-007",
        "embedded content": "PDF-010",
        "path traversal": "FS-004",
        "malicious filenames": "FS-005",
        "symlink behaviour": "FS-006",
        "resource limits": "RESOURCE_LIMITS",
        "cross-document isolation": "ISOLATION",
        "polyglot": "POLYGLOT",
        "archive security": "ARCHIVE",
        "decompression bomb": "ZIPBOMB",
    }

    # Act
    uncovered = {
        label: req_id
        for label, req_id in required.items()
        if not fixtures_by_requirement(req_id)
    }

    # Assert
    assert not uncovered, (
        "Spec section 8 categories with no fixture:\n  "
        + "\n  ".join(f"{label} (expected tag {req})"
                      for label, req in sorted(uncovered.items()))
    )


@pytest.mark.requirement("COVERAGE")
def test_fixture_requirement_tags_resolve_to_known_ids(fixture_manifest):
    """
    COVERAGE (spec 9) - Every fixture requirement tag must be a real ID.

    A typo'd tag silently removes the fixture from requirement-based selection.
    """
    # Arrange
    known_prefixes = (
        "RED", "DET", "PII", "FINANCIAL", "CREDENTIAL", "REPLACEMENT", "OVERLAP",
        "ORDER", "PDF", "OCR", "IMAGE", "TXT", "CSV", "JSON", "MD", "HTML",
        "DOCX", "XLSX", "PPTX", "REC", "CRY", "KDF", "HASH", "META", "FS",
        "INPUT", "MALFORMED", "ZIPBOMB", "RESOURCE", "LOG", "ERROR", "NET",
        "IPC", "CAP", "TEMP", "CANCEL", "CONCUR", "ISOLATION", "DETERM",
        "OUTPUT", "RESIDUAL", "INDEP", "FP", "QUALITY", "REGRESSION", "FUZZ",
        "RUST", "STATIC", "UI", "DEP", "HARDCODED", "PATTERNS", "UNSAFE",
        "PANIC", "MEMORY", "FFI", "ARCHIVE", "POLYGLOT", "LARGE", "UNICODE",
        "CORRUPTION", "PRESERVE", "FIXTURE", "COVERAGE", "TAURI",
        "MALFORMED_DOCUMENT", "RESOURCE_LIMITS", "INPUT_VALIDATION",
        "OUTPUT_VALIDATION", "FALSE_POSITIVE", "SECURE_TEMP_FILES",
    )

    # Act
    unknown = sorted({
        tag
        for entry in fixture_manifest["fixtures"]
        for tag in entry.get("requirements", [])
        if not any(tag.startswith(prefix) for prefix in known_prefixes)
    })

    # Assert
    assert not unknown, (
        f"Fixture requirement tags that match no known ID family: {unknown}"
    )


@pytest.mark.requirement("COVERAGE")
def test_fixture_corpus_is_not_trivially_small(fixtures_by_category):
    """
    COVERAGE (spec 8) - Each category must hold a substantive number of fixtures.

    Guards against a category that exists but is effectively empty.
    """
    # Arrange
    minimums = {"text": 20, "pdf": 10, "office": 15, "malicious": 15}

    # Act
    thin = {
        category: len(fixtures_by_category(category))
        for category, minimum in minimums.items()
        if len(fixtures_by_category(category)) < minimum
    }

    # Assert
    assert not thin, (
        f"Fixture categories below the expected size "
        f"(minimums {minimums}): {thin}"
    )
