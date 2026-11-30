"""Domain models shared by the engine, the formats and the recovery layer.

Field names follow the JSON job schema the test harness builds
(``tests/conftest.py::RedactionEngine.job_spec``) and the TRD models
(sections 11, 12, 16). The ``to_dict``/``from_dict`` pairs exist so
the same shapes can cross the Tauri IPC boundary unchanged.
"""

from __future__ import annotations

import enum
from dataclasses import dataclass, field, asdict
from typing import Any, Dict, List, Optional


class MatchType(str, enum.Enum):
    """TRD section 13."""

    LITERAL = "literal"
    PHRASE = "phrase"
    REGEX = "regex"
    PRESET = "preset"

    @classmethod
    def coerce(cls, value: Any, is_regex: bool = False) -> "MatchType":
        if isinstance(value, cls):
            return value
        if value is None:
            return cls.REGEX if is_regex else cls.LITERAL
        text = str(value).strip().lower()
        if text in {"regex", "regexp"}:
            return cls.REGEX
        if text == "phrase":
            return cls.PHRASE
        if text == "preset":
            return cls.PRESET
        if text == "literal":
            # ``is_regex`` wins when a caller passes both, because a rule with
            # is_regex=True and match_type="literal" is a caller error that
            # should not silently become a literal search.
            return cls.REGEX if is_regex else cls.LITERAL
        return cls.REGEX if is_regex else cls.LITERAL


class RuleCategory(str, enum.Enum):
    """TRD section 14."""

    CUSTOM = "custom"
    PII = "pii"
    FINANCIAL = "financial"
    CONTACT = "contact"
    CREDENTIAL = "credential"
    ORGANISATION = "organisation"
    LEGAL = "legal"
    PROJECT = "project"  # DEF-1, D-118

    @classmethod
    def coerce(cls, value: Any) -> "RuleCategory":
        if isinstance(value, cls):
            return value
        if value is None:
            return cls.CUSTOM
        text = str(value).strip().lower()
        for member in cls:
            if member.value == text:
                return member
        aliases = {
            "org": cls.ORGANISATION,
            "organization": cls.ORGANISATION,
            "credentials": cls.CREDENTIAL,
            "finance": cls.FINANCIAL,
            "legal": cls.LEGAL,
        }
        return aliases.get(text, cls.CUSTOM)


class RedactionMode(str, enum.Enum):
    """TRD section 35."""

    REVERSIBLE = "reversible"
    IRREVERSIBLE = "irreversible"


@dataclass
class RedactionRule:
    """A single redaction rule (TRD section 12, PRD FR-005).

    ``pattern`` is the match value. For a regex rule it is the expression; for
    every other type it is literal text.

    ``word_boundary`` defaults to ``False``.

    RED-007 exercises the ``True`` case explicitly ("cat" must not match inside
    "category" when word boundary matching is requested). RED-001's adjacent
    case requires the ``False`` default: "SECRETSECRET" must yield two matches,
    which a word-bounded pattern cannot produce because the first match is
    followed by a word character. See ``tests/test_assumptions.md`` B-01.

    ``value_group`` lets a pattern match a label as well as a value (for
    example ``password=secret``) while redacting only the value, so the label
    survives and the document stays readable.
    """

    id: str
    pattern: str
    name: str = ""
    match_type: MatchType = MatchType.LITERAL
    case_sensitive: bool = False
    whole_word: Optional[bool] = None
    enabled: bool = True
    replacement: Optional[str] = None
    category: RuleCategory = RuleCategory.CUSTOM
    priority: int = 0
    confidence: Optional[float] = None
    value_group: Optional[int] = None
    # Additive metadata (D-J A: optional fields only, schema_version stays 1).
    # D-K C: high-risk is USER-MARKED at review time; no preset or detection
    # path ever sets it, so it defaults to None everywhere.
    high_risk: Optional[bool] = None

    def __post_init__(self) -> None:
        self.match_type = MatchType.coerce(self.match_type)
        self.category = RuleCategory.coerce(self.category)
        if not self.name:
            self.name = self.id
        # ``word_boundary`` is the spelling the test suite uses; ``whole_word``
        # is the spelling the TRD uses. Accept either and keep them in sync.
        if self.whole_word is not None:
            self.word_boundary = bool(self.whole_word)
        else:
            self.whole_word = self.word_boundary

    @property
    def word_boundary(self) -> bool:
        if self.whole_word is not None:
            return bool(self.whole_word)
        return False

    @word_boundary.setter
    def word_boundary(self, value: bool) -> None:
        self.whole_word = bool(value)

    @property
    def is_regex(self) -> bool:
        return self.match_type is MatchType.REGEX

    @property
    def effective_confidence(self) -> float:
        if self.confidence is None:
            return 1.0
        return float(self.confidence)

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "RedactionRule":
        """Build a rule from the loose dictionaries the test suite passes.

        Unknown keys are ignored rather than rejected: the job schema is
        documented but callers are expected to be able to send extra metadata.
        """
        known = {
            "id", "pattern", "name", "match_type", "case_sensitive",
            "whole_word", "word_boundary", "enabled", "replacement",
            "category", "priority", "confidence", "is_regex", "type",
            "value_group",
        }
        kwargs = {k: v for k, v in data.items() if k in known}

        rule_id = str(kwargs.pop("id", "") or "")
        pattern = kwargs.pop("pattern", "")
        if not isinstance(pattern, str):
            pattern = str(pattern)

        is_regex = bool(kwargs.pop("is_regex", False))
        match_type = kwargs.pop("match_type", None)
        if match_type is None:
            match_type = kwargs.pop("type", None)
        kwargs["match_type"] = MatchType.coerce(match_type, is_regex=is_regex)

        whole_word = kwargs.pop("whole_word", None)
        word_boundary = kwargs.pop("word_boundary", None)
        if whole_word is None and word_boundary is not None:
            whole_word = word_boundary
        kwargs["whole_word"] = whole_word

        kwargs["id"] = rule_id
        kwargs["pattern"] = pattern
        return cls(**kwargs)

    def to_dict(self) -> Dict[str, Any]:
        data = asdict(self)
        data["match_type"] = self.match_type.value
        data["category"] = self.category.value
        data["is_regex"] = self.is_regex
        data["word_boundary"] = self.word_boundary
        return data


@dataclass
class Detection:
    """A single match (TRD section 16).

    ``text`` is the original matched value. It is never written to a log and
    never included in an error message.
    """

    text: str
    start: int
    end: int
    type: str = "unknown"
    confidence: float = 1.0
    rule_id: Optional[str] = None
    page: Optional[int] = None
    category: Optional[str] = None
    replacement: Optional[str] = None
    segment_id: Optional[str] = None

    def to_dict(self) -> Dict[str, Any]:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "Detection":
        return cls(
            text=data["text"],
            start=int(data["start"]),
            end=int(data["end"]),
            type=data.get("type", "unknown"),
            confidence=float(data.get("confidence", 1.0)),
            rule_id=data.get("rule_id"),
            page=data.get("page"),
            category=data.get("category"),
            replacement=data.get("replacement"),
            segment_id=data.get("segment_id"),
        )


@dataclass
class VerificationReport:
    """TRD section 58."""

    passed: bool
    checked_rules: int = 0
    remaining_matches: int = 0
    metadata_checked: bool = False
    warnings: List[str] = field(default_factory=list)

    def to_dict(self) -> Dict[str, Any]:
        return asdict(self)


@dataclass
class RedactionResult:
    """Outcome of a redact/recover operation."""

    success: bool
    output_path: Optional[str] = None
    detections: List[Detection] = field(default_factory=list)
    replacement_count: int = 0
    error: Optional[str] = None
    error_code: Optional[str] = None
    recovery_package_path: Optional[str] = None
    warnings: List[str] = field(default_factory=list)
    verification: Optional[VerificationReport] = None
    cancelled: bool = False

    def to_dict(self) -> Dict[str, Any]:
        return {
            "success": self.success,
            "output_path": self.output_path,
            "detections": [d.to_dict() for d in self.detections],
            "replacement_count": self.replacement_count,
            "error": self.error,
            "error_code": self.error_code,
            "recovery_package_path": self.recovery_package_path,
            "warnings": list(self.warnings),
            "verification": self.verification.to_dict() if self.verification else None,
            "cancelled": self.cancelled,
        }
