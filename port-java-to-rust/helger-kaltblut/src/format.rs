//! `EHybridAttachmentFormat`: the formats BR-HYBRID-19 permits for additional attachments.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Pdf,
    Txt,
    Gif,
    Tiff,
    Jpg,
    Csv,
    Xml,
    Json,
    Xls,
    Xlsx,
    Ods,
}

const ALL: [Format; 11] =
    [Format::Pdf, Format::Txt, Format::Gif, Format::Tiff, Format::Jpg, Format::Csv, Format::Xml, Format::Json, Format::Xls, Format::Xlsx, Format::Ods];

impl Format {
    pub fn display_name(self) -> &'static str {
        match self {
            Format::Pdf => "PDF",
            Format::Txt => "TXT",
            Format::Gif => "GIF",
            Format::Tiff => "TIFF",
            Format::Jpg => "JPG",
            Format::Csv => "CSV",
            Format::Xml => "XML",
            Format::Json => "JSON",
            Format::Xls => "XLS",
            Format::Xlsx => "XLSX",
            Format::Ods => "ODS",
        }
    }

    fn mime_types(self) -> &'static [&'static str] {
        match self {
            Format::Pdf => &["application/pdf"],
            Format::Txt => &["text/plain"],
            Format::Gif => &["image/gif"],
            Format::Tiff => &["image/tiff"],
            Format::Jpg => &["image/jpeg"],
            Format::Csv => &["text/csv"],
            Format::Xml => &["text/xml", "application/xml"],
            Format::Json => &["application/json"],
            Format::Xls => &["application/vnd.ms-excel"],
            Format::Xlsx => &["application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"],
            Format::Ods => &["application/vnd.oasis.opendocument.spreadsheet"],
        }
    }

    pub fn primary_mime_type(self) -> &'static str {
        self.mime_types()[0]
    }

    fn plain_text(self) -> bool {
        matches!(self, Format::Txt | Format::Csv)
    }

    pub fn matches_content(self, detected: Format) -> bool {
        if self.plain_text() {
            return detected.plain_text() || detected == Format::Xml || detected == Format::Json;
        }
        self == detected
    }

    pub fn from_mime_type(mime: &str) -> Option<Format> {
        let clean = mime.split(';').next().unwrap_or("").trim().to_lowercase();
        ALL.into_iter().find(|f| f.mime_types().contains(&clean.as_str()))
    }

    /// The format the content's magic bytes show; text by its first non-blank byte.
    pub fn detect(b: &[u8]) -> Option<Format> {
        let starts = |off: usize, p: &[u8]| b.len() >= off + p.len() && &b[off..off + p.len()] == p;
        let contains = |p: &[u8]| b.windows(p.len()).any(|w| w == p);
        if starts(0, b"%PDF-") {
            return Some(Format::Pdf);
        }
        if starts(0, b"GIF87a") || starts(0, b"GIF89a") {
            return Some(Format::Gif);
        }
        if starts(0, b"II\x2a\x00") || starts(0, b"MM\x00\x2a") {
            return Some(Format::Tiff);
        }
        if starts(0, b"\xff\xd8\xff") {
            return Some(Format::Jpg);
        }
        if starts(0, b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
            return Some(Format::Xls);
        }
        if starts(0, b"PK\x03\x04") {
            if starts(30, b"mimetype") && contains(b"application/vnd.oasis.opendocument.spreadsheet") {
                return Some(Format::Ods);
            }
            if contains(b"xl/workbook") {
                return Some(Format::Xlsx);
            }
            return None;
        }
        let start = if starts(0, b"\xef\xbb\xbf") { 3 } else { 0 };
        let end = b.len().min(start + 8192);
        let mut first = 0u8;
        for &x in &b[start.min(b.len())..end] {
            if x == 0 {
                return None;
            }
            if first == 0 && !matches!(x, b' ' | b'\t' | b'\r' | b'\n') {
                first = x;
            }
        }
        Some(match first {
            b'<' => Format::Xml,
            b'{' | b'[' => Format::Json,
            _ => Format::Txt,
        })
    }
}
