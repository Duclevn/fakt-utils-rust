//! ph-pdf-layout-richtext: the markup of rich text (`PLMarkupParser`, `PLMarkupCharacters`), the
//! runs built from it (`PLRichTextRunBuilder`) and the line breaking of `PLRichText`.

use crate::font::LoadedFont;
use crate::spec::{Color, FontFamily, FontSpec};

/// A decoration or action on a run (`IPLRichTextAnnotation`).
#[derive(Debug, Clone, PartialEq)]
pub enum Annotation {
    Underline { offset: f32, weight: f32 },
    Strikethrough { offset: f32, weight: f32 },
    Hyperlink(String),
    Anchor(String),
    Background { color: Color, line: bool },
}

impl Annotation {
    fn kind(&self) -> u8 {
        match self {
            Annotation::Underline { .. } => 0,
            Annotation::Strikethrough { .. } => 1,
            Annotation::Hyperlink(_) => 2,
            Annotation::Anchor(_) => 3,
            Annotation::Background { .. } => 4,
        }
    }
}

/// `IPLMarkupToken`.
#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Text(String),
    NewLine,
    SoftBreak,
    Bold,
    Italic,
    Code,
    Color(Color),
    Annotation(Annotation),
    Metrics { key: String, scale: f32, offset: f32 },
    Placeholder(String),
}

struct Match {
    start: usize,
    end: usize,
    text_end: usize,
    token: Token,
}

#[derive(Clone, Copy)]
enum Factory {
    HardBreak,
    NewLine,
    Underline,
    Strikethrough,
    Code,
    Metrics,
    ColorCmyk,
    Bold,
    Italic,
    ItalicUnderscore,
    Color,
    Hyperlink,
    Anchor,
    Placeholder,
    Background,
}

const FACTORIES: [Factory; 15] = [
    Factory::HardBreak,
    Factory::NewLine,
    Factory::Underline,
    Factory::Strikethrough,
    Factory::Code,
    Factory::Metrics,
    Factory::ColorCmyk,
    Factory::Bold,
    Factory::Italic,
    Factory::ItalicUnderscore,
    Factory::Color,
    Factory::Hyperlink,
    Factory::Anchor,
    Factory::Placeholder,
    Factory::Background,
];

fn starts_with(s: &[char], at: usize, lit: &str) -> bool {
    let mut i = at;
    for c in lit.chars() {
        if i >= s.len() || s[i] != c {
            return false;
        }
        i += 1;
    }
    true
}

/// Reads `-?\d+(\.\d*)?` at `i`; returns the end.
fn read_number(s: &[char], mut i: usize) -> Option<usize> {
    if i < s.len() && s[i] == '-' {
        i += 1;
    }
    let d0 = i;
    while i < s.len() && s[i].is_ascii_digit() {
        i += 1;
    }
    if i == d0 {
        return None;
    }
    if i < s.len() && s[i] == '.' {
        i += 1;
        while i < s.len() && s[i].is_ascii_digit() {
            i += 1;
        }
    }
    Some(i)
}

fn collect(s: &[char], a: usize, b: usize) -> String {
    s[a..b].iter().collect()
}

impl Factory {
    /// The marker of a toggle, with the characters that must not stand before and after it.
    fn toggle(&self) -> Option<(&'static str, Option<char>, Option<char>, Token)> {
        Some(match self {
            Factory::Bold => ("**", None, Some('*'), Token::Bold),
            Factory::Italic => ("*", Some('*'), Some('*'), Token::Italic),
            Factory::ItalicUnderscore => ("_", Some('_'), Some('_'), Token::Italic),
            Factory::Code => ("`", Some('`'), Some('`'), Token::Code),
            Factory::Strikethrough => (
                "~~",
                Some('~'),
                Some('~'),
                Token::Annotation(Annotation::Strikethrough { offset: 0.3, weight: 1.0 }),
            ),
            _ => return None,
        })
    }

    /// The marker part of the pattern at `q` (after the escaped backslash pairs); its end and token.
    fn marker_at(&self, s: &[char], q: usize) -> Option<(usize, Token)> {
        if let Some((m, before, after, tok)) = self.toggle() {
            if !starts_with(s, q, m) {
                return None;
            }
            if let Some(b) = before
                && q > 0
                && s[q - 1] == b
            {
                return None;
            }
            let e = q + m.chars().count();
            if let Some(a) = after
                && e < s.len()
                && s[e] == a
            {
                return None;
            }
            return Some((e, tok));
        }
        match self {
            Factory::Underline => {
                if !starts_with(s, q, "__") {
                    return None;
                }
                let mut e = q + 2;
                let mut offset = 0.1f32 * -1.0;
                let mut weight = 1f32;
                // (\{(num)?:(num)?\})?
                if e < s.len() && s[e] == '{' {
                    let mut i = e + 1;
                    let n1 = read_number(s, i);
                    let mut v1 = None;
                    if let Some(n) = n1 {
                        v1 = Some(collect(s, i, n));
                        i = n;
                    }
                    if i < s.len() && s[i] == ':' {
                        i += 1;
                        let mut v2 = None;
                        if let Some(n) = read_number(s, i) {
                            v2 = Some(collect(s, i, n));
                            i = n;
                        }
                        if i < s.len() && s[i] == '}' {
                            e = i + 1;
                            if let Some(v) = v1.and_then(|v| v.parse::<f32>().ok()) {
                                offset = v;
                            }
                            if let Some(v) = v2.and_then(|v| v.parse::<f32>().ok()) {
                                weight = v;
                            }
                        }
                    }
                }
                Some((e, Token::Annotation(Annotation::Underline { offset, weight })))
            }
            Factory::Metrics => {
                if !starts_with(s, q, "{") || q + 1 >= s.len() || !(s[q + 1] == '_' || s[q + 1] == '^') {
                    return None;
                }
                let sup = s[q + 1] == '^';
                let mut i = q + 2;
                let mut scale = None;
                let mut off = None;
                if i < s.len() && s[i] == ':' {
                    let a = i + 1;
                    let n1 = read_number(s, a)?;
                    if n1 < s.len() && s[n1] == '|' {
                        let n2 = read_number(s, n1 + 1)?;
                        scale = Some(collect(s, a, n1));
                        off = Some(collect(s, n1 + 1, n2));
                        i = n2;
                    } else {
                        return None;
                    }
                }
                if i >= s.len() || s[i] != '}' {
                    return None;
                }
                let mut key = String::from(if sup { "^" } else { "_" });
                if scale.is_some() || off.is_some() {
                    key.push(':');
                    key.push_str(scale.as_deref().unwrap_or(""));
                    key.push('|');
                    key.push_str(off.as_deref().unwrap_or(""));
                }
                let scale_v = scale.and_then(|v| v.parse().ok()).unwrap_or(0.61f32);
                let off_v = off.and_then(|v| v.parse().ok()).unwrap_or(if sup { -0.4f32 } else { 0.15f32 });
                Some((i + 1, Token::Metrics { key, scale: scale_v, offset: off_v }))
            }
            Factory::ColorCmyk => {
                if !starts_with(s, q, "{color_cmyk:") {
                    return None;
                }
                let mut i = q + 12;
                let mut vals = Vec::new();
                for k in 0..4 {
                    let a = i;
                    while i < s.len() && s[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i == a {
                        return None;
                    }
                    if i < s.len() && s[i] == '.' {
                        i += 1;
                        while i < s.len() && s[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                    vals.push(collect(s, a, i).parse::<f32>().unwrap_or(0.0));
                    if k < 3 {
                        if i >= s.len() || s[i] != ',' {
                            return None;
                        }
                        i += 1;
                    }
                }
                if i >= s.len() || s[i] != '}' {
                    return None;
                }
                let conv = |c: f32, k: f32| (255f32 * (1f32 - c / 100f32) * (1f32 - k / 100f32)).round() as u8;
                Some((i + 1, Token::Color(Color::rgb(conv(vals[0], vals[3]), conv(vals[1], vals[3]), conv(vals[2], vals[3])))))
            }
            Factory::Color => {
                if !starts_with(s, q, "{color:#") || q + 15 > s.len() || s[q + 14] != '}' {
                    return None;
                }
                let hex = collect(s, q + 8, q + 14);
                let c = Color::from_hex(&hex)?;
                Some((q + 15, Token::Color(c)))
            }
            Factory::Hyperlink => {
                if !starts_with(s, q, "{link") {
                    return None;
                }
                let mut i = q + 5;
                if starts_with(s, i, ":ul") {
                    i += 3;
                } else if starts_with(s, i, ":none") {
                    i += 5;
                }
                // (\[([^{}]+)\])?\}
                if i < s.len() && s[i] == '[' {
                    let mut b = i + 1;
                    while b < s.len() && s[b] != '{' && s[b] != '}' {
                        b += 1;
                    }
                    if b < s.len() && s[b] == '}' && b >= i + 3 && s[b - 1] == ']' {
                        let uri = collect(s, i + 1, b - 1);
                        return Some((b + 1, Token::Annotation(Annotation::Hyperlink(uri))));
                    }
                }
                if i < s.len() && s[i] == '}' {
                    return Some((i + 1, Token::Annotation(Annotation::Hyperlink("#close".into()))));
                }
                None
            }
            Factory::Anchor => {
                if !starts_with(s, q, "{anchor") {
                    return None;
                }
                let mut i = q + 7;
                let mut name = None;
                if i < s.len() && s[i] == ':' {
                    let a = i + 1;
                    let mut b = a;
                    while b < s.len() && (s[b].is_alphanumeric() || s[b] == '_') {
                        b += 1;
                    }
                    if b > a && b < s.len() && s[b] == '}' {
                        name = Some(collect(s, a, b));
                        i = b;
                    }
                }
                if i >= s.len() || s[i] != '}' {
                    return None;
                }
                Some((i + 1, Token::Annotation(Annotation::Anchor(name.unwrap_or_else(|| "__close__".into())))))
            }
            Factory::Placeholder => {
                if !starts_with(s, q, "{placeholder:") {
                    return None;
                }
                let a = q + 13;
                let mut b = a;
                while b < s.len() && (s[b].is_ascii_alphanumeric() || matches!(s[b], '_' | '.' | '-')) {
                    b += 1;
                }
                if b == a || b >= s.len() || s[b] != '}' {
                    return None;
                }
                Some((b + 1, Token::Placeholder(collect(s, a, b))))
            }
            Factory::Background => {
                if !starts_with(s, q, "{bg") {
                    return None;
                }
                let mut i = q + 3;
                let mut line = false;
                if starts_with(s, i, ":tight") {
                    i += 6;
                } else if starts_with(s, i, ":line") {
                    i += 5;
                    line = true;
                }
                let mut color = Color::BLACK;
                if starts_with(s, i, ":#") && i + 8 <= s.len()
                    && let Some(c) = Color::from_hex(&collect(s, i + 2, i + 8))
                {
                    color = c;
                    i += 8;
                }
                if i >= s.len() || s[i] != '}' {
                    return None;
                }
                Some((i + 1, Token::Annotation(Annotation::Background { color, line })))
            }
            _ => None,
        }
    }

    /// `Matcher.find` from `from`, with `getTextEnd`.
    fn find(&self, s: &[char], from: usize) -> Option<Match> {
        match self {
            Factory::NewLine => {
                for p in from..s.len() {
                    if s[p] == '\n' {
                        return Some(Match { start: p, end: p + 1, text_end: p, token: Token::SoftBreak });
                    }
                    if s[p] == '\r' && p + 1 < s.len() && s[p + 1] == '\n' {
                        return Some(Match { start: p, end: p + 2, text_end: p, token: Token::SoftBreak });
                    }
                }
                None
            }
            Factory::HardBreak => {
                for p in from..s.len() {
                    let nl_at = |i: usize| -> Option<usize> {
                        if i < s.len() && s[i] == '\n' {
                            Some(i + 1)
                        } else if i + 1 < s.len() && s[i] == '\r' && s[i + 1] == '\n' {
                            Some(i + 2)
                        } else {
                            None
                        }
                    };
                    if s[p] == ' ' && (p == 0 || s[p - 1] != ' ') {
                        let mut e = p;
                        while e < s.len() && s[e] == ' ' {
                            e += 1;
                        }
                        if e - p >= 2
                            && let Some(end) = nl_at(e)
                        {
                            return Some(Match { start: p, end, text_end: p, token: Token::NewLine });
                        }
                    } else if s[p] == '\\' && (p == 0 || s[p - 1] != '\\') {
                        let mut e = p;
                        while e < s.len() && s[e] == '\\' {
                            e += 1;
                        }
                        let n = e - p;
                        if n % 2 == 1
                            && let Some(end) = nl_at(e)
                        {
                            return Some(Match { start: p, end, text_end: p + n - 1, token: Token::NewLine });
                        }
                    }
                }
                None
            }
            _ => {
                for p in from..s.len() {
                    if p > 0 && s[p - 1] == '\\' {
                        continue;
                    }
                    let mut q = p;
                    while q < s.len() && s[q] == '\\' {
                        q += 1;
                    }
                    if (q - p) % 2 != 0 {
                        continue;
                    }
                    if let Some((end, token)) = self.marker_at(s, q) {
                        return Some(Match { start: p, end, text_end: q, token });
                    }
                }
                None
            }
        }
    }

    fn unescape(&self, s: &str) -> String {
        if let Some((m, ..)) = self.toggle() {
            return s.replace(&format!("\\{m}"), m);
        }
        if let Factory::Underline = self {
            return s.replace("\\__", "__");
        }
        s.to_string()
    }
}

enum Seg {
    Str(String),
    Tok(Token),
}

fn unescape_text(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_string();
    }
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < c.len() {
        if c[i] == '\\' && i + 1 < c.len() && matches!(c[i + 1], '\\' | '{' | '}') {
            out.push(c[i + 1]);
            i += 2;
            continue;
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

/// `PLMarkupParser.parse`.
pub fn parse_markup(markup: &str) -> Vec<Token> {
    let mut segs = vec![Seg::Str(markup.to_string())];
    for f in FACTORIES {
        let mut out = Vec::new();
        for seg in segs {
            match seg {
                Seg::Str(cur) => {
                    let s: Vec<char> = cur.chars().collect();
                    let mut begin = 0;
                    let mut from = 0;
                    while let Some(m) = f.find(&s, from) {
                        let part = collect(&s, begin, m.text_end.max(begin));
                        begin = m.end;
                        from = if m.end > m.start { m.end } else { m.end + 1 };
                        if !part.is_empty() {
                            out.push(Seg::Str(f.unescape(&part)));
                        }
                        out.push(Seg::Tok(m.token));
                        if from > s.len() {
                            break;
                        }
                    }
                    if begin < s.len() {
                        out.push(Seg::Str(f.unescape(&collect(&s, begin, s.len()))));
                    }
                }
                t => out.push(t),
            }
        }
        segs = out;
    }
    let mut ret = Vec::new();
    for seg in segs {
        match seg {
            Seg::Str(s) => {
                if !s.is_empty() {
                    ret.push(Token::Text(unescape_text(&s)));
                }
            }
            Seg::Tok(t) => ret.push(t),
        }
    }
    ret
}

/// `PLRichTextRun`.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub text: String,
    pub font: FontSpec,
    pub annotations: Vec<Annotation>,
    pub baseline_offset_scale: f32,
    pub placeholder: Option<String>,
}

/// `PLRichTextRunBuilder.build`.
pub fn build_runs(tokens: &[Token], family: &FontFamily, code_family: &FontFamily, size: f32, color: Color) -> Vec<Run> {
    let mut ret = Vec::new();
    let (mut bold, mut italic, mut code) = (false, false, false);
    let mut col = color;
    let mut anns: Vec<Annotation> = Vec::new();
    let mut metrics: Option<(String, f32, f32)> = None;
    let make = |text: &str, ph: Option<String>, bold: bool, italic: bool, code: bool, col: Color, anns: &Vec<Annotation>, m: &Option<(String, f32, f32)>| {
        let (scale, off) = m.as_ref().map(|(_, s, o)| (*s, *o)).unwrap_or((1.0, 0.0));
        let fam = if code { code_family } else { family };
        Run {
            text: text.to_string(),
            font: FontSpec::new(fam.resolve(bold, italic), size * scale, col),
            annotations: anns.clone(),
            baseline_offset_scale: off,
            placeholder: ph,
        }
    };
    for t in tokens {
        match t {
            Token::Text(s) => ret.push(make(s, None, bold, italic, code, col, &anns, &metrics)),
            Token::NewLine => ret.push(make("\n", None, bold, italic, code, col, &anns, &metrics)),
            Token::SoftBreak => ret.push(make(" ", None, bold, italic, code, col, &anns, &metrics)),
            Token::Bold => bold = !bold,
            Token::Italic => italic = !italic,
            Token::Code => code = !code,
            Token::Color(c) => col = *c,
            Token::Annotation(a) => {
                if let Some(i) = anns.iter().position(|x| x.kind() == a.kind()) {
                    anns.remove(i);
                } else {
                    anns.push(a.clone());
                }
            }
            Token::Metrics { key, scale, offset } => {
                if metrics.as_ref().is_some_and(|(k, ..)| k == key) {
                    metrics = None;
                } else {
                    metrics = Some((key.clone(), *scale, *offset));
                }
            }
            Token::Placeholder(name) => ret.push(make("", Some(name.clone()), bold, italic, code, col, &anns, &metrics)),
        }
    }
    ret
}

/// A piece of a line (`PLRichTextSegment`).
#[derive(Debug, Clone)]
pub struct Segment {
    pub text: String,
    pub font: FontSpec,
    pub width: f32,
    pub annotations: Vec<Annotation>,
    pub baseline_offset_scale: f32,
}

/// `PLRichTextLine`.
#[derive(Debug, Clone)]
pub struct Line {
    pub segments: Vec<Segment>,
    pub width: f32,
    pub ends_with_hard_break: bool,
}

/// `PLRichText._findBreakPoint`. Java measures a character beyond U+FFFF as its two halves, each as wide as the question
/// mark that stands for it, and may break between them.
fn find_break(text: &mut Vec<char>, font: &LoadedFont, size: f32, avail: f32, by_char: bool) -> isize {
    let mut sum = 0f32;
    let mut last_space: isize = -1;
    let mut buf = [0u8; 4];
    for i in 0..text.len() {
        let c = text[i];
        let is_pair = c > '\u{FFFF}';
        let w = font.string_width(if is_pair { "?" } else { c.encode_utf8(&mut buf) }, size);
        if is_pair && sum + w <= avail {
            sum += w;
            if by_char && sum + w > avail {
                text.splice(i..=i, ['?', '?']);
                return i as isize + 1;
            }
        }
        if sum + w > avail {
            return if by_char { i as isize } else { last_space };
        }
        sum += w;
        if c == ' ' {
            last_space = i as isize;
        }
    }
    text.len() as isize
}

/// `PLRichText._layout` (placeholders are drawn by their estimation, as the PDF shows them).
pub fn layout(runs: &[Run], avail: f32, fonts: &[LoadedFont]) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut cur: Vec<Segment> = Vec::new();
    let mut cur_w = 0f32;
    let seg = |text: String, run: &Run, w: f32| Segment {
        text,
        font: run.font,
        width: w,
        annotations: run.annotations.clone(),
        baseline_offset_scale: run.baseline_offset_scale,
    };
    for run in runs {
        let font = &fonts[run.font.font];
        let size = run.font.size;
        if let Some(ph) = &run.placeholder {
            let text = placeholder_estimation(&format!("${{{ph}}}"));
            let w = font.string_width(&text, size);
            if cur_w + w > avail && !cur.is_empty() {
                lines.push(Line { segments: std::mem::take(&mut cur), width: cur_w, ends_with_hard_break: false });
                cur_w = 0.0;
            }
            cur.push(seg(text, run, w));
            cur_w += w;
            continue;
        }
        let hard: Vec<&str> = run.text.split('\n').collect();
        for (hl, part) in hard.iter().enumerate() {
            let mut rem: Vec<char> = part.chars().collect();
            while !rem.is_empty() {
                let fav = avail - cur_w;
                let rem_s: String = rem.iter().collect();
                let sw = font.string_width(&rem_s, size);
                if sw <= fav {
                    cur.push(seg(rem_s, run, sw));
                    cur_w += sw;
                    rem.clear();
                } else {
                    let brk = find_break(&mut rem, font, size, fav, false);
                    if brk <= 0 {
                        if cur.is_empty() {
                            let force = find_break(&mut rem, font, size, fav, true).max(1) as usize;
                            let p: String = rem[..force].iter().collect();
                            let pw = font.string_width(&p, size);
                            cur.push(seg(p, run, pw));
                            cur_w += pw;
                            rem.drain(..force);
                        }
                        lines.push(Line { segments: std::mem::take(&mut cur), width: cur_w, ends_with_hard_break: false });
                        cur_w = 0.0;
                    } else {
                        let brk = brk as usize;
                        let mut p: Vec<char> = rem[..brk].to_vec();
                        let mut consume = brk;
                        if p.last() == Some(&' ') {
                            p.pop();
                        } else if brk < rem.len() && rem[brk] == ' ' {
                            consume = brk + 1;
                        }
                        let p: String = p.into_iter().collect();
                        let pw = font.string_width(&p, size);
                        cur.push(seg(p, run, pw));
                        cur_w += pw;
                        lines.push(Line { segments: std::mem::take(&mut cur), width: cur_w, ends_with_hard_break: false });
                        cur_w = 0.0;
                        rem.drain(..consume);
                    }
                }
            }
            if hl < hard.len() - 1 {
                lines.push(Line { segments: std::mem::take(&mut cur), width: cur_w, ends_with_hard_break: true });
                cur_w = 0.0;
            }
        }
    }
    if !cur.is_empty() {
        lines.push(Line { segments: cur, width: cur_w, ends_with_hard_break: true });
    } else if lines.is_empty() {
        lines.push(Line { segments: Vec::new(), width: 0.0, ends_with_hard_break: true });
    }
    lines
}

/// `EPLPlaceholder.getEstimationReplacements`: a placeholder is laid out as one or two `X`.
pub fn placeholder_estimation(var: &str) -> String {
    match var {
        "${pageset-index}" | "${pageset-number}" | "${pageset-count}" => "X".into(),
        "${pageset-page-index}" | "${pageset-page-number}" | "${pageset-page-count}" | "${total-page-index}"
        | "${total-page-number}" | "${total-page-count}" => "XX".into(),
        _ => var.into(),
    }
}

/// `PLRichText._getRunsWithReplacements` of ph-pdf-layout 8.4.5: the runs with every placeholder of
/// `replacements` (such as `${total-page-number}`) in their texts replaced, or `None` if no run changed.
pub fn runs_with_replacements(runs: &[Run], replacements: &[(String, String)]) -> Option<Vec<Run>> {
    let mut changed = false;
    let ret = runs
        .iter()
        .map(|r| {
            let replaced = replace_multiple(&r.text, replacements);
            if replaced == r.text {
                r.clone()
            } else {
                changed = true;
                Run { text: replaced, ..r.clone() }
            }
        })
        .collect();
    changed.then_some(ret)
}

/// `StringReplace.replaceMultiple`: at each position, the first key that matches is replaced; the
/// replacement is not searched again.
fn replace_multiple(text: &str, replacements: &[(String, String)]) -> String {
    if !text.contains("${") {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'outer: while i < text.len() {
        for (k, v) in replacements {
            if !k.is_empty() && text[i..].starts_with(k.as_str()) {
                out.push_str(v);
                i += k.len();
                continue 'outer;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// `EPLPlaceholder.getEstimationReplacements` as a list.
pub fn estimation_replacements() -> Vec<(String, String)> {
    [
        "${pageset-index}",
        "${pageset-number}",
        "${pageset-count}",
        "${pageset-page-index}",
        "${pageset-page-number}",
        "${pageset-page-count}",
        "${total-page-index}",
        "${total-page-number}",
        "${total-page-count}",
    ]
    .iter()
    .map(|k| (k.to_string(), placeholder_estimation(k)))
    .collect()
}

/// `PLRichText.getRunsFromLines`: the runs of some laid-out lines, for a split fragment.
pub fn runs_from_lines(lines: &[Line], regular: usize) -> Vec<Run> {
    let mut runs = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        for s in &line.segments {
            runs.push(Run {
                text: s.text.clone(),
                font: s.font,
                annotations: s.annotations.clone(),
                baseline_offset_scale: s.baseline_offset_scale,
                placeholder: None,
            });
        }
        if i + 1 < lines.len() {
            let font = line.segments.first().map(|s| s.font).unwrap_or(FontSpec::new(regular, 10.0, Color::BLACK));
            runs.push(Run { text: "\n".into(), font, annotations: Vec::new(), baseline_offset_scale: 0.0, placeholder: None });
        }
    }
    runs
}
