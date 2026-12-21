//! `PeppolIdentifierFactory`, `PeppolIdentifierHelper` and the code list managers of peppol-id.

use crate::codelists::{DOCUMENT_TYPES, PARTICIPANT_SCHEMES, PROCESSES};
use crate::State;

pub const MAX_IDENTIFIER_SCHEME_LENGTH: usize = 25;
pub const DOCUMENT_TYPE_SCHEME_BUSDOX_DOCID_QNS: &str = "busdox-docid-qns";
pub const DOCUMENT_TYPE_SCHEME_PEPPOL_DOCTYPE_WILDCARD: &str = "peppol-doctype-wildcard";
pub const MAX_DOCUMENT_TYPE_VALUE_LENGTH: usize = 500;
pub const PARTICIPANT_SCHEME_ISO6523_ACTORID_UPIS: &str = "iso6523-actorid-upis";
pub const MAX_PARTICIPANT_VALUE_LENGTH: usize = 4 + 1 + 130;
pub const DEFAULT_PROCESS_SCHEME: &str = "cenbii-procid-ubl";
pub const MAX_PROCESS_VALUE_LENGTH: usize = 200;
pub const PEPPOL_PINT_INDICATOR: &str = "##urn:peppol:pint:";

/// An identifier: scheme and value.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Identifier {
    pub scheme: String,
    pub value: String,
}

impl Identifier {
    /// `getURIEncoded ()`: `scheme::value`.
    pub fn uri_encoded(&self) -> String {
        format!("{}::{}", self.scheme, self.value)
    }
}

/// Java `String.length ()`.
fn java_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn is_forbidden_scheme_char(c: char) -> bool {
    matches!(c as u32, 9..=13 | 32 | 133 | 160)
}

/// `PeppolIdentifierHelper.isValidIdentifierScheme`.
pub fn is_valid_identifier_scheme(scheme: &str) -> bool {
    !scheme.is_empty() && !scheme.contains("::") && !scheme.chars().any(is_forbidden_scheme_char) && java_len(scheme) <= MAX_IDENTIFIER_SCHEME_LENGTH
}

fn is_latin1(s: &str) -> bool {
    s.chars().all(|c| (c as u32) <= 0xFF)
}

/// `isValidCustomizationIDBusdoxDocidQns` (Policy 17).
pub fn is_valid_customization_id_busdox(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(|c| c == '*' || is_forbidden_scheme_char(c))
}

/// `isValidCustomizationIDPeppolDoctypeWildcard`.
pub fn is_valid_customization_id_wildcard(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(is_forbidden_scheme_char)
}

/// The parts of a generic document type identifier value:
/// `<syntax specific id>##<customization id>::<version>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentTypeParts {
    pub syntax_specific_id: String,
    pub customization_id: String,
    pub version: String,
}

impl DocumentTypeParts {
    /// `PeppolGenericDocumentTypeIdentifierParts.extractFromString`.
    pub fn extract(value: &str) -> Option<DocumentTypeParts> {
        let (syntax, rest) = value.split_once("##")?;
        if syntax.is_empty() || rest.is_empty() {
            return None;
        }
        let last = rest.rfind("::")?;
        let (customization, version) = (&rest[..last], &rest[last + 2..]);
        if customization.is_empty() || version.is_empty() {
            return None;
        }
        Some(DocumentTypeParts { syntax_specific_id: syntax.into(), customization_id: customization.into(), version: version.into() })
    }

    /// `getAsDocumentTypeIdentifierValue ()`.
    pub fn value(&self) -> String {
        format!("{}##{}::{}", self.syntax_specific_id, self.customization_id, self.version)
    }
}

/// `isDocumentTypeIdentifierValueValid` in strict mode.
pub fn is_document_type_value_valid(scheme: &str, value: &str) -> bool {
    let len = java_len(value);
    if len == 0 || len > MAX_DOCUMENT_TYPE_VALUE_LENGTH || !is_latin1(value) {
        return false;
    }
    let Some(parts) = DocumentTypeParts::extract(value) else { return false };
    match scheme {
        DOCUMENT_TYPE_SCHEME_BUSDOX_DOCID_QNS => is_valid_customization_id_busdox(&parts.customization_id),
        DOCUMENT_TYPE_SCHEME_PEPPOL_DOCTYPE_WILDCARD => is_valid_customization_id_wildcard(&parts.customization_id),
        _ => true,
    }
}

/// `createDocumentTypeIdentifier (scheme, value)`: `None` where either part is not valid.
pub fn create_document_type(scheme: &str, value: &str) -> Option<Identifier> {
    if scheme.is_empty() || value.is_empty() {
        return None;
    }
    (is_valid_identifier_scheme(scheme) && is_document_type_value_valid(scheme, value))
        .then(|| Identifier { scheme: scheme.into(), value: value.into() })
}

/// `isParticipantIdentifierSchemeValid`.
pub fn is_participant_scheme_valid(scheme: &str) -> bool {
    if !is_valid_identifier_scheme(scheme) {
        return false;
    }
    // [a-z0-9]+-[a-z0-9]+-[a-z0-9]+ on the lower-cased scheme.
    let lower = scheme.to_lowercase();
    let parts: Vec<&str> = lower.split('-').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

fn is_valid_pid_value_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~')
}

/// `isParticipantIdentifierValueValid` in strict mode.
pub fn is_participant_value_valid(scheme: &str, value: &str) -> bool {
    let chars: Vec<u16> = value.encode_utf16().collect();
    let len = chars.len();
    if len == 0 || len > MAX_PARTICIPANT_VALUE_LENGTH {
        return false;
    }
    if scheme == PARTICIPANT_SCHEME_ISO6523_ACTORID_UPIS {
        if len < 6 {
            return false;
        }
        // Java's Character.isDigit also takes the decimal digits of other scripts; Peppol codes are
        // ASCII, and only those are taken here.
        let digit = |u: u16| (b'0' as u16..=b'9' as u16).contains(&u);
        if !(0..4).all(|i| digit(chars[i])) || chars[4] != ':' as u16 {
            return false;
        }
        if !chars[5..].iter().all(|&u| char::from_u32(u as u32).is_some_and(is_valid_pid_value_char)) {
            return false;
        }
    }
    true
}

/// `createParticipantIdentifierWithDefaultScheme`: `iso6523-actorid-upis`, value lower-cased.
pub fn create_participant_with_default_scheme(value: &str) -> Option<Identifier> {
    let scheme = PARTICIPANT_SCHEME_ISO6523_ACTORID_UPIS;
    if is_participant_scheme_valid(scheme) && is_participant_value_valid(scheme, value) && !value.is_empty() {
        Some(Identifier { scheme: scheme.into(), value: value.to_lowercase() })
    } else {
        None
    }
}

/// `isProcessIdentifierValueValid`.
pub fn is_process_value_valid(value: &str) -> bool {
    let len = java_len(value);
    len > 0 && len <= MAX_PROCESS_VALUE_LENGTH && is_latin1(value) && !value.chars().any(java_whitespace)
}

fn java_whitespace(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{001C}'..='\u{001F}')
        || (c.is_whitespace() && !matches!(c, '\u{00A0}' | '\u{2007}' | '\u{202F}' | '\u{0085}'))
}

/// A participant identifier scheme of the Peppol code list.
#[derive(Debug, Clone, Copy)]
pub struct ParticipantScheme {
    pub iso6523: &'static str,
    pub scheme_id: &'static str,
    pub name: &'static str,
    pub state: State,
    /// `yyyy-mm-dd`, or empty.
    pub removal_date: &'static str,
}

/// `PeppolParticipantIdentifierSchemeManager.getSchemeOfISO6523Code`.
pub fn scheme_of_iso6523(code: &str) -> Option<ParticipantScheme> {
    if code.is_empty() {
        return None;
    }
    PARTICIPANT_SCHEMES.iter().find(|s| s.0.eq_ignore_ascii_case(code)).map(|s| ParticipantScheme {
        iso6523: s.0,
        scheme_id: s.1,
        name: s.2,
        state: s.3,
        removal_date: s.4,
    })
}

/// A document type of the Peppol code list.
#[derive(Debug, Clone, Copy)]
pub struct PredefinedDocumentType {
    pub id: &'static str,
    pub common_name: &'static str,
    pub state: State,
    pub is_abstract: bool,
    pub processes: &'static [&'static str],
}

/// `PredefinedDocumentTypeIdentifierManager.getDocumentTypeIdentifierOfID` (case sensitive).
pub fn predefined_document_type(id: &str) -> Option<PredefinedDocumentType> {
    DOCUMENT_TYPES.iter().find(|d| d.0 == id).map(|d| PredefinedDocumentType { id: d.0, common_name: d.1, state: d.2, is_abstract: d.3, processes: d.4 })
}

/// `PredefinedProcessIdentifierManager.getProcessIdentifierOfID`: the state of a known process.
pub fn predefined_process_state(id: &str) -> Option<State> {
    if id.is_empty() {
        return None;
    }
    let real = if id.contains("::") { id.to_string() } else { format!("{DEFAULT_PROCESS_SCHEME}::{id}") };
    PROCESSES.iter().find(|p| p.0 == real).map(|p| p.1)
}
