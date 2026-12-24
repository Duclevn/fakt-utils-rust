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
const ASCII: [&str; 11] =
    ["ANSI_X3.4-1968", "ANSI_X3.4-1986", "ASCII", "CP367", "CSASCII", "IBM-367", "IBM367", "ISO-IR-6", "ISO646-US", "US", "US-ASCII"];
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

/// Checks the bytes of a document and its declaration. `text` is what [`super::decode`] made of `bytes`.
pub(super) fn check_source(bytes: &[u8], text: &str) -> Result<(), String> {
    let mark = ByteOrderMark::of(bytes);
    if text.starts_with('\u{feff}') {
        return Err("The file starts with more than one byte order mark.".into());
    }
    let is_utf16 = matches!(mark, ByteOrderMark::Utf16Le | ByteOrderMark::Utf16Be);
    if is_utf16 && bytes.len() % 2 == 1 {
        return Err("The file is UTF-16 and ends in the middle of a character.".into());
    }
    let declaration = declaration(text)?;
    if declaration.version == "1.1"
        && let Some(c) = text.chars().find(|c| matches!(c, '\u{7f}'..='\u{84}' | '\u{86}'..='\u{9f}'))
    {
        return Err(format!("An invalid XML character (Unicode: 0x{:x}) was found in the document.", c as u32));
    }
    let Some(encoding) = declaration.encoding else { return Ok(()) };
    let name = encoding.to_ascii_uppercase();
    let has = |names: &[&str]| names.contains(&name.as_str());
    let is_eight_bit = NAMES.split(' ').any(|n| n == name);
    let fits = match mark {
        ByteOrderMark::None | ByteOrderMark::Utf8 => is_eight_bit,
        ByteOrderMark::Utf16Le => has(&UTF16) || has(&UTF16_LE),
        ByteOrderMark::Utf16Be => has(&UTF16) || has(&UTF16_BE),
    };
    if !fits {
        return Err(if is_eight_bit || has(&UTF16) || has(&UTF16_LE) || has(&UTF16_BE) {
            let actual = match mark {
                ByteOrderMark::Utf16Le => "UTF-16 LE",
                ByteOrderMark::Utf16Be => "UTF-16 BE",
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

/// Checks the names, the namespaces and the processing instructions of a document parsed from `text`.
pub(super) fn check_parsed(doc: &roxmltree::Document<'_>, text: &str) -> Result<(), String> {
    let is_one_one = declaration(text).is_ok_and(|d| d.version == "1.1");
    // Few documents have any of these, so that most are not gone through.
    let has_other_names = !is_one_one && !text.is_ascii();
    let has_empty = text.contains("=\"\"") || text.contains("=''") || text.contains("= ") || text.contains("=\n") || text.contains("=\r") || text.contains("=\t");
    let has_xmlns_prefix = text.contains("xmlns:xmlns");
    let has_instructions = text.match_indices("<?").nth(usize::from(text.starts_with("<?xml"))).is_some();
    if !(has_other_names || has_empty || has_xmlns_prefix || has_instructions) {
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
        if !start_tag(start).contains("xmlns") {
            continue;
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
    let within = |table: &[(u32, u32)], c: char| {
        let after = table.partition_point(|(first, _)| *first <= c as u32);
        after > 0 && c as u32 <= table[after - 1].1
    };
    name.split(':').all(|part| {
        part.chars().enumerate().all(|(i, c)| c.is_ascii() || within(NAME_START, c) || i > 0 && within(NAME_LATER, c))
    })
}

/// The letters a name can start with, beyond ASCII.
#[rustfmt::skip]
const NAME_START: &[(u32, u32)] = &[
    (0xC0, 0xD6), (0xD8, 0xF6), (0xF8, 0x131), (0x134, 0x13E), (0x141, 0x148), (0x14A, 0x17E), (0x180, 0x1C3), (0x1CD, 0x1F0), (0x1F4, 0x1F5),
    (0x1FA, 0x217), (0x250, 0x2A8), (0x2BB, 0x2C1), (0x386, 0x386), (0x388, 0x38A), (0x38C, 0x38C), (0x38E, 0x3A1), (0x3A3, 0x3CE),
    (0x3D0, 0x3D6), (0x3DA, 0x3DA), (0x3DC, 0x3DC), (0x3DE, 0x3DE), (0x3E0, 0x3E0), (0x3E2, 0x3F3), (0x401, 0x40C), (0x40E, 0x44F),
    (0x451, 0x45C), (0x45E, 0x481), (0x490, 0x4C4), (0x4C7, 0x4C8), (0x4CB, 0x4CC), (0x4D0, 0x4EB), (0x4EE, 0x4F5), (0x4F8, 0x4F9),
    (0x531, 0x556), (0x559, 0x559), (0x561, 0x586), (0x5D0, 0x5EA), (0x5F0, 0x5F2), (0x621, 0x63A), (0x641, 0x64A), (0x671, 0x6B7),
    (0x6BA, 0x6BE), (0x6C0, 0x6CE), (0x6D0, 0x6D3), (0x6D5, 0x6D5), (0x6E5, 0x6E6), (0x905, 0x939), (0x93D, 0x93D), (0x958, 0x961),
    (0x985, 0x98C), (0x98F, 0x990), (0x993, 0x9A8), (0x9AA, 0x9B0), (0x9B2, 0x9B2), (0x9B6, 0x9B9), (0x9DC, 0x9DD), (0x9DF, 0x9E1),
    (0x9F0, 0x9F1), (0xA05, 0xA0A), (0xA0F, 0xA10), (0xA13, 0xA28), (0xA2A, 0xA30), (0xA32, 0xA33), (0xA35, 0xA36), (0xA38, 0xA39),
    (0xA59, 0xA5C), (0xA5E, 0xA5E), (0xA72, 0xA74), (0xA85, 0xA8B), (0xA8D, 0xA8D), (0xA8F, 0xA91), (0xA93, 0xAA8), (0xAAA, 0xAB0),
    (0xAB2, 0xAB3), (0xAB5, 0xAB9), (0xABD, 0xABD), (0xAE0, 0xAE0), (0xB05, 0xB0C), (0xB0F, 0xB10), (0xB13, 0xB28), (0xB2A, 0xB30),
    (0xB32, 0xB33), (0xB36, 0xB39), (0xB3D, 0xB3D), (0xB5C, 0xB5D), (0xB5F, 0xB61), (0xB85, 0xB8A), (0xB8E, 0xB90), (0xB92, 0xB95),
    (0xB99, 0xB9A), (0xB9C, 0xB9C), (0xB9E, 0xB9F), (0xBA3, 0xBA4), (0xBA8, 0xBAA), (0xBAE, 0xBB5), (0xBB7, 0xBB9), (0xC05, 0xC0C),
    (0xC0E, 0xC10), (0xC12, 0xC28), (0xC2A, 0xC33), (0xC35, 0xC39), (0xC60, 0xC61), (0xC85, 0xC8C), (0xC8E, 0xC90), (0xC92, 0xCA8),
    (0xCAA, 0xCB3), (0xCB5, 0xCB9), (0xCDE, 0xCDE), (0xCE0, 0xCE1), (0xD05, 0xD0C), (0xD0E, 0xD10), (0xD12, 0xD28), (0xD2A, 0xD39),
    (0xD60, 0xD61), (0xE01, 0xE2E), (0xE30, 0xE30), (0xE32, 0xE33), (0xE40, 0xE45), (0xE81, 0xE82), (0xE84, 0xE84), (0xE87, 0xE88),
    (0xE8A, 0xE8A), (0xE8D, 0xE8D), (0xE94, 0xE97), (0xE99, 0xE9F), (0xEA1, 0xEA3), (0xEA5, 0xEA5), (0xEA7, 0xEA7), (0xEAA, 0xEAB),
    (0xEAD, 0xEAE), (0xEB0, 0xEB0), (0xEB2, 0xEB3), (0xEBD, 0xEBD), (0xEC0, 0xEC4), (0xF40, 0xF47), (0xF49, 0xF69), (0x10A0, 0x10C5),
    (0x10D0, 0x10F6), (0x1100, 0x1100), (0x1102, 0x1103), (0x1105, 0x1107), (0x1109, 0x1109), (0x110B, 0x110C), (0x110E, 0x1112),
    (0x113C, 0x113C), (0x113E, 0x113E), (0x1140, 0x1140), (0x114C, 0x114C), (0x114E, 0x114E), (0x1150, 0x1150), (0x1154, 0x1155),
    (0x1159, 0x1159), (0x115F, 0x1161), (0x1163, 0x1163), (0x1165, 0x1165), (0x1167, 0x1167), (0x1169, 0x1169), (0x116D, 0x116E),
    (0x1172, 0x1173), (0x1175, 0x1175), (0x119E, 0x119E), (0x11A8, 0x11A8), (0x11AB, 0x11AB), (0x11AE, 0x11AF), (0x11B7, 0x11B8),
    (0x11BA, 0x11BA), (0x11BC, 0x11C2), (0x11EB, 0x11EB), (0x11F0, 0x11F0), (0x11F9, 0x11F9), (0x1E00, 0x1E9B), (0x1EA0, 0x1EF9),
    (0x1F00, 0x1F15), (0x1F18, 0x1F1D), (0x1F20, 0x1F45), (0x1F48, 0x1F4D), (0x1F50, 0x1F57), (0x1F59, 0x1F59), (0x1F5B, 0x1F5B),
    (0x1F5D, 0x1F5D), (0x1F5F, 0x1F7D), (0x1F80, 0x1FB4), (0x1FB6, 0x1FBC), (0x1FBE, 0x1FBE), (0x1FC2, 0x1FC4), (0x1FC6, 0x1FCC),
    (0x1FD0, 0x1FD3), (0x1FD6, 0x1FDB), (0x1FE0, 0x1FEC), (0x1FF2, 0x1FF4), (0x1FF6, 0x1FFC), (0x2126, 0x2126), (0x212A, 0x212B),
    (0x212E, 0x212E), (0x2180, 0x2182), (0x3007, 0x3007), (0x3021, 0x3029), (0x3041, 0x3094), (0x30A1, 0x30FA), (0x3105, 0x312C),
    (0x4E00, 0x9FA5), (0xAC00, 0xD7A3),
];
/// What can follow besides.
#[rustfmt::skip]
const NAME_LATER: &[(u32, u32)] = &[
    (0xB7, 0xB7), (0x2D0, 0x2D1), (0x300, 0x345), (0x360, 0x361), (0x387, 0x387), (0x483, 0x486), (0x591, 0x5A1), (0x5A3, 0x5B9),
    (0x5BB, 0x5BD), (0x5BF, 0x5BF), (0x5C1, 0x5C2), (0x5C4, 0x5C4), (0x640, 0x640), (0x64B, 0x652), (0x660, 0x669), (0x670, 0x670),
    (0x6D6, 0x6E4), (0x6E7, 0x6E8), (0x6EA, 0x6ED), (0x6F0, 0x6F9), (0x901, 0x903), (0x93C, 0x93C), (0x93E, 0x94D), (0x951, 0x954),
    (0x962, 0x963), (0x966, 0x96F), (0x981, 0x983), (0x9BC, 0x9BC), (0x9BE, 0x9C4), (0x9C7, 0x9C8), (0x9CB, 0x9CD), (0x9D7, 0x9D7),
    (0x9E2, 0x9E3), (0x9E6, 0x9EF), (0xA02, 0xA02), (0xA3C, 0xA3C), (0xA3E, 0xA42), (0xA47, 0xA48), (0xA4B, 0xA4D), (0xA66, 0xA71),
    (0xA81, 0xA83), (0xABC, 0xABC), (0xABE, 0xAC5), (0xAC7, 0xAC9), (0xACB, 0xACD), (0xAE6, 0xAEF), (0xB01, 0xB03), (0xB3C, 0xB3C),
    (0xB3E, 0xB43), (0xB47, 0xB48), (0xB4B, 0xB4D), (0xB56, 0xB57), (0xB66, 0xB6F), (0xB82, 0xB83), (0xBBE, 0xBC2), (0xBC6, 0xBC8),
    (0xBCA, 0xBCD), (0xBD7, 0xBD7), (0xBE7, 0xBEF), (0xC01, 0xC03), (0xC3E, 0xC44), (0xC46, 0xC48), (0xC4A, 0xC4D), (0xC55, 0xC56),
    (0xC66, 0xC6F), (0xC82, 0xC83), (0xCBE, 0xCC4), (0xCC6, 0xCC8), (0xCCA, 0xCCD), (0xCD5, 0xCD6), (0xCE6, 0xCEF), (0xD02, 0xD03),
    (0xD3E, 0xD43), (0xD46, 0xD48), (0xD4A, 0xD4D), (0xD57, 0xD57), (0xD66, 0xD6F), (0xE31, 0xE31), (0xE34, 0xE3A), (0xE46, 0xE4E),
    (0xE50, 0xE59), (0xEB1, 0xEB1), (0xEB4, 0xEB9), (0xEBB, 0xEBC), (0xEC6, 0xEC6), (0xEC8, 0xECD), (0xED0, 0xED9), (0xF18, 0xF19),
    (0xF20, 0xF29), (0xF35, 0xF35), (0xF37, 0xF37), (0xF39, 0xF39), (0xF3E, 0xF3F), (0xF71, 0xF84), (0xF86, 0xF8B), (0xF90, 0xF95),
    (0xF97, 0xF97), (0xF99, 0xFAD), (0xFB1, 0xFB7), (0xFB9, 0xFB9), (0x20D0, 0x20DC), (0x20E1, 0x20E1), (0x3005, 0x3005), (0x302A, 0x302F),
    (0x3031, 0x3035), (0x3099, 0x309A), (0x309D, 0x309E), (0x30FC, 0x30FE),
];
