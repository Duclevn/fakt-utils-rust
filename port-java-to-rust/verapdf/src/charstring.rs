//! The programs that draw glyphs, read as far as the width in them.

use crate::cff::Index;
use crate::cos::{Fault, io};
use std::collections::HashMap;

/// `CFFNumber`.
#[derive(Clone, Copy)]
pub enum Number {
    Int(i32),
    Real(f32),
}

impl Number {
    pub fn integer(&self) -> i64 {
        match self {
            Number::Int(i) => (*i).into(),
            Number::Real(r) => *r as i64,
        }
    }

    pub fn real(&self) -> f32 {
        match self {
            Number::Int(i) => *i as f32,
            Number::Real(r) => *r,
        }
    }
}

/// `BaseCharStringParser`: subroutines are read from the top of a stack of streams.
struct Reader {
    streams: Vec<(Vec<u8>, usize)>,
    stack: Vec<Number>,
}

/// More are only there where a subroutine calls itself without an end.
const MOST_STREAMS: usize = 10_000;

impl Reader {
    fn byte(&mut self) -> Option<u8> {
        while let Some((data, pos)) = self.streams.last_mut() {
            if let Some(&b) = data.get(*pos) {
                *pos += 1;
                return Some(b);
            }
            self.streams.pop();
        }
        None
    }

    fn some(&mut self) -> i32 {
        self.byte().unwrap_or(0).into()
    }

    fn whole(&mut self) -> i32 {
        (0..4).fold(0, |n, _| n << 8 | self.some())
    }

    /// A number of one or two bytes.
    fn number(&mut self, first: i32) -> Option<i32> {
        match first {
            32..=246 => Some(first - 139),
            247..=250 => Some((first - 247 << 8) + self.some() + 108),
            251..=254 => Some(-(first - 251 << 8) - self.some() - 108),
            _ => None,
        }
    }

    fn drop(&mut self, n: usize) {
        self.stack.truncate(self.stack.len().saturating_sub(n));
    }
}

/// `Type1CharStringParser`.
pub fn type1(string: Vec<u8>, subroutines: Option<&HashMap<i32, Number>>) -> Option<Number> {
    let mut r = Reader { streams: vec![(string, 0)], stack: Vec::new() };
    while let Some(b) = r.byte() {
        if b > 31 {
            let n = r.number(b.into()).unwrap_or_else(|| r.whole());
            r.stack.push(Number::Int(n));
            continue;
        }
        match b {
            4 | 6 | 7 | 22 => r.drop(1),
            1 | 3 | 5 | 21 => r.drop(2),
            30 | 31 => r.drop(4),
            8 => r.drop(6),
            13 => return r.stack.pop(),
            10 => {
                if let Some(n) = r.stack.pop()
                    && let Some(&width) = subroutines.and_then(|s| s.get(&(n.integer() as i32)))
                {
                    return Some(width);
                }
            }
            12 => match r.some() {
                33 => r.drop(2),
                6 => r.drop(5),
                1 | 2 => r.drop(6),
                17 => r.drop(1),
                7 => {
                    r.drop(1);
                    return r.stack.pop();
                }
                12 if r.stack.len() > 1 => {
                    let b = f64::from(r.stack.pop()?.real());
                    let a = f64::from(r.stack.pop()?.real());
                    r.stack.push(Number::Real((a / b) as f32));
                }
                _ => {}
            },
            _ => {}
        }
    }
    None
}

/// `Type2CharStringParser`: the first operator tells whether a width comes before its arguments.
pub fn type2(string: Vec<u8>, locals: Option<&Index>, bias: i32, globals: &Index, global_bias: i32) -> Result<Option<Number>, Fault> {
    let mut r = Reader { streams: vec![(string, 0)], stack: Vec::new() };
    while let Some(b) = r.byte() {
        if b > 31 {
            let n = match r.number(b.into()) {
                Some(n) => Number::Int(n),
                None => Number::Real(r.whole() as f32 / 65536.0),
            };
            r.stack.push(n);
            continue;
        }
        let n = r.stack.len();
        let has_width = match b {
            28 => {
                let n = r.some() << 8 | r.some();
                r.stack.push(Number::Int((n as i16).into()));
                continue;
            }
            10 | 29 => {
                let (list, bias) = if b == 10 { (locals, bias) } else { (Some(globals), global_bias) };
                if let Some(n) = r.stack.pop() {
                    let n = (n.integer() as i32).wrapping_add(bias);
                    if let Some(list) = list.filter(|l| l.len() > n.max(0) as usize) {
                        if r.streams.len() > MOST_STREAMS {
                            return io("a subroutine calls itself");
                        }
                        r.streams.push((list.get(n)?, 0));
                    }
                }
                continue;
            }
            11 => continue,
            1 | 3 | 18 | 19 | 20 | 23 => n % 2 == 1,
            14 => n != 0 && n != 4,
            4 | 22 => n > 1,
            21 => n > 2,
            _ => false,
        };
        return Ok(if has_width { Some(r.stack[0]) } else { None });
    }
    Ok(None)
}
