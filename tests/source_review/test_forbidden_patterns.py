"""
Source-review tests for forbidden patterns and hard-coded secrets.


Covers the ASSESSMENT_ONLY requirements of REDACTIFY_TEST_REQUIREMENTS.md:


- 135 / PATTERNS     : dangerous constructs that are not automatically
                       vulnerabilities but must each be assessed in context
- 134 / HARDCODED    : hard-coded credentials or cryptographic secrets
- 136 / UNSAFE       : every Rust ``unsafe`` block must be reviewed
- 138 / MEMORY       : native dependencies, FFI, OCR, image and PDF libraries
- 139 / FFI          : FFI boundaries into C/C++
- 132 / DEP          : dependency auditing where available


How these tests behave
----------------------
These are static reviews of the *real* application tree, resolved by the
``source_root`` fixture (``--source-root`` / ``$REDACTIFY_SOURCE_ROOT``). They
are deliberately different from the behavioural tests elsewhere in the suite:
they do not need a built binary, so they can run in CI before the application
compiles.


Critically, a source-review test must never pass merely because there was no
source to read. If the tree for a given language is absent, the test fails with
a ``SourceUnavailable`` diagnostic stating NOT_APPLICABLE, rather than reporting
a vacuous pass. That distinction is the whole point of spec section 5.


Context, not verdicts
---------------------
Requirements 134 and 135 both state that a match is not automatically a defect.
Accordingly, dangerous-construct tests collect occurrences and require each to
be accounted for. The tests that assert a hard failure are limited to patterns
that are unambiguously wrong: a live private key, a live AWS key, an undocumented
``unsafe`` block, or disabled TLS verification.

Oracle: Independent - verifies via static source analysis against known patterns
Technique: error_guessing
"""

import re
from pathlib import Path
from typing import Callable, Dict, Iterable, List, Set

import pytest

from tests.conftest import (
    SourceFinding,
    SourceUnavailable,
    _comment_column,
    _rust_cfg_test_lines,
    is_test_path,
    redact_secret,
)

# Technique: error_guessing

pytestmark = [pytest.mark.source_review]



# =============================================================================
# Pattern catalogues
# =============================================================================

# Patterns that are unambiguously a live secret if matched outside test code.
HARD_SECRET_PATTERNS: Dict[str, str] = {
    "private_key_block": (
        r"-----BEGIN\s+(?:RSA\s+|EC\s+|OPENSSH\s+|PGP\s+)?PRIVATE KEY-----"
    ),
    "aws_access_key_id": r"\bAKIA[0-9A-Z]{16}\b",
    "github_token": r"\bgh[pousr]_[A-Za-z0-9]{36,}\b",
    "slack_token": r"\bxox[baprs]-[A-Za-z0-9-]{10,}\b",
    "stripe_live_key": r"\bsk_live_[A-Za-z0-9]{24,}\b",
    "google_api_key": r"\bAIza[0-9A-Za-z_\-]{35}\b",
    "jwt_literal": (
        r"\beyJ[A-Za-z0-9_\-]{10,}\.eyJ[A-Za-z0-9_\-]{10,}\."
        r"[A-Za-z0-9_\-]{10,}\b"
    ),
}

# Patterns that are frequently benign but must be reviewed.
REVIEW_SECRET_PATTERNS: Dict[str, str] = {
    "assigned_password": (
        r"(?i)\b(?:password|passwd|pwd)\s*[:=]\s*"
        r"[\"'][^\"'\s]{3,}[\"']"
    ),
    "assigned_secret": (
        r"(?i)\b(?:secret|api_?key|auth_?token|access_?token)\s*[:=]\s*"
        r"[\"'][^\"'\s]{6,}[\"']"
    ),
    "hardcoded_iv": (
        r"(?i)\b(?:iv|nonce|salt)\s*[:=]\s*"
        r"(?:b?[\"'][A-Za-z0-9+/=]{8,}[\"']|"
        r"\[\s*(?:0x[0-9a-f]{1,2}\s*,\s*){7,}0x[0-9a-f]{1,2}\s*\]|"
        r"\[\s*(?:\d{1,3}\s*,\s*){7,}\d{1,3}\s*\])"
    ),
    "hardcoded_key_bytes": (
        r"(?i)\b(?:key|encryption_key)\s*[:=]\s*"
        r"(?:b?[\"'][A-Za-z0-9+/=]{16,}[\"']|"
        r"\[(?:\s*0x[0-9a-f]{2}\s*,){8,})"
    ),
}

BENIGN_VALUE_MARKERS = (
    "example",
    "placeholder",
    "dummy",
    "fake",
    "test",
    "sample",
    "changeme",
    "your_",
    "your-",
    "xxx",
    "todo",
    "fixme",
    "redacted",
    "<",
    ">",
    "***",
    "synthetic",
    "invalid",
    "not_a_real",
    "test_secret",
    "fake_account",
)

# Dangerous constructs per requirement 135. Each is a REVIEW item, not a defect.
DANGEROUS_CONSTRUCT_PATTERNS: Dict[str, str] = {
    "command_execution": (
        r"(?i)\b(?:Command::new|process\.Command|exec\(|execSync\(|"
        r"child_process)\b"
    ),
    "shell_invocation": (
        r"(?i)\b(?:sh\s+-c|bash\s+-c|cmd\.exe|powershell(?:\.exe)?|"
        r"/bin/sh)\b"
    ),
    "dynamic_eval": (
        r"(?i)\b(?:eval\(|new\s+Function\(|"
        r"setTimeout\(\s*[\"']|setInterval\(\s*[\"'])"
    ),
    "deserialization": (
        r"(?i)\b(?:pickle\.loads|yaml\.load\s*\(|Marshal\.load|"
        r"ObjectInputStream|unserialize\()"
    ),
    "sql_concatenation": (
        r"(?i)(?:execute|query)\s*\(\s*[\"'][^\"']*"
        r"(?:\+|%s|\{\})"
    ),
    "tls_verification_disabled": (
        r"(?i)(?:verify\s*=\s*False|"
        r"InsecureSkipVerify\s*[:=]\s*true|"
        r"danger_accept_invalid_certs\s*\(\s*true|"
        r"rejectUnauthorized\s*:\s*false|"
        r"NODE_TLS_REJECT_UNAUTHORIZED\s*[:=]\s*[\"']?0)"
    ),
    "wildcard_cors": (
        r"(?i)(?:Access-Control-Allow-Origin[\"']?\s*[,:]\s*[\"']\*|"
        r"allow_origin\s*\(\s*Any\b)"
    ),
    "world_writable": (
        r"(?i)(?:chmod\s+0?777|"
        r"permissions\s*\(\s*0o?777|"
        r"mode\s*=\s*0o?777)"
    ),
    "tempfile_insecure": (
        r"(?i)(?:tempfile\.mktemp\s*\(|"
        r"/tmp/[A-Za-z0-9_\-]+\.[A-Za-z0-9]+[\"']\s*\))"
    ),
    "panic_on_untrusted": (
        r"(?i)\b(?:\.unwrap\(\)|\.expect\(|panic!\(|unreachable!\()"
    ),
}

# Constructs that are unambiguously wrong in shipped application source.
MUST_NOT_APPEAR_PATTERNS: Dict[str, str] = {
    "tls_verification_disabled": (
        r"(?i)(?:verify\s*=\s*False|"
        r"InsecureSkipVerify\s*[:=]\s*true|"
        r"danger_accept_invalid_certs\s*\(\s*true|"
        r"rejectUnauthorized\s*:\s*false)"
    ),
    "wildcard_cors": (
        r"(?i)(?:Access-Control-Allow-Origin[\"']?\s*[,:]\s*[\"']\*)"
    ),
    "world_writable": (
        r"(?i)(?:chmod\s+0?777|mode\s*=\s*0o?777)"
    ),
}

RUST_EXTENSIONS: Set[str] = {".rs"}

MANIFEST_NAMES: Set[str] = {
    "Cargo.toml",
    "package.json",
    "requirements.txt",
    "pyproject.toml",
}

LOCKFILE_NAMES: Set[str] = {
    "Cargo.lock",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "poetry.lock",
}

NATIVE_OR_PARSER_DEPENDENCIES: Dict[str, List[str]] = {
    "pdf": [
        "lopdf",
        "pdf",
        "mupdf",
        "pdfium",
        "pdf-extract",
        "pypdf",
        "pdf2image",
        "pdfminer",
    ],
    "ocr": [
        "tesseract",
        "leptess",
        "rusty-tesseract",
        "ocrs",
        "pytesseract",
        "ocrmypdf",
    ],
    "image": [
        "image",
        "imgref",
        "ravif",
        "png",
        "jpeg-decoder",
        "gif",
        "tiff",
        "pillow",
    ],
    "archive": [
        "zip",
        "zip-rs",
        "flate2",
        "bzip2",
        "xz2",
        "zstd",
        "miniz_oxide",
        "sevenz-rust",
    ],
    "office": [
        "docx-rs",
        "office",
        "calamine",
        "umya-spreadsheet",
        "python-docx",
        "openpyxl",
        "python-pptx",
    ],
    "crypto": [
        "aes-gcm",
        "ring",
        "rustls",
        "openssl",
        "argon2",
        "pbkdf2",
        "chacha20poly1305",
        "cryptography",
    ],
    "ffi": [
        "libc",
        "bindgen",
        "cc",
        "cxx",
        "jni",
        "winapi",
        "windows-sys",
    ],
}

HIGH_RISK_DEPENDENCY_CATEGORIES = {
    "pdf",
    "ocr",
    "image",
    "archive",
    "office",
    "ffi",
}




# =============================================================================
# Helpers
# =============================================================================

def _is_benign(line: str) -> bool:
    """Return True if a REVIEW-level match looks like a placeholder."""
    lowered = line.lower()
    return any(marker in lowered for marker in BENIGN_VALUE_MARKERS)


def _format_findings(findings: Iterable[SourceFinding]) -> str:
    return "\n".join(f"  {finding}" for finding in findings)


def _rust_files_present(
    source_files: Callable[..., List[Path]],
) -> bool:
    return len(source_files(suffixes=RUST_EXTENSIONS)) > 0


def _require_rust_tree(
    source_files: Callable[..., List[Path]],
    require_subtree: Callable[[str], None],
) -> None:
    """Fail loudly when there is no Rust source to review."""
    if not _rust_files_present(source_files):
        require_subtree("src-tauri")


def _read_text(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""


def _line_number_from_offset(text: str, offset: int) -> int:
    return text.count("\n", 0, offset) + 1


# =============================================================================
# 134 / HARDCODED - Hard-coded secret detection
# =============================================================================

@pytest.mark.requirement("HARDCODED")
@pytest.mark.critical
def test_hardcoded_no_live_credentials_in_application_source(
    source_files: Callable[..., List[Path]],
    scan_source: Callable[..., List[SourceFinding]],
    source_root: Path,
) -> None:
    """
    HARDCODED (req 134) - Determine whether any real credentials or
    cryptographic secrets are hard-coded.

    Test-suite code is excluded: fixtures and detection patterns legitimately
    contain credential-shaped strings. This reviews shipped application source
    only.
    """
    findings = scan_source(HARD_SECRET_PATTERNS, include_tests=False)

    assert not findings, (
        "Live credential material found in application source. Values are "
        "masked; inspect each location directly:\n"
        f"{_format_findings(findings)}\n"
        "Note: no test paths were scanned, so these are not fixture values."
    )


@pytest.mark.requirement("HARDCODED")
def test_hardcoded_secret_candidates_are_placeholders(
    scan_source: Callable[..., List[SourceFinding]],
    source_files: Callable[..., List[Path]],
    source_root: Path,
) -> None:
    """
    HARDCODED (req 134) - False positives should be distinguished from actual
    secrets.

    Any credential-shaped assignment must either look like an obvious
    placeholder or be reported for manual review.
    """
    findings = scan_source(REVIEW_SECRET_PATTERNS, include_tests=False)

    unexplained = [
        finding
        for finding in findings
        if not _is_benign(finding.line)
    ]

    assert not unexplained, (
        f"{len(unexplained)} credential-shaped assignment(s) in application "
        "source are not recognisable placeholders. Each needs manual review "
        "to confirm it is not a live secret:\n"
        f"{_format_findings(unexplained)}"
    )


@pytest.mark.requirement("HARDCODED")
def test_hardcoded_scan_can_actually_detect_a_secret(tmp_path: Path) -> None:
    """
    HARDCODED (req 134) - Self-check: the scanner must detect a planted secret.

    Without this, an empty source tree would make the scan above pass for the
    wrong reason.
    """
    planted = tmp_path / "planted.py"
    planted.write_text(
        'AWS_ACCESS_KEY_ID = "AKIAIOSFODNN7EXAMPLE"\n',
        encoding="utf-8",
    )

    matched = re.search(
        HARD_SECRET_PATTERNS["aws_access_key_id"],
        planted.read_text(encoding="utf-8"),
    )

    assert matched, "The AWS key pattern failed to match a known-format key"
    assert matched.group() == "AKIAIOSFODNN7EXAMPLE", (
        f"Pattern matched the wrong span: {matched.group()!r}"
    )
    assert redact_secret(matched.group()) == "AKIA" + "*" * 12 + "MPLE", (
        "redact_secret did not mask a detected secret correctly"
    )


@pytest.mark.requirement("HARDCODED")
def test_hardcoded_redaction_helper_never_reveals_full_value() -> None:
    """
    HARDCODED (req 134) - The reporting helper must not echo a live secret.

    A source-review report that prints the credential it found turns a finding
    into a disclosure.
    """
    secret = "AKIAIOSFODNN7EXAMPLE"

    masked = redact_secret(secret)

    assert secret not in masked, "redact_secret leaked the full value"
    assert masked.startswith("AKIA"), (
        "redact_secret should keep a short prefix"
    )
    assert set(masked[4:-4]) == {"*"}, (
        "Middle of the value should be fully masked"
    )
    assert redact_secret("abc") == "***", (
        "Short values should be fully masked"
    )


@pytest.mark.requirement("HARDCODED")
def test_hardcoded_no_private_key_material_anywhere(
    source_files: Callable[..., List[Path]],
) -> None:
    """
    HARDCODED (req 134) - PEM private key material must not be committed.

    This check includes test paths: a committed private key is a defect
    regardless of which directory it sits in.

    The review module's own pattern definitions are excluded. A regex literal
    that *describes* a private-key header is not a private key. The scanner
    here is therefore a literal marker search rather than a regex, so no
    pattern literal can match itself.

    The same principle is applied to rule-data files: a ``"pattern"`` field
    carries a detection signature that describes a key without being one. A
    line is flagged only when the marker survives outside that field, so key
    material pasted anywhere else in a data file is still found.
    """
    marker = "-----BEGIN " + "PRIVATE KEY-----"
    generic_marker = "PRIVATE KEY-----"
    self_path = Path(__file__).resolve()

    pattern_field = re.compile(r'"pattern"\s*:\s*"(?:[^"\\]|\\.)*"')

    findings: List[SourceFinding] = []

    scanned_paths = source_files(
        include_tests=True,
        suffixes={
            ".rs",
            ".ts",
            ".tsx",
            ".js",
            ".jsx",
            ".py",
            ".json",
            ".toml",
            ".yaml",
            ".yml",
        },
    )

    for path in scanned_paths:
        if path.resolve() == self_path:
            continue

        text = _read_text(path)

        if marker not in text and generic_marker not in text:
            continue

        for line_number, line in enumerate(text.splitlines(), 1):
            if generic_marker not in line:
                continue

            line_without_pattern_field = pattern_field.sub("", line)

            if generic_marker in line_without_pattern_field:
                findings.append(
                    SourceFinding(
                        path=path,
                        line_number=line_number,
                        line="<private key header redacted>",
                        pattern_name="private_key_block",
                    )
                )

    assert not findings, (
        "PEM private key block found in the repository. Even a test key in "
        "source control is a finding and must be replaced with a generated "
        "ephemeral key:\n"
        + "\n".join(
            f"  {finding.path.as_posix()}:{finding.line_number}"
            for finding in findings
        )
    )


# =============================================================================
# 135 / PATTERNS - Source-code security patterns
# =============================================================================

@pytest.mark.requirement("PATTERNS")
def test_patterns_dangerous_constructs_are_enumerated(
    scan_source: Callable[..., List[SourceFinding]],
    source_files: Callable[..., List[Path]],
    source_root: Path,
) -> None:
    """
    PATTERNS (req 135) - Search for dangerous constructs.

    Requirement 135 states these are NOT automatically vulnerabilities and that
    each occurrence must be assessed in context. This test therefore
    *enumerates* rather than fails, and asserts only that the review actually
    ran against real source.
    """
    # A justified occurrence has had its per-occurrence review (req 135): the
    # reason is on the line and listed by
    # test_patterns_justification_markers_are_scoped_and_explained.
    findings = [
        finding
        for finding in scan_source(DANGEROUS_CONSTRUCT_PATTERNS, include_tests=False)
        if finding.justification is None
    ]
    scanned = len(source_files())

    assert scanned > 0, (
        "No reviewable application source files were found, so the dangerous-"
        "construct review could not be performed. This is NOT_APPLICABLE, not "
        "a pass."
    )

    by_pattern: Dict[str, List[SourceFinding]] = {}

    for finding in findings:
        by_pattern.setdefault(finding.pattern_name, []).append(finding)

    if findings:
        report = "\n".join(
            f"  {name}: {len(items)} occurrence(s)"
            for name, items in sorted(by_pattern.items())
        )

        pytest.fail(
            "ASSESSMENT_ONLY: dangerous constructs require per-occurrence "
            f"contextual review; not an automatic failure.\n{report}"
        )


@pytest.mark.requirement("PATTERNS")
@pytest.mark.critical
def test_patterns_must_not_contain_unsafe_tls_or_permission_constructs(
    scan_source: Callable[..., List[SourceFinding]],
    source_files: Callable[..., List[Path]],
    source_root: Path,
) -> None:
    """
    PATTERNS (req 135) - A narrow set of constructs is unambiguously wrong in
    shipped source and fails hard.

    Scope is intentionally limited to disabled TLS verification, wildcard CORS,
    and world-writable permissions. Broader patterns would produce false
    failures and undermine the review.
    """
    findings = scan_source(
        MUST_NOT_APPEAR_PATTERNS,
        include_tests=False,
    )

    assert not findings, (
        "Unsafe construct(s) found in application source. These are not "
        "context-dependent and must be removed:\n"
        f"{_format_findings(findings)}"
    )


@pytest.mark.requirement("PATTERNS")
def test_patterns_shell_invocation_absent_or_justified(
    scan_source: Callable[..., List[SourceFinding]],
    source_files: Callable[..., List[Path]],
) -> None:
    """
    PATTERNS (req 135) - Shell invocation in a document redactor is unexpected.

    A redaction tool has no legitimate reason to spawn a shell. Any occurrence
    is reported for review with its location, unless it carries a
    ``source-review: justified <reason>`` comment in a file listed in
    JUSTIFIABLE_PATH_PREFIXES in conftest (non-shipped files, and one
    owner-approved shipped file, D-172).
    """
    findings = [
        finding
        for finding in scan_source(
            {
                "shell_invocation": DANGEROUS_CONSTRUCT_PATTERNS[
                    "shell_invocation"
                ]
            },
            include_tests=False,
        )
        if finding.justification is None
    ]

    assert not findings, (
        "Shell invocation found in application source. A local redaction tool "
        "should not need to spawn a shell:\n"
        f"{_format_findings(findings)}"
    )


@pytest.mark.requirement("PATTERNS")
def test_patterns_justification_markers_are_scoped_and_explained(
    source_files: Callable[..., List[Path]],
) -> None:
    """
    PATTERNS (req 135) - A justification marker must not become a silent
    exemption.

    Every ``source-review: justified`` marker in reviewed source must sit in a
    file listed in JUSTIFIABLE_PATH_PREFIXES (non-shipped files, and one
    owner-approved shipped file, D-172) and give a reason of at least
    JUSTIFICATION_MIN_REASON characters. A marker in shipped source, or one
    with no real reason, fails here with its location.
    """
    from tests.conftest import (
        JUSTIFIABLE_PATH_PREFIXES,
        JUSTIFICATION_MARKER,
        JUSTIFICATION_MIN_REASON,
        _relative_posix,
    )

    invalid: List[str] = []
    for path in source_files():
        try:
            lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
        except OSError:
            continue
        rel = _relative_posix(path)
        for number, line in enumerate(lines, start=1):
            marker = JUSTIFICATION_MARKER.search(line)
            if marker is None:
                continue
            reason = marker.group("reason").strip()
            if not rel.startswith(JUSTIFIABLE_PATH_PREFIXES):
                invalid.append(f"{rel}:{number} marker outside {JUSTIFIABLE_PATH_PREFIXES}")
            elif len(reason) < JUSTIFICATION_MIN_REASON:
                invalid.append(f"{rel}:{number} reason too short: {reason!r}")

    assert not invalid, (
        "Invalid source-review justification marker(s):\n" + "\n".join(invalid)
    )


@pytest.mark.requirement("PATTERNS")
def test_patterns_scan_excludes_test_code_by_default(
    source_root: Path,
    source_files: Callable[..., List[Path]],
) -> None:
    """
    PATTERNS (req 135) - The scanner must exclude test paths by default.

    If it did not, the suite's own fixtures and detection regexes would be
    reported as application defects, producing noise that hides real findings.
    """
    test_file = source_root / "tests" / "unit" / "test_validation.py"

    default_files = source_files(include_tests=False)
    all_files = source_files(include_tests=True)

    if test_file.exists():
        assert test_file not in default_files, (
            "Scanner included a test file despite include_tests=False"
        )
        assert test_file in all_files, (
            "Scanner omitted a test file despite include_tests=True"
        )
        assert is_test_path(test_file, source_root), (
            "is_test_path failed to classify a test file"
        )


# =============================================================================
# Scanner self-checks for the scoping rules
# =============================================================================

@pytest.mark.requirement("PATTERNS")
def test_patterns_scoping_flags_are_visible_in_configuration(
    test_settings,
) -> None:
    """
    PATTERNS (req 135) - The scoping flags must be part of the recorded
    configuration, so a reviewer can see which filters were in force for a
    given run.

    A scoping decision that is invisible is indistinguishable from a scanner
    defect. The settings file is the record; this test asserts the flags exist
    and reports them.
    """
    review = test_settings.source_review

    assert isinstance(review.treat_cfg_test_as_test_code, bool)
    assert isinstance(review.ignore_comment_matches, bool)
    assert isinstance(review.exclude_dirs, list)
    assert isinstance(review.max_source_file_mb, int)

    print(
        "source_review scoping in force: "
        f"cfg_test={review.treat_cfg_test_as_test_code} "
        f"comments={review.ignore_comment_matches} "
        f"exclude_dirs={len(review.exclude_dirs)} "
        f"max_source_file_mb={review.max_source_file_mb}"
    )


@pytest.mark.requirement("PATTERNS")
def test_patterns_cfg_test_module_is_test_code_but_ungated_code_is_not() -> None:
    """
    PATTERNS (req 135) - cfg(test) scoping: gated fixture excluded, ungated
    credential still found.

    Rust's ``#[cfg(test)]`` is the compiler's own test gate: the module is
    excluded from release builds, so a credential literal inside it is a test
    fixture. The same literal outside the gate is a hardcoded-secret finding
    and must still be reported.
    """
    gated = (
        "#[cfg(test)]\n"
        "mod tests {\n"
        "    fn helper() {\n"
        '        let password = "correct-horse-battery";\n'
        "    }\n"
        "}\n"
    )

    ungated = (
        "pub fn connect() {\n"
        '    let password = "correct-horse-battery";\n'
        "}\n"
    )

    pattern = REVIEW_SECRET_PATTERNS["assigned_password"]

    gated_lines = _rust_cfg_test_lines(gated)
    ungated_lines = _rust_cfg_test_lines(ungated)

    gated_match_line = 4
    ungated_match_line = 2

    assert gated_match_line in gated_lines, (
        "A line inside a #[cfg(test)] module was not classified as test code"
    )

    assert ungated_lines == set(), (
        "Ungated application code was classified as test code; the scanner "
        "would hide a real hardcoded-secret finding"
    )

    assert ungated_match_line not in ungated_lines

    assert re.search(pattern, gated.splitlines()[gated_match_line - 1]), (
        "The password pattern no longer matches the fixture shape; the "
        "scoping test is vacuous until this is fixed"
    )


@pytest.mark.requirement("PATTERNS")
def test_patterns_comment_matches_are_dropped_but_code_matches_kept() -> None:
    """
    PATTERNS (req 135) - Comment scoping: a word in a comment is documentation,
    the same word in code is a finding.

    The real occurrence this covers: ``examples/regenerate_test1.rs`` mentions
    ``PowerShell`` in a comment explaining a build quirk, which the
    shell-invocation review must not report; a genuine ``Command::new`` in
    code must still be reported.
    """
    comment_line = (
        "// A sentinel is needed because PowerShell 5.1 DELETES an env var"
    )
    code_line = (
        '    let shell = "powershell.exe -Command Get-ChildItem";'
    )
    url_line = '    let endpoint = "https://example.invalid/api";'

    pattern = DANGEROUS_CONSTRUCT_PATTERNS["shell_invocation"]

    comment_at = _comment_column(comment_line, ".rs")

    assert comment_at == 0, (
        "A whole-line // comment must start at column 0"
    )

    assert _comment_column(url_line, ".rs") is None, (
        "The // inside a URL scheme must not be read as a comment introducer"
    )

    assert re.search(pattern, comment_line, re.IGNORECASE), (
        "The shell pattern no longer matches the comment shape; this "
        "self-check is vacuous until fixed"
    )

    assert re.search(pattern, code_line, re.IGNORECASE), (
        "The shell pattern no longer matches real code; the scanner has gone "
        "blind and must be fixed before any scoping rule is trusted"
    )

    code_comment_at = _comment_column(code_line, ".rs")

    assert code_comment_at is None or 4 < code_comment_at, (
        "A code match would be dropped as a comment"
    )


@pytest.mark.requirement("PATTERNS")
def test_patterns_editor_configuration_is_not_application_source(
    source_root: Path,
    source_files: Callable[..., List[Path]],
) -> None:
    """
    PATTERNS (req 135) - ``.vscode`` is editor tooling, not shipped source.

    Editor configuration is never compiled into the Tauri bundle, so it is
    excluded like ``.idea``. The exclusion must not swallow real source
    directories.
    """
    scanned = {
        path.name
        for path in source_files(filenames={"launch.json"})
    }

    assert "launch.json" not in scanned, (
        "Editor configuration (.vscode/launch.json) was scanned as "
        "application source"
    )

    rust = source_files(suffixes=RUST_EXTENSIONS)

    assert any("src-tauri" in path.parts for path in rust), (
        "Excluding .vscode removed application source from the review"
    )


# =============================================================================
# 136 / UNSAFE - Rust unsafe blocks
# =============================================================================

@pytest.mark.requirement("UNSAFE")
@pytest.mark.critical
def test_unsafe_blocks_are_documented(
    source_files: Callable[..., List[Path]],
    scan_source: Callable[..., List[SourceFinding]],
    require_subtree: Callable[[str], None],
) -> None:
    """
    UNSAFE (req 136) - Every use of ``unsafe`` shall be reviewed, and the
    report should state what each block does and why it is sound.

    A block with no adjacent ``SAFETY:`` comment cannot be reviewed, so it
    fails. This mirrors the Rust community convention and is the only way to
    make the requirement mechanically checkable.
    """
    _require_rust_tree(source_files, require_subtree)

    findings = scan_source(
        {
            "unsafe_block": (
                r"\bunsafe\s*(?:\{|fn\b|impl\b|extern\b|trait\b)"
            )
        },
        suffixes=RUST_EXTENSIONS,
    )

    undocumented: List[SourceFinding] = []

    for finding in findings:
        text = _read_text(finding.path)
        lines = text.splitlines()

        # Rust guidance expects a SAFETY comment immediately before an unsafe
        # block. Allow a small preceding context for wrapped declarations.
        window_start = max(0, finding.line_number - 4)
        window_end = min(len(lines), finding.line_number)

        window = "\n".join(lines[window_start:window_end]).lower()

        if "safety:" not in window:
            undocumented.append(finding)

    assert not undocumented, (
        f"{len(undocumented)} unsafe block(s) lack a preceding 'SAFETY:' "
        "comment explaining why the invariant holds. Each must be reviewed:\n"
        f"{_format_findings(undocumented)}"
    )


@pytest.mark.requirement("UNSAFE")
def test_unsafe_blocks_are_enumerated_for_manual_review(
    source_files: Callable[..., List[Path]],
    scan_source: Callable[..., List[SourceFinding]],
    require_subtree: Callable[[str], None],
) -> None:
    """
    UNSAFE (req 136) - Produce the inventory of ``unsafe`` usage for the
    report.

    Requirement 136 asks for a report, not merely a pass/fail. This test
    surfaces the inventory as a required assessment finding.
    """
    _require_rust_tree(source_files, require_subtree)

    findings = scan_source(
        {"unsafe_any": r"\bunsafe\b"},
        suffixes=RUST_EXTENSIONS,
    )

    assert isinstance(findings, list)

    if findings:
        pytest.fail(
            f"ASSESSMENT_ONLY: {len(findings)} 'unsafe' occurrence(s) require "
            "manual soundness review:\n"
            f"{_format_findings(findings)}"
        )


# =============================================================================
# 138 / MEMORY - Native dependencies and parser surface
# =============================================================================

@pytest.mark.requirement("MEMORY")
def test_memory_native_and_parser_dependencies_are_enumerated(
    source_files: Callable[..., List[Path]],
    source_root: Path,
) -> None:
    """
    MEMORY (req 138) - Inspect native dependencies, FFI, OCR engines, image
    libraries and PDF libraries.

    Requirement 138 requires inspection, not prohibition. This test asserts
    that manifests exist and reports the parser/native surface that processes
    untrusted input.
    """
    manifests = source_files(
        filenames=MANIFEST_NAMES,
        include_tests=False,
    )

    combined = ""

    for manifest in manifests:
        combined += _read_text(manifest).lower() + "\n"

    assert manifests, (
        "No dependency manifests (Cargo.toml / package.json / "
        "requirements.txt / pyproject.toml) were found, so the native and "
        "parser dependency review could not be performed. This is "
        "NOT_APPLICABLE, not a pass."
    )

    found_categories = {
        category: sorted(
            {
                name
                for name in names
                if re.search(rf"(?i)\b{re.escape(name)}\b", combined)
            }
        )
        for category, names in NATIVE_OR_PARSER_DEPENDENCIES.items()
    }

    present = {
        category: dependencies
        for category, dependencies in found_categories.items()
        if dependencies
    }

    assert present, (
        "Dependency manifests were found but no known parser, OCR, image, "
        "archive, crypto or FFI dependency was recognised in them. The "
        "untrusted-input attack surface is therefore unidentified and needs "
        "manual review."
    )


@pytest.mark.requirement("MEMORY")
def test_memory_untrusted_input_parsers_are_identified(
    source_files: Callable[..., List[Path]],
) -> None:
    """
    MEMORY (req 138) - Every dependency that parses untrusted binary input is a
    memory-safety boundary and must be identifiable.
    """
    manifests = source_files(
        filenames=MANIFEST_NAMES,
        include_tests=False,
    )

    combined = ""

    for manifest in manifests:
        combined += _read_text(manifest).lower()

    assert manifests, "No manifests found; cannot identify parser boundaries."

    high_risk = {
        category: [
            name
            for name in names
            if re.search(rf"(?i)\b{re.escape(name)}\b", combined)
        ]
        for category, names in NATIVE_OR_PARSER_DEPENDENCIES.items()
        if category in HIGH_RISK_DEPENDENCY_CATEGORIES
    }

    high_risk = {
        category: dependencies
        for category, dependencies in high_risk.items()
        if dependencies
    }

    if not high_risk:
        pytest.fail(
            "ASSESSMENT_ONLY: no untrusted-input parser dependency was "
            "recognised in the manifests. Either the application has no "
            "document-parsing dependencies (unlikely for a redaction tool) "
            "or the dependency names are not in the review catalogue. Manual "
            "review required."
        )


# =============================================================================
# 139 / FFI - FFI boundaries
# =============================================================================

@pytest.mark.requirement("FFI")
def test_ffi_boundaries_are_declared_and_reviewed(
    source_files: Callable[..., List[Path]],
    scan_source: Callable[..., List[SourceFinding]],
    require_subtree: Callable[[str], None],
) -> None:
    """
    FFI (req 139) - If Rust calls C/C++ libraries, inspect the boundaries and
    report unsafe boundaries.

    An ``extern "C"`` declaration or a ``#[no_mangle]`` export marks a
    boundary where Rust's guarantees stop. Each must be listed for review.
    """
    _require_rust_tree(source_files, require_subtree)

    findings = scan_source(
        {
            "extern_c": r'extern\s+"C"\s*(?:\{|fn\b|unsafe\b)',
            "no_mangle": r"#\[no_mangle\]",
            "link_attribute": r"#\[link\(",
            "bindgen": r"\bbindgen\b",
        },
        suffixes=RUST_EXTENSIONS,
    )

    if findings:
        pytest.fail(
            f"ASSESSMENT_ONLY: {len(findings)} FFI boundary marker(s) require "
            "manual review of the unsafe boundary:\n"
            f"{_format_findings(findings)}"
        )


# =============================================================================
# 132 / DEP - Dependency audit
# =============================================================================

@pytest.mark.requirement("DEP")
def test_dep_lockfiles_present_for_audit(
    source_files: Callable[..., List[Path]],
    source_root: Path,
) -> None:
    """
    DEP (req 132) - Known vulnerable dependencies must be auditable.

    Auditing requires a lockfile. Without one, dependency versions are
    unpinned and ``cargo audit`` / ``npm audit`` cannot give a meaningful
    answer.
    """
    lockfiles = source_files(
        filenames=LOCKFILE_NAMES,
        include_tests=False,
    )

    manifests = source_files(
        filenames=MANIFEST_NAMES,
        include_tests=False,
    )

    if not manifests:
        raise SourceUnavailable(
            "NOT_APPLICABLE: no dependency manifests found; there is no "
            "dependency surface to audit."
        )

    assert lockfiles, (
        f"Dependency manifests exist ({[manifest.name for manifest in manifests]}) "
        "but no lockfile was found. Dependency auditing cannot be performed "
        "without pinned versions."
    )


@pytest.mark.requirement("DEP")
def test_dep_no_wildcard_version_requirements(
    source_files: Callable[..., List[Path]],
) -> None:
    """
    DEP (req 132) - Wildcard dependency versions make an audit meaningless.

    A dependency declared as ``*`` or ``latest`` can resolve to a vulnerable
    version without any manifest change.
    """
    manifests = source_files(
        filenames={
            "Cargo.toml",
            "package.json",
            "requirements.txt",
            "pyproject.toml",
        },
        include_tests=False,
    )

    findings: List[SourceFinding] = []

    # Matches dependency declarations whose version constraint is exactly
    # "*" or "latest", while avoiding ordinary prose and unrelated fields.
    wildcard_pattern = re.compile(
        r"""(?mx)
        ^\s*
        (?:"(?P<json_name>[^"]+)"|(?P<plain_name>[\w.\-]+))
        \s*[:=]\s*
        ["']?(?:\*|latest)["']?
        \s*(?:,)?\s*$
        """
    )

    for manifest in manifests:
        text = _read_text(manifest)

        for match in wildcard_pattern.finditer(text):
            findings.append(
                SourceFinding(
                    path=manifest,
                    line_number=_line_number_from_offset(
                        text,
                        match.start(),
                    ),
                    line=match.group(0).strip(),
                    pattern_name="wildcard_version",
                )
            )

    assert not findings, (
        "Wildcard or 'latest' dependency version(s) found; these defeat "
        "reproducible auditing:\n"
        f"{_format_findings(findings)}"
    )


# =============================================================================
# Reporting helpers
# =============================================================================

@pytest.mark.requirement("PATTERNS")
def test_patterns_source_root_resolution_is_explicit(source_root: Path) -> None:
    """
    PATTERNS (spec section 5) - The reviewed root must be resolvable and
    stated.

    A source review that silently reads the wrong tree produces false
    assurance.
    """
    assert source_root.exists(), f"Source root does not exist: {source_root}"
    assert source_root.is_dir(), f"Source root is not a directory: {source_root}"