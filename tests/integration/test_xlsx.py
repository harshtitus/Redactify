"""
Integration tests for XLSX Processing (XLSX-001 through XLSX-002).

These tests verify XLSX redaction functionality as specified
in REDACTIFY_TEST_REQUIREMENTS.md sections 64-65.

Requirement IDs covered:
- XLSX Tests (64)
- XLSX-001: Hidden Sheet
- XLSX-002: Additional XLSX verification
"""

import pytest
from openpyxl import load_workbook
from tests.conftest import DocumentFactory


pytestmark = [pytest.mark.integration]

# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning



# =============================================================================
# Mock Redaction Engine with XLSX Support
# =============================================================================

# =============================================================================
# Test Fixtures
# =============================================================================

@pytest.fixture
def structured_engine(redaction_engine):
    """Adapter bound to the real Redactify implementation."""
    return redaction_engine


@pytest.fixture
def temp_output_file(temp_dir):
    return temp_dir / "output"


# =============================================================================
# XLSX Tests (64, 65)
# =============================================================================

@pytest.mark.requirement("XLSX")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_xlsx_various_locations(structured_engine, temp_dir, temp_output_file):
    """XLSX Tests — Sensitive content in various workbook structures."""
    input_file = temp_dir / "test.xlsx"

    doc_factory = DocumentFactory()
    sheets = {
        "Sheet1": [
            ["Name", "SSN", "Email"],
            ["John", "FAKE_SSN_123-45-6789", "synthetic@example.invalid"],
            ["Jane", "FAKE_SSN_123-45-6789", "synthetic@example.invalid"]
        ],
        "HiddenSheet": [
            ["Secret", "Value"],
            ["Hidden SSN", "FAKE_SSN_123-45-6789"]
        ]
    }
    doc_factory.create_xlsx_file(input_file, sheets)

    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})

    output = temp_output_file.with_suffix(".xlsx")
    result = structured_engine.redact(input_file, output)

    assert result.success

    from openpyxl import load_workbook
    wb = load_workbook(str(output))

    all_text = ""
    for sheet in wb.worksheets:
        for row in sheet.iter_rows(values_only=True):
            all_text += " ".join(str(c) for c in row if c is not None)

    assert "FAKE_SSN_123-45-6789" not in all_text
    assert "FAKE_SSN_123-45-6789" not in all_text
    assert "FAKE_SSN_123-45-6789" not in all_text
    assert "synthetic@example.invalid" not in all_text


@pytest.mark.requirement("XLSX-001")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_xlsx_001_hidden_sheet(structured_engine, temp_dir, temp_output_file):
    """XLSX-001 — Hidden Sheet

    Create workbook with hidden sheet containing sensitive data.
    Verify: Hidden content is detected or explicitly reported.
    """
    from openpyxl import Workbook, load_workbook
    from openpyxl.worksheet.worksheet import Worksheet

    input_file = temp_dir / "hidden_sheet.xlsx"

    wb = Workbook()
    
    # Access the initial default worksheet safely
    ws1 = wb.worksheets[0]
    assert isinstance(ws1, Worksheet)
    ws1.title = "Visible"
    ws1.append(["Name", "Data"])
    ws1.append(["John", "Public info"])

    # Create hidden sheet
    ws2 = wb.create_sheet("Hidden")
    assert isinstance(ws2, Worksheet)
    ws2.sheet_state = "hidden"
    ws2.append(["Secret", "Value"])
    ws2.append(["Hidden SSN", "111-22-3333"])

    wb.save(str(input_file))
    wb.close()

    structured_engine.add_rule({
        "id": "ssn",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
    })

    output = temp_output_file.with_suffix(".xlsx")
    result = structured_engine.redact(input_file, output)

    assert result.success

    # Check hidden sheet was processed
    wb_out = load_workbook(str(output))
    sheet_map = {name.lower(): name for name in wb_out.sheetnames}
    assert "hidden" in sheet_map

    hidden_ws = wb_out[sheet_map["hidden"]]
    hidden_text = " ".join(
        str(c)
        for row in hidden_ws.iter_rows(values_only=True)
        for c in row
        if c is not None
    )
    wb_out.close()

    assert "111-22-3333" not in hidden_text, "Hidden sheet SSN not redacted"


# =============================================================================
# Requirement Coverage Map
# =============================================================================

REQUIREMENT_TESTS = {
    "XLSX": [
        "test_xlsx_various_locations",
    ],
    "XLSX-001": [
        "test_xlsx_001_hidden_sheet",
    ],
}


def get_requirement_coverage():
    """Return a mapping of requirement IDs to test function names."""
    return REQUIREMENT_TESTS


if __name__ == "__main__":
    pytest.main([__file__, "-v", "--traceability"])