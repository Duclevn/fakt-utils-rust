//! Signatures: whether the byte range covers the document, and what the PKCS #7 object in them holds.

use crate::cos::{Fault, Kind, Lexer, Obj, ObjectParser, io};
use crate::ctx::Ctx;
use crate::engine::NodeRef;
use crate::model::Plain;
use std::rc::{Rc, Weak};

/// `getdoesByteRangeCoverEntireDocument`. A signature that cannot be read again does not.
pub fn covers_document(reference: &Obj, cx: &Rc<Ctx>) -> bool {
    let offset = reference.ref_key().map_or(-1, |k| cx.doc.offset(k));
    let Ok((range, floating, at_end)) = actual_range(offset, cx) else { return false };
    let given = reference.key("ByteRange");
    let given: Option<Vec<i64>> = (0..4).map(|i| given.at(i).integer().map(|n| i64::from(n as i32))).collect();
    let Some(given) = given else {
        cx.fail("NullPointerException");
        return false;
    };
    given[..3] == range[..3] && if at_end { given[3] == range[3] } else { (range[3] - floating..=range[3]).contains(&given[3]) }
}

/// `SignatureParser`: the byte range as it should be, the line ends counted in it, and whether the file ends there.
fn actual_range(offset: i64, cx: &Rc<Ctx>) -> Result<([i64; 4], i64, bool), Fault> {
    let mut p = ObjectParser::new(cx.doc.source().clone(), Weak::new(), false);
    p.lex.seek(offset)?;
    p.next()?;
    p.reset();
    p.lex.skip_spaces(false);
    if p.lex.byte() != 60 || p.lex.byte() != 60 {
        return io("no dictionary");
    }
    let (from, to) = loop {
        p.lex.skip_spaces(false);
        if p.lex.peek() == 62 || p.lex.eof() {
            // Without `Contents` the numbers stay as they are.
            break (0, 0);
        }
        match p.name()? {
            Obj::Name(n) if &*n == "Contents" => {
                p.lex.skip_spaces(false);
                let from = p.lex.pos as i64;
                p.next()?;
                let to = p.lex.pos as i64;
                p.lex.skip_spaces(false);
                if !digit_next(&p.lex) {
                    break (from, to);
                }
                p.next()?;
                p.lex.skip_spaces(false);
                if p.lex.byte() != 111 || p.lex.byte() != 98 || p.lex.byte() != 106 {
                    return io("\"R\" or \"obj\" expected");
                }
                p.lex.skip_spaces(false);
                let from = p.lex.pos as i64;
                p.next()?;
                break (from, p.lex.pos as i64);
            }
            Obj::Name(_) => {
                let number = p.next()?;
                p.lex.skip_spaces(false);
                if digit_next(&p.lex) {
                    let generation = p.next()?;
                    p.lex.skip_spaces(false);
                    if p.lex.byte() != 82 || number.kind() != Kind::Int || generation.kind() != Kind::Int {
                        return io("expected a reference");
                    }
                }
            }
            _ => {}
        }
    };
    let next = cx.doc.sections.iter().copied().filter(|&s| s > to).min().unwrap_or(to);
    p.lex.seek(next + cx.doc.header.offset)?;
    let (end, floating, at_end) = next_eof(&mut p.lex)?;
    Ok(([0, from, to, end - to], floating, at_end))
}

fn digit_next(lex: &Lexer) -> bool {
    (48..=57).contains(&lex.peek())
}

/// Copies what is left into the buffer, over what was there.
fn read(lex: &mut Lexer, buffer: &mut [u8]) -> usize {
    let n = buffer.len().min(lex.src.len() - lex.pos);
    buffer[..n].copy_from_slice(&lex.src[lex.pos..lex.pos + n]);
    lex.pos += n;
    n
}

/// `getOffsetOfNextEOF`: the first `%%EOF` on a line of its own outside the streams.
fn next_eof(lex: &mut Lexer) -> Result<(i64, i64, bool), Fault> {
    let mut buffer = [0u8; 5];
    read(lex, &mut buffer);
    lex.unread(4)?;
    let mut in_stream = false;
    while in_stream || !(buffer == *b"%%EOF" && matches!(lex.src[lex.pos.saturating_sub(2)], 10 | 13)) {
        let word: &[u8] = if in_stream { b"endstream" } else { b"stream" };
        if lex.src[lex.pos..].starts_with(word) {
            in_stream = !in_stream;
            buffer.copy_from_slice(&word[..5]);
            lex.pos += word.len();
            if lex.eof() {
                return Ok((lex.src.len() as i64, 0, true));
            }
        } else {
            read(lex, &mut buffer);
            if lex.eof() {
                return Ok((lex.src.len() as i64, 0, true));
            }
            lex.unread(4)?;
        }
    }
    let mut end = lex.pos + 4;
    let line_end = match lex.src.get(end..) {
        Some([13, 10, ..]) => 2,
        Some([10 | 13, ..]) => 1,
        _ => 0,
    };
    end += line_end;
    Ok((end as i64, line_end as i64, end == lex.src.len()))
}

/// `GFPKCSDataObject`.
pub fn node(bytes: &[u8]) -> NodeRef {
    let (signers, certificates) = pkcs7(bytes).unwrap_or((0, 0));
    let props = vec![("SignerInfoCount", signers.into()), ("signingCertificatePresent", (certificates > 0).into())];
    Rc::new(Plain { kind: "PKCSDataObject", id: None, props, links: Vec::new() })
}

const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;

/// `InputBuffer`: a window on bytes, with the place where it began.
#[derive(Clone)]
struct Buffer {
    data: Rc<[u8]>,
    pos: usize,
    end: usize,
    mark: usize,
}

struct Value {
    tag: u8,
    length: usize,
    inside: Buffer,
}

impl Buffer {
    fn new(data: Vec<u8>) -> Buffer {
        Buffer { end: data.len(), data: data.into(), pos: 0, mark: 0 }
    }

    /// `new DEREncodedInputStream(byte[])`.
    fn encoded(data: &[u8]) -> Option<Buffer> {
        Some(Buffer::new(if *data.get(1)? == 0x80 { to_definite(data)? } else { data.to_vec() }))
    }

    fn left(&self) -> usize {
        self.end - self.pos
    }

    fn read(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos).filter(|_| self.pos < self.end)?;
        self.pos += 1;
        Some(b)
    }

    fn skip(&mut self, n: usize) {
        self.pos += n.min(self.left());
    }

    fn window(&self, length: usize) -> Option<Buffer> {
        (length <= self.left()).then(|| Buffer { data: self.data.clone(), pos: self.pos, end: self.pos + length, mark: self.pos })
    }

    /// A length, or nothing where it is left open.
    fn length(&mut self) -> Option<Option<usize>> {
        let first = self.read()?;
        let long = first & 0x7F;
        if first < 0x80 {
            return Some(Some(first.into()));
        }
        if long == 0 {
            return Some(None);
        }
        if long > 4 {
            return None;
        }
        // Past the end Java reads the byte 255.
        let mut n = i32::from(self.read().unwrap_or(255));
        if n == 0 {
            return None;
        }
        for _ in 1..long {
            n = n.wrapping_shl(8).wrapping_add(i32::from(self.read().unwrap_or(255)));
        }
        (n > 127).then_some(Some(n as usize))
    }

    /// The rest of what has an open length, with the length written out.
    fn defined(&self, tag: u8) -> Option<(Buffer, usize)> {
        let mut data = vec![tag, 0x80];
        data.extend_from_slice(&self.data[self.pos..self.end]);
        let mut b = Buffer::new(to_definite(&data)?);
        if b.read()? != tag {
            return None;
        }
        let length = b.length()??;
        Some((b, length))
    }

    fn value(&mut self) -> Option<Value> {
        let tag = self.read()?;
        match self.length()? {
            Some(length) => {
                let inside = self.window(length)?;
                self.skip(length);
                Some(Value { tag, length, inside })
            }
            None => {
                let (b, length) = self.defined(tag)?;
                let inside = b.window(length)?;
                self.skip(length + 2);
                Some(Value { tag, length, inside })
            }
        }
    }

    /// `getSequence` and `getSet`: all the values in it.
    fn values(&mut self, tag: Option<u8>) -> Option<Vec<Value>> {
        let found = self.read()?;
        if tag.is_some_and(|t| t != found) {
            return None;
        }
        let length = match self.length()? {
            Some(length) => length,
            None => {
                let (b, length) = self.defined(found)?;
                *self = b;
                length
            }
        };
        if length == 0 {
            return Some(Vec::new());
        }
        let mut inside = self.window(length)?;
        self.skip(length);
        let mut out = vec![inside.value()?];
        while inside.left() > 0 {
            out.push(inside.value()?);
        }
        Some(out)
    }

    fn integer(&mut self, length: usize) -> Option<Vec<u8>> {
        let n = self.data.get(self.pos..self.pos + length)?.to_vec();
        self.skip(length);
        (length != 0).then_some(n)
    }

    fn identifier(&mut self) -> Option<Vec<u8>> {
        if self.read()? != 6 {
            return None;
        }
        let length = self.length()??;
        let id = self.window(length)?.rest().to_vec();
        self.skip(length);
        let open = |b: u8| b & 0x80 != 0;
        let is_padded = (0..length).any(|i| id[i] == 0x80 && (i == 0 || !open(id[i - 1])));
        (length > 0 && !open(id[length - 1]) && !is_padded).then_some(id)
    }

    fn rest(&self) -> &[u8] {
        &self.data[self.pos..self.end]
    }
}

impl Value {
    fn bytes(&self) -> Option<Vec<u8>> {
        let mut out = vec![self.tag];
        out.extend(length_bytes(self.length));
        out.extend(self.inside.data.get(self.inside.mark..self.inside.mark + self.length)?);
        Some(out)
    }

    fn is_context(&self, n: u8) -> bool {
        self.tag & 0xC0 == 0x80 && self.tag & 0x1F == n
    }
}

/// `IndefiniteLengthConverter.getLenBytes`.
fn length_bytes(n: usize) -> Vec<u8> {
    let b = (n as u32).to_be_bytes();
    match n {
        0..128 => vec![b[3]],
        128..256 => vec![0x81, b[3]],
        256..0x1_0000 => vec![0x82, b[2], b[3]],
        0x1_0000..0x100_0000 => vec![0x83, b[1], b[2], b[3]],
        _ => vec![0x84, b[0], b[1], b[2], b[3]],
    }
}

/// `IndefiniteLengthConverter.convertBytes`: the same data with all its lengths written out.
fn to_definite(data: &[u8]) -> Option<Vec<u8>> {
    enum Open {
        From(usize),
        Closed(Vec<u8>),
    }
    let ends = |at: usize| data[at + 1] == 0 && data[at] == 0;
    let mut open: Vec<Open> = Vec::new();
    let (mut at, mut unresolved, mut end) = (0, 0, data.len());
    while at < end {
        if at + 2 > end {
            return None;
        }
        if ends(at) {
            let mut inner = 0isize;
            let i = open.iter().rposition(|o| match o {
                Open::From(_) => true,
                Open::Closed(b) => {
                    inner += b.len() as isize - 3;
                    false
                }
            })?;
            let Open::From(from) = open[i] else { return None };
            open[i] = Open::Closed(length_bytes(usize::try_from(at as isize + inner - from as isize).ok()?));
            unresolved -= 1;
        }
        at += 1;
        let first = data[at];
        at += 1;
        let mut length = usize::from(first & 0x7F);
        if first == 0x80 {
            open.push(Open::From(at));
            unresolved += 1;
            length = 0;
        } else if first > 0x80 {
            let long = length;
            if long > 4 || end - at < long + 1 {
                return None;
            }
            length = data[at..at + long].iter().fold(0, |n, &b| n << 8 | usize::from(b));
            if length > i32::MAX as usize {
                return None;
            }
            at += long;
        }
        at += length;
        if unresolved == 0 {
            end = at;
            break;
        }
    }
    if unresolved != 0 || end > data.len() {
        return None;
    }
    let mut out = Vec::with_capacity(data.len());
    let mut closed = open.into_iter();
    let mut at = 0;
    while at < end {
        while at < end && ends(at) {
            at += 2;
        }
        if at >= end {
            break;
        }
        out.push(data[at]);
        let first = *data.get(at + 1)?;
        at += 2;
        if first == 0x80 {
            if let Open::Closed(b) = closed.next()? {
                out.extend(b);
            }
            continue;
        }
        let long = if first > 0x80 { usize::from(first & 0x7F) } else { 0 };
        let length = if long == 0 { usize::from(first) } else { data[at..at + long].iter().fold(0, |n, &b| n << 8 | usize::from(b)) };
        at += long;
        out.extend(length_bytes(length));
        out.extend(data.get(at..at + length)?);
        at += length;
    }
    out.extend(&data[end..]);
    Some(out)
}

/// `PKCS7`: how many signers and how many certificates there are.
fn pkcs7(bytes: &[u8]) -> Option<(usize, usize)> {
    let start = Buffer::encoded(bytes)?;
    signed(start.clone(), false).or_else(|| signed(start, true))
}

fn signed(mut b: Buffer, old_style: bool) -> Option<(usize, usize)> {
    let (kind, content) = content_info(&mut b, old_style)?;
    let old = match &kind[..] {
        [42, 0x86, 0x48, 0x86, 0xF7, 13, 1, 7, 2] => false,
        [42, 0x86, 0x48, 0xC3, 0xFB, 77, 1, 7, 2] => true,
        _ => return Some((0, 0)),
    };
    let mut b = content.filter(|c| matches!(c.tag, SET | SEQUENCE))?.inside;
    if b.read()? != 2 {
        return None;
    }
    let length = b.length()??;
    b.integer(length)?;
    b.values(Some(SET))?;
    content_info(&mut b, false)?;
    let mut certificates = 0;
    if old {
        for c in b.values(Some(SET))? {
            certificate(c)?;
            certificates += 1;
        }
        b.values(Some(SET))?;
    } else {
        if *b.rest().first()? == 0xA0 {
            for c in b.values(None)?.into_iter().filter(|c| c.tag == SEQUENCE) {
                certificate(c)?;
                certificates += 1;
            }
        }
        if *b.rest().first()? == 0xA1 {
            b.values(None)?;
        }
    }
    Some((b.values(Some(SET))?.len(), certificates))
}

fn content_info(b: &mut Buffer, old_style: bool) -> Option<(Vec<u8>, Option<Value>)> {
    let info = b.values(Some(SEQUENCE))?;
    if info.len() > 2 {
        return None;
    }
    let kind = Buffer::encoded(&info.first()?.bytes()?)?.identifier()?;
    let content = match info.into_iter().nth(1) {
        Some(c) if old_style => Some(c),
        Some(c) => Some(Buffer::encoded(&c.bytes()?)?.values(None)?.into_iter().next()?),
        None if old_style => return None,
        None => None,
    };
    Some((kind, content))
}

fn algorithm(v: Value) -> Option<Vec<u8>> {
    if v.tag != SEQUENCE {
        return None;
    }
    let mut b = v.inside;
    let id = b.identifier()?;
    if b.left() > 0 {
        let parameters = b.value()?;
        if parameters.tag == 5 && parameters.length != 0 {
            return None;
        }
    }
    (b.left() == 0).then_some(id)
}

/// `X509CertificateImpl`: nothing where it is none.
fn certificate(v: Value) -> Option<()> {
    if v.tag != SEQUENCE {
        return None;
    }
    let mut b = v.inside;
    let (mut info, id, signature) = (b.value()?, algorithm(b.value()?)?, b.value()?);
    let padding = signature.inside.rest().first().copied()?;
    let is_bits = signature.tag == 3 && padding < 8 && (padding == 0 || signature.length > 1);
    if b.left() > 0 || !is_bits || info.tag != SEQUENCE {
        return None;
    }
    let b = &mut info.inside;
    let mut version = 0;
    let mut serial = b.value()?;
    if serial.is_context(0) {
        if serial.tag & 0x20 != 0 {
            let mut v = serial.inside.value()?;
            let n = v.inside.integer(v.length).filter(|n| v.tag == 2 && n.len() <= 16)?;
            let sign = if n[0] < 0x80 { 0 } else { -1i128 };
            version = i32::try_from(n.iter().fold(sign, |r, &b| r << 8 | i128::from(b))).ok()?;
        }
        serial = b.value()?;
    }
    let length = serial.length;
    serial.inside.integer(length).filter(|_| serial.tag == 2)?;
    if algorithm(b.value()?)? != id {
        return None;
    }
    names(name(b)?)?;
    let validity = b.value().filter(|v| v.tag == SEQUENCE && v.length > 0)?;
    let times = Buffer::encoded(&validity.bytes()?)?.values(Some(SEQUENCE))?;
    if times.len() != 2 || times.iter().any(|t| !matches!(t.tag, 0x17 | 0x18)) {
        return None;
    }
    let subject = name(b)?;
    if version == 0 {
        names(subject)?;
    }
    let mut key = b.value().filter(|k| k.tag == SEQUENCE)?;
    algorithm(key.inside.value()?)?;
    if b.left() == 0 {
        return Some(());
    }
    if version == 0 {
        return None;
    }
    let mut extra = b.value()?;
    for n in [1, 2] {
        if extra.is_context(n) {
            if b.left() == 0 {
                return Some(());
            }
            extra = b.value()?;
        }
    }
    (version == 2).then_some(())
}

/// `parseX500Name`: where it is no sequence, all that is left is taken for the inside of one.
fn name(b: &mut Buffer) -> Option<Option<Vec<Value>>> {
    let rest = b.rest().to_vec();
    if let Some(v) = b.values(Some(SEQUENCE)) {
        return Some(Some(v));
    }
    if rest.is_empty() {
        return Some(None);
    }
    let mut whole = vec![SEQUENCE];
    whole.extend(length_bytes(rest.len()));
    whole.extend(rest);
    Some(Some(Buffer::encoded(&whole)?.values(Some(SEQUENCE))?))
}

fn names(names: Option<Vec<Value>>) -> Option<()> {
    for n in names.into_iter().flatten() {
        if n.tag != SET || Buffer::encoded(&n.bytes()?)?.values(Some(SET))?.is_empty() {
            return None;
        }
    }
    Some(())
}
