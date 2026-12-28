//! The parts of `EN16931CodeLists` and its enums (en16931-basics 1.1.0) the converters use, as
//! that library behaves when asked.

pub const MISSING_VALUE_PLACEHOLDER: &str = "None";
pub const CREDITOR_REFERENCE_SCHEME_ID: &str = "SEPA";
pub const DOCUMENT_TYPE_CODE_ORIGINATOR_DOCUMENT: &str = "50";
pub const DOCUMENT_TYPE_CODE_OBJECT_DOCUMENT: &str = "130";
pub const DOCUMENT_TYPE_CODE_SUPPORTING_DOCUMENT: &str = "916";

/// `String.trim ()`: what is at most a space goes, a no-break space stays.
pub fn java_trim(s: &str) -> &str {
    s.trim_matches(|c| c <= ' ')
}

/// `isValidDocumentReferenceTypeCode`: 50 and 130.
pub fn is_valid_document_reference_type_code(code: Option<&str>) -> bool {
    matches!(code, Some("50") | Some("130"))
}

/// `EEN16931TaxSchemeCode.getFromUBLCodeEN2017OrNull (...).getCIICode ()`: `VAT` in any case and
/// between any spaces is VA, any other value FC.
pub fn tax_scheme_from_ubl_en2017(code: Option<&str>) -> Option<&'static str> {
    match code.map(java_trim) {
        None | Some("") => None,
        Some(c) if c.eq_ignore_ascii_case("VAT") => Some("VA"),
        Some(_) => Some("FC"),
    }
}

/// `mapTaxSchemeCodeCIIToUBL`.
pub fn map_tax_scheme_code_cii_to_ubl(code: Option<&str>) -> Option<String> {
    code.map(|c| match c {
        "VA" => "VAT".to_string(),
        "FC" => "LOC".to_string(),
        other => other.to_string(),
    })
}

/// `mapDueDateTypeCodeUBLToCII`.
pub fn map_due_date_type_code_ubl_to_cii(code: Option<&str>) -> Option<String> {
    code.map(|c| match c {
        "3" => "5".to_string(),
        "35" => "29".to_string(),
        "432" => "72".to_string(),
        other => other.to_string(),
    })
}

/// `mapDueDateTypeCodeCIIToUBL`.
pub fn map_due_date_type_code_cii_to_ubl(code: Option<&str>) -> Option<String> {
    code.map(|c| match c {
        "5" => "3".to_string(),
        "29" => "35".to_string(),
        "72" => "432".to_string(),
        other => other.to_string(),
    })
}

pub const INVOICE_TYPE_CODES: &[&str] = &[
    "71", "80", "82", "84", "102", "130", "202", "203", "204", "211", "218", "219", "295", "325", "326", "331", "380", "382", "383", "384", "385", "386",
    "387", "388", "389", "390", "393", "394", "395", "456", "457", "471", "472", "473", "500", "501", "527", "553", "575", "623", "633", "751", "780", "817",
    "870", "875", "876", "877", "935",
];

pub const CREDIT_NOTE_TYPE_CODES: &[&str] = &["81", "83", "261", "262", "296", "308", "381", "396", "420", "458", "502", "503", "532"];

pub fn is_invoice_type_code(code: Option<&str>) -> bool {
    code.is_some_and(|c| INVOICE_TYPE_CODES.contains(&c))
}

pub fn is_credit_note_type_code(code: Option<&str>) -> bool {
    code.is_some_and(|c| CREDIT_NOTE_TYPE_CODES.contains(&c))
}

pub fn is_payment_means_code_credit_transfer(code: Option<&str>) -> bool {
    matches!(code, Some("30") | Some("42") | Some("58"))
}

pub fn is_payment_means_code_payment_card(code: Option<&str>) -> bool {
    matches!(code, Some("48"))
}

pub fn is_payment_means_code_direct_debit(code: Option<&str>) -> bool {
    matches!(code, Some("49") | Some("59"))
}
