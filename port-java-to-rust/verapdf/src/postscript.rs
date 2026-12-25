//! `org.verapdf.parser.postscript`: as much of PostScript as Type 1 fonts and character maps are read with.

use crate::cos::{Fault, Lexer, Text, Tok, io};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

type Res<T> = Result<T, Fault>;
type Items = Rc<RefCell<Vec<Item>>>;

#[derive(Clone)]
pub enum Item {
    Empty,
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Str(Rc<Text>),
    Name(Rc<str>),
    Operator(Rc<str>),
    Array(Items),
    Procedure(Items),
    /// Always empty: what is defined goes into one dictionary for all.
    Dict,
    Mark,
}

fn fatal<T>(why: &str) -> Res<T> {
    Err(Fault::Fatal(why.into()))
}

impl Item {
    pub fn is_number(&self) -> bool {
        matches!(self, Item::Int(_) | Item::Real(_))
    }

    pub fn real(&self) -> f64 {
        match self {
            Item::Int(i) => *i as f64,
            Item::Real(r) => *r,
            _ => 0.0,
        }
    }

    pub fn integer(&self) -> Option<i64> {
        match self {
            Item::Int(i) => Some(*i),
            Item::Real(r) => Some(*r as i64),
            Item::Str(s) => Some(s.bytes.len() as i64),
            _ => None,
        }
    }

    fn whole(&self) -> i64 {
        self.integer().unwrap_or(0)
    }

    pub fn text(&self) -> Option<String> {
        match self {
            Item::Str(s) => Some(s.string()),
            Item::Name(n) | Item::Operator(n) => Some(n.to_string()),
            _ => None,
        }
    }

    pub fn items(&self) -> Option<Vec<Item>> {
        if let Item::Array(a) | Item::Procedure(a) = self { Some(a.borrow().clone()) } else { None }
    }
}

/// `PSParser`: `NotSeekableCOSParser` for PostScript.
pub struct Parser {
    pub lex: Lexer,
    fresh: bool,
    ready: VecDeque<Item>,
    integers: VecDeque<i64>,
    depth: usize,
}

impl Parser {
    pub fn new(src: Rc<[u8]>) -> Parser {
        let mut lex = Lexer::new(src);
        lex.ps = true;
        Parser { lex, fresh: true, ready: VecDeque::new(), integers: VecDeque::new(), depth: 0 }
    }

    pub fn next(&mut self) -> Res<Item> {
        loop {
            if let Some(o) = self.ready.pop_front() {
                return Ok(o);
            }
            if self.fresh {
                self.lex.next()?;
            }
            self.fresh = true;
            let t = &self.lex.token;
            if t.kind == Tok::Integer {
                self.integers.push_back(t.integer);
                if self.integers.len() == 3 {
                    return Ok(Item::Int(self.integers.pop_front().unwrap()));
                }
                continue;
            }
            if t.kind == Tok::Keyword && t.keyword == "R" && self.integers.len() == 2 {
                self.integers.clear();
                return Ok(Item::Empty);
            }
            if let Some(first) = self.integers.pop_front() {
                self.ready.extend(self.integers.drain(..).map(Item::Int));
                self.fresh = false;
                return Ok(Item::Int(first));
            }
            break;
        }
        let t = &self.lex.token;
        Ok(match t.kind {
            Tok::Keyword => match t.keyword {
                "" => Item::Operator(t.text().into()),
                "null" => Item::Null,
                "true" => Item::Bool(true),
                "false" => Item::Bool(false),
                _ => Item::Empty,
            },
            Tok::Real => Item::Real(t.real),
            Tok::Literal | Tok::Hex => Item::Str(Rc::new(Text::new(t.value.clone()))),
            Tok::Name => Item::Name(t.text().into()),
            // Names, and no operators: they end up on the stack.
            Tok::OpenDict => Item::Name("<<".into()),
            Tok::CloseDict => Item::Name(">>".into()),
            Tok::OpenArray => Item::Array(self.array()?),
            Tok::StartProc => Item::Procedure(self.array()?),
            _ => Item::Empty,
        })
    }

    fn array(&mut self) -> Res<Items> {
        if self.depth == 256 {
            return fatal("StackOverflowError");
        }
        self.depth += 1;
        let mut items = Vec::new();
        loop {
            match self.next()? {
                Item::Empty => break,
                o => items.push(o),
            }
        }
        self.depth -= 1;
        if !matches!(self.lex.token.kind, Tok::CloseArray | Tok::EndProc) {
            return io("invalid array syntax");
        }
        Ok(Rc::new(RefCell::new(items)))
    }
}

/// The operand stack and `userDict`, with what `PSOperator` does to them.
#[derive(Default)]
pub struct Machine {
    pub stack: Vec<Item>,
    pub dict: HashMap<String, Item>,
}

const LARGEST_ARRAY: i64 = 1 << 16;
const MOST_ROUNDS: i64 = 10_000;

impl Machine {
    /// `PSObject.execute`.
    pub fn execute(&mut self, item: &Item) -> Res<()> {
        match item {
            Item::Operator(o) => self.operator(o),
            Item::Empty => Ok(()),
            other => {
                self.stack.push(other.clone());
                Ok(())
            }
        }
    }

    /// `Stack.pop`.
    fn take(&mut self) -> Res<Item> {
        self.stack.pop().map_or_else(|| fatal("EmptyStackException"), Ok)
    }

    fn top(&self) -> Res<Item> {
        self.stack.last().cloned().map_or_else(|| fatal("EmptyStackException"), Ok)
    }

    fn some(&mut self) -> Res<Item> {
        self.stack.pop().map_or_else(|| io("Operand stack is empty"), Ok)
    }

    fn number(&mut self) -> Res<Item> {
        let n = self.some()?;
        if n.is_number() { Ok(n) } else { io("top element is not a number") }
    }

    fn boolean(&mut self) -> Res<bool> {
        if let Item::Bool(b) = self.some()? { Ok(b) } else { io("top element is not a boolean") }
    }

    /// The top one, and the one below it.
    fn two_numbers(&mut self) -> Res<(Item, Item)> {
        if self.stack.len() < 2 {
            return io("Stack doesn't have two elements");
        }
        Ok((self.number()?, self.number()?))
    }

    fn run(&mut self, procedure: &Item) -> Res<()> {
        for item in procedure.items().unwrap_or_default() {
            self.execute(&item)?;
        }
        Ok(())
    }

    fn operator(&mut self, name: &str) -> Res<()> {
        let result = match name {
            "{" | "}" => return Ok(()),
            "if" | "ifelse" => {
                let other = if name == "if" { None } else { self.stack.pop() };
                let (then, Some(Item::Bool(so))) = (self.stack.pop(), self.stack.pop()) else {
                    return io("Can't execute if operator");
                };
                let is_procedure = |p: &Option<Item>| matches!(p, Some(Item::Procedure(_)));
                if !is_procedure(&then) || (name == "ifelse" && !is_procedure(&other)) {
                    return io("Can't execute if operator");
                }
                return if let Some(p) = if so { then } else { other } { self.run(&p) } else { Ok(()) };
            }
            "dup" => self.top()?,
            "exch" => {
                let (a, b) = (self.take()?, self.take()?);
                self.stack.push(a);
                b
            }
            "pop" => {
                self.take()?;
                return Ok(());
            }
            "copy" => {
                let n = self.number()?.whole();
                let size = self.stack.len();
                if (size as i64) < n {
                    return io("Stack does not contain enough elements to copy");
                }
                let Ok(n) = usize::try_from(n) else { return fatal("IndexOutOfBoundsException") };
                self.stack.extend_from_within(size - n..);
                return Ok(());
            }
            "index" => {
                let n = self.number()?.whole();
                let size = self.stack.len() as i64;
                if size < n {
                    return io("Stack does not contain enough elements");
                }
                match usize::try_from(size - n - 1).ok().and_then(|i| self.stack.get(i)) {
                    Some(o) => o.clone(),
                    None => return fatal("ArrayIndexOutOfBoundsException"),
                }
            }
            "roll" => return self.roll(),
            "clear" => {
                self.stack.clear();
                return Ok(());
            }
            "count" => Item::Int(self.stack.len() as i64),
            "mark" | "<<" => Item::Mark,
            "cleartomark" => {
                while !matches!(self.top()?, Item::Mark) {
                    self.stack.pop();
                }
                return Ok(());
            }
            "counttomark" => {
                let above = self.stack.iter().rev().take_while(|o| !matches!(o, Item::Mark)).count();
                match self.stack.len() {
                    0 => return Ok(()),
                    all => Item::Int(above.min(all - 1) as i64),
                }
            }
            "and" | "or" | "xor" => {
                if self.stack.len() < 2 {
                    return io("Stack doesn't have two elements");
                }
                let (a, b) = (self.boolean()?, self.boolean()?);
                Item::Bool(match name {
                    "and" => a && b,
                    "or" => a || b,
                    _ => a ^ b,
                })
            }
            "not" => Item::Bool(!self.boolean()?),
            "true" => Item::Bool(true),
            "false" => Item::Bool(false),
            "bitshift" => Item::Int(self.number()?.whole() >> 1),
            "abs" | "neg" | "ceiling" | "floor" | "round" | "truncate" | "sqrt" | "cos" | "atan" | "sin" | "exp" | "cvi" | "cvr" | "ln"
            | "log" => {
                let r = self.number()?.real();
                match name {
                    "abs" => Item::Real(r.abs()),
                    "neg" => Item::Real(-r),
                    "ceiling" => Item::Int(r.ceil() as i64),
                    "floor" => Item::Int(r.floor() as i64),
                    "round" => Item::Int((r + 0.5).floor() as i64),
                    "truncate" => Item::Int(r as i64),
                    "sqrt" => Item::Real(r.sqrt()),
                    "cos" => Item::Real(r.cos()),
                    "atan" => Item::Real(r.atan()),
                    "sin" => Item::Real(r.sin()),
                    "exp" => Item::Real(r.exp()),
                    "cvi" => Item::Int(i64::from(r as i32)),
                    "ln" => Item::Real(r.ln()),
                    "log" => Item::Real(r.log10()),
                    _ => Item::Real(r),
                }
            }
            "add" | "div" | "idiv" | "mod" | "mul" | "sub" | "eq" | "ne" | "gt" | "ge" | "lt" | "le" => {
                let (b, a) = self.two_numbers()?;
                let (x, y) = (a.real(), b.real());
                match name {
                    "add" => Item::Real(x + y),
                    "div" => Item::Real(x / y),
                    "mul" => Item::Real(x * y),
                    "sub" => Item::Real(x - y),
                    "idiv" | "mod" if b.whole() == 0 => return fatal("ArithmeticException"),
                    "idiv" => Item::Int(a.whole().wrapping_div(b.whole())),
                    "mod" => Item::Int(a.whole().wrapping_rem(b.whole())),
                    "eq" => Item::Bool(x.to_bits() == y.to_bits()),
                    "ne" => Item::Bool(x.to_bits() != y.to_bits()),
                    "gt" => Item::Bool(x > y),
                    "ge" => Item::Bool(x >= y),
                    "lt" => Item::Bool(x < y),
                    _ => Item::Bool(x <= y),
                }
            }
            "dict" => {
                self.number()?;
                Item::Dict
            }
            "begin" => {
                self.stack.pop();
                return Ok(());
            }
            "length" => match self.some()? {
                Item::Dict => Item::Int(0),
                Item::Array(a) | Item::Procedure(a) => Item::Int(a.borrow().len() as i64),
                _ => return io("Can't execute length operator"),
            },
            "def" => {
                if self.stack.len() > 1 {
                    let (value, key) = (self.take()?, self.take()?);
                    if let Some(key) = key.text() {
                        self.dict.insert(key, value);
                    }
                }
                return Ok(());
            }
            "load" => {
                let Some(key) = self.some()?.text() else { return io("Can't execute load operator") };
                match self.dict.get(&key) {
                    Some(v) => v.clone(),
                    None => return Ok(()),
                }
            }
            "array" => {
                let n = self.number()?.whole();
                if !(0..=LARGEST_ARRAY).contains(&n) {
                    return io("Array size is out of range");
                }
                Item::Array(Rc::new(RefCell::new(vec![Item::Empty; n as usize])))
            }
            "put" => {
                if self.stack.len() >= 3 {
                    let (value, at) = (self.take()?, self.number()?.whole() as i32);
                    if let Item::Array(a) | Item::Procedure(a) = self.take()? {
                        return match usize::try_from(at).ok().and_then(|at| a.borrow_mut().get_mut(at).map(|o| *o = value)) {
                            Some(()) => Ok(()),
                            None => io("Index greater than array size or less than 0"),
                        };
                    }
                }
                return io("Problem with stack");
            }
            "for" => {
                let Some(body @ Item::Procedure(_)) = self.stack.pop() else { return io("Can't execute for operator") };
                let (limit, step, first) = (self.number()?.whole(), self.number()?.whole(), self.number()?.whole());
                if step == 0 || (step > 0 && first > limit) || (step < 0 && first < limit) {
                    return Ok(());
                }
                let rounds = (limit.wrapping_sub(first).wrapping_div(step)).wrapping_abs().wrapping_add(1);
                if rounds > MOST_ROUNDS {
                    return io("Loop iteration count is too large");
                }
                for i in 0..rounds {
                    self.stack.push(Item::Int(first.wrapping_add(step.wrapping_mul(i))));
                    self.run(&body)?;
                }
                return Ok(());
            }
            "StandardEncoding" => {
                if matches!(self.stack.last(), Some(Item::Name(n)) if &**n == "Encoding") {
                    self.stack.pop();
                    self.dict.insert("Encoding".into(), Item::Name("StandardEncoding".into()));
                }
                return Ok(());
            }
            _ => match self.dict.get(name) {
                Some(v) => v.clone(),
                None => return Ok(()),
            },
        };
        self.stack.push(result);
        Ok(())
    }

    fn roll(&mut self) -> Res<()> {
        let (j, n) = self.two_numbers()?;
        let (mut j, n) = (j.whole() as i32, n.whole() as i32);
        if n == 0 {
            return fatal("ArithmeticException");
        }
        if j < 0 {
            j = n - j.wrapping_abs().wrapping_rem(n);
        }
        if (self.stack.len() as i64) < i64::from(n) {
            return io("Stack has less than n elements");
        }
        let taken: Vec<Item> = (0..n).filter_map(|_| self.stack.pop()).collect();
        let split = j.wrapping_sub(1).wrapping_rem(n);
        for i in (0..=split).rev().chain((split + 1..n).rev()) {
            match usize::try_from(i).ok().and_then(|i| taken.get(i)) {
                Some(o) => self.stack.push(o.clone()),
                None => return fatal("IndexOutOfBoundsException"),
            }
        }
        Ok(())
    }
}
