//! `PDFStreamParser`: a content stream as operands and operators.

use crate::cos::{Dict, Fault, Kind, Obj, ObjectParser, Text, Tok, is_space};
use std::rc::{Rc, Weak};

pub enum Token {
    Operand(Obj),
    Operator(String),
    /// `BI`, with the parameters of the image after it.
    Image(Obj),
}

const OPERATORS: &str = " b B BMC BDC b* B* BX c cm d Do EMC EX f F f* gs h i J j l M m MP DP n Q q re ri s S sh v W w W* y \
    CS cs SCN scn SC sc G g RG rg K k BI ID EI ET BT Td TD Tm T* Tj TJ ' \" Tc Tw Tz TL Tf Tr Ts d0 d1 ";

fn is_operator(name: &str) -> bool {
    !name.contains(' ') && OPERATORS.contains(&format!(" {name} "))
}

struct Parser {
    objects: ObjectParser,
    /// `Length` of the image last begun: none given is no limit.
    image_length: Option<i64>,
}

/// All of them, up to the end or to what Java takes for the end.
pub fn tokens(data: Rc<[u8]>) -> Result<Vec<Token>, Fault> {
    let mut p = Parser { objects: ObjectParser::new(data, Weak::new(), false), image_length: Some(0) };
    let mut out = Vec::new();
    while let Some(t) = p.next()? {
        out.push(t);
    }
    Ok(out)
}

/// `getInlineImageKey`: by the short name of the key, or by the long one.
pub fn image_key(image: &Obj, short: &str, long: &str) -> Obj {
    image.key(if image.known(short) { short } else { long })
}

impl Parser {
    fn next(&mut self) -> Result<Option<Token>, Fault> {
        let lex = &mut self.objects.lex;
        lex.skip_spaces(true);
        let Ok(c) = u8::try_from(lex.peek()) else { return Ok(None) };
        Ok(Some(match c {
            b'(' => {
                lex.next()?;
                Token::Operand(Obj::Str(Rc::new(Text::new(lex.token.value.clone()))))
            }
            b'<' if lex.src.get(lex.pos + 1) == Some(&b'<') => Token::Operand(self.objects.dictionary()?),
            b'<' => {
                lex.next()?;
                let t = &lex.token;
                let text = Text { bytes: t.value.clone(), hex: true, hex_count: t.hex_count, only_hex: t.only_hex };
                Token::Operand(Obj::Str(Rc::new(text)))
            }
            b'[' => Token::Operand(self.objects.array()?),
            b'/' => Token::Operand(self.objects.name()?),
            b'n' | b't' | b'f' => {
                let word = lex.until_delimiter();
                match (c, word.as_str()) {
                    (b'n', "null") => Token::Operand(Obj::Null),
                    (b't' | b'f', "true") => Token::Operand(Obj::Bool(true)),
                    (b't' | b'f', "false") => Token::Operand(Obj::Bool(false)),
                    _ => Token::Operator(word),
                }
            }
            b'.' | b'0'..=b'9' | b'+' | b'-' => {
                lex.next()?;
                match lex.token.kind {
                    Tok::Real => Token::Operand(Obj::Real(lex.token.real)),
                    Tok::Integer => Token::Operand(Obj::Int(lex.token.integer)),
                    _ => return Ok(None),
                }
            }
            b'B' => {
                lex.next()?;
                let word = lex.token.text();
                if word == "BI" { self.image()? } else { Token::Operator(word) }
            }
            b'I' => {
                if lex.byte() != 73 || lex.byte() != 68 {
                    return Err(Fault::Io("Corrupted inline image operator".into()));
                }
                if is_space(lex.peek()) {
                    lex.byte();
                }
                self.skip_image();
                Token::Operator("ID".into())
            }
            _ => {
                let word = self.operator();
                if word.is_empty() {
                    return Ok(None);
                }
                Token::Operator(word)
            }
        }))
    }

    fn image(&mut self) -> Result<Token, Fault> {
        let mut dict = Dict::default();
        self.image_length = None;
        let mut next = self.next()?;
        while let Some(Token::Operand(Obj::Name(key))) = &next {
            if let Some(Token::Operand(value)) = self.next()? {
                dict.set(key, value);
                let image = Obj::dict_of(std::mem::take(&mut dict));
                self.image_length = image_key(&image, "L", "Length").integer();
                if let Obj::Dict(d) = image {
                    dict = Rc::try_unwrap(d).unwrap_or_default();
                }
            }
            next = self.next()?;
        }
        match next {
            Some(Token::Image(_)) => {}
            Some(Token::Operator(o)) if o == "ID" => {}
            _ => return Err(Fault::Io("Unexpected token instead of operator in operator parsing".into())),
        }
        Ok(Token::Image(Obj::dict_of(dict)))
    }

    fn operator(&mut self) -> String {
        let lex = &mut self.objects.lex;
        lex.skip_spaces(false);
        let mut word = String::new();
        let mut next = lex.peek();
        while !lex.eof() && !is_space(next) && !matches!(next, 40 | 47 | 48..=57 | 60 | 91 | 93) {
            let c = lex.byte();
            word.push(char::from(c as u8));
            if !lex.eof() {
                next = lex.peek();
                if c == 100 && matches!(next, 48 | 49) {
                    word.push(char::from(lex.byte() as u8));
                    next = lex.peek();
                }
            }
        }
        word
    }

    /// `readInlineImage`: up to an `EI` that something known comes after.
    fn skip_image(&mut self) {
        let start = self.objects.lex.pos;
        let least = self.image_length.unwrap_or(i64::MIN);
        let mut before = self.objects.lex.byte();
        let mut now = self.objects.lex.byte();
        while !self.objects.lex.eof() {
            let lex = &self.objects.lex;
            if before == 69 && now == 73 && (lex.pos - start) as i64 >= least && is_space(lex.peek()) && self.goes_on() {
                return;
            }
            before = now;
            now = self.objects.lex.byte();
        }
    }

    fn goes_on(&mut self) -> bool {
        let pos = self.objects.lex.pos;
        let known = match self.next() {
            Ok(Some(Token::Operator(o))) => is_operator(&o),
            Ok(_) => true,
            Err(_) => false,
        };
        self.objects.lex.pos = pos;
        known
    }
}

/// Whether an operand is of that kind itself, and no reference to one.
pub fn is(o: Option<&Obj>, kind: Kind) -> bool {
    o.is_some_and(|o| o.kind() == kind)
}
