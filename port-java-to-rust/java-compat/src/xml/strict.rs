//! The checks Java's XML parser makes and [`super::decode`] and roxmltree do not. The editor opens a file that
//! fails them, for that is where it gets repaired; nothing judges, converts, draws or saves it as an invoice.
//!
//! What Java takes is recorded in tools/rule-parity (parsing.tsv and encodings.tsv).

use super::ByteOrderMark;

/// The encoding names Java's parser takes for bytes that start like ASCII. In upper case and sorted.
const NAMES: &str = "\
ANSI-1251 ANSI_X3.4-1968 ANSI_X3.4-1986 ARABIC ASCII ASCII7 ASMO-708 BIG5 BIG5-HKSCS BIG5-HKSCS-2001 BIG5HK BIG5HK-2001 BIG5HKSCS BIG5HKSCS-2001 \
BIG5_HKSCS BIG5_HKSCS_2001 BIG5_SOLARIS CCSID00858 CESU-8 CESU8 CNS11643 CP-AR CP-GR CP-IS CP00858 CP1006 CP1046 CP1089 CP1098 CP1124 CP1129 CP1250 \
CP1251 CP1252 CP1253 CP1254 CP1255 CP1256 CP1257 CP1258 CP1381 CP1383 CP29626C CP33722 CP367 CP437 CP50220 CP50221 CP5346 CP5347 CP5348 CP5349 CP5350 \
CP5353 CP737 CP775 CP813 CP819 CP850 CP852 CP855 CP856 CP857 CP858 CP860 CP861 CP862 CP863 CP864 CP865 CP866 CP868 CP869 CP874 CP912 CP913 CP914 \
CP915 CP916 CP920 CP921 CP922 CP923 CP932 CP936 CP942 CP942C CP943 CP943C CP948 CP949 CP949C CP950 CP964 CP970 CPEUCCN CSASCII CSBIG5 CSCESU-8 \
CSEUCKR CSEUCPKDFMTJAPANESE CSGB2312 CSHALFWIDTHKATAKANA CSIBM855 CSIBM857 CSIBM860 CSIBM861 CSIBM862 CSIBM863 CSIBM864 CSIBM865 CSIBM866 CSIBM868 \
CSIBM869 CSISO13JISC6220JP CSISO153GOST1976874 CSISO2022CN CSISO2022JP CSISO2022JP2 CSISO2022KR CSISO885915 CSISO885916 CSISOLATIN0 CSISOLATIN1 \
CSISOLATIN2 CSISOLATIN3 CSISOLATIN4 CSISOLATIN5 CSISOLATIN9 CSISOLATINARABIC CSISOLATINCYRILLIC CSISOLATINGREEK CSISOLATINHEBREW CSJISENCODING \
CSKOI8R CSKSC56011987 CSPC775BALTIC CSPC850MULTILINGUAL CSPC862LATINHEBREW CSPC8CODEPAGE437 CSPCP852 CSPCP855 CSSHIFTJIS CSWINDOWS31J CYRILLIC \
ECMA-114 ECMA-118 ELOT_928 EUC-CN EUC-JP EUC-JP-LINUX EUC-KR EUC-TW EUCCN EUCJIS EUCJP EUCJP-OPEN EUCKR EUCTW EUC_CN EUC_JP EUC_JP_LINUX \
EUC_JP_SOLARIS EUC_KR EUC_TW EXTENDED_UNIX_CODE_PACKED_FORMAT_FOR_JAPANESE GB18030 GB18030-2022 GB2312 GB2312-1980 GB2312-80 GBK GREEK GREEK8 HEBREW \
IBM-1006 IBM-1046 IBM-1089 IBM-1098 IBM-1124 IBM-1129 IBM-1252 IBM-1381 IBM-1383 IBM-29626C IBM-33722 IBM-33722_VASCII_VPUA IBM-367 IBM-437 IBM-5050 \
IBM-737 IBM-775 IBM-813 IBM-819 IBM-850 IBM-852 IBM-855 IBM-856 IBM-857 IBM-858 IBM-860 IBM-861 IBM-862 IBM-863 IBM-864 IBM-865 IBM-866 IBM-868 \
IBM-869 IBM-874 IBM-912 IBM-913 IBM-914 IBM-915 IBM-916 IBM-920 IBM-921 IBM-922 IBM-923 IBM-932 IBM-942 IBM-942C IBM-943 IBM-943C IBM-948 IBM-949 \
IBM-949C IBM-950 IBM-964 IBM-970 IBM-EUCCN IBM-EUCJP IBM-EUCKR IBM-EUCTW IBM00858 IBM1006 IBM1046 IBM1089 IBM1098 IBM1124 IBM1129 IBM1252 IBM1381 \
IBM1383 IBM29626C IBM33722 IBM367 IBM437 IBM737 IBM775 IBM813 IBM819 IBM850 IBM852 IBM855 IBM856 IBM857 IBM858 IBM860 IBM861 IBM862 IBM863 IBM864 \
IBM865 IBM866 IBM868 IBM869 IBM874 IBM912 IBM913 IBM914 IBM915 IBM916 IBM920 IBM921 IBM922 IBM923 IBM932 IBM942 IBM942C IBM943 IBM943C IBM948 IBM949 \
IBM949C IBM950 IBM964 IBM970 IBMEUCCN ISCII ISCII91 ISO-2022-CN ISO-2022-CN-CNS ISO-2022-CN-GB ISO-2022-JP ISO-2022-JP-2 ISO-2022-KR ISO-8859-1 \
ISO-8859-11 ISO-8859-13 ISO-8859-15 ISO-8859-16 ISO-8859-2 ISO-8859-3 ISO-8859-4 ISO-8859-5 ISO-8859-6 ISO-8859-7 ISO-8859-8 ISO-8859-8-I ISO-8859-9 \
ISO-IR-100 ISO-IR-101 ISO-IR-109 ISO-IR-110 ISO-IR-126 ISO-IR-127 ISO-IR-138 ISO-IR-144 ISO-IR-148 ISO-IR-149 ISO-IR-153 ISO-IR-226 ISO-IR-6 \
ISO2022CN ISO2022CN_CNS ISO2022CN_GB ISO2022JP ISO2022JP2 ISO2022KR ISO646-US ISO8859-1 ISO8859-13 ISO8859-15 ISO8859-2 ISO8859-3 ISO8859-4 ISO8859-5 \
ISO8859-6 ISO8859-7 ISO8859-8 ISO8859-9 ISO8859_1 ISO8859_11 ISO8859_13 ISO8859_15 ISO8859_15_FDIS ISO8859_16 ISO8859_2 ISO8859_3 ISO8859_4 ISO8859_5 \
ISO8859_6 ISO8859_7 ISO8859_8 ISO8859_9 ISO_8859-1 ISO_8859-13 ISO_8859-15 ISO_8859-16 ISO_8859-2 ISO_8859-3 ISO_8859-4 ISO_8859-5 ISO_8859-6 \
ISO_8859-7 ISO_8859-8 ISO_8859-9 ISO_8859_1 JIS JIS0201 JISAUTODETECT JIS_ENCODING JIS_X0201 JOHAB KOI8 KOI8-R KOI8-U KOI8_R KOI8_U KOREAN KSC5601 \
KSC5601-1987 KSC5601-1992 KSC5601_1987 KSC5601_1992 KSC_5601 KS_C_5601-1987 KS_C_5601-1989 L1 L10 L2 L3 L4 L5 L9 LATIN-9 LATIN0 LATIN1 LATIN10 LATIN2 \
LATIN3 LATIN4 LATIN5 LATIN9 MACARABIC MACCENTRALEUROPE MACCROATIAN MACCYRILLIC MACGREEK MACHEBREW MACICELAND MACROMAN MACROMANIA MACTHAI MACTURKISH \
MACUKRAINE MS-874 MS1361 MS50220 MS50221 MS874 MS932 MS932-0213 MS932_0213 MS936 MS949 MS950 MS950_HKSCS MS950_HKSCS_XP MS_936 MS_949 MS_KANJI PCK \
SHIFT-JIS SHIFT_JIS SJIS SJIS-0213 SJIS_0213 ST_SEV_358-88 SUN_EU_GREEK TIS-620 TIS620 TIS620.2533 UNICODE-1-1-UTF-8 US US-ASCII UTF-8 UTF8 \
WINDOWS-1250 WINDOWS-1251 WINDOWS-1252 WINDOWS-1253 WINDOWS-1254 WINDOWS-1255 WINDOWS-1256 WINDOWS-1257 WINDOWS-1258 WINDOWS-31J WINDOWS-437 \
WINDOWS-874 WINDOWS-932 WINDOWS-932-0213 WINDOWS-936 WINDOWS-949 WINDOWS-950 WINDOWS-ISO2022JP WINDOWS949 X-BIG5-HKSCS-2001 X-BIG5-SOLARIS X-EUC-CN \
X-EUC-JP X-EUC-JP-LINUX X-EUC-TW X-EUCJP X-EUCJP-OPEN X-IBM1006 X-IBM1046 X-IBM1098 X-IBM1124 X-IBM1129 X-IBM1381 X-IBM1383 X-IBM29626C X-IBM33722 \
X-IBM737 X-IBM856 X-IBM874 X-IBM921 X-IBM922 X-IBM932 X-IBM942 X-IBM942C X-IBM943 X-IBM943C X-IBM948 X-IBM949 X-IBM949C X-IBM950 X-IBM964 X-IBM970 \
X-ISCII91 X-ISO-2022-CN-CNS X-ISO-2022-CN-GB X-ISO-8859-11 X-JISAUTODETECT X-JOHAB X-MACARABIC X-MACCENTRALEUROPE X-MACCROATIAN X-MACCYRILLIC \
X-MACGREEK X-MACHEBREW X-MACICELAND X-MACROMAN X-MACROMANIA X-MACTHAI X-MACTURKISH X-MACUKRAINE X-MS932_0213 X-MS950-HKSCS X-MS950-HKSCS-XP \
X-MSWIN-936 X-PCK X-SJIS X-SJIS_0213 X-WINDOWS-50220 X-WINDOWS-50221 X-WINDOWS-874 X-WINDOWS-949 X-WINDOWS-950 X-WINDOWS-ISO2022JP X0201";

/// The names of plain ASCII, where a byte above 7F is an error. Java replaces what other encodings do not have.
const ASCII: [&str; 11] = ["ANSI_X3.4-1968", "ANSI_X3.4-1986", "ASCII", "CP367", "CSASCII", "IBM-367", "IBM367", "ISO-IR-6", "ISO646-US", "US", "US-ASCII"];
/// The names that fit a file with the byte order mark of UTF-16, whatever the order of its bytes.
const UTF16: [&str; 2] = ["ISO-10646-UCS-2", "UTF-16"];
const UTF16_LE: [&str; 6] = ["UNICODELITTLE", "UNICODELITTLEUNMARKED", "UTF-16LE", "UTF_16LE", "X-UTF-16LE", "X-UTF-16LE-BOM"];
const UTF16_BE: [&str; 8] = ["UNICODE", "UNICODEBIG", "UNICODEBIGUNMARKED", "UTF-16BE", "UTF16", "UTF_16", "UTF_16BE", "X-UTF-16BE"];

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

#[derive(Default)]
struct Declaration<'a> {
    version: &'a str,
    encoding: Option<&'a str>,
}

/// Reads the XML declaration of `text`, if it has one.
fn declaration(text: &str) -> Result<Declaration<'_>, String> {
    let Some(mut rest) = text.strip_prefix("<?xml").filter(|r| r.starts_with(|c| is_space(c) || c == '?')) else {
        return Ok(Declaration::default());
    };
    let (mut found, mut before) = (Declaration::default(), "");
    loop {
        let trimmed = rest.trim_start_matches(is_space);
        let spaced = trimmed.len() < rest.len();
        rest = trimmed;
        if let Some(end) = rest.strip_prefix('?') {
            return match (end.starts_with('>'), before) {
                (false, _) => Err("The XML declaration must end with \"?>\".".into()),
                (_, "") => Err("The version is required in the XML declaration.".into()),
                _ => Ok(found),
            };
        }
        let Some(name) = ["version", "encoding", "standalone"].into_iter().find(|n| rest.starts_with(n)) else {
            return Err("The XML declaration can hold only a version, an encoding and \"standalone\".".into());
        };
        match (before, name) {
            ("", "version") | ("version", "encoding" | "standalone") | ("encoding", "standalone") => {}
            ("", _) => return Err("The version is required in the XML declaration.".into()),
            _ => return Err(format!("\"{name}\" is not in its place in the XML declaration.")),
        }
        if !spaced {
            return Err(format!("White space is required before \"{name}\" in the XML declaration."));
        }
        let value = rest[name.len()..].trim_start_matches(is_space).strip_prefix('=').map(|r| r.trim_start_matches(is_space));
        let quoted = value.and_then(|v| {
            let quote = v.chars().next().filter(|q| matches!(q, '"' | '\''))?;
            v[1..].split_once(quote)
        });
        let Some((value, after)) = quoted else {
            return Err(format!("The value of \"{name}\" in the XML declaration must be a quoted string."));
        };
        match name {
            "version" if !matches!(value, "1.0" | "1.1") => return Err(format!("XML version \"{value}\" is not supported, only XML 1.0 is supported.")),
            "version" => found.version = value,
            "encoding" => found.encoding = Some(value),
            _ if !matches!(value, "yes" | "no") => {
                return Err(format!("The standalone document declaration value must be \"yes\" or \"no\", not \"{value}\"."));
            }
            _ => {}
        }
        (before, rest) = (name, after);
    }
}

/// Checks a document that comes as text.
pub(super) fn check_text(text: &str) -> Result<(), String> {
    if text.starts_with('\u{feff}') {
        return Err("Content is not allowed in prolog.".into());
    }
    check_version(text).map(|_| ())
}

fn check_version(text: &str) -> Result<Declaration<'_>, String> {
    let declaration = declaration(text)?;
    if declaration.version == "1.1"
        && let Some(c) = text.chars().find(|c| matches!(c, '\u{7f}'..='\u{84}' | '\u{86}'..='\u{9f}'))
    {
        return Err(format!("An invalid XML character (Unicode: 0x{:x}) was found in the document.", c as u32));
    }
    Ok(declaration)
}

/// Checks the bytes of a document and its declaration. `text` is what [`super::decode`] made of `bytes`.
pub(super) fn check_source(bytes: &[u8], text: &str) -> Result<(), String> {
    let mark = ByteOrderMark::of(bytes);
    if text.starts_with('\u{feff}') {
        return Err("The file starts with more than one byte order mark.".into());
    }
    if mark.is_utf16() && bytes.len() % 2 == 1 {
        return Err("The file is UTF-16 and ends in the middle of a character.".into());
    }
    let declaration = check_version(text)?;
    let Some(encoding) = declaration.encoding else { return Ok(()) };
    let name = encoding.to_ascii_uppercase();
    let has = |names: &[&str]| names.contains(&name.as_str());
    let is_eight_bit = NAMES.split(' ').any(|n| n == name);
    let fits = match mark {
        ByteOrderMark::None | ByteOrderMark::Utf8 => is_eight_bit,
        ByteOrderMark::Utf16Le | ByteOrderMark::NoneUtf16Le => has(&UTF16) || has(&UTF16_LE),
        ByteOrderMark::Utf16Be | ByteOrderMark::NoneUtf16Be => has(&UTF16) || has(&UTF16_BE),
    };
    if !fits {
        return Err(if is_eight_bit || has(&UTF16) || has(&UTF16_LE) || has(&UTF16_BE) {
            let actual = match mark {
                ByteOrderMark::Utf16Le | ByteOrderMark::NoneUtf16Le => "UTF-16 LE",
                ByteOrderMark::Utf16Be | ByteOrderMark::NoneUtf16Be => "UTF-16 BE",
                _ => "not UTF-16",
            };
            format!("The XML declares the encoding \"{encoding}\", but the file is {actual}.")
        } else {
            format!("Invalid encoding name \"{encoding}\".")
        });
    }
    if has(&ASCII)
        && let Some(byte) = bytes.iter().skip(if mark == ByteOrderMark::Utf8 { 3 } else { 0 }).find(|b| !b.is_ascii())
    {
        return Err(format!("Byte \"{byte}\" is not a member of the (7-bit) ASCII character set."));
    }
    Ok(())
}

/// The limits JDK 25 sets on a document: `jdk.xml.maxXMLNameLimit`, of names and of namespaces alike,
/// `jdk.xml.elementAttributeLimit` and `jdk.xml.maxGeneralEntitySizeLimit`, which counts references like "&amp;".
const MAX_NAME: usize = 1000;
const MAX_ATTRIBUTES: usize = 200;
const MAX_REFERENCES: usize = 100_000;

fn check_limits(doc: &roxmltree::Document<'_>, text: &str) -> Result<(), String> {
    let fits = |what: &str, name: &str| {
        if name.len() > MAX_NAME && name.encode_utf16().count() > MAX_NAME {
            let start: String = name.chars().take(40).collect();
            return Err(format!("The {what} \"{start}…\" is longer than {MAX_NAME} characters."));
        }
        Ok(())
    };
    for node in doc.descendants() {
        if let Some(pi) = node.pi() {
            fits("name", pi.target)?;
        }
        // Whatever breaks a limit makes the start tag longer than that.
        if !node.is_element() || text.len() - node.range().start <= MAX_NAME {
            continue;
        }
        let start = start_tag(&text[node.range().start + 1..]);
        if start.len() < MAX_NAME {
            continue;
        }
        fits("name", node.tag_name().name())?;
        for attribute in node.attributes() {
            fits("name", attribute.name())?;
        }
        // The declarations of namespaces count too, and roxmltree keeps none.
        if attribute_names(start).count() > MAX_ATTRIBUTES {
            return Err(format!("Element \"{}\" has more than {MAX_ATTRIBUTES} attributes.", node.tag_name().name()));
        }
        for namespace in node.namespaces() {
            fits("name", namespace.name().unwrap_or(""))?;
            fits("namespace", namespace.uri())?;
        }
    }
    if named_references(text) > MAX_REFERENCES {
        return Err(format!("The document has more than {MAX_REFERENCES} references such as \"&amp;\"."));
    }
    Ok(())
}

/// How many references by name, such as "&amp;", the text and the attributes have.
fn named_references(text: &str) -> usize {
    if text.matches('&').count() <= MAX_REFERENCES {
        return 0;
    }
    let (mut rest, mut found) = (text, 0);
    while let Some(at) = rest.find(['&', '<']) {
        rest = &rest[at..];
        let end = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")].into_iter().find(|(start, _)| rest.starts_with(start));
        match end {
            Some((start, end)) => rest = rest[start.len()..].split_once(end).map_or("", |(_, after)| after),
            None => {
                found += usize::from(rest.starts_with('&') && !rest.starts_with("&#"));
                rest = &rest[1..];
            }
        }
    }
    found
}

/// The names of the attributes and namespace declarations of a start tag, without its "<".
fn attribute_names(tag: &str) -> impl Iterator<Item = &str> {
    let mut rest = tag.split_once(is_space).map_or("", |(_, rest)| rest);
    std::iter::from_fn(move || {
        let (name, value) = rest.split_once('=')?;
        let value = value.trim_start_matches(is_space);
        let quote = value.chars().next()?;
        rest = value[1..].split_once(quote)?.1;
        Some(name.trim_matches(is_space))
    })
}

/// Checks the names, the namespaces and the processing instructions of a document parsed from `text`.
pub(super) fn check_parsed(doc: &roxmltree::Document<'_>, text: &str) -> Result<(), String> {
    check_limits(doc, text)?;
    let is_one_one = declaration(text).is_ok_and(|d| d.version == "1.1");
    // Few documents have any of these, so that most are not gone through.
    let has_other_names = !is_one_one && !text.is_ascii();
    let has_empty =
        text.contains("=\"\"") || text.contains("=''") || text.contains("= ") || text.contains("=\n") || text.contains("=\r") || text.contains("=\t");
    let has_instructions = text.match_indices("<?").nth(usize::from(text.starts_with("<?xml"))).is_some();
    let has_xml_prefix = text.contains("xmlns:xml");
    if !(has_other_names || has_empty || has_xml_prefix || has_instructions) {
        return Ok(());
    }
    let check_name = |name: &str| if has_other_names && !is_name(name) { Err(format!("\"{name}\" is not a name in XML 1.0.")) } else { Ok(()) };
    let unbound = |name: &str, namespace: Option<&str>| match name.split_once(':') {
        Some((prefix, _)) if namespace.unwrap_or("").is_empty() => Err(format!("The prefix \"{prefix}\" for \"{name}\" is not bound.")),
        _ => Ok(()),
    };
    for node in doc.descendants() {
        if let Some(pi) = node.pi() {
            let after = &text[node.range()][2 + pi.target.len()..];
            // XML 1.1 has two more line breaks.
            if !after.starts_with("?>") && !after.starts_with(is_space) && !(is_one_one && after.starts_with(['\u{85}', '\u{2028}'])) {
                return Err("White space is required between the processing instruction target and data.".into());
            }
            check_name(pi.target)?;
        }
        if !node.is_element() {
            continue;
        }
        let start = &text[node.range()][1..];
        let name = &start[..start.find(|c| is_space(c) || matches!(c, '/' | '>')).unwrap_or(start.len())];
        check_name(name)?;
        unbound(name, node.tag_name().namespace())?;
        for attribute in node.attributes() {
            let name = &text[attribute.range_qname()];
            check_name(name)?;
            unbound(name, attribute.namespace())?;
        }
        let tag = start_tag(start);
        if !tag.contains("xmlns") {
            continue;
        }
        // roxmltree looks for the same name twice, but not for this one.
        if has_xml_prefix && attribute_names(tag).filter(|n| *n == "xmlns:xml").count() > 1 {
            return Err("Attribute \"xmlns:xml\" was already specified for the element.".into());
        }
        for namespace in node.namespaces() {
            let Some(prefix) = namespace.name() else { continue };
            if prefix == "xmlns" {
                return Err("The prefix \"xmlns\" cannot be bound to any namespace explicitly.".into());
            }
            if namespace.uri().is_empty() && !is_one_one {
                return Err(format!("The value of the attribute \"xmlns:{prefix}\" is invalid. Prefixed namespace bindings may not be empty."));
            }
            check_name(prefix)?;
        }
    }
    Ok(())
}

/// The start tag that `text` begins with, after its "<": up to the first ">" that no quotes hold.
fn start_tag(text: &str) -> &str {
    let mut quote = None;
    let end = text.bytes().position(|b| match quote {
        Some(q) => {
            if b == q {
                quote = None;
            }
            false
        }
        None => {
            if matches!(b, b'"' | b'\'') {
                quote = Some(b);
            }
            b == b'>'
        }
    });
    &text[..end.unwrap_or(text.len())]
}

/// Whether every part of `name` is one in the XML 1.0 that Java's parser goes by, its fourth edition: the fifth
/// allows more letters. The ASCII ones are the same in both, and roxmltree has looked at them.
fn is_name(name: &str) -> bool {
    use super::names::{is_name_char, is_name_start};
    name.split(':').all(|part| part.chars().enumerate().all(|(i, c)| c.is_ascii() || if i == 0 { is_name_start(c) } else { is_name_char(c) }))
}
