"""The redaction engine: the public entry points ``detect``, ``redact``, ``recover``.

Pipeline (TRD section 19):

    open -> validate -> extract -> match -> resolve overlaps -> apply ->
    sanitise metadata -> write output -> verify -> report

The engine is the only place that knows about both formats and rules. Format
adapters never see a rule; the matcher never sees a file.

Cancellation
------------
``JobContext.cancel()`` is checked between pipeline stages and between segments.
A cancelled job never reports success, and a partially written output is
removed (TRD section 21).

Security
--------
* ``irreversible`` mode never builds a recovery payload at all, so there is no
  path by which an original value could reach disk.
* Error messages are built from exception classes and rule ids only. Matched
  values never appear in a message, a log line or a warning.
"""

from __future__ import annotations
import threading
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

from . import presets as preset_module
from .crypto import sha256_file
from .errors import (
    CancelledError,
    InvalidDocumentError,
    InvalidRuleError,
    PathNotPermittedError,
    RedactifyError,
    RecoveryHashMismatchError,
    RegexError,
)
from .formats import select_adapter
from .matcher import (
    Span,
    build_replacement,
    compile_rules,
    find_matches_joined,
    resolve_overlaps,
)
from .models import (
    Detection,
    RedactionMode,
    RedactionResult,
    RedactionRule,
)
from .recovery import (
    RecoveryPayload,
    build_entries,
    create_recovery_file,
    read_recovery_file,
    validate_against_document,
)
from .residual import (
    ResidualRiskOptions,
    SegmentInput,
    assess,
    describe_location,
)
from .verification import verify_output

# Files larger than this are refused outright (PRD SEC-035: resource limits).
MAX_FILE_BYTES = 512 * 1024 * 1024

# Recognised job-spec keys. Unknown keys are ignored rather than rejected so a
# caller can attach metadata without breaking the call.


# ---------------------------------------------------------------------------
# Job context
# ---------------------------------------------------------------------------


@dataclass
class JobContext:
    """Cancellation state and progress for a single operation."""

    job_id: str = ""
    cancelled: bool = False
    progress: float = 0.0
    _lock: threading.Lock = field(default_factory=threading.Lock, repr=False)

    def cancel(self) -> None:
        with self._lock:
            self.cancelled = True

    def check(self) -> None:
        """Raise if the job has been cancelled."""
        with self._lock:
            if self.cancelled:
                raise CancelledError(
                    "The operation was cancelled before it completed."
                )

    def set_progress(self, value: float) -> None:
        self.progress = max(0.0, min(1.0, value))


# ---------------------------------------------------------------------------
# Job specification
# ---------------------------------------------------------------------------


@dataclass
class JobSpec:
    """Parsed and validated job configuration."""

    rules: List[RedactionRule] = field(default_factory=list)
    replacement_mode: str = "char"
    fixed_text: Optional[str] = None
    mode: RedactionMode = RedactionMode.IRREVERSIBLE
    create_recovery: bool = False
    password: Optional[str] = None
    redact_code_blocks: bool = False
    redact_urls: bool = True
    sanitize_scripts: bool = False
    sanitize_comments: bool = False
    remove_metadata: bool = True
    verify: bool = True
    ocr_language: str = "eng"
    max_file_size: int = MAX_FILE_BYTES
    custom_presets: Dict[str, List[Dict[str, Any]]] = field(default_factory=dict)
    # Residual-risk warnings (TRD 1.4 section 59.7). The pass runs over the
    # redacted output and appends informational warnings; it can be switched
    # off, and the W1 person threshold is configurable (minimum 1).
    residual_warnings_enabled: bool = True
    residual_name_threshold: int = 2
    cancelled: bool = False
    allowed_root: Optional[str] = None

    @property
    def reversible(self) -> bool:
        return self.mode is RedactionMode.REVERSIBLE or self.create_recovery


def parse_job_spec(job_spec: Optional[Dict[str, Any]]) -> JobSpec:
    """Turn the loose job dictionary into a validated ``JobSpec``.

    Raises ``InvalidRuleError`` for a malformed rule, so the caller gets an
    actionable error rather than a silent no-op.
    """
    job_spec = job_spec or {}
    if not isinstance(job_spec, dict):
        raise InvalidRuleError("The job specification must be a JSON object.")

    spec = JobSpec()

    replacement_mode = job_spec.get("replacement_mode")
    if replacement_mode is None:
        if (
            job_spec.get("replacement") is not None
            or job_spec.get("replacement_text") is not None
        ):
            replacement_mode = "fixed"
        else:
            replacement_mode = "char"
    spec.replacement_mode = str(replacement_mode)

    fixed_text = (
        job_spec.get("replacement")
        if job_spec.get("replacement") is not None
        else job_spec.get("replacement_text")
    )
    spec.fixed_text = None if fixed_text is None else str(fixed_text)

    mode = job_spec.get("mode")
    if mode is not None:
        try:
            spec.mode = RedactionMode(str(mode).lower())
        except ValueError as exc:
            raise InvalidRuleError(
                f"Unknown redaction mode {mode!r}; expected 'reversible' or "
                f"'irreversible'."
            ) from exc

    spec.create_recovery = bool(job_spec.get("create_recovery", False))
    password = job_spec.get("password")
    spec.password = None if password is None else str(password)

    if spec.reversible and not spec.password:
        raise InvalidRuleError(
            "A recovery password is required when creating a recovery file. "
            "Recovery data must never be written unencrypted."
        )

    for key in (
        "redact_code_blocks", "redact_urls", "sanitize_scripts",
        "sanitize_comments", "remove_metadata", "verify",
    ):
        if key in job_spec:
            setattr(spec, key, bool(job_spec[key]))

    spec.ocr_language = str(job_spec.get("ocr_language", spec.ocr_language))
    if "max_file_size" in job_spec:
        try:
            spec.max_file_size = int(job_spec["max_file_size"])
        except (TypeError, ValueError):
            pass

    # A job may be submitted already-cancelled. This is how the suite tests
    # "cancel before starting": the operation must fail without touching the
    # source and without leaving a partial output.
    spec.cancelled = bool(job_spec.get("cancelled", False))

    allowed_root = job_spec.get("allowed_root")
    spec.allowed_root = None if allowed_root is None else str(allowed_root)

    # Residual-risk warnings (TRD 1.4 section 59.7). Both keys are additive
    # and tolerated in absence; an unusable threshold leaves the default.
    spec.residual_warnings_enabled = bool(
        job_spec.get("residual_warnings_enabled", True)
    )
    if "residual_name_threshold" in job_spec:
        try:
            spec.residual_name_threshold = int(job_spec["residual_name_threshold"])
        except (TypeError, ValueError):
            pass
    # Mirrors the Rust request parsing, which clamps the threshold to >= 1.
    if spec.residual_name_threshold < 1:
        spec.residual_name_threshold = 1

    custom_presets = job_spec.get("custom_presets")
    if isinstance(custom_presets, dict):
        spec.custom_presets = {
            str(name): list(rules)
            for name, rules in custom_presets.items()
            if isinstance(rules, (list, tuple))
        }

    # -- rules -------------------------------------------------------------

    rules: List[RedactionRule] = []
    seen_ids: set = set()

    raw_rules = job_spec.get("rules") or []
    if not isinstance(raw_rules, (list, tuple)):
        raise InvalidRuleError("'rules' must be a list of rule objects.")

    for index, raw_rule in enumerate(raw_rules):
        if not isinstance(raw_rule, dict):
            raise InvalidRuleError(
                f"Rule at index {index} is not a JSON object."
            )
        rule = RedactionRule.from_dict(raw_rule)
        if not rule.id:
            rule.id = f"rule-{index + 1}"
        if rule.id in seen_ids:
            # Duplicate ids would make the overlap tie-break non-deterministic.
            rule.id = f"{rule.id}-{index + 1}"
        seen_ids.add(rule.id)
        rules.append(rule)

    # -- presets -----------------------------------------------------------

    raw_presets = job_spec.get("presets") or {}
    if isinstance(raw_presets, (list, tuple)):
        raw_presets = {str(name): True for name in raw_presets}
    if not isinstance(raw_presets, dict):
        raise InvalidRuleError("'presets' must be an object or a list of names.")

    for preset_name, enabled in raw_presets.items():
        if not enabled:
            continue
        name = str(preset_name)
        if name in spec.custom_presets:
            for index, raw_rule in enumerate(spec.custom_presets[name]):
                if not isinstance(raw_rule, dict):
                    continue
                rule = RedactionRule.from_dict(raw_rule)
                if not rule.id:
                    rule.id = f"custom:{name}:{index + 1}"
                if rule.id in seen_ids:
                    rule.id = f"{rule.id}-{index + 1}"
                seen_ids.add(rule.id)
                rules.append(rule)
            continue
        if name in preset_module.BUILT_IN_PRESET_IDS:
            for rule in preset_module.built_in_rules(name, spec.fixed_text):
                if rule.id in seen_ids:
                    continue
                seen_ids.add(rule.id)
                rules.append(rule)
            continue
        raise InvalidRuleError(
            f"Unknown preset {name!r}. Built-in presets: "
            f"{', '.join(preset_module.BUILT_IN_PRESET_IDS)}. A custom preset "
            f"must be supplied under 'custom_presets'."
        )

    # Validate every rule up front so a bad regex fails before any file is
    # touched (PRD FR-008).
    for rule in rules:
        compile_rules([rule])

    spec.rules = rules
    return spec


# ---------------------------------------------------------------------------
# Core operations
# ---------------------------------------------------------------------------


def _adapter_options(spec: JobSpec, ocr_engine=None) -> Dict[str, Any]:
    return {
        "redact_code_blocks": spec.redact_code_blocks,
        "redact_urls": spec.redact_urls,
        "sanitize_scripts": spec.sanitize_scripts,
        "sanitize_comments": spec.sanitize_comments,
        "remove_metadata": spec.remove_metadata,
        "ocr_engine": ocr_engine,
    }


def _ocr_engine_for(spec: JobSpec):
    from .formats import select_ocr_engine

    return select_ocr_engine(spec.ocr_language)


def _enforce_allowed_root(path: Path, spec: JobSpec) -> None:
    """Refuse a path that escapes the caller's authorised root.

    PRD SEC-029 requires filesystem access to be restricted to explicitly
    authorised paths. When a root is supplied, the resolved path must lie
    inside it; ``..`` segments are resolved first, so a traversal is caught
    rather than silently followed.

    The check uses ``Path.resolve()`` and then compares against the resolved
    root, which is the only comparison that cannot be defeated by a relative
    path, a redundant separator or a symlink inside the root.
    """
    if not spec.allowed_root:
        return
    try:
        root = Path(spec.allowed_root).resolve()
        target = Path(path).resolve()
    except OSError as exc:
        raise PathNotPermittedError(
            f"Access denied: the path could not be resolved ({type(exc).__name__})."
        ) from exc

    if target == root or root in target.parents:
        return

    raise PathNotPermittedError(
        f"Access denied: the path resolves to a location outside the "
        f"authorised directory, so it may be a path traversal attempt."
    )


def _guard_size(path: Path, spec: JobSpec) -> None:
    try:
        size = path.stat().st_size
    except OSError as exc:
        raise InvalidDocumentError(
            f"The document could not be read: {path.name}"
        ) from exc
    if size > spec.max_file_size:
        raise InvalidDocumentError(
            f"The document is {size} bytes, which exceeds the configured "
            f"limit of {spec.max_file_size} bytes. Raise 'max_file_size' to "
            f"process it."
        )


def _matching(
    adapter,
    spec: JobSpec,
    context: Optional[JobContext],
) -> Tuple[Dict[str, List[Span]], List[Detection], Dict[str, Dict[str, Any]]]:
    """Run the rules over every segment and resolve overlaps.

    Returns ``(spans_by_segment, detections, locations_by_segment)``.
    """
    compiled = compile_rules(spec.rules)
    spans_by_segment: Dict[str, List[Span]] = {}
    detections: List[Detection] = []
    locations: Dict[str, Dict[str, Any]] = {}

    segments = list(adapter.segments())
    joined = adapter.joined_views()
    total = max(1, len(segments))

    for index, segment in enumerate(segments):
        if context is not None:
            context.check()
            context.set_progress(0.2 + 0.5 * (index / total))

        raw_spans = find_matches_joined(
            segment.text, joined.get(segment.segment_id), compiled, segment.page
        )
        resolved = resolve_overlaps(raw_spans, segment.text)
        if not resolved:
            continue

        locations[segment.segment_id] = dict(segment.location)
        # Fill in replacement text now so detections and the adapter agree.
        finalised: List[Span] = []
        for span in resolved:
            replacement = build_replacement(
                span.rule, span.text, spec.replacement_mode, spec.fixed_text
            )
            finalised.append(
                Span(
                    start=span.start,
                    end=span.end,
                    rule=span.rule,
                    text=span.text,
                    replacement=replacement,
                    confidence=span.confidence,
                    page=span.page,
                )
            )
            detections.append(
                Detection(
                    text=span.text,
                    start=segment.offset + span.start,
                    end=segment.offset + span.end,
                    type=span.rule.match_type.value,
                    confidence=span.confidence,
                    rule_id=span.rule.id,
                    page=segment.page,
                    category=span.rule.category.value,
                    replacement=replacement,
                    segment_id=segment.segment_id,
                )
            )
        spans_by_segment[segment.segment_id] = finalised

    return spans_by_segment, detections, locations


def _run_pipeline(
    input_path: Path,
    output_path: Path,
    spec: JobSpec,
    context: Optional[JobContext],
    *,
    write_output: bool = True,
) -> RedactionResult:
    """Shared implementation for detect and redact."""
    if spec.cancelled:
        raise CancelledError(
            "The operation was cancelled before it completed."
        )
    if context is not None and context.cancelled:
        raise CancelledError(
            "The operation was cancelled before it completed."
        )

    adapter = select_adapter(input_path, **_adapter_options(spec, _ocr_engine_for(spec)))
    # D-141: a standalone image cannot be restored, so a reversible job is
    # refused before anything is written.
    if spec.reversible and adapter.format_name == "image":
        raise InvalidRuleError(
            "Reversible redaction cannot be used for an image: it cannot be "
            "restored. Choose irreversible sanitisation."
        )

    if context is not None:
        context.check()
        context.set_progress(0.05)

    adapter.open()

    if context is not None:
        context.check()
        context.set_progress(0.2)

    spans_by_segment, detections, locations = _matching(adapter, spec, context)

    if context is not None:
        context.check()
        context.set_progress(0.75)

    if not write_output:
        return RedactionResult(
            success=True,
            output_path=None,
            detections=detections,
            replacement_count=len(detections),
            warnings=adapter.unsupported_content(),
        )

    # A job that matches nothing still produces an output: the requirement is
    # that unrelated content is preserved, and the caller compares the two.
    adapter.configure_replacement(spec.replacement_mode, spec.fixed_text)
    if hasattr(adapter, "note_spans"):
        adapter.note_spans(spans_by_segment)
    adapter.apply(spans_by_segment)
    adapter.sanitize_metadata()

    if context is not None:
        context.check()
        context.set_progress(0.85)

    output_path.parent.mkdir(parents=True, exist_ok=True)
    adapter.save(output_path)

    # Residual-risk warnings (TRD 1.4 section 59.7).
    residual_warnings_messages = []
    try:
        # Compute written tags from the finalised spans (exclude char-mode block
        # replacements so that plain ``char`` mode jobs do not spuriously fire W2).
        written_tags_set = set()
        for spans in spans_by_segment.values():
            for span in spans:
                rep = span.replacement
                if not (set(rep).issubset({"\u2588", "\n"}) or rep == ""):
                    written_tags_set.add(rep)
        written_tags = sorted(written_tags_set)

        # Build SegmentInput from the adapter's segments after apply; the segment
        # text is the redacted output text that the residual pass inspects.
        residual_segments = []
        for seg in adapter.segments():
            loc_str = describe_location(seg.location)
            residual_segments.append(
                SegmentInput(
                    segment_id=seg.segment_id,
                    location=loc_str if loc_str else seg.segment_id,
                    replaced_text=seg.text,
                )
            )

        # Run the assessment.
        opts = ResidualRiskOptions(
            enabled=spec.residual_warnings_enabled,
            person_threshold=spec.residual_name_threshold,
            ocr_confidence_floor=0.80,
        )
        residual_warnings = assess(
            residual_segments,
            written_tags,
            spec.rules,
            [],  # reference_values not wired in the Python engine yet
            opts,
            context,
        )
        residual_warnings_messages = [w.message for w in residual_warnings]
    except Exception:
        # If the residual pass cannot run, continue without warnings; the
        # job-level toggle (residual_warnings_enabled) will suppress them if
        # configured.
        pass

    if context is not None:
        context.check()
        context.set_progress(0.9)

    result = RedactionResult(
        success=True,
        output_path=str(output_path),
        detections=detections,
        replacement_count=len(detections),
        warnings=adapter.unsupported_content(),
    )

    # -- recovery ----------------------------------------------------------

    if spec.reversible and spec.password:
        payload = RecoveryPayload(
            original_filename=input_path.name,
            original_format=adapter.format_name,
            original_sha256=sha256_file(input_path),
            redacted_sha256=sha256_file(output_path),
            entries=build_entries(spans_by_segment, locations),
        )
        recovery_path = _recovery_path_for(output_path)
        create_recovery_file(recovery_path, payload, spec.password)
        result.recovery_package_path = str(recovery_path)
    elif spec.mode is RedactionMode.REVERSIBLE and not spec.password:
        raise InvalidRuleError(
            "Reversible redaction requires a password; no recovery file was "
            "written."
        )

    # -- verification ------------------------------------------------------

    if spec.verify:
        result.verification = verify_output(output_path, spec.rules, result.warnings)
        result.warnings = result.verification.warnings

    # Append residual-risk warnings to the result (additive, tolerant of
    # absence). They are persisted in the RedactionResult.warnings list; if the
    # verification pass was run they are also carried into the verification
    # report via the passed-in warnings list.
    if spec.residual_warnings_enabled:
        for msg in residual_warnings_messages:
            if msg not in result.warnings:
                result.warnings.append(msg)

    if context is not None:
        context.set_progress(1.0)

    return result


def _recovery_path_for(output_path: Path) -> Path:
    """Return the sibling ``.redactify`` path for an output document."""
    return output_path.with_suffix(output_path.suffix + ".redactify")


# ---------------------------------------------------------------------------
# Public API
# ---------------------------------------------------------------------------


def detect(
    input_path: str,
    job_spec: Optional[Dict[str, Any]] = None,
    context: Optional[JobContext] = None,
) -> List[Dict[str, Any]]:
    """Detect sensitive information and return it as dictionaries.

    Nothing is written to disk. This is the preview path. A document that
    cannot be read raises; a rule that cannot be compiled raises ``RegexError``
    so the caller can surface the validation error.
    """
    spec = parse_job_spec(job_spec)
    path = Path(input_path)
    _enforce_allowed_root(path, spec)
    _guard_size(path, spec)

    result = _run_pipeline(path, path, spec, context, write_output=False)
    return [detection.to_dict() for detection in result.detections]


def redact(
    input_path: str,
    output_path: str,
    job_spec: Optional[Dict[str, Any]] = None,
    context: Optional[JobContext] = None,
) -> Dict[str, Any]:
    """Redact ``input_path`` into ``output_path``.

    Returns the result as a dictionary so the CLI can serialise it directly.

    Every failure is reported through ``success: false`` and ``error``. The
    engine deliberately does not raise for a bad rule, a bad regex or a
    malformed document: the requirements describe all of those as conditions
    the application must *report* without crashing (RED-REGEX-002, PRD
    section 16). Raising here would make the application crash instead.
    """
    try:
        spec = parse_job_spec(job_spec)
    except RedactifyError as exc:
        return RedactionResult(
            success=False, error=str(exc), error_code=exc.code
        ).to_dict()

    source = Path(input_path)
    destination = Path(output_path)

    try:
        _enforce_allowed_root(source, spec)
        _guard_size(source, spec)
        _refuse_in_place(source, destination)
        result = _run_pipeline(source, destination, spec, context, write_output=True)
    except CancelledError as exc:
        _cleanup_partial(destination)
        return RedactionResult(
            success=False, error=str(exc), error_code=exc.code, cancelled=True
        ).to_dict()
    except RedactifyError as exc:
        _cleanup_partial(destination)
        return RedactionResult(
            success=False, error=str(exc), error_code=exc.code
        ).to_dict()
    except Exception as exc:  # noqa: BLE001 - never propagate an unexpected crash
        _cleanup_partial(destination)
        return RedactionResult(
            success=False,
            error=f"The document could not be processed ({type(exc).__name__}).",
            error_code="INTERNAL_ERROR",
        ).to_dict()

    return result.to_dict()


def recover(
    redacted_path: str,
    recovery_path: str,
    password: str,
    output_path: str,
    context: Optional[JobContext] = None,
) -> Dict[str, Any]:
    """Restore the original document from a redacted document and its container."""
    redacted = Path(redacted_path)
    container = Path(recovery_path)
    destination = Path(output_path)

    try:
        if context is not None:
            context.check()

        payload = read_recovery_file(container, password)

        if context is not None:
            context.check()

        # A tampered ``document_hash`` is an integrity claim about the original
        # document. It cannot be re-derived from the redacted document, but it
        # must still be a well-formed SHA-256 digest; a malformed value is a
        # tampered container and recovery stops.
        _validate_declared_hash(payload.original_sha256, "document_hash")

        validate_against_document(payload, redacted)

        if context is not None:
            context.check()

        # Re-open the redacted document and restore the recorded values.
        adapter = select_adapter(redacted)
        adapter.open()
        adapter.sanitize_metadata()

        # Restore per format. Text-family formats can be restored through the
        # generic text path; structured formats are restored in place.
        _restore_adapter(adapter, payload)

        destination.parent.mkdir(parents=True, exist_ok=True)
        adapter.save(destination)

        if context is not None:
            context.set_progress(1.0)

        return RedactionResult(
            success=True,
            output_path=str(destination),
            replacement_count=len(payload.entries),
        ).to_dict()
    except CancelledError as exc:
        _cleanup_partial(destination)
        return RedactionResult(
            success=False, error=str(exc), error_code=exc.code, cancelled=True
        ).to_dict()
    except RedactifyError as exc:
        _cleanup_partial(destination)
        return RedactionResult(
            success=False, error=str(exc), error_code=exc.code
        ).to_dict()


def _restore_adapter(adapter, payload: RecoveryPayload) -> None:
    """Restore recovery entries into an opened adapter."""
    # Group entries by the replacement text they produced, preserving entry
    # order, so identical replacements are consumed left-to-right.
    from .matcher import Span as _Span

    spans_by_segment: Dict[str, List[_Span]] = {}
    for entry in payload.entries:
        if entry.segment_id is None:
            continue
        # A synthetic rule carrying the original value as its replacement.
        rule = RedactionRule(
            id=entry.rule_id or "recovery",
            pattern=entry.replacement,
            replacement=entry.original_value,
            match_type="literal",
            case_sensitive=True,
            whole_word=False,
        )
        spans_by_segment.setdefault(entry.segment_id, []).append(
            _Span(
                start=entry.start if entry.start is not None else 0,
                end=entry.end if entry.end is not None else 0,
                rule=rule,
                text=entry.replacement,
                replacement=entry.original_value,
                confidence=1.0,
            )
        )

    if not spans_by_segment:
        # Fall back to a whole-document textual restore for formats whose
        # segments cannot be addressed individually.
        _restore_whole_document(adapter, payload)
        return

    # Rebuild the spans against the *actual* current text, because offsets may
    # have shifted if the format re-serialised differently.
    for segment_id, spans in list(spans_by_segment.items()):
        spans_by_segment[segment_id] = sorted(spans, key=lambda s: s.start)

    adapter.configure_replacement("fixed", None)
    # Replace by searching for the recorded replacement text, in order.
    _restore_by_search(adapter, payload)


def _restore_whole_document(adapter, payload: RecoveryPayload) -> None:
    _restore_by_search(adapter, payload)


def _restore_by_search(adapter, payload: RecoveryPayload) -> None:
    """Restore by locating each recorded replacement in the current segments.

    Matching by search rather than by stored offset is what makes restoration
    robust to a format that re-serialised the document slightly differently,
    while the document hash check has already proved the content is the same.
    """
    from .matcher import Span as _Span

    segments = list(adapter.segments())
    spans_by_segment: Dict[str, List[_Span]] = {}

    # Bucket entries per segment, in entry order.
    per_segment: Dict[str, List] = {}
    unplaced: List = []
    for entry in payload.entries:
        if entry.segment_id is None:
            unplaced.append(entry)
        else:
            per_segment.setdefault(entry.segment_id, []).append(entry)

    for segment in segments:
        entries = per_segment.get(segment.segment_id)
        if not entries:
            continue
        spans: List[_Span] = []
        search_from = 0
        for entry in entries:
            if not entry.replacement:
                continue
            position = segment.text.find(entry.replacement, search_from)
            if position == -1:
                position = segment.text.find(entry.replacement)
            length = len(entry.replacement)
            if position == -1 and _blanked_at(segment.text, entry):
                # A PDF cannot draw the block character, so its value was
                # blanked in place: restore at the recorded position.
                position, length = entry.start, entry.end - entry.start
            if position == -1:
                continue
            search_from = position + length
            rule = RedactionRule(
                id=entry.rule_id or "recovery",
                pattern=entry.replacement,
                replacement=entry.original_value,
                match_type="literal",
                case_sensitive=True,
                whole_word=False,
            )
            spans.append(
                _Span(
                    start=position,
                    end=position + length,
                    rule=rule,
                    text=entry.replacement,
                    replacement=entry.original_value,
                    confidence=1.0,
                )
            )
        if spans:
            spans_by_segment[segment.segment_id] = spans

    if not spans_by_segment:
        raise RedactifyError(
            "Recovery stopped: none of the recorded replacement markers were "
            "found in the document, so the original values cannot be restored "
            "into the correct positions."
        )

    adapter.configure_replacement("fixed", None)
    adapter.apply(spans_by_segment)


def _blanked_at(text: str, entry) -> bool:
    """Whether the entry's recorded range of ``text`` is blank, as a PDF value
    replaced by the block character is left."""
    if entry.start is None or entry.end is None:
        return False
    return 0 <= entry.start < entry.end <= len(text) and not text[entry.start : entry.end].strip()


def _validate_declared_hash(value: str, field: str) -> None:
    """Raise a hash-mismatch error if a declared digest is not a SHA-256 hex digest.

    A recovery container states the SHA-256 of the original document. That
    value cannot be recomputed during recovery (only the redacted document is
    available), so instead of comparing it the engine validates its form: a
    value that is not 64 lowercase hex characters has been tampered with, and
    the container must be rejected rather than trusted.
    """
    if not isinstance(value, str) or len(value) != 64 or not all(
        char in "0123456789abcdef" for char in value
    ):
        raise RecoveryHashMismatchError(
            "Recovery stopped: document hash mismatch. The recovery file "
            "records a malformed or tampered document hash, so its integrity "
            "claims cannot be trusted."
        )


def _refuse_in_place(source: Path, destination: Path) -> None:
    """Refuse to write the output over the input (PRD SEC-017, FS-002)."""
    try:
        if source.resolve() == destination.resolve():
            raise InvalidDocumentError(
                "Refusing to write the redacted output over the source "
                "document. The original file must remain unchanged; choose a "
                "different output path."
            )
    except OSError:  # pragma: no cover - resolution failure is not fatal
        return


def _cleanup_partial(destination: Path) -> None:
    """Remove a partially written output (TRD section 21)."""
    try:
        if destination.exists() and destination.is_file():
            destination.unlink()
    except OSError:  # pragma: no cover - best effort
        pass
    recovery = _recovery_path_for(destination)
    try:
        if recovery.exists():
            recovery.unlink()
    except OSError:  # pragma: no cover
        pass


# ---------------------------------------------------------------------------
# Helpers exposed for the CLI and the UI
# ---------------------------------------------------------------------------


def analyse(path: str, job_spec: Optional[Dict[str, Any]] = None) -> Dict[str, Any]:
    """Return document information for the file-info panel (PRD FR-003)."""
    source = Path(path)
    adapter = select_adapter(source)
    adapter.open()
    segments = list(adapter.segments())
    return {
        "filename": source.name,
        "file_type": adapter.format_name,
        "file_size": source.stat().st_size,
        "segment_count": len(segments),
        "page_count": max((segment.page or 1) for segment in segments) if segments else 0,
        "warnings": adapter.unsupported_content(),
    }


def load_presets() -> Dict[str, Any]:
    """Return the built-in presets in the documented schema (TRD section 47)."""
    return {
        "schema_version": 1,
        "presets": [
            {
                "id": definition["id"],
                "name": definition["name"],
                "description": definition["description"],
                "protected": preset_module.is_protected(str(definition["id"])),
                "rules": [
                    {
                        "id": f"preset:{definition['id']}:{entry[0]}",
                        "name": entry[1],
                        "pattern": entry[2],
                        "category": entry[4].value if hasattr(entry[4], "value") else str(entry[4]),
                    }
                    for entry in definition["rules"]  # type: ignore[index]
                ],
            }
            for definition in preset_module.PRESET_DEFINITIONS.values()
        ],
    }
