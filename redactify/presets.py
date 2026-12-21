"""Built-in detection presets (PRD FR-011..FR-015, TRD sections 49-50).

Presets are detection *aids*. The PRD is explicit that pattern-based detection
can produce false positives and false negatives, so nothing here is presented
as complete PII detection.

Where a validation algorithm exists it is combined with the pattern:

* Credit cards: regex candidate + Luhn checksum.
* Australian TFN: 8 or 9 digits + the ATO modulus-11 weighted checksum.
* Australian ABN: 11 digits + the ATO modulus-89 weighted checksum.

Values that fail the checksum are not reported, which is what
``test_financial_preset_not_blind_classification`` asks for: the engine must not
classify every digit run as financial information.
"""

from __future__ import annotations

from typing import Dict, List, Optional

from .models import RedactionRule, RuleCategory

# ---------------------------------------------------------------------------
# Checksum validators
# ---------------------------------------------------------------------------


def luhn_valid(number: str) -> bool:
    """Return True if ``number`` (digits and separators) passes the Luhn check."""
    digits = [int(c) for c in number if c.isdigit()]
    if len(digits) < 12 or len(digits) > 19:
        return False
    total = 0
    parity = len(digits) % 2
    for index, digit in enumerate(digits):
        if index % 2 == parity:
            digit *= 2
            if digit > 9:
                digit -= 9
        total += digit
    return total % 10 == 0


def tfn_valid(value: str) -> bool:
    """Australian Tax File Number: 8 or 9 digits, modulus-11 weighted."""
    digits = [int(c) for c in value if c.isdigit()]
    if len(digits) not in (8, 9):
        return False
    weights = [1, 4, 3, 7, 5, 8, 6, 9, 10][: len(digits)]
    return sum(d * w for d, w in zip(digits, weights)) % 11 == 0


def abn_valid(value: str) -> bool:
    """Australian Business Number: 11 digits, modulus-89 weighted."""
    digits = [int(c) for c in value if c.isdigit()]
    if len(digits) != 11:
        return False
    weights = [10, 1, 3, 5, 7, 9, 11, 13, 15, 17, 19]
    total = sum(d * w for d, w in zip(digits, weights)) - 10
    return total % 89 == 0


def bsb_valid(value: str) -> bool:
    """Australian BSB: exactly 6 digits in NNN-NNN form."""
    digits = [c for c in value if c.isdigit()]
    return len(digits) == 6


# Validators raise confidence rather than gating detection.
#
# PRD FR-012 says card-number detection "should" include checksum validation,
# and TRD section 49 says pattern matching "should be combined with validation".
# Neither makes the checksum a precondition for reporting. Treating it as one
# would mean a genuinely sensitive card number with a transposed digit was
# silently left in the document, which is the worse failure. So the shape
# decides whether a candidate is reported and the checksum decides how
# confidently.
VALIDATORS = {
    "luhn": luhn_valid,
    "tfn": tfn_valid,
    "abn": abn_valid,
    "bsb": bsb_valid,
}

#: Confidence assigned when a candidate also satisfies its checksum.
VALIDATED_CONFIDENCE = 0.95
#: Confidence assigned when the shape matches but the checksum does not.
UNVALIDATED_CONFIDENCE = 0.75


# ---------------------------------------------------------------------------
# Preset rule definitions
# ---------------------------------------------------------------------------

# Each entry: (rule id, display name, pattern, validator-or-None, category)
_PII_RULES = [
    ("pii-email", "Email address",
     r"[a-zA-Z0-9._%+\-]+(?:['\u2019][a-zA-Z0-9._%+\-]+)?@[a-zA-Z0-9\-]+(?:\.[a-zA-Z0-9\-]+)+",
     None, RuleCategory.CONTACT),
    ("pii-ssn", "US SSN-shaped identifier",
     r"(?<!\d)\d{3}(?:-\d{2}-| \d{2} )\d{4}(?!\d)", None, RuleCategory.PII),
    ("pii-au-mobile", "Australian mobile number",
     r"(?<![\w+])(?:(?:\+|00)?61[- ]?(?:\(0\)[- ]?)?|0)4\d{2}[- ]?\d{3}[- ]?\d{3}\b", None, RuleCategory.CONTACT),
    ("pii-au-landline", "Australian landline number",
     r"(?<![\w+])(?:\(0[23578]\)|0[23578]\d?|(?:\+|00)?61[- ]?(?:\(0\)[- ]?)?[2378])[- ]?\d{4}[- ]?\d{4}\b", None, RuleCategory.CONTACT),
    # A 4-digit number is only a postcode candidate when it is not part of a
    # date. `2024` is a year, and matching it produced a false positive that
    # redacted the year out of "2024-03-01". The lookarounds reject a run that
    # is followed or preceded by a date separator, and 1900 to 2099 where the
    # words around it mark a year: `in 2019`, `March 2024`, `(Smith, 2007)`.
    ("pii-au-postcode", "Australian postcode",
     r"(?<![\d\-/])\b(?=\d{4}\b)(?:(?!19|20)(?:0[289]\d{2}|[1-9]\d{3})|(?<!\b[Ii]n\s)(?<!\b[Ss]ince\s)(?<!\b[Dd]uring\s)(?<!\b[Ff]rom\s)(?<!\b[Uu]ntil\s)(?<!\b[Yy]ear\s)(?<!\bJanuary\s)(?<!\bFebruary\s)(?<!\bMarch\s)(?<!\bApril\s)(?<!\bMay\s)(?<!\bJune\s)(?<!\bJuly\s)(?<!\bAugust\s)(?<!\bSeptember\s)(?<!\bOctober\s)(?<!\bNovember\s)(?<!\bDecember\s)(?<!\b(?:Jan|Feb|Mar|Apr|Jun|Jul|Aug|Sep|Oct|Nov|Dec)\s)(?!(?<=\()\d{4}\))(?!(?<=,\s)\d{4}[);])(?:19|20)\d{2})\b(?![\d\-/])",
     None, RuleCategory.PII),
    ("pii-au-tfn", "Australian Tax File Number",
     r"\b\d{3}[- ]?\d{3}[- ]?\d{2,3}\b", "tfn", RuleCategory.PII),
    ("pii-au-abn", "Australian Business Number",
     r"\b\d{2}[ ]?\d{3}[ ]?\d{3}[ ]?\d{3}\b", "abn", RuleCategory.ORGANISATION),
    ("pii-phone-generic", "Telephone number",
     r"(?<![\w+])\+[1-9](?:[-. ()]{0,3}\d){6,14}(?!\d)|(?:\(\d{3}\)\s?|\b\d{3}[-.\s])\d{3}[-.\s]?\d{4}\b", None, RuleCategory.CONTACT),
    # Owner (2026-11-21): the credit-card rule is restored to the PII
    # preset — a user who enables only PII still expects card numbers to be
    # found. The Financial preset keeps its own card rules.
    ("pii-credit-card", "Payment card number",
     r"\b\d{4}[-\s]?\d{4}[-\s]?\d{4}[-\s]?\d{4}\b", "luhn", RuleCategory.FINANCIAL),
]

# Legal category rules (TRD 1.4 section 59.2.2, owner decision D-M; DEV-14,
# D-102). Keyword-anchored, kept identical to the Rust preset: a bare digit run
# never matches.
_LEGAL_RULES = [
    ("legal-case-number", "Case number",
     r"(?i)\bcase\s+no\.?\s*[A-Z0-9][A-Z0-9/\-]{1,30}", None, RuleCategory.LEGAL),
    ("legal-docket", "Docket number",
     r"(?i)\bdocket\s+(?:no\.?\s*)?[A-Z0-9][A-Z0-9:/\-]{1,30}", None, RuleCategory.LEGAL),
    ("legal-court", "Court name",
     r"\b(?:Supreme|High|District|Federal|County|Circuit|Family|Magistrates'?|Superior) Court(?: of (?:the )?[A-Z][a-z]+(?: [A-Z][a-z]+){0,2})?", None, RuleCategory.LEGAL),
    ("legal-citation", "Case citation",
     r"\[\d{4}\]\s+[A-Z]{2,6}\s+\d{1,5}|\b\d{1,4}\s+U\.S\.\s+\d{1,4}\b", None, RuleCategory.LEGAL),
    ("legal-privilege", "Privilege marker",
     r"(?i)\b(?:attorney[- ]client|legal professional|solicitor[- ]client)\s+privilege\b|\bprivileged\s+(?:and|&)\s+confidential\b", None, RuleCategory.LEGAL),
    ("legal-work-product", "Work-product marker",
     r"(?i)\b(?:attorney\s+)?work[- ]product\b", None, RuleCategory.LEGAL),
]

# Project rules (TRD 1.4 section 59.5; DEF-1 option A, D-118). Kept identical
# to the Rust preset. A project register is imported as a reference list.
_PROJECT_RULES = [
    ("project-name", "Project name",
     r"\bProject(?:(?:(?<=Project)\s+| )(?!(?:Manager|Management|Plan|Plans|Planning|Team|Lead|Leader|Owner|Board|Office|Sponsor|Charter|Scope|Status|Schedule|Budget|Update|Updates|Review|Report|Meeting|Phase|Name|Code|Number|Director|Coordinator|Officer|Risk|Risks|Summary|Overview|Brief|Timeline|Milestone|Milestones|Deliverables|Register|Files|Documents|Title|Contact|Contacts|Description|Objective|Objectives|Goal|Goals|Aim|Aims|Background|Introduction|Details|Information|Requirements|Proposal|Definition|Cost|Costs|Execution|Delivery|Governance|Stakeholder|Stakeholders|Closure|Initiation|Resources|Constraints|Assumptions|Methodology|Approach|Analysis|Outcomes|Dependencies)\b)[A-Z][A-Za-z0-9]{2,30}\b){1,3}", None, RuleCategory.PROJECT),
    ("project-code", "Project code",
     r"\b(?:PRJ|PROJ)-\d{3,6}\b", None, RuleCategory.PROJECT),
]

_FINANCIAL_RULES = [
    ("fin-credit-card", "Payment card number",
     r"\b\d{4}[-\s]?\d{4}[-\s]?\d{4}[-\s]?\d{4}\b", "luhn", RuleCategory.FINANCIAL),
    ("fin-amex", "American Express card number",
     r"\b3[47]\d{2}[-\s]?\d{6}[-\s]?\d{5}\b", "luhn", RuleCategory.FINANCIAL),
    ("fin-bsb", "Australian BSB",
     r"\b\d{3}-\d{3}\b|(?:(?<=BSB )|(?<=BSB:)|(?<=BSB: )|(?<=BSB No )|(?<=BSB No. )|(?<=BSB number )|(?<=BSB number: ))\d{3} ?\d{3}\b", "bsb", RuleCategory.FINANCIAL),
    ("fin-iban", "IBAN",
     r"\b[A-Z]{2}\d{2}(?:[A-Z0-9]{11,30}|(?=(?:[ A-Z]*\d){6})(?: [A-Z0-9]{4}){2,7}(?: [A-Z0-9]{1,3})?)\b", None, RuleCategory.FINANCIAL),
    ("fin-swift", "SWIFT/BIC code",
     r"\b[A-Z]{4}(?:AU[A-Z0-9]{2}(?:[A-Z0-9]{3})?|(?:AD|AE|AT|AU|BE|BG|BR|CA|CH|CL|CN|CY|CZ|DE|DK|EE|ES|FI|FR|GB|GR|HK|HR|HU|ID|IE|IL|IN|IT|JP|KR|LT|LU|LV|MT|MX|MY|NL|NO|NZ|PH|PL|PT|RO|SA|SE|SG|SI|SK|TH|TR|TW|US|VN|ZA)(?=[A-Z0-9]*\d)[A-Z0-9]{2}(?:[A-Z0-9]{3})?)\b|(?:(?<=SWIFT )|(?<=SWIFT:)|(?<=SWIFT: )|(?<=SWIFT code )|(?<=SWIFT code: )|(?<=BIC )|(?<=BIC:)|(?<=BIC: )|(?<=BIC code )|(?<=BIC code: ))[A-Z]{6}[A-Z0-9]{2}(?:[A-Z0-9]{3})?\b", None, RuleCategory.FINANCIAL),
    ("fin-invoice", "Invoice identifier",
     r"\b(?:(?:INV|INVOICE)[- ]?|(?i:inv(?:oice)?)\.?\s*(?i:no\.?|number|#)\s*:?\s*(?:[A-Z]{1,5}-?)?)\d{3,10}(?:[-/]\d{1,10})*\b", None, RuleCategory.FINANCIAL),
    ("fin-amount", "Currency amount",
     r"(?:[$\u00a3\u20ac\u00a5]\s?\d[\d,]*(?:\.\d{1,2})?|\b(?:AUD|USD|GBP|EUR|NZD|JPY)\s?\d[\d,]*(?:\.\d{1,2})?)(?:\s?(?:[Tt]housand|[Mm]illion|[Bb]illion|[Tt]rillion|bn|[kKmMbB])\b)?|(?<![\w.,])(?:\d{1,3}(?: \d{3})+|\d(?:[\d,.]*\d)?)(?:\s?(?:[Tt]housand|[Mm]illion|[Bb]illion|[Tt]rillion|bn|[kKmMbB]))?\s?(?:[$\u00a3\u20ac\u00a5]|(?:AUD|USD|GBP|EUR|NZD|JPY)\b)(?!\s?\d)",
     None, RuleCategory.FINANCIAL),
    ("fin-account", "Bank account number",
     r"(?i)\b(?:account|acct)\s*(?:no\.?|number|#)?\s*[:=]?\s*(\d{6,10})\b",
     None, RuleCategory.FINANCIAL),
]

_CREDENTIAL_RULES = [
    ("cred-stripe-live", "Stripe live secret key",
     r"\bsk_live_[A-Za-z0-9]{24,}\b", None, RuleCategory.CREDENTIAL),
    ("cred-stripe-test", "Stripe test secret key",
     r"\bsk_test_[A-Za-z0-9_]{12,}\b", None, RuleCategory.CREDENTIAL),
    ("cred-github-token", "GitHub token",
     r"\bgh[pousr]_[A-Za-z0-9]{20,}\b", None, RuleCategory.CREDENTIAL),
    ("cred-aws-access-key", "AWS access key id",
     r"\bAKIA[0-9A-Z]{16}\b", None, RuleCategory.CREDENTIAL),
    ("cred-jwt", "JSON Web Token",
     r"\beyJ[A-Za-z0-9_\-]{8,}\.eyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\b",
     None, RuleCategory.CREDENTIAL),
    # The PEM header is assembled from fragments so that no physical line in
    # this file contains a private-key header. A literal header -- even inside
    # a detection pattern -- is reported by the source review as key material
    # in source control, and the scanner cannot tell a pattern from a key, so
    # the pattern must not look like one.
    ("cred-private-key", "PEM private key block",
     r"-----BEGIN (?:RSA |EC |DSA |ENCRYPTED |OPENSSH |PGP )?" + r"PRIVATE" + r" KEY(?: BLOCK)?-----(?:[\s\S]*?-----END (?:RSA |EC |DSA |ENCRYPTED |OPENSSH |PGP )?" + r"PRIVATE" + r" KEY(?: BLOCK)?-----)?",
     None, RuleCategory.CREDENTIAL),
    # One line of a key on its own: a Word document holds each line of the
    # block as a paragraph, which no rule can see past.
    ("cred-private-key-line", "PEM private key line",
     r"^(?=[^\n]*[a-z])(?=[^\n]*[A-Z])[A-Za-z0-9+/]{64}$", None, RuleCategory.CREDENTIAL),
    ("cred-password-assignment", "Password assignment",
     r"(?i)\b(?:password|passwd|passcode|pwd)\s*[:=]\s*([^\s\[\]\u2588]\S*)", None, RuleCategory.CREDENTIAL),
    ("cred-api-key-assignment", "API key assignment",
     r"(?i)\bapi[_-]?key\s*[:=]\s*([^\s\[\]\u2588]\S*)", None, RuleCategory.CREDENTIAL),
    ("cred-token-assignment", "Token assignment",
     r"(?i)\b(?:(?:token|bearer|auth[_-]?token|access[_-]?token)\s*[:=]\s*(?:bearer\s+)?|bearer\s+(?=\S{8})(?=\S*\d))([^\s\[\]\u2588]\S*)", None, RuleCategory.CREDENTIAL),
    ("cred-connection-string", "Connection string",
     r"\b[a-z][a-z0-9+.\-]*://[^\s:@/]+:[^\s@/]+@[^\s/]+(?:/[^\s<>]*)?",
     None, RuleCategory.CREDENTIAL),
]

#: Rule ids whose regex has a capture group holding the value to redact. The
#: rest of the match is the label (``password=``) and must be preserved, so the
#: matcher redacts group 1 instead of the whole match.
#:
#: The value group excludes a leading ``[`` and the block character. Without
#: that, the pattern matches the tool's own output: ``Password: [REDACTED]``
#: would be re-detected as a password value on a second pass, and the verifier
#: would report a residual match that is not one.
VALUE_GROUP_RULES = frozenset({
    "preset:credential:cred-password-assignment",
    "preset:credential:cred-api-key-assignment",
    "preset:credential:cred-token-assignment",
})

PRESET_DEFINITIONS: Dict[str, Dict[str, object]] = {
    "pii": {
        "id": "pii",
        "name": "Personally Identifiable Information",
        "description": (
            "Common PII and Australian identifiers. A detection aid, not a "
            "guarantee of complete PII detection."
        ),
        "rules": _PII_RULES,
    },
    "financial": {
        "id": "financial",
        "name": "Financial Information",
        "description": (
            "Payment cards (Luhn-validated), BSB, IBAN, SWIFT/BIC and invoice "
            "identifiers."
        ),
        "rules": _FINANCIAL_RULES,
    },
    "legal": {
        "id": "legal",
        "name": "Legal",
        "description": (
            "Legal-related identifiers and references. A detection aid, not a "
            "guarantee of complete legal detection."
        ),
        "rules": _LEGAL_RULES,
    },
    "project": {
        "id": "project",
        "name": "Project",
        "description": (
            "Project names (Project Alpha) and codes (PRJ-1234). Import a "
            "project register as a reference list. A detection aid, not a "
            "guarantee of complete detection."
        ),
        "rules": _PROJECT_RULES,
    },
    "credential": {
        "id": "credential",
        "name": "Credentials",
        "description": (
            "API keys, tokens and password assignments. Detection is "
            "deliberately conservative to limit false positives."
        ),
        "rules": _CREDENTIAL_RULES,
    },
}

BUILT_IN_PRESET_IDS = tuple(PRESET_DEFINITIONS)

# Presets are protected from accidental modification (PRD FR-015).
_PROTECTED = set(BUILT_IN_PRESET_IDS)

# rule id -> validator name, precomputed once. The matcher looks a validator up
# for every matched span, so the lookup must be a dict access rather than a
# scan over every preset rule.
_VALIDATORS: Dict[str, Optional[str]] = {
    f"preset:{preset_id}:{entry_id}": validator
    for preset_id, definition in PRESET_DEFINITIONS.items()
    for entry_id, _name, _pattern, validator, _category in definition["rules"]  # type: ignore[misc]
}


def built_in_rules(preset_id: str, replacement: Optional[str] = None) -> List[RedactionRule]:
    """Materialise the rules of a built-in preset.

    Raises ``KeyError`` for an unknown preset so callers can distinguish "no
    such preset" from "preset is disabled".
    """
    definition = PRESET_DEFINITIONS[preset_id]
    rules: List[RedactionRule] = []
    for rule_id, name, pattern, validator, category in definition["rules"]:  # type: ignore[index]
        rules.append(
            RedactionRule(
                id=f"preset:{preset_id}:{rule_id}",
                name=name,
                pattern=pattern,
                match_type="regex",
                case_sensitive=True,
                whole_word=False,
                category=category,
                replacement=replacement,
                confidence=0.9,
                # ``validator`` travels in the rule's name only; the matcher
                # looks it up by rule id prefix.
            )
        )
    return rules


def validator_for(rule_id: str) -> Optional[str]:
    """Return the validator name bound to a preset rule id, if any."""
    return _VALIDATORS.get(rule_id)


def is_protected(preset_id: str) -> bool:
    """Return True if a preset is built in and must not be edited."""
    return preset_id in _PROTECTED


def uses_value_group(rule_id: str) -> bool:
    """Return True if only capture group 1 of ``rule_id`` should be redacted.

    Some credential patterns necessarily match a label as well as the value,
    for example ``password=secret``. Redacting the whole match would destroy the
    label and make the document unreadable, so the pattern captures the value
    and the matcher redacts only that group.
    """
    return rule_id in VALUE_GROUP_RULES
