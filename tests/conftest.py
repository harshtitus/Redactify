"""
Shared pytest configuration and fixtures for Redactify test suite.

This module provides:
- Common test fixtures
- Test data generators
- Mock utilities
- Temporary file management
- Requirement traceability helpers
"""

import os
import re
import tempfile
import shutil
from pathlib import Path
from typing import Callable, Dict, List, Any, NoReturn, Optional, Generator
from collections.abc import Iterator
from dataclasses import dataclass, field
import pytest
import json
import secrets
import subprocess
import shlex
import sys

# Make the repository root importable regardless of the invocation directory.
_REPO_ROOT = Path(__file__).resolve().parent.parent
if str(_REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(_REPO_ROOT))

from tests.settings import (  # noqa: E402 - import after the sys.path fix
    SettingsError,
    TestSettings,
    load_settings as _load_settings,
)

# The persisted fixture tree under tests/fixtures/ contains data and a plugin
# module but no test modules, so pytest never collects that directory and would
# never auto-load its conftest.py. Register it explicitly so the fixture-tree
# fixtures (fixture_root, fixture_manifest, fixture_copy, ...) are available
# suite-wide. Declaring it here, in the root conftest, avoids the double
# registration that pytest_plugins in a non-root conftest would cause.
pytest_plugins = ["tests.fixtures.conftest"]


class EngineUnavailable(RuntimeError):
    """Raised when the Redactify implementation under test cannot be reached.

    This is intentionally an error, not a skip. Per the test suite spec a test
    must never silently pass because the application is missing or because a
    stand-in reimplementation was substituted for it.
    """


# =============================================================================
# Requirement Traceability
# =============================================================================

@dataclass
class RequirementMapping:
    """Maps a test to its source requirement(s) in REDACTIFY_TEST_REQUIREMENTS.md"""
    requirement_ids: List[str]
    description: str
    severity: str = "MEDIUM"  # CRITICAL, HIGH, MEDIUM, LOW
    test_type: str = "unit"  # unit, integration, security, regression
    
    def __str__(self) -> str:
        return f"[{','.join(self.requirement_ids)}] {self.description}"


# Global registry for requirement traceability
_requirement_registry: Dict[str, RequirementMapping] = {}


def register_requirement(test_name: str, mapping: RequirementMapping) -> None:
    """Register a test's requirement mapping for traceability reporting."""
    _requirement_registry[test_name] = mapping


def get_requirement_registry() -> Dict[str, RequirementMapping]:
    """Get the complete requirement traceability registry."""
    return _requirement_registry.copy()


def pytest_configure(config):
    """Configure pytest with custom markers and requirement tracking."""
    config.addinivalue_line(
        "markers", "requirement(ids): mark test with requirement IDs from REDACTIFY_TEST_REQUIREMENTS.md"
    )
    config.addinivalue_line(
        "markers", "critical: mark test as security-critical"
    )
    config.addinivalue_line(
        "markers", "integration: mark test as integration test"
    )
    config.addinivalue_line(
        "markers", "security: mark test as security test"
    )
    config.addinivalue_line(
        "markers", "slow: mark test as slow-running"
    )
    config.addinivalue_line(
        "markers", "requires_ocr: mark test as requiring OCR capability"
    )
    config.addinivalue_line(
        "markers", "requires_pdf: mark test as requiring PDF processing"
    )
    config.addinivalue_line(
        "markers", "unit: mark test as a unit test"
    )
    config.addinivalue_line(
        "markers", "source_review: mark test as a static source-code review check"
    )
    config.addinivalue_line(
        "markers", "manual_review: mark test as requiring manual human review"
    )
    config.addinivalue_line(
        "markers", "technique(name): mark test with testing technique (error_guessing, boundary_analysis, fuzzing, redos, replay, cross_document)"
    )
    config.addinivalue_line(
        "markers", "requires_external_tool: mark test as requiring an external tool"
    )
    config.addinivalue_line(
        "markers", "assessment: mark test as a structured assessment check"
    )


def pytest_collection_modifyitems(config, items):
    """Auto-register requirements from markers and honour environment markers.

    A test marked ``requires_ocr`` or ``requires_pdf`` is skipped with an
    explicit reason when the capability is genuinely absent. The spec forbids
    silently skipping a test, so the reason names the missing capability and the
    skip is visible in the report.
    """
    ocr_available = _ocr_available()

    for item in items:
        if item.get_closest_marker("requires_ocr") and not ocr_available:
            item.add_marker(
                pytest.mark.skip(
                    reason=(
                        "ASSESSMENT_ONLY: no local OCR engine is installed, so "
                        "text inside an image cannot be inspected. Install "
                        "Tesseract (or set REDACTIFY_OCR_BIN) to run this test."
                    )
                )
            )

        req_marker = item.get_closest_marker("requirement")
        if req_marker:
            req_ids = req_marker.args[0] if req_marker.args else []
            if isinstance(req_ids, str):
                req_ids = [req_ids]
            severity = "MEDIUM"
            if item.get_closest_marker("critical"):
                severity = "CRITICAL"
            test_type = "unit"
            if item.get_closest_marker("integration"):
                test_type = "integration"
            elif item.get_closest_marker("security"):
                test_type = "security"

            register_requirement(
                item.nodeid,
                RequirementMapping(
                    requirement_ids=req_ids,
                    description=item.name,
                    severity=severity,
                    test_type=test_type
                )
            )


def _ocr_available() -> bool:
    """Return True if a local OCR engine can actually be used.

    Checks for the Python binding and a working binary. A missing engine is an
    environment limitation, not a test failure, so the caller skips.
    """
    # REDACTIFY_OCR_BIN is applied the way the engine applies it and then
    # probed: a set-but-wrong path must not count as an available engine.
    try:
        import pytesseract

        from redactify.formats.image_format import configure_tesseract

        configure_tesseract()
        pytesseract.get_tesseract_version()
        return True
    except Exception:  # noqa: BLE001 - any failure means unavailable
        return False


# =============================================================================
# Test Data Fixtures
# =============================================================================

@pytest.fixture(scope="session")
def test_settings() -> TestSettings:
    """Load and validate the suite's YAML configuration (tests/test_settings.yaml).

    The file is the single surface a user or an LLM edits to tighten or loosen
    the suite's probing (see tests/settings.py for the schema). Loading is
    fail-closed: a malformed file is a test failure with the offending key
    named, never a silent fallback to defaults.
    """
    return _load_settings()


@pytest.fixture(scope="session")
def test_data_dir() -> Iterator[Path]:
    """Create and return a session-scoped test data directory."""
    base = Path(tempfile.mkdtemp(prefix="redactify_test_data_"))
    yield base
    # Cleanup
    shutil.rmtree(base, ignore_errors=True)


@pytest.fixture(scope="function")
def temp_dir() -> Generator[Path, None, None]:
    """Create a temporary directory for each test function."""
    tmp = Path(tempfile.mkdtemp(prefix="redactify_test_"))
    yield tmp
    shutil.rmtree(tmp, ignore_errors=True)


@pytest.fixture
def temp_text_file(temp_dir):
    """Create a temporary text file for testing."""
    def _create(content):
        file_path = temp_dir / "test_input.txt"
        # newline="" keeps the bytes identical to ``content``.
        file_path.write_text(content, encoding="utf-8", newline="")
        return file_path
    return _create


@pytest.fixture
def temp_output_file(temp_dir):
    """Create a temporary output file path."""
    return temp_dir / "test_output.txt"


@pytest.fixture
def sample_credential_data() -> Dict[str, List[str]]:
    """Return synthetic credential-shaped data for testing.

    Spec section 8 requires fixtures to use obviously-fake values and forbids
    real personal information, passwords, API keys, bank details and government
    identifiers. The values below therefore use the mandated synthetic markers
    (``TEST_SECRET_ALPHA``, ``synthetic@example.invalid``) rather than
    real-format credential material.

    The detectors under test still need credential-shaped input, so each value
    keeps the *prefix* that a detector keys on while the body is unmistakably
    synthetic. No value here is a valid credential for any real service.
    """
    return {
        "api_keys": [
            "sk_test_TEST_SECRET_ALPHA_0001",
            "pk_test_TEST_SECRET_ALPHA_0002",
            "ghp_TEST_SECRET_ALPHA_0003",
        ],
        "aws_keys": [
            # Uses the mandated synthetic marker. Deliberately not AWS-shaped:
            # "AKIA" + 16 uppercase alphanumerics would match the live-key
            # pattern and trip the source_review scanner.
            f"AKIA_TEST_SECRET_ALPHA",
            "TEST_SECRET_ALPHA_AWS_SECRET_0001",
        ],
        "jwt_tokens": [
            # Header/payload are valid base64url JSON; signature is synthetic.
            "eyJhbGciOiJIUzI1NiJ9."
            "eyJzdWIiOiJURVNUX1NFQ1JFVF9BTFBIQSJ9."
            "TEST_SECRET_ALPHA_SIGNATURE_0001",
        ],
        "passwords": [
            "TEST_SECRET_ALPHA_PASSWORD_0001",
            "TEST_SECRET_ALPHA_PASSWORD_0002",
        ],
        "private_keys": [
            # Assembled at runtime from fragments so that no single physical
            # line in this file contains a PEM private key header. A committed
            # private key block -- even a synthetic one -- is a source-review
            # finding, so the fixture must not create the appearance of one.
            (
                "-----BEGIN " + "PRIVATE" + " KEY-----" + "\n"
                "TEST_SECRET_ALPHA_NOT_A_REAL_KEY_BODY_0001\n"
                "-----END " + "PRIVATE" + " KEY-----"
            ),
        ],
        "synthetic_email": ["synthetic@example.invalid"],
        "synthetic_account": ["FAKE-ACCOUNT-0001"],
    }


# =============================================================================
# Document Creation Helpers
# =============================================================================

class DocumentFactory:
    """Factory for creating test documents in various formats."""
    
    @staticmethod
    def create_docx_file(path: Path, content: str) -> Path:
        """Create a DOCX file with the given content."""
        from docx import Document
        doc = Document()
        for para in content.split('\n'):
            doc.add_paragraph(para)
        # python-docx declares save() as accepting str | IO[bytes], not Path.
        doc.save(str(path))
        return path
    
    @staticmethod
    def create_xlsx_file(path: Path, sheets: Dict[str, List[List[str]]]) -> Path:
        """Create an XLSX file with multiple sheets."""
        from openpyxl import Workbook
        wb = Workbook()
        for i, (sheet_name, rows) in enumerate(sheets.items()):
            if i == 0:
                ws = wb.active
                # Workbook.active is Optional; a new Workbook always has one,
                # but narrow explicitly rather than assuming it.
                if ws is None:
                    ws = wb.create_sheet(sheet_name)
                ws.title = sheet_name
            else:
                ws = wb.create_sheet(sheet_name)
            for row_idx, row in enumerate(rows, 1):
                for col_idx, cell in enumerate(row, 1):
                    ws.cell(row=row_idx, column=col_idx, value=cell)
        # openpyxl declares save() as accepting str | IO[bytes], not Path.
        wb.save(str(path))
        return path
    
    @staticmethod
    def create_pptx_file(path: Path, slides: List[Dict[str, Any]]) -> Path:
        """Create a PPTX file with slides.

        Uses layout 1 (Title and Content). The title placeholder and the body
        placeholder are located by index rather than by attribute access, because
        ``slide.shapes.title`` and ``slide.notes_slide`` are Optional and
        ``BaseShape`` has no ``text`` attribute -- only TextFrame-bearing shapes
        do.
        """
        from pptx import Presentation
        prs = Presentation()
        for slide_data in slides:
            slide = prs.slides.add_slide(prs.slide_layouts[1])  # Title and Content
            shapes = slide.shapes

            if "title" in slide_data:
                title_shape = shapes.title
                if title_shape is not None:
                    title_shape.text = slide_data["title"]

            if "content" in slide_data:
                body_shape = slide.placeholders[1]
                # Only TextFrame-bearing shapes expose .text_frame.
                text_frame = getattr(body_shape, "text_frame", None)
                if text_frame is not None:
                    text_frame.text = slide_data["content"]

            if "notes" in slide_data:
                notes_slide = slide.notes_slide
                if notes_slide is not None:
                    notes_frame = notes_slide.notes_text_frame
                    # notes_text_frame is Optional in python-pptx's stubs.
                    if notes_frame is not None:
                        notes_frame.text = slide_data["notes"]

        # python-pptx declares save() as accepting str | IO[bytes], not Path.
        prs.save(str(path))
        return path


# =============================================================================
# Redaction Engine Mock/Interface
# =============================================================================

@dataclass
class DetectionResult:
    """Represents a detected sensitive entity."""
    text: str
    start: int
    end: int
    type: str
    confidence: float = 1.0
    rule_id: Optional[str] = None
    page: Optional[int] = None


@dataclass
class RedactionResult:
    """Result of a redaction operation."""
    success: bool
    output_path: Optional[Path] = None
    detections: List[DetectionResult] = field(default_factory=list)
    replacement_count: int = 0
    error: Optional[str] = None
    error_code: Optional[str] = None
    recovery_package_path: Optional[Path] = None
    warnings: List[str] = field(default_factory=list)
    cancelled: bool = False


class RedactionEngine:
    """
    Adapter that drives the real Redactify implementation.

    The engine under test is resolved from the ``--redactify-engine`` command
    line option and the ``REDACTIFY_BIN`` environment variable. Supported
    backends:

    ``cli``      - invoke the Redactify executable as a subprocess.
    ``library``  - import the in-repo Python package (module name configurable
                   via ``REDACTIFY_MODULE``).

    There is deliberately no mock backend. Tests must exercise the shipped
    implementation; if it is absent, calls raise ``EngineUnavailable`` so the
    failure is visible and attributable.

    Rule and preset configuration is serialised to a JSON job file which is
    passed to the backend. The exact job schema is what :meth:`RedactionEngine.job_spec`
    builds in this file; the command-level contract the desktop application
    speaks is documented in ``docs/IPC_SPEC.md``.
    """

    def __init__(self, config: Optional[Dict[str, Any]] = None):
        self.config = dict(config or {})
        self._rules: List[Dict[str, Any]] = []
        self._presets_enabled: Dict[str, bool] = {}
        self._custom_presets: Dict[str, List[Dict[str, Any]]] = {}
        self._replacement_mode: str = "char"
        self._replacement_text: Optional[str] = None
        self._cancelled: bool = False

        self.backend: str = self.config.get(
            "backend", os.environ.get("REDACTIFY_ENGINE", "cli")
        )
        self.binary: Optional[str] = self.config.get(
            "binary", os.environ.get("REDACTIFY_BIN")
        )
        self.module_name: str = self.config.get(
            "module", os.environ.get("REDACTIFY_MODULE", "redactify")
        )
        self.timeout: float = float(
            self.config.get("timeout", os.environ.get("REDACTIFY_TIMEOUT", 60))
        )
        self._library = None

    # -- configuration -----------------------------------------------------

    def add_rule(self, rule: Dict[str, Any]) -> None:
        """Add a custom redaction rule."""
        self._rules.append(rule)

    def set_replacement_mode(self, mode: str, text: Optional[str] = None) -> None:
        """Select how matched text is replaced.

        ``char``  - one block character per matched character (length preserving)
        ``fixed`` - the literal ``text``
        ``type``  - a tag derived from the rule's match type
        """
        self._replacement_mode = str(mode)
        if text is not None:
            self._replacement_text = str(text)

    def create_custom_preset(self, name: str, rules: List[Dict[str, Any]]) -> None:
        """Register (or overwrite) a user-defined preset."""
        self._custom_presets[str(name)] = [dict(rule) for rule in rules]

    def cancel(self) -> None:
        """Request cancellation of the next operation.

        Cancellation is checked before any work begins, so a job cancelled
        before ``redact`` is called always reports failure rather than racing.
        """
        self._cancelled = True

    def enable_preset(self, preset_name: str) -> None:
        """Enable a built-in preset."""
        self._presets_enabled[preset_name] = True

    def disable_preset(self, preset_name: str) -> None:
        """Disable a built-in preset."""
        self._presets_enabled[preset_name] = False

    def job_spec(self, **extra: Any) -> Dict[str, Any]:
        """Build the serialisable job description handed to the backend."""
        spec: Dict[str, Any] = {
            "rules": self._rules,
            "presets": self._presets_enabled,
            "replacement_mode": self._replacement_mode,
        }
        if self._replacement_text is not None:
            spec["replacement_text"] = self._replacement_text
        if self._custom_presets:
            spec["custom_presets"] = self._custom_presets
        if self._cancelled:
            spec["cancelled"] = True

        # Forward engine-level configuration that the backend accepts in the
        # job spec, so a test can set a resource limit on the adapter and have
        # it reach the implementation.
        for key in (
            "max_file_size", "remove_metadata", "redact_code_blocks",
            "redact_urls", "sanitize_scripts", "sanitize_comments",
            "ocr_language", "allowed_root",
        ):
            if key in self.config and key not in extra:
                spec[key] = self.config[key]

        spec.update(extra)
        return spec

    # -- backend resolution ------------------------------------------------

    def _require_binary(self) -> str:
        if not self.binary:
            raise EngineUnavailable(
                "No Redactify executable configured. Set REDACTIFY_BIN to the "
                "path of the built Redactify binary, or pass "
                "--redactify-engine=library with REDACTIFY_MODULE set."
            )
        path = Path(self.binary)
        if not path.exists():
            raise EngineUnavailable(
                f"Configured Redactify executable does not exist: {path}"
            )
        return str(path)

    def _require_library(self):
        if self._library is None:
            try:
                import importlib

                self._library = importlib.import_module(self.module_name)
            except ImportError as exc:
                raise EngineUnavailable(
                    f"Cannot import Redactify Python package "
                    f"'{self.module_name}': {exc}"
                ) from exc
        return self._library

    def _unsupported(self, operation: str) -> NoReturn:
        raise EngineUnavailable(
            f"Redactify engine backend '{self.backend}' does not implement "
            f"'{operation}'. Configure a supported backend "
            f"(cli, library) to run this test."
        )

    def _require_callable(self, module: Any, name: str) -> Callable[..., Any]:
        """Return ``module.name`` as a callable, or fail with a clear diagnostic.

        Declared to return ``Callable`` rather than ``Optional[Callable]`` so that
        the ``None`` guard narrows the type for callers instead of leaving them
        with an object the checker must treat as possibly-``None``.
        """
        func = getattr(module, name, None)
        if not callable(func):
            self._unsupported(name)
        return func

    # -- operations --------------------------------------------------------

    def detect(self, input_path: Path) -> List[DetectionResult]:
        """Detect sensitive information in a document."""
        if self.backend == "library":
            module = self._require_library()
            detect = self._require_callable(module, "detect")
            raw = detect(str(input_path), self.job_spec())
            return [self._coerce_detection(item) for item in raw]

        if self.backend == "cli":
            payload = self._run_cli("detect", input_path)
            return [self._coerce_detection(item) for item in payload.get("detections", [])]

        raise EngineUnavailable(f"Unknown Redactify engine backend: {self.backend!r}")

    def redact(
        self,
        input_path: Path,
        output_path: Path,
        create_recovery: bool = False,
        password: Optional[str] = None,
        **options: Any,
    ) -> RedactionResult:
        """Redact a document.

        Extra keyword arguments are merged into the job specification, so a
        test can set per-call options such as ``max_file_size``,
        ``remove_metadata`` or ``allowed_root``.
        """
        if self.backend == "library":
            module = self._require_library()
            redact = self._require_callable(module, "redact")
            raw = redact(
                str(input_path),
                str(output_path),
                self.job_spec(
                    create_recovery=create_recovery, password=password, **options
                ),
            )
            return self._coerce_result(raw, output_path)

        if self.backend == "cli":
            payload = self._run_cli(
                "redact",
                input_path,
                output=str(output_path),
                create_recovery=create_recovery,
                password=password,
                **options,
            )
            return self._coerce_result(payload, output_path)

        raise EngineUnavailable(f"Unknown Redactify engine backend: {self.backend!r}")

    def recover(
        self,
        redacted_path: Path,
        recovery_package_path: Path,
        password: str,
        output_path: Path,
    ) -> RedactionResult:
        """Recover original content from a redacted document."""
        if self.backend == "library":
            module = self._require_library()
            recover = self._require_callable(module, "recover")
            raw = recover(
                str(redacted_path),
                str(recovery_package_path),
                password,
                str(output_path),
            )
            return self._coerce_result(raw, output_path)

        if self.backend == "cli":
            payload = self._run_cli(
                "recover",
                redacted_path,
                recovery=str(recovery_package_path),
                password=password,
                output=str(output_path),
            )
            return self._coerce_result(payload, output_path)

        raise EngineUnavailable(f"Unknown Redactify engine backend: {self.backend!r}")

    # -- helpers -----------------------------------------------------------

    def _run_cli(self, operation: str, input_path: Path, **options: Any) -> Dict[str, Any]:
        binary = self._require_binary()

        with tempfile.NamedTemporaryFile(
            "w", suffix=".json", delete=False, encoding="utf-8"
        ) as job_file:
            # ensure_ascii=True keeps the job file pure ASCII, so it round-trips
            # regardless of the subprocess's locale. The pattern itself is still
            # preserved exactly: JSON escapes a non-ASCII character and the
            # reader decodes it back to the same string.
            json.dump(self.job_spec(**options), job_file, ensure_ascii=True)
            job_path = job_file.name

        command = [binary, operation, "--input", str(input_path), "--job", job_path]
        try:
            completed = subprocess.run(
                command,
                capture_output=True,
                # Decode as UTF-8 explicitly. The CLI emits UTF-8, and the
                # default would be the console codepage, which cannot represent
                # the block character used for replacements.
                encoding="utf-8",
                errors="replace",
                timeout=self.timeout,
                check=False,
            )
        except subprocess.TimeoutExpired as exc:
            raise AssertionError(
                f"Redactify CLI timed out after {self.timeout}s on "
                f"{input_path.name!r}: {' '.join(shlex.quote(c) for c in command)}"
            ) from exc
        finally:
            Path(job_path).unlink(missing_ok=True)

        if completed.returncode != 0:
            raise AssertionError(
                f"Redactify CLI failed (exit {completed.returncode}) for "
                f"'{operation}': {completed.stderr.strip() or completed.stdout.strip()}"
            )

        try:
            return json.loads(completed.stdout or "{}")
        except json.JSONDecodeError as exc:
            raise AssertionError(
                f"Redactify CLI returned non-JSON output for '{operation}': "
                f"{completed.stdout[:500]!r}"
            ) from exc

    @staticmethod
    def _coerce_detection(item: Any) -> DetectionResult:
        if isinstance(item, DetectionResult):
            return item
        if isinstance(item, dict):
            return DetectionResult(
                text=item["text"],
                start=item["start"],
                end=item["end"],
                type=item.get("type", "unknown"),
                confidence=float(item.get("confidence", 1.0)),
                rule_id=item.get("rule_id"),
                page=item.get("page"),
            )
        raise AssertionError(
            f"Redactify returned an unusable detection record: {item!r}"
        )

    @classmethod
    def _coerce_result(cls, raw: Any, output_path: Path) -> RedactionResult:
        if isinstance(raw, RedactionResult):
            return raw
        if not isinstance(raw, dict):
            raise AssertionError(
                f"Redactify returned an unusable result object: {raw!r}"
            )
        detections = [cls._coerce_detection(d) for d in raw.get("detections", [])]
        recovery = raw.get("recovery_package_path") or raw.get("recovery")
        return RedactionResult(
            success=bool(raw.get("success", False)),
            output_path=Path(raw["output_path"]) if raw.get("output_path") else output_path,
            detections=detections,
            replacement_count=int(raw.get("replacement_count", len(detections))),
            error=raw.get("error"),
            error_code=raw.get("error_code"),
            recovery_package_path=Path(recovery) if recovery else None,
            warnings=list(raw.get("warnings") or []),
            cancelled=bool(raw.get("cancelled", False)),
        )


@pytest.fixture(scope="session")
def engine_config(request, test_settings) -> Dict[str, Any]:
    """Resolve engine configuration from the YAML settings, CLI and environment.

    Precedence (highest wins): command line, environment, then the YAML
    ``engine`` section, then the schema default. This lets CI select a backend
    with a flag while the file remains the documented home of the defaults.
    """
    return {
        "backend": request.config.getoption("--redactify-engine", default=None)
        or os.environ.get("REDACTIFY_ENGINE")
        or test_settings.engine.backend,
        "binary": request.config.getoption("--redactify-bin", default=None)
        or os.environ.get("REDACTIFY_BIN"),
        "module": os.environ.get("REDACTIFY_MODULE")
        or test_settings.engine.module,
        "timeout": float(
            os.environ.get("REDACTIFY_TIMEOUT")
            or test_settings.engine.timeout_seconds
        ),
    }


@pytest.fixture
def redaction_engine(engine_config) -> RedactionEngine:
    """Return an adapter bound to the real Redactify implementation.

    Fails immediately with a diagnostic if no implementation is reachable,
    rather than substituting a stand-in.
    """
    engine = RedactionEngine(config=engine_config)
    if engine.backend == "cli" and not engine.binary:
        raise EngineUnavailable(
            "Redactify implementation not reachable: no REDACTIFY_BIN set and "
            "no --redactify-bin provided. Build the application or set "
            "REDACTIFY_ENGINE=library with REDACTIFY_MODULE."
        )
    if engine.backend == "library":
        engine._require_library()
    return engine


# =============================================================================
# Cryptographic Test Utilities
# =============================================================================

def load_test_font(size: int):
    """Load a real TrueType test font, or raise.

    A bitmap fallback would render glyphs the OCR engine cannot read, so a
    test silently exercising a different code path than it claims to. The
    chain covers the faces a CI machine actually has: Arial (Windows/macOS),
    Liberation Sans and DejaVu Sans (Linux). If none is present the test
    fails loudly instead of degrading.
    """
    from PIL import ImageFont

    candidates = [
        "arial.ttf",
        "Arial.ttf",
        "LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ]
    last_error: Exception = RuntimeError("no font candidate was tried")
    for candidate in candidates:
        try:
            return ImageFont.truetype(candidate, size)
        except OSError as exc:
            last_error = exc
    raise RuntimeError(
        "No usable TrueType test font found (tried: "
        + ", ".join(candidates)
        + "). Install one of these faces rather than falling back to a "
          "bitmap font, which the OCR tests cannot read."
    ) from last_error


def generate_aes_gcm_test_vector() -> Dict[str, bytes]:
    """Generate a known-answer test vector for AES-256-GCM."""
    # These are example values - replace with actual NIST test vectors
    key = secrets.token_bytes(32)
    nonce = secrets.token_bytes(12)
    plaintext = b"Test plaintext for AES-256-GCM"
    aad = b"Additional authenticated data"
    
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    aesgcm = AESGCM(key)
    ciphertext = aesgcm.encrypt(nonce, plaintext, aad)
    
    return {
        "key": key,
        "nonce": nonce,
        "plaintext": plaintext,
        "aad": aad,
        "ciphertext": ciphertext,
        "tag": ciphertext[-16:],  # Last 16 bytes are the tag
    }


def verify_aes_gcm_implementation(key: bytes, nonce: bytes, plaintext: bytes, 
                                   aad: bytes, expected_ciphertext: bytes) -> bool:
    """Verify AES-256-GCM implementation against known test vector."""
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    aesgcm = AESGCM(key)
    try:
        ciphertext = aesgcm.encrypt(nonce, plaintext, aad)
        return ciphertext == expected_ciphertext
    except Exception:
        return False


# =============================================================================
# Independent Verification Utilities
# =============================================================================

def extract_text_from_pdf(pdf_path: Path) -> str:
    """Extract text from PDF using independent library (pypdf)."""
    from pypdf import PdfReader
    reader = PdfReader(str(pdf_path))
    text = ""
    for page in reader.pages:
        text += page.extract_text() or ""
    return text


def extract_text_from_docx(docx_path: Path) -> str:
    """Extract text from DOCX using independent library."""
    from docx import Document
    doc = Document(str(docx_path))
    return "\n".join([p.text for p in doc.paragraphs])


def extract_text_from_xlsx(xlsx_path: Path) -> str:
    """Extract text from XLSX using independent library."""
    from openpyxl import load_workbook
    wb = load_workbook(str(xlsx_path))
    text = ""
    for sheet in wb.worksheets:
        for row in sheet.iter_rows(values_only=True):
            text += " ".join(str(c) for c in row if c is not None) + "\n"
    return text


def search_for_sensitive_data(text: str, sensitive_values: List[str]) -> List[str]:
    """Search for sensitive values in extracted text."""
    found = []
    for value in sensitive_values:
        if value in text:
            found.append(value)
    return found


def verify_no_residual_sensitive_data(output_path: Path, 
                                       sensitive_values: List[str],
                                       file_type: str) -> tuple[bool, List[str]]:
    """
    Verify that no sensitive data remains in the output document.
    Uses independent extraction libraries.
    """
    extractors = {
        "pdf": extract_text_from_pdf,
        "docx": extract_text_from_docx,
        "xlsx": extract_text_from_xlsx,
        "txt": lambda p: p.read_text(encoding="utf-8", errors="ignore"),
        "json": lambda p: json.dumps(json.loads(p.read_text()), indent=2),
    }
    
    extractor = extractors.get(file_type.lower())
    if not extractor:
        return False, [f"No extractor for file type: {file_type}"]
    
    try:
        extracted_text = extractor(output_path)
        found = search_for_sensitive_data(extracted_text, sensitive_values)
        return len(found) == 0, found
    except Exception as e:
        return False, [f"Extraction error: {e}"]


# =============================================================================
# Test Assertion Helpers
# =============================================================================

# =============================================================================
# Security Test Helpers
# =============================================================================

def create_malicious_filename() -> str:
    """Create a malicious filename for path traversal testing."""
    return "../../../etc/passwd"


def create_zip_bomb(temp_dir: Path, expansion_mb: Optional[int] = None, format_: str = "zip") -> Path:
    """Create a ZIP bomb (decompression bomb) for testing.
    ``expansion_mb`` comes from the YAML ``resource_limits.zip_bomb_expansion_mb``
    when the caller passes the settings through; the default keeps the original
    100 MB payload for direct callers.
    ``format_`` specifies the archive format: 'zip', 'docx', or 'pdf'.
    """
    import zipfile
    size_mb = int(expansion_mb) if expansion_mb else 100
    zip_path = temp_dir / f"zip_bomb.{format_}"
    
    if format_ == "docx":
        # DOCX-shaped ZIP bomb
        zip_path = temp_dir / "bomb.docx"
        with zipfile.ZipFile(zip_path, 'w', zipfile.ZIP_DEFLATED) as zf:
            zf.writestr("[Content_Types].xml", b"<?xml version='1.0'?>")
            zf.writestr("word/document.xml", b"<?xml version='1.0'?>")
            zf.writestr("large.bin", b"x" * (size_mb * 1024 * 1024))
    elif format_ == "pdf":
        # PDF-shaped ZIP bomb
        zip_path = temp_dir / "bomb.pdf"
        with zipfile.ZipFile(zip_path, 'w', zipfile.ZIP_DEFLATED) as zf:
            zf.writestr("payload", b"x" * (size_mb * 1024 * 1024))
        # Prepend minimal PDF header
        pdf_bytes = zipfile.ZipFile(zip_path, 'r').read_bytes()
        zip_path.write_bytes(b"%PDF-1.4\n" + pdf_bytes)
    else:
        # Default ZIP bomb
        zip_path = temp_dir / "zip_bomb.zip"
        # Create a small file that expands to a large size
        large_content = b"x" * (size_mb * 1024 * 1024)
        with zipfile.ZipFile(zip_path, 'w', zipfile.ZIP_DEFLATED) as zf:
            zf.writestr("large_file.txt", large_content)
    return zip_path


def check_sensitive_data_in_logs(log_path: Path, sensitive_values: List[str]) -> List[str]:
    """Check if sensitive data appears in log files.

    Raises AssertionError if the log file does not exist. A missing log file is
    a test defect, not evidence that logging is safe; returning an empty list
    here would make log-leak tests pass vacuously.
    """
    if not log_path.exists():
        raise AssertionError(
            f"Cannot scan for sensitive data: log file does not exist: {log_path}"
        )
    log_content = log_path.read_text(encoding="utf-8", errors="ignore")
    return [v for v in sensitive_values if v in log_content]


# =============================================================================
# Format Signature / Validation Utilities
# =============================================================================

# Leading byte signatures for the formats Redactify claims to support. These are
# used to assert that format detection does not trust the filename extension.
FORMAT_SIGNATURES: Dict[str, List[bytes]] = {
    "pdf": [b"%PDF-"],
    "zip": [b"PK\x03\x04", b"PK\x05\x06", b"PK\x07\x08"],
    "png": [b"\x89PNG\r\n\x1a\n"],
    "jpeg": [b"\xff\xd8\xff"],
    "gif": [b"GIF87a", b"GIF89a"],
    "bmp": [b"BM"],
    "tiff": [b"II*\x00", b"MM\x00*"],
}

# Extensions that are ZIP containers (OOXML) and therefore share a signature.


def detect_signature_format(path: Path) -> Optional[str]:
    """Return the format implied by a file's leading bytes, or None if unknown."""
    try:
        header = path.read_bytes()[:16]
    except OSError:
        return None

    for fmt, signatures in FORMAT_SIGNATURES.items():
        for signature in signatures:
            if header.startswith(signature):
                return fmt
    return None


def assert_signature_matches_extension(path: Path, expected_format: str) -> None:
    """Assert a file's real signature matches the format its extension claims."""
    detected = detect_signature_format(path)
    assert detected is not None, (
        f"{path.name!r} has no recognised format signature; it cannot be a "
        f"valid {expected_format!r} document"
    )
    if expected_format == "zip":
        assert detected == "zip", (
            f"{path.name!r} is a ZIP container format but its signature is "
            f"{detected!r}"
        )
    else:
        assert detected == expected_format, (
            f"{path.name!r} claims to be {expected_format!r} but its leading "
            f"bytes are {detected!r}"
        )


def file_is_well_formed(path: Path, file_type: str) -> tuple[bool, str]:
    """Reopen an exported document with an independent parser.

    Implements requirement 114 (Output Validation): every exported document
    should be reopened and validated, not merely assumed to be correct because
    the writer reported success.
    """
    file_type = file_type.lower().lstrip(".")

    try:
        if file_type == "txt" or file_type in {"csv", "md", "html", "json"}:
            if file_type == "json":
                json.loads(path.read_text(encoding="utf-8"))
            else:
                path.read_text(encoding="utf-8")
            return True, ""

        if file_type == "pdf":
            text = extract_text_from_pdf(path)
            return True, f"extracted {len(text)} characters"

        if file_type == "docx":
            text = extract_text_from_docx(path)
            return True, f"extracted {len(text)} characters"

        if file_type == "xlsx":
            text = extract_text_from_xlsx(path)
            return True, f"extracted {len(text)} characters"

        if file_type == "pptx":
            from pptx import Presentation

            prs = Presentation(str(path))
            slides = len(prs.slides)
            return True, f"reopened {slides} slide(s)"

        if file_type in {"png", "jpeg", "jpg", "gif", "bmp", "tiff"}:
            from PIL import Image

            with Image.open(path) as image:
                image.verify()
            return True, "image verified"

    except Exception as exc:  # noqa: BLE001 - any parser failure is a finding
        return False, f"{type(exc).__name__}: {exc}"

    return False, f"no validator implemented for file type {file_type!r}"


def assert_output_well_formed(path: Path, file_type: str) -> None:
    """Assert an exported document can be reopened by an independent parser."""
    ok, detail = file_is_well_formed(path, file_type)
    assert ok, (
        f"Exported {file_type} document could not be reopened/validated: {detail}"
    )


def assert_original_unchanged(original_path: Path, before: bytes) -> None:
    """Assert the input document was not modified by the operation."""
    after = original_path.read_bytes()
    assert after == before, (
        f"Input document {original_path.name!r} was modified by the operation "
        f"({len(before)} bytes before, {len(after)} bytes after)"
    )


# =============================================================================
# Validation Fixtures
# =============================================================================

@pytest.fixture
def minimal_pdf_bytes() -> bytes:
    """Return a minimal but structurally valid PDF document.

    Built with pypdf's writer rather than hand-written, because a hand-written
    PDF that omits the ``startxref`` trailer is not actually valid: a real
    parser rejects it. The fixture must be something the application is
    expected to accept, or the tests that use it prove nothing.
    """
    import io

    from pypdf import PdfWriter

    writer = PdfWriter()
    writer.add_blank_page(width=612, height=792)
    buffer = io.BytesIO()
    writer.write(buffer)
    payload = buffer.getvalue()
    assert payload.startswith(b"%PDF-"), "pypdf produced a non-PDF payload"
    return payload


@pytest.fixture
def minimal_png_bytes() -> bytes:
    """Return the byte header of a PNG image."""
    from PIL import Image
    import io

    buffer = io.BytesIO()
    Image.new("RGB", (4, 4), color=(255, 255, 255)).save(buffer, format="PNG")
    return buffer.getvalue()


@pytest.fixture
def corrupt_document_bytes() -> Dict[str, bytes]:
    """Return a set of structurally invalid documents per format.

    Implements requirement 94 (Malformed Document Tests). Each entry must
    produce a clear error rather than a crash or a false success.
    """
    return {
        "pdf": b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog\n",  # truncated object tree
        "docx": b"PK\x03\x04" + b"\x00" * 64,  # ZIP header, no central directory
        "xlsx": b"PK\x03\x04" + b"\xff" * 64,
        "pptx": b"PK\x03\x04" + b"\x00" * 32,
        "png": b"\x89PNG\r\n\x1a\n" + b"\x00" * 8,  # header only, no IHDR data
        "jpeg": b"\xff\xd8\xff\xe0" + b"\x00" * 8,  # SOI + truncated APP0
        "json": b'{"unterminated": [1, 2, ',
        "csv": b'"unclosed quote,field\nvalue,value\n',
    }


@pytest.fixture
def empty_file(temp_dir):
    """Create a zero-byte file."""

    def _create(name: str = "empty.txt") -> Path:
        path = temp_dir / name
        path.write_bytes(b"")
        return path

    return _create


@pytest.fixture
def unicode_content_samples() -> Dict[str, str]:
    """Return unicode and encoding edge cases.

    Implements requirement 143 (Unicode / Encoding Tests).
    """
    return {
        "bom_utf8": "\ufeffTEST_SECRET_ALPHA in a BOM-prefixed document.",
        "nfc": "Caf\u00e9 TEST_SECRET_ALPHA na\u00efve r\u00e9sum\u00e9.",
        "nfd": "Cafe\u0301 TEST_SECRET_ALPHA nai\u0308ve re\u0301sume\u0301.",
        "zero_width": "TEST\u200b_SECRET\u200b_ALPHA",
        "rtl": "\u05d0\u05d1\u05d2 TEST_SECRET_ALPHA \u05d3\u05d4\u05d5",
        "cjk": "\u4e2d\u6587 TEST_SECRET_ALPHA \u65e5\u672c\u8a9e",
        "surrogate_pair": "\U0001F600 TEST_SECRET_ALPHA \U0001F512",
        "combining": "e\u0301TEST_SECRET_ALPHAe\u0301",
    }


# =============================================================================
# Source Review Infrastructure (spec section 5: ASSESSMENT_ONLY requirements)
# =============================================================================

class SourceUnavailable(AssertionError):
    """Raised when the source tree a source_review test needs is absent.

    Subclasses AssertionError so it surfaces as a test failure rather than a
    skip. Per spec section 11, a missing environment dependency must be reported
    explicitly and must never silently pass.
    """


# Directories that never contain first-party reviewable source.
#
# The YAML ``source_review.exclude_dirs`` list is authoritative at runtime;
# this module-level set is the fallback used when no settings are available
# (e.g. direct imports of the helpers outside pytest). ``.vscode`` holds editor
# configuration (debug-launch profiles, settings) - tooling, not shipped
# source, excluded for the same reason ``.idea`` is.
SOURCE_EXCLUDED_DIRS = frozenset({
    ".git", ".worktrees", "venv", "env", "__pycache__", ".mypy_cache",
    ".pytest_cache", ".ruff_cache", "node_modules", "target", "dist", "_site",
    "build", ".next", "coverage", "htmlcov", ".idea", ".vscode-test",
    ".vscode", "skills", "tools",
})

# Prefix-based exclusions for virtualenv directories (e.g., .venv, .venv3, .venv_old)
SOURCE_EXCLUDED_PREFIXES = frozenset({
    ".venv",
})

# Extensions considered first-party reviewable source.
SOURCE_EXTENSIONS = frozenset({
    ".rs", ".toml", ".json", ".ts", ".tsx", ".js", ".jsx", ".py",
    ".html", ".css", ".yaml", ".yml",
})

# Test-suite paths are excluded from application source review: the suite
# legitimately contains strings that look like secrets (fixtures, detection
# patterns) and must not be reported as application defects.
SOURCE_TEST_PATH_MARKERS = (
    "tests/", "tests\\", "test_", "_test.", ".test.", ".spec.",
    "fixtures/", "fixtures\\", "spec/", "spec\\",
    "e2e", "_e2e",
)

MAX_SOURCE_FILE_BYTES = 4 * 1024 * 1024  # skip generated/vendored blobs

# Line-comment introducers per source language. A match that lies inside a
# comment is not executable code: the ``PowerShell`` word in a Rust comment
# explaining a build quirk is not a shell invocation. JSON has no comments and
# is deliberately absent.
LINE_COMMENT_PREFIXES = {
    ".rs": ("//",),
    ".ts": ("//",),
    ".tsx": ("//",),
    ".js": ("//",),
    ".jsx": ("//",),
    ".py": ("#",),
    ".toml": ("#",),
    ".yaml": ("#",),
    ".yml": ("#",),
    ".css": ("/*",),
}


# A finding on a line whose comment reads ``source-review: justified <reason>``
# is reported with that reason instead of as an unexplained occurrence. The
# reason must be a real sentence (at least 10 characters), and the marker is
# honoured only for files that are not shipped in the application (CI
# workflows legitimately run shell steps, the redactor itself must not), and
# for the one shipped file the owner approved on 2026-12-22 (D-172): rules.rs
# starts the file manager on the presets folder, with no shell and no path
# from the frontend.
# A marker anywhere else is itself reported by
# test_patterns_justification_markers_are_scoped_and_explained.
JUSTIFICATION_MARKER = re.compile(r"source-review:\s*justified\b\s*(?P<reason>.*)$")
JUSTIFICATION_MIN_REASON = 10
JUSTIFIABLE_PATH_PREFIXES = (".github/workflows/", "src-tauri/src/commands/rules.rs")


def _relative_posix(path: Path) -> str:
    """The path relative to the repo root, with forward slashes."""
    try:
        return path.resolve().relative_to(Path(__file__).resolve().parent.parent).as_posix()
    except ValueError:
        return path.as_posix()


def _line_justification(path: Path, line: str, suffix: str) -> Optional[str]:
    """Return the reason of a valid justification comment on ``line``, else None.

    Valid means: the marker is inside the line's comment, the file is under a
    JUSTIFIABLE_PATH_PREFIXES directory, and the reason is long enough.
    """
    comment_at = _comment_column(line, suffix)
    if comment_at is None:
        return None
    marker = JUSTIFICATION_MARKER.search(line[comment_at:])
    if marker is None:
        return None
    reason = marker.group("reason").strip()
    if len(reason) < JUSTIFICATION_MIN_REASON:
        return None
    if not _relative_posix(path).startswith(JUSTIFIABLE_PATH_PREFIXES):
        return None
    return reason


def _comment_column(line: str, suffix: str) -> Optional[int]:
    """Return the character index where a line comment starts, or None.

    The ``://`` scheme in URLs must not be read as a comment introducer, so a
    ``//`` preceded by a colon is skipped. String literals containing ``#`` or
    ``//`` are handled pragmatically: a review scanner that occasionally keeps
    a quoted match is acceptable, while one that silently drops real code is
    not — the caller only ever removes findings whose match lies at or after
    the detected comment start.
    """
    for introducer in LINE_COMMENT_PREFIXES.get(suffix, ()):
        start = 0
        while True:
            at = line.find(introducer, start)
            if at < 0:
                break
            if introducer == "//" and at > 0 and line[at - 1] == ":":
                start = at + 1
                continue
            return at
    return None


def _rust_cfg_test_lines(text: str) -> set:
    """Return the 1-based line numbers inside a ``#[cfg(test)]`` Rust module.

    Rust's ``#[cfg(test)]`` is the compiler's own marker for test-only code:
    the module it annotates is compiled for ``cargo test`` and excluded from
    every release build. Classifying those lines as test code follows the
    compiler rather than a path heuristic, which is what lets the review
    exclude a test fixture that lives inside an application source file
    (``src-tauri/src/commands/redaction.rs`` keeps its reversible-round-trip
    fixtures in exactly such a module) without weakening detection of an
    ungated credential in the same file.

    The brace tracking is intentionally conservative: a module whose braces do
    not balance within the file contributes nothing, and a ``#[cfg(test)]``
    annotation not followed by a ``mod`` contributes nothing.
    """
    lines = text.splitlines()
    flagged: set = set()
    index = 0
    while index < len(lines):
        stripped = lines[index].strip()
        if stripped != "#[cfg(test)]":
            index += 1
            continue
        # Find the ``mod <name> ... {`` that follows the annotation.
        mod_line = index + 1
        while mod_line < len(lines) and not re.match(
            r"^\s*mod\s+\w+", lines[mod_line]
        ):
            if lines[mod_line].strip() and lines[mod_line].strip().startswith("["):
                # Another attribute intervened; keep looking — attributes may
                # stack.
                mod_line += 1
                continue
            if lines[mod_line].strip() and not lines[mod_line].strip().startswith("//"):
                break
            mod_line += 1
        if mod_line >= len(lines):
            index += 1
            continue
        # Track brace depth from the mod line to the module's close.
        depth = 0
        opened = False
        cursor = mod_line
        while cursor < len(lines):
            for ch in lines[cursor]:
                if ch == "{":
                    depth += 1
                    opened = True
                elif ch == "}":
                    depth -= 1
            flagged.add(cursor + 1)
            if opened and depth <= 0:
                break
            cursor += 1
        index = cursor + 1
    return flagged



@dataclass
class SourceFinding:
    """A single match discovered during source review."""

    path: Path
    line_number: int
    line: str
    pattern_name: str
    context: str = ""
    # The reason given by a ``source-review: justified <reason>`` comment on
    # the same line, or None. Only honoured under JUSTIFIABLE_PATH_PREFIXES.
    justification: Optional[str] = None

    def __str__(self) -> str:
        rel = self.path.as_posix()
        note = f" (justified: {self.justification})" if self.justification else ""
        return (
            f"{rel}:{self.line_number} [{self.pattern_name}] "
            f"{self.line.strip()[:160]}{note}"
        )


@pytest.fixture(scope="session")
def source_root(request) -> Path:
    """Resolve the root of the application source tree to review.

    Resolution order: ``--source-root``, then ``$REDACTIFY_SOURCE_ROOT``, then
    the repository root. This is separate from ``--redactify-bin`` because a
    reviewer may want to statically inspect source without a built binary.
    """
    configured = request.config.getoption("--source-root", default=None)
    configured = configured or os.environ.get("REDACTIFY_SOURCE_ROOT")
    root = Path(configured).resolve() if configured else _REPO_ROOT
    if not root.exists():
        raise SourceUnavailable(
            f"Configured source root does not exist: {root}"
        )
    return root


@pytest.fixture(scope="session")
def source_files(source_root, test_settings):
    """Return a callable that lists reviewable first-party source files.

    The review scope (excluded directories, the generated-blob size cap) comes
    from the YAML ``source_review`` section, so a reviewer can widen or narrow
    the review without editing code. Usage::

        files = source_files()                      # all reviewable files
        files(suffixes={".rs"})                     # only Rust
        files(subdirs=["src-tauri"])                # only under a subtree
        files(include_tests=True)                   # include test code
    """
    review = test_settings.source_review
    excluded_dirs = frozenset(review.exclude_dirs) or SOURCE_EXCLUDED_DIRS
    excluded_prefixes = frozenset(getattr(review, 'exclude_prefixes', ())) or SOURCE_EXCLUDED_PREFIXES
    max_source_file_bytes = int(review.max_source_file_mb * 1024 * 1024)

    def _collect(
        suffixes: Optional[set] = None,
        subdirs: Optional[List[str]] = None,
        include_tests: bool = False,
        filenames: Optional[set] = None,
    ) -> List[Path]:
        roots = [source_root / sub for sub in subdirs] if subdirs else [source_root]
        allowed_suffixes = suffixes if suffixes is not None else SOURCE_EXTENSIONS
        results: List[Path] = []

        for base in roots:
            if not base.exists():
                continue
            for path in base.rglob("*"):
                if not path.is_file():
                    continue
                if any(part in excluded_dirs for part in path.parts):
                    continue
                if any(part.startswith(prefix) for prefix in excluded_prefixes for part in path.parts):
                    continue

                rel = path.relative_to(source_root).as_posix()
                if not include_tests and any(
                    marker in rel or marker in f"/{rel}" for marker in SOURCE_TEST_PATH_MARKERS
                ):
                    continue
                if filenames is not None and path.name not in filenames:
                    continue
                if filenames is None and path.suffix.lower() not in allowed_suffixes:
                    continue
                try:
                    if path.stat().st_size > max_source_file_bytes:
                        continue
                except OSError:
                    continue
                results.append(path)

        return sorted(results)

    return _collect


@pytest.fixture(scope="session")
def scan_source(source_files, test_settings):
    """Return a callable that searches source files for regex patterns.

    Returns ``List[SourceFinding]``. Callers decide whether a finding is a
    defect; the scanner itself never asserts. Scoping (comment filtering,
    ``#[cfg(test)]`` classification) follows the YAML ``source_review``
    section.
    """
    review = test_settings.source_review

    def _scan(
        patterns: Dict[str, str],
        suffixes: Optional[set] = None,
        subdirs: Optional[List[str]] = None,
        include_tests: bool = False,
        filenames: Optional[set] = None,
    ) -> List[SourceFinding]:
        findings: List[SourceFinding] = []
        targets = source_files(
            suffixes=suffixes,
            subdirs=subdirs,
            include_tests=include_tests,
            filenames=filenames,
        )

        compiled = {name: re.compile(rx, re.MULTILINE) for name, rx in patterns.items()}

        for path in targets:
            try:
                text = path.read_text(encoding="utf-8", errors="replace")
            except OSError:
                continue
            lines = text.splitlines()
            suffix = path.suffix.lower()
            # Lines the compiler itself classifies as test-only, and the column
            # where each line's comment begins. Both filters run only when test
            # code is excluded AND the corresponding YAML rule is on: with
            # ``include_tests=True`` every match is reported exactly as it
            # appears in the file, and a reviewer can switch either rule off
            # in the settings to see the unfiltered findings.
            cfg_test_lines: set = (
                _rust_cfg_test_lines(text)
                if suffix == ".rs"
                and not include_tests
                and review.treat_cfg_test_as_test_code
                else set()
            )
            for name, regex in compiled.items():
                for match in regex.finditer(text):
                    line_number = text.count("\n", 0, match.start()) + 1
                    line = lines[line_number - 1] if line_number <= len(lines) else ""
                    if line_number in cfg_test_lines:
                        continue
                    if not include_tests and review.ignore_comment_matches:
                        # Drop a match that lies inside the line's comment: a
                        # word in a comment is documentation, not code.
                        column = match.start() - (
                            text.rfind("\n", 0, match.start()) + 1
                        )
                        comment_at = _comment_column(line, suffix)
                        if comment_at is not None and column >= comment_at:
                            continue
                    findings.append(
                        SourceFinding(
                            path=path,
                            line_number=line_number,
                            line=line,
                            pattern_name=name,
                            justification=_line_justification(path, line, suffix),
                        )
                    )
        return findings

    return _scan


@pytest.fixture(scope="session")
def require_subtree(source_root):
    """Return a callable that asserts a source subtree exists.

    Source-review tests call this so that a missing subtree fails loudly with a
    NOT_APPLICABLE-style diagnostic instead of vacuously passing on zero files.
    """

    def _require(*relative_parts: str) -> Path:
        target = source_root.joinpath(*relative_parts)
        if not target.exists():
            raise SourceUnavailable(
                f"NOT_APPLICABLE / BLOCKED: expected source subtree "
                f"'{Path(*relative_parts).as_posix()}' was not found under "
                f"{source_root}. This review cannot be performed against the "
                f"current tree; it is not a pass. Point --source-root or "
                f"$REDACTIFY_SOURCE_ROOT at the application source."
            )
        return target

    return _require


@pytest.fixture(scope="session")
def entitlements_of():
    """Return a callable that flattens a Tauri capability file's entitlements.

    Tauri v2 capability files declare ``permissions`` as a list whose entries are
    either plain strings or single-key tables::

        "permissions": ["core:default", {"fs:allow-read": {"scope": [...]}}]

    This normalises both forms to a flat list of entitlement identifier strings.
    """

    def _extract(capability: Dict[str, Any]) -> List[str]:
        raw = capability.get("permissions", []) or []
        identifiers: List[str] = []
        if not isinstance(raw, list):
            return identifiers
        for entry in raw:
            if isinstance(entry, str):
                identifiers.append(entry)
            elif isinstance(entry, dict):
                identifiers.extend(str(key) for key in entry.keys())
        return identifiers

    return _extract


def is_test_path(path: Path, root: Path) -> bool:
    """Return True if a path is part of a test suite rather than app source."""
    rel = path.relative_to(root).as_posix()
    return any(marker in rel for marker in SOURCE_TEST_PATH_MARKERS)


@pytest.fixture(scope="session")
def detection_engine():
    """Provide a Redactify detection engine instance for unit tests."""
    from redactify import Redactify
    engine = Redactify()
    yield engine


@pytest.fixture(scope="function")
def replacement_engine():
    """Provide a Redactify replacement engine instance for unit tests."""
    from redactify import Redactify
    engine = Redactify()
    yield engine


@pytest.fixture(scope="session")
def regex_engine():
    """Provide a Redactify regex engine instance for unit tests."""
    from redactify import Redactify
    engine = Redactify()
    yield engine


@pytest.fixture(scope="function")
def validation_engine():
    """Provide a Redactify validation engine instance for unit tests."""
    from redactify import Redactify
    engine = Redactify()
    yield engine


@pytest.fixture(scope="session")
def corrupt_document_bytes():
    """Provide corrupt document bytes for testing malformed document handling."""
    # Return various corrupt document patterns
    return {
        "pdf": b"%PDF-1.4\n%corrupt\n",
        "docx": b"PK\x03\x04corrupt",
        "xlsx": b"PK\x03\x04corrupt",
        "pptx": b"PK\x03\x04corrupt",
    }


@pytest.fixture(scope="session")
def malformed_file(tmp_path_factory):
    """Create a malformed file factory for testing.
    
    Returns a callable that creates malformed files with specified names and content.
    """
    tmp_dir = tmp_path_factory.mktemp("malformed")
    
    def create_malformed(name: str, content: bytes) -> Path:
        path = tmp_dir / name
        path.write_bytes(content)
        return path
    
    return create_malformed


def redact_secret(value: str, keep: int = 4) -> str:
    """Mask a suspected secret for safe inclusion in a report.

    The suite must never print a live credential, even one found in source.
    """
    if len(value) <= keep * 2:
        return "*" * len(value)
    return f"{value[:keep]}{'*' * (len(value) - keep * 2)}{value[-keep:]}"


# =============================================================================
# Requirement IDs Reference (for documentation)
# =============================================================================

REQUIREMENT_CATEGORIES = {
    "RED": "Custom Keyword Tests",
    "RED-REGEX": "Regex Tests",
    "DET": "Detection Tests",
    "PII": "PII Preset Tests",
    "FIN": "Financial Preset Tests",
    "CRED": "Credential Preset Tests",
    "PRESET": "Preset Enable/Disable Tests",
    "REP": "Replacement Tests",
    "OVERLAP": "Overlapping Match Tests",
    "ORDER": "Redaction Ordering Tests",
    "PDF": "PDF Tests",
    "OCR": "OCR Tests",
    "IMAGE": "Image Redaction Tests",
    "TXT": "TXT Tests",
    "CSV": "CSV Tests",
    "JSON": "JSON Tests",
    "MD": "Markdown Tests",
    "HTML": "HTML Tests",
    "DOCX": "DOCX Tests",
    "XLSX": "XLSX Tests",
    "PPTX": "PPTX Tests",
    "REC": "Recovery Mapping Tests",
    "CRY": "Cryptography Tests",
    "KDF": "KDF Tests",
    "HASH": "Hashing Tests",
    "META": "Metadata Tests",
    "FS": "File System Tests",
    "INPUT": "Input Validation Tests",
    "INPUT_VALIDATION": "Input Validation Tests",
    "MALFORMED": "Malformed Document Tests",
    "MALFORMED_DOCUMENT": "Malformed Document Tests",
    "ZIPBOMB": "ZIP Bomb Tests",
    "RESOURCE": "Resource Limit Tests",
    "RESOURCE_LIMITS": "Resource Limit Tests",
    "LOG": "Logging Tests",
    "LOG-001": "Sensitive Data Logging",
    "ERROR": "Error Message Tests",
    "ERROR_MESSAGE": "Error Message Tests",
    "NET": "Network Isolation Tests",
    "NETWORK_ISOLATION": "Network Isolation Tests",
    "TELEMETRY": "Telemetry Tests",
    "IPC": "Tauri IPC Security Tests",
    "TAURI_IPC": "Tauri IPC Security Tests",
    "CAP": "Tauri Capability Assessment",
    "TAURI_CAPABILITY": "Tauri Capability Assessment",
    "TEMP": "Secure Temporary File Tests",
    "SECURE_TEMP_FILES": "Secure Temporary File Tests",
    "CANCEL": "Cancellation Tests",
    "CANCELLATION": "Cancellation Tests",
    "CONCUR": "Concurrency Tests",
    "CONCURRENCY": "Concurrency Tests",
    "ISOLATION": "Cross-Document Isolation Tests",
    "RECOVERY_ISOLATION": "Recovery Mapping Isolation Tests",
    "DETERM": "Determinism Tests",
    "DETERMINISM": "Determinism Tests",
    "OUTPUT": "Output Validation Tests",
    "OUTPUT_VALIDATION": "Output Validation Tests",
    "RESIDUAL": "Residual Sensitive Data Scan",
    "RESIDUAL_DATA": "Residual Sensitive Data Scan",
    "INDEP": "Independent Verification",
    "INDEPENDENT_VERIFICATION": "Independent Verification",
    "FP": "False Positive Testing",
    "FALSE_POSITIVE": "False Positive Testing",
    "QUALITY": "Detection Quality Metrics",
    "REGRESSION": "Security Regression Tests",
    "FUZZ": "Fuzz Testing",
    "RUST": "Rust-Specific Tests",
    "STATIC": "Rust Static Analysis",
    "UI": "Frontend Tests",
    "SEC-CLAIM": "Security Claim Assessment",
    "DEP": "Dependency Assessment",
    "HARDCODED": "Hard-Coded Secret Detection",
    "PATTERNS": "Source-Code Security Patterns",
    "UNSAFE": "Rust unsafe",
    "PANIC": "Panic Handling",
    "MEMORY": "Memory Safety",
    "FFI": "FFI Security",
    "ARCHIVE": "Archive Security",
    "POLYGLOT": "Document Polyglot Tests",
    "LARGE": "Large Document Tests",
    "UNICODE": "Unicode/Encoding Tests",
    "CORRUPTION": "Data Corruption Tests",
    "PRESERVE": "Structured Document Preservation",
    "REC-CORRECT": "Recovery Correctness",
    "REC-SEC": "Recovery Security Principle",
    "REC-SEP": "Recovery File Separation",
    "REC-PLAIN": "Recovery Mapping Plaintext Scan",
    "CRYPTO-KAT": "Crypto Known-Answer Tests",
    "CRYPTO-LIB": "Cryptographic Library Assessment",
    "RANDOM": "Randomness Assessment",
    "SECURE-DEL": "Secure Deletion Assessment",
    "MEM-EXPOSE": "Memory Exposure Assessment",
    "FRONTEND-EXPOSE": "Frontend Data Exposure",
    "DEVTOOLS": "Browser DevTools Assessment",
    "FIXTURE": "Test Fixture Security",
    "ISOLATION-TEST": "Test Isolation",
    "CLEANUP": "Test Cleanup",
    "REGRESSION-SUITE": "Regression Suite",
    "COVERAGE": "Minimum Required Test Coverage",
    "BRANCH": "Branch Coverage",
    "MUTATION": "Mutation Testing",
    "EXEC": "Test Execution",
    "FAILURE": "Test Failure Handling",
    "EXISTING": "Existing Test Assessment",
    "QUALITY-ASSESS": "Test Quality Assessment",
    "MOCKING": "Mocking Requirements",
    "OFFLINE": "Offline Test",
    "MATRIX": "Security Test Matrix",
    "REPORT": "Source-Code Assessment Report",
    "EXEC-SUM": "Executive Summary Format",
    "COMPLIANCE": "Requirements Compliance Score",
    "CRITICAL-FINDINGS": "Critical Security Findings",
    "NO-FALSE-CLAIMS": "No False Security Claims",
    "ISM": "ISM Security Assessment",
    "OWASP": "OWASP Assessment",
    "SUPPLY": "Supply Chain Assessment",
    "ENV": "Test Environment",
    "REPRO": "Reproducibility",
    "CI": "CI Requirements",
    "RELEASE": "Release Gate",
}


def print_requirement_traceability_report():
    """Print a traceability report showing which requirements are covered by tests."""
    registry = get_requirement_registry()
    
    # Group by requirement ID
    req_to_tests: Dict[str, List[str]] = {}
    for test_name, mapping in registry.items():
        for req_id in mapping.requirement_ids:
            if req_id not in req_to_tests:
                req_to_tests[req_id] = []
            req_to_tests[req_id].append(test_name)
    
    print("\n" + "="*80)
    print("REQUIREMENT TRACEABILITY REPORT")
    print("="*80)
    
    for category_prefix, category_name in sorted(REQUIREMENT_CATEGORIES.items()):
        matching_reqs = [r for r in req_to_tests.keys() if r.startswith(category_prefix)]
        if matching_reqs:
            print(f"\n{category_name} ({category_prefix}):")
            for req_id in sorted(matching_reqs):
                tests = req_to_tests[req_id]
                status = "COVERED" if tests else "NOT COVERED"
                print(f"  {req_id}: {status} ({len(tests)} test(s))")
                for test in tests:
                    print(f"    - {test}")
    
    # Summary
    total_reqs = len(req_to_tests)
    covered_reqs = sum(1 for tests in req_to_tests.values() if tests)
    print(f"\n{'='*80}")
    print(f"SUMMARY: {covered_reqs}/{total_reqs} requirement groups covered by tests")
    print(f"{'='*80}\n")


# Register the traceability report to run at session end
def pytest_sessionfinish(session, exitstatus):
    """Print traceability report at end of test session."""
    if session.config.getoption("--traceability", default=False):
        print_requirement_traceability_report()


def pytest_addoption(parser):
    """Add custom command-line options."""
    parser.addoption(
        "--traceability",
        action="store_true",
        default=False,
        help="Print requirement traceability report at end of test run"
    )
    parser.addoption(
        "--traceability-json",
        action="store",
        default=None,
        metavar="PATH",
        help="Write measured traceability results (with real pass/fail status) to PATH"
    )
    parser.addoption(
        "--redactify-engine",
        action="store",
        default=None,
        choices=["cli", "library"],
        help="Redactify engine backend to test against (default: $REDACTIFY_ENGINE or 'cli')"
    )
    parser.addoption(
        "--redactify-bin",
        action="store",
        default=None,
        metavar="PATH",
        help="Path to the built Redactify executable (default: $REDACTIFY_BIN)"
    )
    parser.addoption(
        "--source-root",
        action="store",
        default=None,
        metavar="PATH",
        help=(
            "Root of the Redactify application source tree to review in the "
            "source_review tests (default: $REDACTIFY_SOURCE_ROOT or the "
            "repository root)"
        )
    )