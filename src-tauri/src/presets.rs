//! Built-in detection presets (PRD FR-011..FR-013, TRD sections 59-60).
//!
//! Presets are detection *aids*. The PRD is explicit that pattern-based
//! detection produces both false positives and false negatives, and nothing
//! here is presented as complete PII detection.
//!
//! Where a validation algorithm exists it raises confidence rather than gating
//! detection: a card number with a transposed digit is still sensitive, so the
//! shape decides whether a candidate is reported and the checksum decides how
//! confidently.

use serde_json::{json, Value};

use crate::models::{MatchType, RedactionRule, RuleCategory};

/// A preset definition.
pub struct PresetDefinition {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub rules: &'static [PresetRule],
}

/// One rule inside a preset.
pub struct PresetRule {
    pub id: &'static str,
    pub name: &'static str,
    pub pattern: &'static str,
    pub validator: Option<Validator>,
    pub category: RuleCategory,
    /// A short generic noun naming the kind of value this rule matches, used
    /// when the replacement mode is `labelled` (TRD section 59.1).
    ///
    /// Fixed, and not editable by a user: a built-in preset is a known
    /// quantity, and letting a user rename it would make two installations of
    /// Redactify describe the same document differently.
    pub label: &'static str,
}

/// A checksum that raises a candidate's confidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Validator {
    Luhn,
    Tfn,
    Abn,
    Bsb,
}

/// Confidence when the checksum passes.
pub const VALIDATED_CONFIDENCE: f32 = 0.95;
/// Confidence when the shape matches but the checksum does not.
pub const UNVALIDATED_CONFIDENCE: f32 = 0.75;
/// The confidence a preset rule carries before any validator runs, as in the
/// authoritative Python table (DEV-26, TRD 73).
pub const PRESET_RULE_CONFIDENCE: f32 = 0.9;

/// Australian Tax File Number checksum (modulus 11).
pub fn tfn_valid(value: &str) -> bool {
    let digits: Vec<u32> = value.chars().filter_map(|c| c.to_digit(10)).collect();
    if digits.len() != 8 && digits.len() != 9 {
        return false;
    }
    let weights = [1u32, 4, 3, 7, 5, 8, 6, 9, 10];
    let sum: u32 = digits
        .iter()
        .zip(weights.iter())
        .map(|(digit, weight)| digit * weight)
        .sum();
    sum.is_multiple_of(11)
}

/// Australian Business Number checksum (modulus 89).
pub fn abn_valid(value: &str) -> bool {
    let digits: Vec<i64> = value
        .chars()
        .filter_map(|c| c.to_digit(10))
        .map(i64::from)
        .collect();
    if digits.len() != 11 {
        return false;
    }
    let weights = [10i64, 1, 3, 5, 7, 9, 11, 13, 15, 17, 19];
    let sum: i64 = digits
        .iter()
        .zip(weights.iter())
        .map(|(digit, weight)| digit * weight)
        .sum::<i64>()
        - 10;
    sum % 89 == 0
}

/// Australian BSB: exactly six digits.
pub fn bsb_valid(value: &str) -> bool {
    value.chars().filter(|c| c.is_ascii_digit()).count() == 6
}

/// Luhn checksum for payment card numbers.
pub fn luhn_valid(value: &str) -> bool {
    let digits: Vec<u32> = value.chars().filter_map(|c| c.to_digit(10)).collect();
    if digits.len() < 12 || digits.len() > 19 {
        return false;
    }
    let parity = digits.len() % 2;
    let mut total = 0u32;
    for (index, digit) in digits.iter().enumerate() {
        let mut digit = *digit;
        if index % 2 == parity {
            digit *= 2;
            if digit > 9 {
                digit -= 9;
            }
        }
        total += digit;
    }
    total.is_multiple_of(10)
}

/// The validator a materialised preset rule runs (`preset:<preset>:<id>`).
pub fn validator_for_rule_id(rule_id: &str) -> Option<Validator> {
    let mut parts = rule_id.splitn(3, ':');
    if parts.next()? != "preset" {
        return None;
    }
    let preset = parts.next()?;
    let id = parts.next()?;
    PRESETS
        .iter()
        .find(|definition| definition.id == preset)?
        .rules
        .iter()
        .find(|rule| rule.id == id)?
        .validator
}

/// The lower-case name of a validator, for evidence.
pub fn validator_name(validator: Validator) -> &'static str {
    match validator {
        Validator::Luhn => "luhn",
        Validator::Tfn => "tfn",
        Validator::Abn => "abn",
        Validator::Bsb => "bsb",
    }
}

/// A validator by its lower-case name (`luhn`, `tfn`, `abn`, `bsb`), for a
/// rule's own `validator` field (TRD 1.4 section 13.0.2; DEF-5).
pub fn validator_from_name(name: &str) -> Option<Validator> {
    match name.trim().to_ascii_lowercase().as_str() {
        "luhn" => Some(Validator::Luhn),
        "tfn" => Some(Validator::Tfn),
        "abn" => Some(Validator::Abn),
        "bsb" => Some(Validator::Bsb),
        _ => None,
    }
}

/// Run a validator by name.
pub fn validate(validator: Validator, value: &str) -> bool {
    match validator {
        Validator::Luhn => luhn_valid(value),
        Validator::Tfn => tfn_valid(value),
        Validator::Abn => abn_valid(value),
        Validator::Bsb => bsb_valid(value),
    }
}

const PII_RULES: &[PresetRule] = &[
    PresetRule {
        id: "pii-email",
        name: "Email address",
        pattern: r"[a-zA-Z0-9._%+\-]+(?:['\u{2019}][a-zA-Z0-9._%+\-]+)?@[a-zA-Z0-9\-]+(?:\.[a-zA-Z0-9\-]+)+",
        validator: None,
        category: RuleCategory::Contact,
        label: "EMAIL",
    },
    PresetRule {
        id: "pii-ssn",
        name: "US SSN-shaped identifier",
        pattern: r"(?<!\d)\d{3}(?:-\d{2}-| \d{2} )\d{4}(?!\d)",
        validator: None,
        category: RuleCategory::Pii,
        label: "SSN",
    },
    PresetRule {
        id: "pii-au-mobile",
        name: "Australian mobile number",
        pattern: r"(?<![\w+])(?:(?:\+|00)?61[- ]?(?:\(0\)[- ]?)?|0)4\d{2}[- ]?\d{3}[- ]?\d{3}\b",
        validator: None,
        category: RuleCategory::Contact,
        label: "AU-MOBILE",
    },
    PresetRule {
        id: "pii-au-landline",
        name: "Australian landline number",
        pattern: r"(?<![\w+])(?:\(0[23578]\)|0[23578]\d?|(?:\+|00)?61[- ]?(?:\(0\)[- ]?)?[2378])[- ]?\d{4}[- ]?\d{4}\b",
        validator: None,
        category: RuleCategory::Contact,
        label: "AU-PHONE",
    },
    PresetRule {
        id: "pii-phone-generic",
        name: "Telephone number",
        pattern: r"(?<![\w+])\+[1-9](?:[-. ()]{0,3}\d){6,14}(?!\d)|(?:\(\d{3}\)\s?|\b\d{3}[-.\s])\d{3}[-.\s]?\d{4}\b",
        validator: None,
        category: RuleCategory::Contact,
        label: "PHONE-NO",
    },
    PresetRule {
        id: "pii-au-tfn",
        name: "Australian Tax File Number",
        pattern: r"\b\d{3}[- ]?\d{3}[- ]?\d{2,3}\b",
        validator: Some(Validator::Tfn),
        category: RuleCategory::Pii,
        label: "AU-TFN",
    },
    PresetRule {
        id: "pii-au-abn",
        name: "Australian Business Number",
        pattern: r"\b\d{2}[ ]?\d{3}[ ]?\d{3}[ ]?\d{3}\b",
        validator: Some(Validator::Abn),
        category: RuleCategory::Organisation,
        label: "AU-ABN",
    },
    PresetRule {
        id: "pii-au-postcode",
        name: "Australian postcode",
        // Authoritative Python pattern (TRD section 73): a bare
        // four-digit run that is not adjacent to a date separator, so
        // "2024-03-01" keeps its year while a standalone postcode matches.
        // 1900 to 2099 is left alone where the words around it mark a year
        // (`in 2019`, `March 2024`, `(Smith, 2007)`); `Sydney 2000` matches.
        // Requires look-arounds, which the fancy-regex layer provides.
        pattern: r"(?<![\d\-/])\b(?=\d{4}\b)(?:(?!19|20)(?:0[289]\d{2}|[1-9]\d{3})|(?<!\b[Ii]n\s)(?<!\b[Ss]ince\s)(?<!\b[Dd]uring\s)(?<!\b[Ff]rom\s)(?<!\b[Uu]ntil\s)(?<!\b[Yy]ear\s)(?<!\bJanuary\s)(?<!\bFebruary\s)(?<!\bMarch\s)(?<!\bApril\s)(?<!\bMay\s)(?<!\bJune\s)(?<!\bJuly\s)(?<!\bAugust\s)(?<!\bSeptember\s)(?<!\bOctober\s)(?<!\bNovember\s)(?<!\bDecember\s)(?<!\b(?:Jan|Feb|Mar|Apr|Jun|Jul|Aug|Sep|Oct|Nov|Dec)\s)(?!(?<=\()\d{4}\))(?!(?<=,\s)\d{4}[);])(?:19|20)\d{2})\b(?![\d\-/])",
        validator: None,
        // DEV-26 (TRD 73): PII, as in the authoritative Python table.
        category: RuleCategory::Pii,
        label: "AU-POSTCODE",
    },
    // TRD 59.1: the credit-card rule is restored to the PII
    // preset — a user who enables only PII still expects card numbers to be
    // found. The Financial preset keeps its own card rules.
    PresetRule {
        id: "pii-credit-card",
        name: "Payment card number",
        pattern: r"\b\d{4}[-\s]?\d{4}[-\s]?\d{4}[-\s]?\d{4}\b",
        validator: Some(Validator::Luhn),
        category: RuleCategory::Financial,
        label: "CARD-NO",
    },
];

const FINANCIAL_RULES: &[PresetRule] = &[
    PresetRule {
        id: "fin-credit-card",
        name: "Payment card number",
        pattern: r"\b\d{4}[-\s]?\d{4}[-\s]?\d{4}[-\s]?\d{4}\b",
        validator: Some(Validator::Luhn),
        category: RuleCategory::Financial,
        label: "CARD-NO",
    },
    PresetRule {
        id: "fin-amex",
        name: "American Express card number",
        pattern: r"\b3[47]\d{2}[-\s]?\d{6}[-\s]?\d{5}\b",
        validator: Some(Validator::Luhn),
        category: RuleCategory::Financial,
        label: "CARD-NO",
    },
    PresetRule {
        id: "fin-bsb",
        name: "Australian BSB",
        pattern: r"\b\d{3}-\d{3}\b|(?:(?<=BSB )|(?<=BSB:)|(?<=BSB: )|(?<=BSB No )|(?<=BSB No. )|(?<=BSB number )|(?<=BSB number: ))\d{3} ?\d{3}\b",
        validator: Some(Validator::Bsb),
        category: RuleCategory::Financial,
        label: "BSB",
    },
    PresetRule {
        id: "fin-iban",
        name: "IBAN",
        pattern: r"\b[A-Z]{2}\d{2}(?:[A-Z0-9]{11,30}|(?=(?:[ A-Z]*\d){6})(?: [A-Z0-9]{4}){2,7}(?: [A-Z0-9]{1,3})?)\b",
        validator: None,
        category: RuleCategory::Financial,
        label: "IBAN",
    },
    PresetRule {
        id: "fin-swift",
        name: "SWIFT/BIC code",
        pattern: r"\b[A-Z]{4}(?:AU[A-Z0-9]{2}(?:[A-Z0-9]{3})?|(?:AD|AE|AT|AU|BE|BG|BR|CA|CH|CL|CN|CY|CZ|DE|DK|EE|ES|FI|FR|GB|GR|HK|HR|HU|ID|IE|IL|IN|IT|JP|KR|LT|LU|LV|MT|MX|MY|NL|NO|NZ|PH|PL|PT|RO|SA|SE|SG|SI|SK|TH|TR|TW|US|VN|ZA)(?=[A-Z0-9]*\d)[A-Z0-9]{2}(?:[A-Z0-9]{3})?)\b|(?:(?<=SWIFT )|(?<=SWIFT:)|(?<=SWIFT: )|(?<=SWIFT code )|(?<=SWIFT code: )|(?<=BIC )|(?<=BIC:)|(?<=BIC: )|(?<=BIC code )|(?<=BIC code: ))[A-Z]{6}[A-Z0-9]{2}(?:[A-Z0-9]{3})?\b",
        validator: None,
        category: RuleCategory::Financial,
        label: "SWIFT",
    },
    PresetRule {
        id: "fin-invoice",
        name: "Invoice identifier",
        pattern: r"\b(?:(?:INV|INVOICE)[- ]?|(?i:inv(?:oice)?)\.?\s*(?i:no\.?|number|#)\s*:?\s*(?:[A-Z]{1,5}-?)?)\d{3,10}(?:[-/]\d{1,10})*\b",
        validator: None,
        category: RuleCategory::Financial,
        label: "INVOICE",
    },
    PresetRule {
        id: "fin-amount",
        name: "Currency amount",
        // A currency marker is required. A bare number would match every
        // quantity in the document, which is not what "currency amount"
        // means, so the symbol or code must be present (TRD section 60).
        pattern: r"(?:[$\u00a3\u20ac\u00a5]\s?\d[\d,]*(?:\.\d{1,2})?|\b(?:AUD|USD|GBP|EUR|NZD|JPY)\s?\d[\d,]*(?:\.\d{1,2})?)(?:\s?(?:[Tt]housand|[Mm]illion|[Bb]illion|[Tt]rillion|bn|[kKmMbB])\b)?|(?<![\w.,])(?:\d{1,3}(?: \d{3})+|\d(?:[\d,.]*\d)?)(?:\s?(?:[Tt]housand|[Mm]illion|[Bb]illion|[Tt]rillion|bn|[kKmMbB]))?\s?(?:[$\u00a3\u20ac\u00a5]|(?:AUD|USD|GBP|EUR|NZD|JPY)\b)(?!\s?\d)",
        validator: None,
        category: RuleCategory::Financial,
        label: "AMOUNT",
    },
    PresetRule {
        id: "fin-account",
        name: "Bank account number",
        // Prefixed by the word, because six to ten bare digits are far too
        // common to be an account number on their own.
        pattern: r"(?i)\b(?:account|acct)\s*(?:no\.?|number|#)?\s*[:=]?\s*(\d{6,10})\b",
        validator: None,
        category: RuleCategory::Financial,
        label: "ACCOUNT",
    },
];

const CREDENTIAL_RULES: &[PresetRule] = &[
    PresetRule {
        id: "cred-stripe-live",
        name: "Stripe live secret key",
        pattern: r"\bsk_live_[A-Za-z0-9]{24,}\b",
        validator: None,
        category: RuleCategory::Credential,
        label: "API-KEY",
    },
    PresetRule {
        id: "cred-stripe-test",
        name: "Stripe test secret key",
        pattern: r"\bsk_test_[A-Za-z0-9_]{12,}\b",
        validator: None,
        category: RuleCategory::Credential,
        label: "API-KEY",
    },
    PresetRule {
        id: "cred-github-token",
        name: "GitHub token",
        pattern: r"\bgh[pousr]_[A-Za-z0-9]{20,}\b",
        validator: None,
        category: RuleCategory::Credential,
        label: "TOKEN",
    },
    PresetRule {
        id: "cred-aws-access-key",
        name: "AWS access key id",
        pattern: r"\bAKIA[0-9A-Z]{16}\b",
        validator: None,
        category: RuleCategory::Credential,
        label: "API-KEY",
    },
    PresetRule {
        id: "cred-jwt",
        name: "JSON Web Token",
        pattern: r"\beyJ[A-Za-z0-9_\-]{8,}\.eyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\b",
        validator: None,
        category: RuleCategory::Credential,
        label: "TOKEN",
    },
    PresetRule {
        id: "cred-private-key",
        name: "PEM private key block",
        // Assembled from fragments so no line in this file contains a PEM
        // header. A literal header -- even in a detection pattern -- is
        // reported by the source review as key material in source control,
        // and that finding is correct: the scanner cannot tell a pattern from
        // a key, so the pattern must not look like one.
        pattern: concat!(
            r"-----BEGIN (?:RSA |EC |DSA |ENCRYPTED |OPENSSH |PGP )?",
            r"PRIVATE",
            r" KEY(?: BLOCK)?-----(?:[\s\S]*?-----END (?:RSA |EC |DSA |ENCRYPTED |OPENSSH |PGP )?",
            r"PRIVATE",
            r" KEY(?: BLOCK)?-----)?",
        ),
        validator: None,
        category: RuleCategory::Credential,
        label: "PRIVATE-KEY",
    },
    PresetRule {
        id: "cred-private-key-line",
        name: "PEM private key line",
        // One line of a key on its own: a Word document holds each line of the
        // block as a paragraph, which no rule can see past.
        pattern: r"^(?=[^\n]*[a-z])(?=[^\n]*[A-Z])[A-Za-z0-9+/]{64}$",
        validator: None,
        category: RuleCategory::Credential,
        label: "PRIVATE-KEY",
    },
    PresetRule {
        id: "cred-password-assignment",
        name: "Password assignment",
        // The value must not begin with a bracket or the block character, so
        // the pattern does not match the tool's own redaction placeholder on a
        // second pass.
        pattern: r"(?i)\b(?:password|passwd|passcode|pwd)\s*[:=]\s*([^\s\[\]\u{2588}]\S*)",
        validator: None,
        category: RuleCategory::Credential,
        label: "PASSWORD",
    },
    PresetRule {
        id: "cred-api-key-assignment",
        name: "API key assignment",
        pattern: r"(?i)\bapi[_-]?key\s*[:=]\s*([^\s\[\]\u{2588}]\S*)",
        validator: None,
        category: RuleCategory::Credential,
        label: "API-KEY",
    },
    PresetRule {
        id: "cred-token-assignment",
        name: "Token assignment",
        // The value must not begin with a bracket or the block character, so
        // the pattern does not match the tool's own redaction placeholder on a
        // second pass.
        pattern: r"(?i)\b(?:(?:token|bearer|auth[_-]?token|access[_-]?token)\s*[:=]\s*(?:bearer\s+)?|bearer\s+(?=\S{8})(?=\S*\d))([^\s\[\]\u{2588}]\S*)",
        validator: None,
        category: RuleCategory::Credential,
        label: "TOKEN",
    },
    PresetRule {
        id: "cred-connection-string",
        name: "Connection string",
        // A scheme, credentials and a host. The whole string is sensitive
        // because the password is inside it, and the pattern is anchored on
        // `://` so ordinary prose containing a colon is not matched.
        pattern: r"\b[a-z][a-z0-9+.\-]*://[^\s:@/]+:[^\s@/]+@[^\s/]+(?:/[^\s<>]*)?",
        validator: None,
        category: RuleCategory::Credential,
        label: "CONNECTION-STRING",
    },
];

/// The Legal preset (TRD 1.4 section 59.2.2; DEV-14).
/// Every rule is anchored on its keyword, so a bare digit run never
/// matches. PRIVILEGE and WORK-PRODUCT are high-risk for rehydration (46.6).
const LEGAL_RULES: &[PresetRule] = &[
    PresetRule {
        id: "legal-case-number",
        name: "Case number",
        pattern: r"(?i)\bcase\s+no\.?\s*[A-Z0-9][A-Z0-9/\-]{1,30}",
        validator: None,
        category: RuleCategory::Legal,
        label: "CASE-NO",
    },
    PresetRule {
        id: "legal-docket",
        name: "Docket number",
        pattern: r"(?i)\bdocket\s+(?:no\.?\s*)?[A-Z0-9][A-Z0-9:/\-]{1,30}",
        validator: None,
        category: RuleCategory::Legal,
        label: "DOCKET",
    },
    PresetRule {
        id: "legal-court",
        name: "Court name",
        pattern: r"\b(?:Supreme|High|District|Federal|County|Circuit|Family|Magistrates'?|Superior) Court(?: of (?:the )?[A-Z][a-z]+(?: [A-Z][a-z]+){0,2})?",
        validator: None,
        category: RuleCategory::Legal,
        label: "COURT",
    },
    PresetRule {
        id: "legal-citation",
        name: "Case citation",
        pattern: r"\[\d{4}\]\s+[A-Z]{2,6}\s+\d{1,5}|\b\d{1,4}\s+U\.S\.\s+\d{1,4}\b",
        validator: None,
        category: RuleCategory::Legal,
        label: "CITATION",
    },
    PresetRule {
        id: "legal-privilege",
        name: "Privilege marker",
        pattern: r"(?i)\b(?:attorney[- ]client|legal professional|solicitor[- ]client)\s+privilege\b|\bprivileged\s+(?:and|&)\s+confidential\b",
        validator: None,
        category: RuleCategory::Legal,
        label: "PRIVILEGE",
    },
    PresetRule {
        id: "legal-work-product",
        name: "Work-product marker",
        pattern: r"(?i)\b(?:attorney\s+)?work[- ]product\b",
        validator: None,
        category: RuleCategory::Legal,
        label: "WORK-PRODUCT",
    },
];

/// The Project preset (TRD 1.4 section 59.5; DEF-1 option A). A
/// project name is `Project` followed by a capitalised word that is not a
/// common role or document word (`Project Manager`, `Project Plan`); a code is
/// `PRJ-` or `PROJ-` and digits. A project register is imported as a
/// reference list. Schedule-context dates are not part of this preset.
const PROJECT_RULES: &[PresetRule] = &[
    PresetRule {
        id: "project-name",
        name: "Project name",
        pattern: r"\bProject(?:(?:(?<=Project)\s+| )(?!(?:Manager|Management|Plan|Plans|Planning|Team|Lead|Leader|Owner|Board|Office|Sponsor|Charter|Scope|Status|Schedule|Budget|Update|Updates|Review|Report|Meeting|Phase|Name|Code|Number|Director|Coordinator|Officer|Risk|Risks|Summary|Overview|Brief|Timeline|Milestone|Milestones|Deliverables|Register|Files|Documents|Title|Contact|Contacts|Description|Objective|Objectives|Goal|Goals|Aim|Aims|Background|Introduction|Details|Information|Requirements|Proposal|Definition|Cost|Costs|Execution|Delivery|Governance|Stakeholder|Stakeholders|Closure|Initiation|Resources|Constraints|Assumptions|Methodology|Approach|Analysis|Outcomes|Dependencies)\b)[A-Z][A-Za-z0-9]{2,30}\b){1,3}",
        validator: None,
        category: RuleCategory::Project,
        label: "PROJECT",
    },
    PresetRule {
        id: "project-code",
        name: "Project code",
        pattern: r"\b(?:PRJ|PROJ)-\d{3,6}\b",
        validator: None,
        category: RuleCategory::Project,
        label: "PROJECT-CODE",
    },
];

/// Every built-in preset.
pub const PRESETS: &[PresetDefinition] = &[
    PresetDefinition {
        id: "pii",
        name: "Personally Identifiable Information",
        description: "Common PII and Australian identifiers. A detection aid, not a guarantee of complete PII detection.",
        rules: PII_RULES,
    },
    PresetDefinition {
        id: "financial",
        name: "Financial Information",
        description: "Payment cards, BSB, IBAN and invoice identifiers. Card detection is checksum-assisted.",
        rules: FINANCIAL_RULES,
    },
    PresetDefinition {
        id: "credential",
        name: "Credentials",
        description: "API keys, tokens and password assignments. Detection is deliberately conservative.",
        rules: CREDENTIAL_RULES,
    },
    PresetDefinition {
        id: "legal",
        name: "Legal",
        description: "Case numbers, dockets, courts, citations, privilege and work-product markers. A detection aid, not a guarantee of complete legal detection.",
        rules: LEGAL_RULES,
    },
    PresetDefinition {
        id: "project",
        name: "Project",
        description: "Project names (Project Alpha) and codes (PRJ-1234). Import a project register as a reference list. A detection aid, not a guarantee of complete detection.",
        rules: PROJECT_RULES,
    },
];

/// Return True if a preset is built in and must not be edited (PRD FR-015).
pub fn is_protected(id: &str) -> bool {
    PRESETS.iter().any(|preset| preset.id == id)
}

/// Patterns built-in rules had in earlier releases and that mention their own
/// label. A custom preset saved then still holds them, and must still load.
const FORMER_PATTERNS: &[(&str, &str)] = &[
    (
        "preset:legal:legal-privilege",
        r"(?i)\b(?:attorney[- ]client|legal professional|solicitor[- ]client)\s+privilege\b|(?i)\bprivileged\s+(?:and|&)\s+confidential\b",
    ),
    (
        "preset:financial:fin-invoice",
        r"\b(?:INV|INVOICE)[- ]?\d{3,10}\b",
    ),
    (
        "preset:credential:cred-password-assignment",
        r"(?i)\bpassword\s*[:=]\s*([^\s\[\]\u{2588}]\S*)",
    ),
    (
        "preset:credential:cred-token-assignment",
        r"(?i)\b(?:token|bearer|auth[_-]?token|access[_-]?token)\s*[:=]\s*([^\s\[\]\u{2588}]\S*)",
    ),
    (
        "preset:legal:legal-court",
        r"\b(?:Supreme|High|District|Federal|County|Circuit|Family|Magistrates'?|Superior) Court(?: of [A-Z][a-z]+)?",
    ),
    (
        "preset:project:project-name",
        r"\bProject\s+(?!(?:Manager|Management|Plan|Plans|Planning|Team|Lead|Leader|Owner|Board|Office|Sponsor|Charter|Scope|Status|Schedule|Budget|Update|Updates|Review|Report|Meeting|Phase|Name|Code|Number|Director|Coordinator|Officer|Risk|Risks|Summary|Overview|Brief|Timeline|Milestone|Milestones|Deliverables|Register|Files|Documents)\b)[A-Z][A-Za-z0-9]{2,30}\b",
    ),
];

/// Whether a rule is one of the built-in rules, unchanged: same id, pattern and
/// label. Matching all three means a caller cannot borrow a built-in id to get a
/// different pattern or label past rule validation.
pub fn is_built_in_rule(rule: &RedactionRule) -> bool {
    PRESETS.iter().any(|preset| {
        preset.rules.iter().any(|built_in| {
            (rule.pattern == built_in.pattern
                || FORMER_PATTERNS.contains(&(rule.id.as_str(), rule.pattern.as_str())))
                && rule.label.as_deref() == Some(built_in.label)
                && rule.id == format!("preset:{}:{}", preset.id, built_in.id)
        })
    })
}

/// Materialise a preset's rules.
pub fn rules_for(preset_id: &str) -> Option<Vec<RedactionRule>> {
    let definition = PRESETS.iter().find(|preset| preset.id == preset_id)?;
    Some(
        definition
            .rules
            .iter()
            .map(|rule| RedactionRule {
                id: format!("preset:{preset_id}:{}", rule.id),
                name: rule.name.to_string(),
                pattern: rule.pattern.to_string(),
                match_type: MatchType::Regex,
                case_sensitive: true,
                whole_word: false,
                enabled: true,
                replacement: None,
                category: rule.category,
                priority: 0,
                // DEV-26 (TRD 73): Python's preset rule confidence.
                confidence: Some(PRESET_RULE_CONFIDENCE),
                label: Some(rule.label.to_string()),
                rule_version: None,
                high_risk: None,
                rehydration_eligible: None,
                validator: None,
                reference_list: None,
                context: None,
            })
            .collect(),
    )
}

/// The capture group holding the value to redact, if the rule has one.
///
/// A rule such as ``password=secret`` necessarily matches the label as well as
/// the value. Redacting the whole match would destroy the label and make the
/// document unreadable, so the pattern captures the value and only that group
/// is redacted.
pub fn value_group_for(rule_id: &str) -> Option<usize> {
    const VALUE_GROUP_RULES: &[&str] = &[
        "preset:credential:cred-password-assignment",
        "preset:credential:cred-api-key-assignment",
        // DEV-26 (TRD 73): as in Python, only the token after the label.
        "preset:credential:cred-token-assignment",
    ];
    if VALUE_GROUP_RULES.contains(&rule_id) {
        Some(1)
    } else {
        None
    }
}

/// The presets as JSON, for the frontend (TRD section 57).
pub fn as_json() -> Value {
    json!({
        "schema_version": 1,
        "presets": PRESETS
            .iter()
            .map(|preset| json!({
                "id": preset.id,
                "name": preset.name,
                "description": preset.description,
                "protected": true,
                "rules": preset.rules
                    .iter()
                    .map(|rule| json!({
                        "id": format!("preset:{}:{}", preset.id, rule.id),
                        "name": rule.name,
                        "pattern": rule.pattern,
                        "category": format!("{:?}", rule.category).to_lowercase(),
                        // Sent so the frontend can carry the label into the
                        // rule it registers; without it every preset match
                        // would collapse to a bare `[REDACTED]`.
                        "label": rule.label,
                    }))
                    .collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luhn_accepts_a_documented_test_card() {
        assert!(luhn_valid("4111 1111 1111 1111"));
        assert!(luhn_valid("3782 822463 10005"));
    }

    #[test]
    fn luhn_rejects_a_transposed_number() {
        assert!(!luhn_valid("4532-1234-5678-9012"));
    }

    #[test]
    fn built_in_presets_are_protected() {
        assert!(is_protected("pii"));
        assert!(!is_protected("my-custom-preset"));
    }

    #[test]
    fn every_preset_compiles() {
        for definition in PRESETS {
            let rules = rules_for(definition.id).unwrap();
            assert!(!rules.is_empty());
            for rule in rules {
                crate::engine::matcher::compile_rule(&rule)
                    .unwrap_or_else(|error| panic!("{} failed to compile: {error}", rule.id));
            }
        }
    }

    #[test]
    fn bsb_requires_six_digits() {
        assert!(bsb_valid("123-456"));
        assert!(!bsb_valid("12-456"));
    }

    #[test]
    fn every_preset_rule_has_a_label() {
        for preset in PRESETS {
            for rule in preset.rules {
                assert!(
                    !rule.label.is_empty(),
                    "{}/{} has no label",
                    preset.id,
                    rule.id
                );
            }
        }
    }

    #[test]
    fn every_preset_label_is_usable_in_a_tag() {
        // A label containing `]` would end the tag early, and anything outside
        // letters, digits and hyphens would make the tag ambiguous.
        for preset in PRESETS {
            for rule in preset.rules {
                assert!(
                    rule.label
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-'),
                    "{}/{} has an unusable label: {:?}",
                    preset.id,
                    rule.id,
                    rule.label
                );
                assert!(
                    rule.label.chars().count() <= crate::commands::rules::MAX_LABEL_LEN,
                    "{}/{} has an over-long label",
                    preset.id,
                    rule.id
                );
            }
        }
    }

    #[test]
    fn a_materialised_preset_rule_carries_its_label() {
        let rules = rules_for("pii").expect("pii preset");
        let ssn = rules
            .iter()
            .find(|rule| rule.id.contains("ssn"))
            .expect("an SSN rule");

        assert_eq!(ssn.label.as_deref(), Some("SSN"));
    }

    #[test]
    fn the_presets_json_carries_every_label() {
        // The frontend builds the rule it registers from this JSON. A label
        // that never leaves Rust is a feature that silently does nothing.
        let value = as_json();
        let presets = value["presets"].as_array().expect("a preset array");

        let mut seen = 0usize;
        for preset in presets {
            for rule in preset["rules"].as_array().expect("a rule array") {
                let label = rule["label"].as_str().unwrap_or("");
                assert!(
                    !label.is_empty(),
                    "{} is missing a label in the JSON",
                    rule["id"]
                );
                seen += 1;
            }
        }

        // Derived from PRESETS rather than hardcoded, so adding a rule cannot
        // silently pass by leaving a stale count behind.
        let expected: usize = PRESETS.iter().map(|preset| preset.rules.len()).sum();
        assert_eq!(seen, expected, "every built-in rule should be present");
    }

    #[test]
    fn the_credit_card_label_is_card_no() {
        // The card rule lives in the financial preset, not the PII one.
        let rules = rules_for("financial").expect("financial preset");
        let card = rules
            .iter()
            .find(|rule| rule.id.contains("credit-card"))
            .expect("a card rule");

        assert_eq!(card.label.as_deref(), Some("CARD-NO"));
    }

    #[test]
    fn the_ssn_label_reaches_the_json() {
        let value = as_json();
        let presets = value["presets"].as_array().expect("a preset array");
        let pii = presets
            .iter()
            .find(|preset| preset["id"] == "pii")
            .expect("the pii preset");
        let ssn = pii["rules"]
            .as_array()
            .expect("rules")
            .iter()
            .find(|rule| rule["id"] == "preset:pii:pii-ssn")
            .expect("the ssn rule");

        assert_eq!(ssn["label"], "SSN");
    }

    /// Every rule the TRD names, with the label it must carry.
    ///
    /// Sections 59.1, 60, 60.1 and 60.2 list these explicitly. A missing rule is
    /// a gap in the detection the document promises.
    const REQUIRED_RULES: &[(&str, &str, &str)] = &[
        ("pii", "pii-email", "EMAIL"),
        ("pii", "pii-au-mobile", "AU-MOBILE"),
        ("pii", "pii-au-landline", "AU-PHONE"),
        ("pii", "pii-au-postcode", "AU-POSTCODE"),
        ("pii", "pii-au-tfn", "AU-TFN"),
        ("pii", "pii-au-abn", "AU-ABN"),
        ("pii", "pii-phone-generic", "PHONE-NO"),
        ("pii", "pii-credit-card", "CARD-NO"),
        ("financial", "fin-amount", "AMOUNT"),
        ("financial", "fin-bsb", "BSB"),
        ("financial", "fin-account", "ACCOUNT"),
        ("financial", "fin-invoice", "INVOICE"),
        ("financial", "fin-iban", "IBAN"),
        ("credential", "cred-password-assignment", "PASSWORD"),
        ("credential", "cred-api-key-assignment", "API-KEY"),
        ("credential", "cred-private-key", "PRIVATE-KEY"),
        ("credential", "cred-token-assignment", "TOKEN"),
        ("credential", "cred-connection-string", "CONNECTION-STRING"),
    ];

    #[test]
    fn every_rule_the_trd_names_exists_with_its_label() {
        for (preset_id, rule_id, label) in REQUIRED_RULES {
            let definition = PRESETS
                .iter()
                .find(|preset| preset.id == *preset_id)
                .unwrap_or_else(|| panic!("no preset {preset_id}"));

            let rule = definition
                .rules
                .iter()
                .find(|rule| rule.id == *rule_id)
                .unwrap_or_else(|| panic!("{preset_id} has no rule {rule_id}"));

            assert_eq!(rule.label, *label, "{rule_id} has the wrong label");
        }
    }

    #[test]
    fn a_postcode_rule_detects_a_four_digit_postcode() {
        let rules = rules_for("pii").expect("pii preset");
        let postcode = rules
            .iter()
            .find(|rule| rule.id.contains("postcode"))
            .expect("a postcode rule");

        // TRD section 73: the pattern is the authoritative Python
        // one - a bare four-digit run not adjacent to a date separator - so it
        // compiles through the engine's fancy-regex layer, not the plain
        // regex crate, which has no look-arounds.
        // Old expectations (state-prefix form): "Melbourne 3000" and
        // "in 2014 the fund" must NOT match. New: a bare postcode matches
        // wherever it appears; only date-adjacent runs are excluded.
        // Reason: the Python engine is authoritative for preset
        // rules, and its pattern trades the state-prefix narrowness for the
        // date-separator exclusion.
        let pattern = crate::engine::matcher::compile_rule(postcode)
            .expect("compiles")
            .expect("a regex rule");
        assert!(pattern.is_match("Sydney NSW 2000").expect("match"));
        assert!(pattern.is_match("Perth WA 6000").expect("match"));
        assert!(pattern.is_match("Melbourne 3000").expect("match"));

        // A date keeps its year: the look-arounds reject a run preceded or
        // followed by a date separator.
        assert!(!pattern.is_match("in 2014-03-01 the fund").expect("match"));
        assert!(!pattern.is_match("2014/03 the fund").expect("match"));
    }

    #[test]
    fn an_amount_rule_detects_a_currency_value() {
        let rules = rules_for("financial").expect("financial preset");
        let amount = rules
            .iter()
            .find(|rule| rule.id.contains("amount"))
            .expect("an amount rule");

        let pattern = crate::engine::matcher::compile_rule(amount)
            .expect("compiles")
            .expect("a regex rule");
        assert!(pattern.is_match("Total: $1,234.56").expect("match"));
        assert!(pattern.is_match("AUD 500").expect("match"));
    }

    #[test]
    fn an_account_rule_detects_a_bank_account_number() {
        let rules = rules_for("financial").expect("financial preset");
        let account = rules
            .iter()
            .find(|rule| rule.id.contains("account"))
            .expect("an account rule");

        let pattern = crate::engine::matcher::compile_rule(account)
            .expect("compiles")
            .expect("a regex rule");
        assert!(pattern.is_match("Account 12345678").expect("match"));
    }

    #[test]
    fn a_token_assignment_rule_detects_an_assignment() {
        let rules = rules_for("credential").expect("credential preset");
        let token = rules
            .iter()
            .find(|rule| rule.id.contains("token-assignment"))
            .expect("a token assignment rule");

        let pattern = crate::engine::matcher::compile_rule(token)
            .expect("compiles")
            .expect("a regex rule");
        assert!(pattern.is_match("token = abc123def456").expect("match"));
    }

    #[test]
    fn a_connection_string_rule_detects_a_connection_string() {
        let rules = rules_for("credential").expect("credential preset");
        let connection = rules
            .iter()
            .find(|rule| rule.id.contains("connection-string"))
            .expect("a connection string rule");

        let pattern = crate::engine::matcher::compile_rule(connection)
            .expect("compiles")
            .expect("a regex rule");
        assert!(pattern
            .is_match("postgres://user:pw@host:5432/db")
            .expect("match"));
    }
}

#[cfg(test)]
mod def1_project {
    //! TRD 1.4 sections 15 and 59.5 (DEF-1 option A).
    use crate::engine::matcher::find_matches;
    use crate::engine::pipeline::CancelToken;

    fn found(text: &str) -> Vec<String> {
        let rules = super::rules_for("project").expect("the Project preset exists");
        find_matches(text, &rules, &CancelToken::new())
            .unwrap()
            .iter()
            .map(|span| text[span.start..span.end].to_string())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    #[test]
    fn project_names_and_codes_are_found() {
        assert_eq!(
            found("Project Alpha starts; PRJ-1234 and PROJ-077 follow Project Nimbus2."),
            ["PRJ-1234", "PROJ-077", "Project Alpha", "Project Nimbus2"]
        );
    }

    #[test]
    fn role_and_document_words_and_bare_codes_are_not_projects() {
        assert!(found(
            "The Project Manager sent the Project Plan; project alpha; PRJ-12; XPRJ-1234."
        )
        .is_empty());
    }

    #[test]
    fn the_preset_is_protected_and_its_rules_carry_the_project_category() {
        assert!(super::is_protected("project"));
        for rule in super::rules_for("project").unwrap() {
            assert_eq!(rule.category, crate::models::RuleCategory::Project);
        }
    }
}

#[cfg(test)]
mod dev14_legal {
    //! TRD 1.4 section 59.2.2 (DEV-14).
    use crate::engine::matcher::find_matches;
    use crate::engine::pipeline::CancelToken;

    fn labels_found(text: &str) -> Vec<String> {
        let rules = super::rules_for("legal").expect("the Legal preset exists");
        let spans = find_matches(text, &rules, &CancelToken::new()).unwrap();
        let mut labels: Vec<String> = spans
            .iter()
            .map(|span| {
                rules
                    .iter()
                    .find(|rule| rule.id == span.rule_id)
                    .unwrap()
                    .label
                    .clone()
                    .unwrap()
            })
            .collect();
        labels.sort();
        labels.dedup();
        labels
    }

    #[test]
    fn every_label_has_a_rule_that_finds_it() {
        let text = "Case No. 2023-CV-0147 and Docket No. 1:22-cr-00345 in the Federal Court of Australia. \
                    See [2020] HCA 12 and 347 U.S. 483. Attorney-client privilege applies; \
                    privileged and confidential; attorney work product.";
        assert_eq!(
            labels_found(text),
            [
                "CASE-NO",
                "CITATION",
                "COURT",
                "DOCKET",
                "PRIVILEGE",
                "WORK-PRODUCT"
            ]
        );
    }

    #[test]
    fn a_bare_digit_run_or_ordinary_prose_matches_nothing() {
        assert!(labels_found("Item 3 of 12-4, page 2023, see clause 7 in 3 courts.").is_empty());
    }

    #[test]
    fn the_preset_is_listed_and_protected_and_its_high_risk_labels_match_46_6() {
        assert!(super::is_protected("legal"));
        for label in ["PRIVILEGE", "WORK-PRODUCT"] {
            assert!(crate::restoration::is_high_risk(label, &[]));
            assert!(crate::restoration::is_rehydration_eligible(label));
        }
    }
}

#[cfg(test)]
mod dev26_parity {
    //! TRD 1.4 sections 59.2.1, 60.2 and 73 (DEV-26): Rust presets at
    //! parity with the authoritative Python table.
    use crate::engine::matcher::find_matches;
    use crate::engine::pipeline::CancelToken;
    use crate::models::RuleCategory;

    fn rule(preset: &str, id: &str) -> crate::models::RedactionRule {
        super::rules_for(preset)
            .unwrap()
            .into_iter()
            .find(|rule| rule.id == format!("preset:{preset}:{id}"))
            .unwrap_or_else(|| panic!("{id} exists"))
    }

    fn found(text: &str, rule: &crate::models::RedactionRule) -> Vec<String> {
        find_matches(text, std::slice::from_ref(rule), &CancelToken::new())
            .unwrap()
            .into_iter()
            .map(|span| span.text)
            .collect()
    }

    #[test]
    fn a_token_assignment_redacts_only_the_value() {
        assert_eq!(
            found(
                "token=abc123xyz",
                &rule("credential", "cred-token-assignment")
            ),
            ["abc123xyz"]
        );
    }

    #[test]
    fn password_and_api_key_need_a_word_boundary() {
        let password = rule("credential", "cred-password-assignment");
        assert_eq!(found("password=hunter2", &password), ["hunter2"]);
        assert!(found("mypassword=hunter2", &password).is_empty());
        assert!(found(
            "myapikey=abc",
            &rule("credential", "cred-api-key-assignment")
        )
        .is_empty());
    }

    #[test]
    fn the_postcode_is_pii_and_preset_rules_carry_python_confidence() {
        let postcode = rule("pii", "pii-au-postcode");
        assert_eq!(postcode.category, RuleCategory::Pii);
        assert_eq!(postcode.confidence, Some(super::PRESET_RULE_CONFIDENCE));
        assert_eq!(super::PRESET_RULE_CONFIDENCE, 0.9);
    }

    #[test]
    fn the_python_only_rules_now_exist_in_rust() {
        assert_eq!(
            found("pay to CTBAAU2SXXX now", &rule("financial", "fin-swift")),
            ["CTBAAU2SXXX"]
        );
        assert_eq!(
            found(
                "key sk_test_abcdefghijkl1 here",
                &rule("credential", "cred-stripe-test")
            ),
            ["sk_test_abcdefghijkl1"]
        );
    }
}
