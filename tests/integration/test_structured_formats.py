"""
Integration tests for Structured Document Formats (TXT, CSV, JSON, Markdown, HTML, DOCX, XLSX, PPTX).

These tests verify structured format processing as specified
in REDACTIFY_TEST_REQUIREMENTS.md sections 52-67.

Requirement IDs covered:
- TXT Tests (52)
- CSV Tests (53, CSV-001: 54)
- JSON Tests (55, JSON-001 through JSON-004: 56-59)
- Markdown Tests (60)
- HTML Tests (61)
- DOCX Tests (62, DOCX-001: 63)
- XLSX Tests (64, XLSX-001: 65)
- PPTX Tests (66, PPTX-001: 67)
"""

import pytest
import json
import csv
from typing import List
from openpyxl import load_workbook
from openpyxl.cell.cell import Cell


from tests.conftest import DocumentFactory



pytestmark = [pytest.mark.integration]

# Oracle: Independent - verifies output via independent text comparison
# Technique: equivalence_partitioning

# =============================================================================
# Mock Redaction Engine with Structured Format Support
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
# TXT Tests (52)
# =============================================================================

@pytest.mark.requirement("TXT")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_txt_utf8(structured_engine, temp_dir, temp_output_file):
    """TXT Tests — UTF-8 encoding."""
    input_file = temp_dir / "test.txt"
    content = "UTF-8: café résumé naïve 中文 🌍"
    input_file.write_text(content, encoding="utf-8")
    
    structured_engine.add_rule({"id": "test", "pattern": "café", "case_sensitive": True})
    
    output = temp_output_file.with_suffix(".txt")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    assert "café" not in output.read_text(encoding="utf-8")


@pytest.mark.requirement("TXT")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_txt_crlf_line_endings(structured_engine, temp_dir, temp_output_file):
    """TXT Tests — CRLF line endings."""
    input_file = temp_dir / "test.txt"
    content = "Line 1\r\nLine 2\r\nSECRET: FAKE_SSN_123-45-6789\r\n"
    input_file.write_text(content, encoding="utf-8", newline="")
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    output = temp_output_file.with_suffix(".txt")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    output_content = output.read_text(encoding="utf-8", newline="")
    assert "FAKE_SSN_123-45-6789" not in output_content
    assert "\r\n" in output_content  # CRLF preserved


@pytest.mark.requirement("TXT")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_txt_lf_line_endings(structured_engine, temp_dir, temp_output_file):
    """TXT Tests — LF line endings."""
    input_file = temp_dir / "test.txt"
    content = "Line 1\nLine 2\nSECRET: FAKE_SSN_123-45-6789\n"
    input_file.write_text(content, encoding="utf-8")
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    output = temp_output_file.with_suffix(".txt")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    output_content = output.read_text(encoding="utf-8")
    assert "FAKE_SSN_123-45-6789" not in output_content
    assert "\n" in output_content  # LF preserved


@pytest.mark.requirement("TXT")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_txt_empty_file(structured_engine, temp_dir, temp_output_file):
    """TXT Tests — Empty files."""
    input_file = temp_dir / "empty.txt"
    input_file.write_text("", encoding="utf-8")
    
    structured_engine.add_rule({"id": "test", "pattern": "SECRET", "case_sensitive": True})
    
    output = temp_output_file.with_suffix(".txt")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    assert result.replacement_count == 0
    assert output.read_text(encoding="utf-8") == ""


# =============================================================================
# CSV Tests (53, 54)
# =============================================================================

@pytest.mark.requirement("CSV")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_csv_comma_separated(structured_engine, temp_dir, temp_output_file):
    """CSV Tests — Comma-separated data."""
    input_file = temp_dir / "test.csv"
    content = "Name,SSN,Email\nJohn,FAKE_SSN_123-45-6789,synthetic@example.invalid\nJane,FAKE_SSN_123-45-6789,synthetic@example.invalid"
    input_file.write_text(content, encoding="utf-8")
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    
    output = temp_output_file.with_suffix(".csv")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    assert result.replacement_count >= 4
    
    # Verify CSV structure preserved
    with open(output, 'r', encoding='utf-8') as f:
        reader = csv.reader(f)
        rows = list(reader)
        assert len(rows) == 3  # Header + 2 data rows
        assert len(rows[0]) == 3  # 3 columns


@pytest.mark.requirement("CSV")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_csv_tab_separated(structured_engine, temp_dir, temp_output_file):
    """CSV Tests — Tab-separated data."""
    input_file = temp_dir / "test.tsv"
    content = "Name\tSSN\tEmail\nJohn\tFAKE_SSN_123-45-6789\tsynthetic@example.invalid"
    input_file.write_text(content, encoding="utf-8")
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    output = temp_output_file.with_suffix(".tsv")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    with open(output, 'r', encoding='utf-8') as f:
        reader = csv.reader(f, delimiter='\t')
        rows = list(reader)
        assert "FAKE_SSN_123-45-6789" not in str(rows)


@pytest.mark.requirement("CSV")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_csv_quoted_fields(structured_engine, temp_dir, temp_output_file):
    """CSV Tests — Quoted fields with embedded commas."""
    input_file = temp_dir / "test.csv"
    content = 'Name,Description,SSN\n"Smith, John","Employee, ID: 123",FAKE_SSN_123-45-6789'
    input_file.write_text(content, encoding="utf-8")
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    output = temp_output_file.with_suffix(".csv")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    with open(output, 'r', encoding='utf-8') as f:
        reader = csv.reader(f)
        rows = list(reader)
        assert "FAKE_SSN_123-45-6789" not in str(rows)


@pytest.mark.requirement("CSV")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_csv_embedded_newlines(structured_engine, temp_dir, temp_output_file):
    """CSV Tests — Embedded newlines in fields."""
    input_file = temp_dir / "test.csv"
    content = 'Name,Notes\n"John","Line 1\nLine 2\nSSN: FAKE_SSN_123-45-6789"'
    input_file.write_text(content, encoding="utf-8")
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    output = temp_output_file.with_suffix(".csv")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    with open(output, 'r', encoding='utf-8') as f:
        reader = csv.reader(f)
        rows = list(reader)
        assert "FAKE_SSN_123-45-6789" not in str(rows)


@pytest.mark.requirement("CSV")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_csv_utf8_bom(structured_engine, temp_dir, temp_output_file):
    """CSV Tests — UTF-8 with BOM."""
    input_file = temp_dir / "test.csv"
    content = "Name,SSN\nJohn,FAKE_SSN_123-45-6789"
    input_file.write_text(content, encoding="utf-8-sig")  # With BOM
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    output = temp_output_file.with_suffix(".csv")
    result = structured_engine.redact(input_file, output)
    
    assert result.success


@pytest.mark.requirement("CSV-001")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("boundary_value_analysis")
def test_csv_001_structural_preservation(structured_engine, temp_dir, temp_output_file):
    """
    CSV-001 — Structural Preservation
    
    Given CSV data, after redaction:
    - Same row count
    - Same column count
    - Valid CSV
    - Intended fields only are modified
    """
    input_file = temp_dir / "structural.csv"
    content = """Name,Email,Phone,SSN,Notes
John,synthetic@example.invalid,555-1234,FAKE_SSN_123-45-6789,Employee
Jane,synthetic@example.invalid,555-5678,FAKE_SSN_123-45-6789,Manager
Bob,bob@test.com,555-9012,FAKE_SSN_123-45-6789,Contractor"""
    input_file.write_text(content, encoding="utf-8")
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    
    output = temp_output_file.with_suffix(".csv")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    
    # Verify structure
    with open(input_file, 'r', encoding='utf-8') as f:
        reader = csv.reader(f)
        input_rows = list(reader)
    
    with open(output, 'r', encoding='utf-8') as f:
        reader = csv.reader(f)
        output_rows = list(reader)
    
    # Same row count
    assert len(output_rows) == len(input_rows), f"Row count changed: {len(input_rows)} -> {len(output_rows)}"
    
    # Same column count for each row
    for i, (in_row, out_row) in enumerate(zip(input_rows, output_rows)):
        assert len(out_row) == len(in_row), f"Column count changed at row {i}: {len(in_row)} -> {len(out_row)}"
    
    # Valid CSV (can be parsed)
    assert all(len(row) > 0 for row in output_rows)
    
    # SSN and email redacted, but other fields preserved
    assert "John" in str(output_rows)
    assert "Employee" in str(output_rows)
    assert "Manager" in str(output_rows)


# =============================================================================
# JSON Tests (55-59)
# =============================================================================

@pytest.mark.requirement("JSON")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_json_validity(structured_engine, temp_dir, temp_output_file):
    """JSON Tests — JSON Validity after redaction."""
    input_file = temp_dir / "test.json"
    data = {
        "user": {
            "name": "FAKE-ACCOUNT-0001",
            "ssn": "FAKE_SSN_123-45-6789",
            "email": "synthetic@example.invalid"
        },
        "accounts": [
            {"type": "credit", "number": "FAKE_CREDIT_CARD_1234"},
            {"type": "debit", "number": "FAKE_CREDIT_CARD_1234"}
        ]
    }
    with open(input_file, 'w', encoding='utf-8') as f:
        json.dump(data, f, indent=2)
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    structured_engine.add_rule({"id": "cc", "pattern": r"\d{4}-\d{4}-\d{4}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "fake_cc", "pattern": "FAKE_CREDIT_CARD_1234", "case_sensitive": True})
    
    output = temp_output_file.with_suffix(".json")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    
    # Verify output is valid JSON
    with open(output, 'r', encoding='utf-8') as f:
        redacted_data = json.load(f)
    
    # Original sensitive data should be redacted
    redacted_str = json.dumps(redacted_data)
    assert "FAKE_SSN_123-45-6789" not in redacted_str
    assert "synthetic@example.invalid" not in redacted_str
    assert "FAKE_CREDIT_CARD_1234" not in redacted_str
    assert "FAKE_CREDIT_CARD_1234" not in redacted_str


@pytest.mark.requirement("JSON-001")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_json_001_independent_parser(structured_engine, temp_dir, temp_output_file):
    """
    JSON-001 — JSON Validity with Independent Parser
    
    After redaction, parse the output using an independent JSON parser.
    Expected: Valid JSON.
    """
    input_file = temp_dir / "test.json"
    data = {"secret": "FAKE_SSN_123-45-6789", "public": "visible"}
    with open(input_file, 'w', encoding='utf-8') as f:
        json.dump(data, f)
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    
    output = temp_output_file.with_suffix(".json")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    
    # Parse with independent JSON parser (standard library json)
    import json as json_parser
    with open(output, 'r', encoding='utf-8') as f:
        parsed = json_parser.load(f)
    
    assert isinstance(parsed, dict)
    assert "public" in parsed
    assert parsed["public"] == "visible"


@pytest.mark.requirement("JSON-002")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_json_002_nested_objects(structured_engine, temp_dir, temp_output_file):
    """
    JSON-002 — Nested Objects
    
    Test deeply nested JSON. Verify sensitive fields detected at any supported nesting depth.
    """
    input_file = temp_dir / "nested.json"
    data = {
        "level1": {
            "level2": {
                "level3": {
                    "level4": {
                        "ssn": "FAKE_SSN_123-45-6789",
                        "deep_secret": "TEST_SECRET_ALPHA_nested_key"
                    }
                }
            }
        }
    }
    with open(input_file, 'w', encoding='utf-8') as f:
        json.dump(data, f, indent=2)
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "api_key", "pattern": r"sk_live_[a-zA-Z0-9]+", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "nested_secret", "pattern": "TEST_SECRET_ALPHA_nested_key", "case_sensitive": True})
    
    output = temp_output_file.with_suffix(".json")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    
    with open(output, 'r', encoding='utf-8') as f:
        redacted = json.load(f)
    
    redacted_str = json.dumps(redacted)
    assert "FAKE_SSN_123-45-6789" not in redacted_str
    assert "TEST_SECRET_ALPHA_nested_key" not in redacted_str


@pytest.mark.requirement("JSON-003")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_json_003_arrays(structured_engine, temp_dir, temp_output_file):
    """
    JSON-003 — Arrays
    
    Test sensitive information inside arrays.
    """
    input_file = temp_dir / "arrays.json"
    data = {
        "users": [
            {"name": "John", "ssn": "FAKE_SSN_123-45-6789"},
            {"name": "Jane", "ssn": "FAKE_SSN_123-45-6789"},
            {"name": "Bob", "ssn": "FAKE_SSN_123-45-6789"}
        ],
        "emails": ["a@test.com", "b@test.com", "c@test.com"]
    }
    with open(input_file, 'w', encoding='utf-8') as f:
        json.dump(data, f, indent=2)
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    
    output = temp_output_file.with_suffix(".json")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    assert result.replacement_count >= 5  # 3 SSNs + 2 emails
    
    with open(output, 'r', encoding='utf-8') as f:
        redacted = json.load(f)
    
    redacted_str = json.dumps(redacted)
    assert "FAKE_SSN_123-45-6789" not in redacted_str
    assert "FAKE_SSN_123-45-6789" not in redacted_str
    assert "FAKE_SSN_123-45-6789" not in redacted_str
    assert "a@test.com" not in redacted_str


@pytest.mark.requirement("JSON-004")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_json_004_json_keys(structured_engine, temp_dir, temp_output_file):
    """
    JSON-004 — JSON Keys
    
    Test both keys and values are handled according to configured rules.
    """
    input_file = temp_dir / "keys.json"
    data = {
        "FAKE_SSN_123-45-6789": "This is an SSN used as a key",
        "user_ssn": "FAKE_SSN_123-45-6789",
        "email": "synthetic@example.invalid"
    }
    with open(input_file, 'w', encoding='utf-8') as f:
        json.dump(data, f, indent=2)
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    
    output = temp_output_file.with_suffix(".json")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    
    with open(output, 'r', encoding='utf-8') as f:
        redacted = json.load(f)
    
    redacted_str = json.dumps(redacted)
    # Both keys and values should be redacted
    assert "FAKE_SSN_123-45-6789" not in redacted_str
    assert "FAKE_SSN_123-45-6789" not in redacted_str
    assert "synthetic@example.invalid" not in redacted_str


# =============================================================================
# Markdown Tests (60)
# =============================================================================

@pytest.mark.requirement("MARKDOWN")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("equivalence_partitioning")
def test_markdown_formatting_preserved(structured_engine, temp_dir, temp_output_file):
    """Markdown Tests — Formatting remains valid."""
    input_file = temp_dir / "test.md"
    content = """# Heading 1
## Heading 2

| Table | Header |
|-------|--------|
| Cell  | SSN: FAKE_SSN_123-45-6789 |

`code block with secret: TEST_SECRET_ALPHA`

[Link](https://example.com?secret=FAKE_SSN_123-45-6789)

> Blockquote with email: synthetic@example.invalid

- List item with phone: 555-123-4567
"""
    input_file.write_text(content, encoding="utf-8")
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    structured_engine.add_rule({"id": "api_key", "pattern": r"sk_live_[a-zA-Z0-9]+", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "phone", "pattern": r"\d{3}-\d{3}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "test_secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})
    
    output = temp_output_file.with_suffix(".md")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    output_content = output.read_text(encoding="utf-8")
    
    # Verify markdown structure preserved
    assert "# Heading 1" in output_content
    assert "## Heading 2" in output_content
    assert "| Table | Header |" in output_content
    assert "`code block" in output_content
    assert "[Link]" in output_content
    assert "> Blockquote" in output_content
    assert "- List item" in output_content
    
    # Sensitive data redacted
    assert "FAKE_SSN_123-45-6789" not in output_content
    assert "synthetic@example.invalid" not in output_content
    assert "TEST_SECRET_ALPHA" not in output_content


# =============================================================================
# HTML Tests (61)
# =============================================================================

@pytest.mark.requirement("HTML")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_html_sensitive_locations(structured_engine, temp_dir, temp_output_file):
    """HTML Tests — Sensitive info in various HTML locations."""
    input_file = temp_dir / "test.html"
    content = """<!DOCTYPE html>
<html>
<head>
    <title>Secret Page - SSN: FAKE_SSN_123-45-6789</title>
    <meta name="description" content="User email: synthetic@example.invalid">
</head>
<body>
    <h1>Welcome</h1>
    <p>Your SSN: FAKE_SSN_123-45-6789</p>
    <div data-secret="TEST_SECRET_ALPHA">Content</div>
    <script>var apiKey = "TEST_SECRET_ALPHA";</script>
    <input type="hidden" value="FAKE_SSN_123-45-6789">
    <!-- Comment with secret: FAKE_SSN_123-45-6789 -->
</body>
</html>"""
    input_file.write_text(content, encoding="utf-8")
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    structured_engine.add_rule({"id": "api_key", "pattern": r"sk_live_[a-zA-Z0-9]+", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "test_secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})
    
    output = temp_output_file.with_suffix(".html")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    output_content = output.read_text(encoding="utf-8")
    
    # HTML structure preserved
    assert "<html>" in output_content
    assert "</html>" in output_content
    assert "<h1>Welcome</h1>" in output_content
    
    # Sensitive data redacted in all locations
    assert "FAKE_SSN_123-45-6789" not in output_content
    assert "FAKE_SSN_123-45-6789" not in output_content
    assert "FAKE_SSN_123-45-6789" not in output_content
    assert "synthetic@example.invalid" not in output_content
    assert "TEST_SECRET_ALPHA" not in output_content
    assert "TEST_SECRET_ALPHA" not in output_content


# =============================================================================
# DOCX Tests (62, 63)
# =============================================================================

@pytest.mark.requirement("DOCX")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_docx_various_locations(structured_engine, temp_dir, temp_output_file):
    """DOCX Tests — Sensitive content in various locations."""
    input_file = temp_dir / "test.docx"
    
    doc_factory = DocumentFactory()
    doc_factory.create_docx_file(input_file, """Paragraph 1: SSN FAKE_SSN_123-45-6789
Paragraph 2: Email synthetic@example.invalid
Table cell: API Key TEST_SECRET_ALPHA
Header: Secret in header
Footer: Secret in footer""")
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    structured_engine.add_rule({"id": "api_key", "pattern": r"sk_live_[a-zA-Z0-9]+", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "test_secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})
    
    output = temp_output_file.with_suffix(".docx")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    assert output.exists()
    
    # Verify output is valid DOCX
    from docx import Document
    doc = Document(str(output))
    full_text = "\n".join([p.text for p in doc.paragraphs])
    
    assert "FAKE_SSN_123-45-6789" not in full_text
    assert "synthetic@example.invalid" not in full_text
    assert "TEST_SECRET_ALPHA" not in full_text


@pytest.mark.requirement("DOCX-001")
@pytest.mark.integration
@pytest.mark.critical
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_docx_001_xml_residual_search(structured_engine, temp_dir, temp_output_file):
    """
    DOCX-001 — XML Residual Search (CRITICAL)
    
    A DOCX is a ZIP/XML container. After redaction:
    1. Extract the DOCX package.
    2. Search all XML content.
    3. Search for original sensitive values.
    Expected: No original sensitive values remain in supported/sanitised content.
    """
    import zipfile
    import xml.etree.ElementTree as ET
    
    input_file = temp_dir / "test.docx"
    
    doc_factory = DocumentFactory()
    doc_factory.create_docx_file(input_file, """SSN: FAKE_SSN_123-45-6789
Email: synthetic@example.invalid
API: TEST_SECRET_ALPHA""")
    
    structured_engine.add_rule({"id": "ssn", "pattern": r"\d{3}-\d{2}-\d{4}", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "email", "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "case_sensitive": False, "is_regex": True})
    structured_engine.add_rule({"id": "api_key", "pattern": r"sk_live_[a-zA-Z0-9]+", "case_sensitive": True, "is_regex": True})
    structured_engine.add_rule({"id": "test_secret", "pattern": "TEST_SECRET_ALPHA", "case_sensitive": True})
    
    output = temp_output_file.with_suffix(".docx")
    result = structured_engine.redact(input_file, output)
    
    assert result.success
    
    # CRITICAL: Extract and search XML content
    sensitive_values = ["FAKE_SSN_123-45-6789", "synthetic@example.invalid", "TEST_SECRET_ALPHA"]
    
    with zipfile.ZipFile(str(output), 'r') as zf:
        for name in zf.namelist():
            if name.endswith('.xml'):
                with zf.open(name) as f:
                    xml_content = f.read().decode('utf-8', errors='ignore')
                    for value in sensitive_values:
                        assert value not in xml_content, \
                            f"CRITICAL: DOCX-001 FAILED - Sensitive value '{value}' found in XML: {name}"

    # Also verify via python-docx independent parser
    from docx import Document
    doc = Document(str(output))
    full_text = "\n".join([p.text for p in doc.paragraphs])
    for value in sensitive_values:
        assert value not in full_text, f"Sensitive value '{value}' found in DOCX text via python-docx"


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
# PPTX Tests (66, 67)
# =============================================================================

@pytest.mark.requirement("PPTX")
@pytest.mark.integration
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_pptx_various_locations(
    structured_engine, temp_dir, temp_output_file
):
    """PPTX Tests — Sensitive content in various locations."""
    input_file = temp_dir / "test.pptx"

    doc_factory = DocumentFactory()
    slides = [
        {
            "title": "Slide 1",
            "content": "SSN: FAKE_SSN_123-45-6789",
            "notes": "Speaker note with secret: TEST_SECRET_ALPHA",
        },
        {
            "title": "Slide 2",
            "content": "Email: synthetic@example.invalid",
            "notes": "Another note",
        },
        {"title": "Slide 3", "content": "Public content", "notes": ""},
    ]
    doc_factory.create_pptx_file(input_file, slides)

    structured_engine.add_rule({
        "id": "ssn",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
    })
    structured_engine.add_rule({
        "id": "email",
        "pattern": r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}",
        "case_sensitive": False,
        "is_regex": True,
    })
    structured_engine.add_rule({
        "id": "api_key",
        "pattern": r"TEST_SECRET_ALPHA(?:_key)?",
        "case_sensitive": True,
        "is_regex": True,
    })

    output = temp_output_file.with_suffix(".pptx")
    result = structured_engine.redact(input_file, output)

    assert result.success

    from pptx import Presentation

    prs = Presentation(str(output))

    all_text = ""
    for slide in prs.slides:
        for shape in slide.shapes:
            if getattr(shape, "has_text_frame", False):
                text_frame = getattr(shape, "text_frame", None)
                if text_frame and hasattr(text_frame, "text"):
                    all_text += text_frame.text + "\n"

        if getattr(slide, "has_notes_slide", False) and slide.notes_slide:
            notes_tf = getattr(slide.notes_slide, "notes_text_frame", None)
            if notes_tf and hasattr(notes_tf, "text"):
                all_text += notes_tf.text + "\n"

    assert "FAKE_SSN_123-45-6789" not in all_text
    assert "synthetic@example.invalid" not in all_text
    assert "TEST_SECRET_ALPHA" not in all_text


@pytest.mark.requirement("PPTX-001")
@pytest.mark.integration
@pytest.mark.critical
@pytest.mark.technique("requirements_based_testing")
@pytest.mark.technique("error_guessing")
def test_pptx_001_speaker_notes(structured_engine, temp_dir, temp_output_file):
    """PPTX-001 — Speaker Notes

    Insert sensitive information into speaker notes.
    Verify notes do not bypass sanitisation.
    """
    input_file = temp_dir / "notes.pptx"

    doc_factory = DocumentFactory()
    slides = [{
        "title": "Public Slide",
        "content": "Public content",
        "notes": (
            "SECRET SPEAKER NOTE: SSN FAKE_SSN_123-45-6789 and API"
            " TEST_SECRET_ALPHA_key"
        ),
    }]
    doc_factory.create_pptx_file(input_file, slides)

    structured_engine.add_rule({
        "id": "ssn",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
    })
    structured_engine.add_rule({
        "id": "api_key",
        "pattern": r"sk_live_[a-zA-Z0-9]+",
        "case_sensitive": True,
        "is_regex": True,
    })
    structured_engine.add_rule({
        "id": "test_secret",
        "pattern": "TEST_SECRET_ALPHA_key",
        "case_sensitive": True,
    })

    output = temp_output_file.with_suffix(".pptx")
    result = structured_engine.redact(input_file, output)

    assert result.success

    from pptx import Presentation

    prs = Presentation(str(output))

    notes_text = ""
    for slide in prs.slides:
        if getattr(slide, "has_notes_slide", False) and slide.notes_slide:
            notes_tf = getattr(slide.notes_slide, "notes_text_frame", None)
            if notes_tf:
                notes_text += getattr(notes_tf, "text", "")

    assert "FAKE_SSN_123-45-6789" not in notes_text
    assert "TEST_SECRET_ALPHA_key" not in notes_text


# =============================================================================
# Requirement Coverage Map
# =============================================================================

REQUIREMENT_TESTS = {
    "TXT": [
        "test_txt_utf8",
        "test_txt_crlf_line_endings",
        "test_txt_lf_line_endings",
        "test_txt_empty_file",
    ],
    "CSV": [
        "test_csv_comma_separated",
        "test_csv_tab_separated",
        "test_csv_quoted_fields",
        "test_csv_embedded_newlines",
        "test_csv_utf8_bom",
    ],
    "CSV-001": [
        "test_csv_001_structural_preservation",
    ],
    "JSON": [
        "test_json_validity",
    ],
    "JSON-001": [
        "test_json_001_independent_parser",
    ],
    "JSON-002": [
        "test_json_002_nested_objects",
    ],
    "JSON-003": [
        "test_json_003_arrays",
    ],
    "JSON-004": [
        "test_json_004_json_keys",
    ],
    "MARKDOWN": [
        "test_markdown_formatting_preserved",
    ],
    "HTML": [
        "test_html_sensitive_locations",
    ],
    "DOCX": [
        "test_docx_various_locations",
    ],
    "DOCX-001": [
        "test_docx_001_xml_residual_search",
    ],
    "XLSX": [
        "test_xlsx_various_locations",
    ],
    "XLSX-001": [
        "test_xlsx_001_hidden_sheet",
    ],
    "PPTX": [
        "test_pptx_various_locations",
    ],
    "PPTX-001": [
        "test_pptx_001_speaker_notes",
    ],
}


def get_requirement_coverage():
    """Return a mapping of requirement IDs to test function names."""
    return REQUIREMENT_TESTS


if __name__ == "__main__":
    pytest.main([__file__, "-v", "--traceability"])


@pytest.mark.integration
@pytest.mark.requirement(["PPTX", "TRD 32"])
def test_pptx_graphic_frame_that_is_not_a_table_is_skipped_and_reported(
    structured_engine, temp_dir, temp_output_file
):
    """A PPTX graphic frame that is not a table (an embedded OLE object or a
    chart) must not crash the adapter, and its unscanned part must be
    reported (TRD section 30: tables; PRD section 5.2: unsupported elements
    are reported, never silently skipped).

    Regression: `getattr(shape, "table", None)` does not protect against
    python-pptx's GraphicFrame.table, which RAISES ValueError for a
    non-table frame (an embedded worksheet, chart or OLE object), so any
    deck carrying one failed at open() with an internal ValueError.
    """
    input_file = temp_dir / "chart.pptx"

    doc_factory = DocumentFactory()
    slides = [
        {"title": "Slide 1", "content": "SSN: FAKE_SSN_123-45-6789", "notes": ""},
    ]
    doc_factory.create_pptx_file(input_file, slides)

    # A chart is a graphic frame that is not a table - python-pptx models it
    # exactly like the OLE objects found in field documents.
    from pptx import Presentation
    from pptx.chart.data import CategoryChartData
    from pptx.enum.chart import XL_CHART_TYPE
    from pptx.util import Inches

    prs = Presentation(str(input_file))
    chart_data = CategoryChartData()
    chart_data.categories = ["a", "b"]
    chart_data.add_series("series", (1.0, 2.0))
    prs.slides[0].shapes.add_chart(
        XL_CHART_TYPE.COLUMN_CLUSTERED,
        Inches(1), Inches(3), Inches(4), Inches(3),
        chart_data,
    )
    prs.save(str(input_file))

    structured_engine.add_rule({
        "id": "ssn",
        "pattern": r"\d{3}-\d{2}-\d{4}",
        "case_sensitive": True,
        "is_regex": True,
    })

    output = temp_output_file.with_suffix(".pptx")
    result = structured_engine.redact(input_file, output)

    assert result.success, getattr(result, "error", None)
    assert getattr(result, "replacement_count", 0) == 1
    # The unscanned chart part is reported, never silently skipped.
    assert any("chart" in w.lower() for w in result.warnings), result.warnings

    # The ordinary slide text was still redacted.
    prs = Presentation(str(output))
    slide_text = "\n".join(
        shape.text_frame.text
        for shape in prs.slides[0].shapes
        if getattr(shape, "has_text_frame", False)
    )
    assert "FAKE_SSN_123-45-6789" not in slide_text
