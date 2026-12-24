//! Tokenizer for XPath 2.0 expressions.

use crate::XPathError;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    /// An NCName or QName, possibly with a wildcard part (`*:x`, `p:*`).
    Name(String),
    Var(String),
    Str(String),
    Int(String),
    Dec(String),
    Dbl(String),
    Star,
    Slash,
    DSlash,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Dot,
    DDot,
    At,
    ColonColon,
    Pipe,
    Plus,
    Minus,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    LtLt,
    GtGt,
    Question,
    Eof,
}

pub struct Lexer<'s> {
    src: &'s [u8],
    text: &'s str,
    pos: usize,
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-' || c == '.' || c == '\u{B7}'
}

impl<'s> Lexer<'s> {
    pub fn new(text: &'s str) -> Self {
        Lexer { src: text.as_bytes(), text, pos: 0 }
    }

    fn peek_char(&self) -> Option<char> {
        self.text[self.pos..].chars().next()
    }

    fn peek_char_at(&self, off: usize) -> Option<char> {
        self.text.get(self.pos + off..).and_then(|s| s.chars().next())
    }

    fn skip_ws_and_comments(&mut self) -> Result<(), XPathError> {
        loop {
            while let Some(c) = self.peek_char() {
                if matches!(c, ' ' | '\t' | '\r' | '\n') {
                    self.pos += c.len_utf8();
                } else {
                    break;
                }
            }
            if self.text[self.pos..].starts_with("(:") {
                let mut depth = 0usize;
                while self.pos < self.src.len() {
                    if self.text[self.pos..].starts_with("(:") {
                        depth += 1;
                        self.pos += 2;
                    } else if self.text[self.pos..].starts_with(":)") {
                        depth -= 1;
                        self.pos += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        self.pos += self.peek_char().map(char::len_utf8).unwrap_or(1);
                    }
                }
                if depth != 0 {
                    return Err(XPathError::Syntax("unterminated comment".into()));
                }
            } else {
                return Ok(());
            }
        }
    }

    fn ncname(&mut self) -> Option<String> {
        let start = self.pos;
        match self.peek_char() {
            Some(c) if is_name_start(c) => self.pos += c.len_utf8(),
            _ => return None,
        }
        while let Some(c) = self.peek_char() {
            if is_name_char(c) {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        Some(self.text[start..self.pos].to_string())
    }

    pub fn tokenize(mut self) -> Result<Vec<Tok>, XPathError> {
        let mut out = Vec::new();
        loop {
            self.skip_ws_and_comments()?;
            let Some(c) = self.peek_char() else {
                out.push(Tok::Eof);
                return Ok(out);
            };
            let tok = match c {
                '"' | '\'' => self.string(c)?,
                '0'..='9' => self.number(),
                '.' if matches!(self.peek_char_at(1), Some('0'..='9')) => self.number(),
                '$' => {
                    self.pos += 1;
                    self.skip_ws_and_comments()?;
                    let mut name = self.ncname().ok_or_else(|| XPathError::Syntax("bad variable name".into()))?;
                    if self.peek_char() == Some(':') && self.peek_char_at(1).is_some_and(is_name_start) {
                        self.pos += 1;
                        name.push(':');
                        name.push_str(&self.ncname().unwrap());
                    }
                    Tok::Var(name)
                }
                '*' => {
                    self.pos += 1;
                    if self.peek_char() == Some(':') && self.peek_char_at(1).is_some_and(is_name_start) {
                        self.pos += 1;
                        let local = self.ncname().unwrap();
                        Tok::Name(format!("*:{local}"))
                    } else {
                        Tok::Star
                    }
                }
                c if is_name_start(c) => {
                    let mut name = self.ncname().unwrap();
                    if self.peek_char() == Some(':') {
                        match self.peek_char_at(1) {
                            Some(n) if is_name_start(n) => {
                                self.pos += 1;
                                name.push(':');
                                name.push_str(&self.ncname().unwrap());
                            }
                            Some('*') => {
                                self.pos += 2;
                                name.push_str(":*");
                            }
                            _ => {}
                        }
                    }
                    Tok::Name(name)
                }
                _ => self.symbol()?,
            };
            out.push(tok);
        }
    }

    fn string(&mut self, q: char) -> Result<Tok, XPathError> {
        self.pos += 1;
        let mut s = String::new();
        loop {
            let Some(c) = self.peek_char() else {
                return Err(XPathError::Syntax("unterminated string literal".into()));
            };
            self.pos += c.len_utf8();
            if c == q {
                if self.peek_char() == Some(q) {
                    self.pos += 1;
                    s.push(q);
                } else {
                    return Ok(Tok::Str(s));
                }
            } else {
                s.push(c);
            }
        }
    }

    fn number(&mut self) -> Tok {
        let start = self.pos;
        let mut has_dot = false;
        while let Some(c) = self.peek_char() {
            if c.is_ascii_digit() {
                self.pos += 1;
            } else if c == '.' && !has_dot {
                has_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if matches!(self.peek_char(), Some('e' | 'E')) {
            let save = self.pos;
            self.pos += 1;
            if matches!(self.peek_char(), Some('+' | '-')) {
                self.pos += 1;
            }
            if matches!(self.peek_char(), Some('0'..='9')) {
                while matches!(self.peek_char(), Some('0'..='9')) {
                    self.pos += 1;
                }
                return Tok::Dbl(self.text[start..self.pos].to_string());
            }
            self.pos = save;
        }
        let s = self.text[start..self.pos].to_string();
        if has_dot { Tok::Dec(s) } else { Tok::Int(s) }
    }

    fn symbol(&mut self) -> Result<Tok, XPathError> {
        let rest = &self.text[self.pos..];
        let two = [
            ("//", Tok::DSlash),
            ("..", Tok::DDot),
            ("::", Tok::ColonColon),
            ("!=", Tok::Ne),
            ("<=", Tok::Le),
            (">=", Tok::Ge),
            ("<<", Tok::LtLt),
            (">>", Tok::GtGt),
        ];
        for (s, t) in two {
            if rest.starts_with(s) {
                self.pos += 2;
                return Ok(t);
            }
        }
        let c = rest.chars().next().unwrap();
        self.pos += c.len_utf8();
        Ok(match c {
            '/' => Tok::Slash,
            '(' => Tok::LParen,
            ')' => Tok::RParen,
            '[' => Tok::LBracket,
            ']' => Tok::RBracket,
            ',' => Tok::Comma,
            '.' => Tok::Dot,
            '@' => Tok::At,
            '|' => Tok::Pipe,
            '+' => Tok::Plus,
            '-' => Tok::Minus,
            '=' => Tok::Eq,
            '<' => Tok::Lt,
            '>' => Tok::Gt,
            '?' => Tok::Question,
            other => return Err(XPathError::Syntax(format!("unexpected character '{other}'"))),
        })
    }
}
