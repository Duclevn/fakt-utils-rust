//! Stable Java FacturxException codes and the original CLI diagnostic.
use std::fmt;

macro_rules! codes {
    ($($code:ident),+ $(,)?) => {
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub enum MessageCode { $($code),+ }

        impl MessageCode {
            pub const ALL: &'static [Self] = &[$(Self::$code),+];

            pub const fn name(self) -> &'static str {
                match self { $(Self::$code => stringify!($code)),+ }
            }
        }
    };
}

// Java UNSPECIFIED is represented by None.
codes! {
    PDF_LIMIT, SAVE_CII, NOT_UBL, PINT_TO_CII, UBL_REJECTED, CII_MISSING, TO_CII, FACTURX_PROFILE,
    CONVERSION_LOSS, LINE_REFERENCE, MULTIPLE_REFERENCES, XRECHNUNG_PROFILE, NOT_INVOICE, SAVE_UBL,
    NOT_CII, UBL_MISSING, XML_LIMIT, TO_UBL, UBL_ERRORS, UNSUPPORTED_UBL, NO_LINES, UBL_SCHEMA,
    CTC_CLEANUP, OUTPUT_NAME, XML_VALIDATION, EMBEDDED_MISSING, PDF_VALIDATION, OVERWRITE_PDF,
    RECOVERY_SOURCE, READ_SIGNED, RECOVERY_FORMAT, RECOVERY_TARGET, RECOVERY_UNSIGNED, NO_PARENT,
    SAVE_UNSIGNED, INSPECT_SIGNATURES, BUILD_PDF, REMOVE_SIGNATURES, NO_ATTACHMENT, REEXPORT,
    EXTRACT_XML, READ_ATTACHMENTS, NORMALIZE_ATTACHMENTS, REPLACE_PDF, READ_PDF, PAGE_LIMIT,
    PAGE_COUNT, NO_INVOICE, FILE_MISSING, SOURCE_LIMIT, XML_REQUIRED, NO_VISUALIZATION,
    VISUALIZATION, ANONYMIZE_UBL, XRECHNUNG_VALIDATION, SAVE_TARGET, REPLACE_FILE, INPUT_FORMAT,
    OPEN_INVOICE, VALIDATOR_REQUIRED, NO_REPORT, OVERWRITE_XML, SAVE_XML, READ_XML, PARTICIPANT_ID,
    PARTICIPANT_SCHEME, INACTIVE_SCHEME, INVALID_SCHEME, PARTICIPANT_FORMAT, TEST_FORMAT,
    TEST_PROCESS, TEST_LINES, TEST_ADJUSTMENT, TEST_DISCOUNT, TEST_NUMBER, TEST_DATE, TEST_RATE,
    TEST_AMOUNT, TEST_DESCRIPTION, ANONYMIZE_FORMAT, ANONYMIZE, ANONYMIZE_RESULT,
    IDENTITY_RETAINED, RULES_MISSING, RULES_LOAD, ANONYMIZE_READ, MALFORMED_XML, FORMAT_XML,
    CREATE_XML, NORMALIZE_XML, THEME_MISSING, THEME_READ,
}

#[derive(Clone, Debug)]
pub struct CoreMessage {
    pub code: Option<MessageCode>,
    /// Values inserted into the English diagnostic, in display order.
    pub params: Vec<String>,
    pub text: String,
}

impl fmt::Display for CoreMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl From<String> for CoreMessage {
    fn from(text: String) -> Self {
        Self {
            code: None,
            params: Vec::new(),
            text,
        }
    }
}

impl From<&str> for CoreMessage {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl crate::FaktError {
    pub(crate) fn coded(code: MessageCode, text: String, params: Vec<String>) -> Self {
        Self::Facturx(CoreMessage {
            code: Some(code),
            text,
            params,
        })
    }

    /// Java FacturxException.Code, absent for UNSPECIFIED and unrelated errors.
    pub fn code(&self) -> Option<MessageCode> {
        match self {
            Self::Facturx(m) => m.code,
            _ => None,
        }
    }

    /// Diagnostic arguments in display order. Uncoded errors have no arguments.
    pub fn params(&self) -> &[String] {
        match self {
            Self::Facturx(m) => &m.params,
            _ => &[],
        }
    }
}

// Evaluate each argument once, including potentially expensive validator diagnostics.
macro_rules! facturx {
    ($code:ident, $text:expr $(,)?) => {
        $crate::FaktError::coded($crate::MessageCode::$code, $text.into(), Vec::new())
    };
    ($code:ident, $fmt:literal, $a:expr $(,)?) => {{
        let a = ($a).to_string();
        $crate::FaktError::coded($crate::MessageCode::$code, format!($fmt, a), vec![a])
    }};
    ($code:ident, $fmt:literal, $a:expr, $b:expr $(,)?) => {{
        let (a, b) = (($a).to_string(), ($b).to_string());
        $crate::FaktError::coded($crate::MessageCode::$code, format!($fmt, a, b), vec![a, b])
    }};
}
