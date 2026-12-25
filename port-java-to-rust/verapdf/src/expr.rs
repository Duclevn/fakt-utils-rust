//! The tests of the rules: the part of JavaScript they are written in, over the properties of one object.
//!
//! Java runs them with Rhino, where a missing property is `null`, and where a method of `null` is an error that ends
//! the whole validation.

use regex::Regex;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Null,
    Bool(bool),
    Num(f64),
    Str(Rc<str>),
    List(Rc<Vec<Val>>),
}

impl From<bool> for Val {
    fn from(b: bool) -> Val {
        Val::Bool(b)
    }
}
impl From<i64> for Val {
    fn from(i: i64) -> Val {
        Val::Num(i as f64)
    }
}
impl From<usize> for Val {
    fn from(i: usize) -> Val {
        Val::Num(i as f64)
    }
}
impl From<f64> for Val {
    fn from(d: f64) -> Val {
        Val::Num(d)
    }
}
impl From<&str> for Val {
    fn from(s: &str) -> Val {
        Val::Str(s.into())
    }
}
impl From<String> for Val {
    fn from(s: String) -> Val {
        Val::Str(s.into())
    }
}
impl<T: Into<Val>> From<Option<T>> for Val {
    fn from(o: Option<T>) -> Val {
        o.map_or(Val::Null, Into::into)
    }
}

impl Val {
    fn truthy(&self) -> bool {
        match self {
            Val::Null => false,
            Val::Bool(b) => *b,
            Val::Num(n) => *n != 0.0 && !n.is_nan(),
            Val::Str(s) => !s.is_empty(),
            Val::List(_) => true,
        }
    }

    fn number(&self) -> f64 {
        match self {
            Val::Null => 0.0,
            Val::Bool(b) => f64::from(u8::from(*b)),
            Val::Num(n) => *n,
            Val::Str(s) if s.trim().is_empty() => 0.0,
            Val::Str(s) => s.trim().parse().unwrap_or(f64::NAN),
            Val::List(_) => f64::NAN,
        }
    }

    fn text(&self) -> String {
        match self {
            Val::Null => "null".into(),
            Val::Bool(b) => b.to_string(),
            Val::Num(n) => n.to_string(),
            Val::Str(s) => s.to_string(),
            Val::List(l) => l.iter().map(Val::text).collect::<Vec<_>>().join(","),
        }
    }

    /// `==`.
    fn same(&self, other: &Val) -> bool {
        match (self, other) {
            (Val::Null, Val::Null) => true,
            (Val::Null, _) | (_, Val::Null) => false,
            (Val::Str(a), Val::Str(b)) => a == b,
            _ => self.number() == other.number(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    Or,
    And,
    BitAnd,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Rem,
}

#[derive(Debug)]
pub enum Expr {
    Const(Val),
    Regex(Regex),
    Name(String),
    Not(Box<Expr>),
    Minus(Box<Expr>),
    Two(Op, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `a.name`
    Member(Box<Expr>, String),
    /// `a.name(b)`
    Call(Box<Expr>, String, Vec<Expr>),
    /// `name => body`
    Function(String, Box<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Num(f64),
    Str(String),
    Regex(String),
    Sign(&'static str),
}

const SIGNS: [&str; 22] = ["=>", "==", "!=", "<=", ">=", "&&", "||", "(", ")", "<", ">", "!", "?", ":", "&", "+", "-", "%", ".", ",", "[", "]"];

fn tokens(source: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = source.chars().collect();
    let mut i = 0;
    let mut out: Vec<Tok> = Vec::new();
    while i < c.len() {
        let start = i;
        if c[i].is_whitespace() {
            i += 1;
        } else if c[i].is_ascii_digit() {
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '.' || matches!(c[i], '+' | '-') && matches!(c[i - 1], 'e' | 'E')) {
                i += 1;
            }
            let s: String = c[start..i].iter().collect();
            out.push(Tok::Num(s.parse().map_err(|_| format!("number {s}"))?));
        } else if c[i].is_ascii_alphabetic() || c[i] == '_' {
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            out.push(Tok::Word(c[start..i].iter().collect()));
        } else if matches!(c[i], '"' | '\'') {
            let mut s = String::new();
            i += 1;
            while c.get(i).ok_or("open string")? != &c[start] {
                if c[i] == '\\' {
                    i += 1;
                    match c.get(i) {
                        Some('u') => {
                            let hex: String = c.get(i + 1..i + 5).ok_or("escape")?.iter().collect();
                            s.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).ok_or("escape")?);
                            i += 4;
                        }
                        Some(x) => s.push(*x),
                        None => return Err("open string".into()),
                    }
                } else {
                    s.push(c[i]);
                }
                i += 1;
            }
            i += 1;
            out.push(Tok::Str(s));
        } else if c[i] == '/' {
            let mut s = String::new();
            i += 1;
            let mut class = false;
            while c.get(i).ok_or("open pattern")? != &'/' || class {
                if c[i] == '\\' {
                    s.push(c[i]);
                    i += 1;
                }
                class = c[i] == '[' || class && c[i] != ']';
                s.push(*c.get(i).ok_or("open pattern")?);
                i += 1;
            }
            i += 1;
            out.push(Tok::Regex(s));
        } else {
            let sign = SIGNS.iter().find(|s| c[i..].iter().take(s.len()).copied().eq(s.chars())).ok_or_else(|| format!("sign {}", c[i]))?;
            i += sign.len();
            out.push(Tok::Sign(sign));
        }
    }
    Ok(out)
}

struct Parser {
    t: Vec<Tok>,
    i: usize,
}

impl Parser {
    fn sign(&mut self, s: &str) -> bool {
        let yes = matches!(self.t.get(self.i), Some(Tok::Sign(x)) if *x == s);
        self.i += usize::from(yes);
        yes
    }

    fn need(&mut self, s: &str) -> Result<(), String> {
        if self.sign(s) { Ok(()) } else { Err(format!("{s} expected at {}", self.i)) }
    }

    fn whole(&mut self) -> Result<Expr, String> {
        if let (Some(Tok::Word(w)), Some(Tok::Sign("=>"))) = (self.t.get(self.i), self.t.get(self.i + 1)) {
            let w = w.clone();
            self.i += 2;
            return Ok(Expr::Function(w, Box::new(self.whole()?)));
        }
        let test = self.level(0)?;
        if !self.sign("?") {
            return Ok(test);
        }
        let yes = self.whole()?;
        self.need(":")?;
        Ok(Expr::If(Box::new(test), Box::new(yes), Box::new(self.whole()?)))
    }

    fn level(&mut self, n: usize) -> Result<Expr, String> {
        const LEVELS: [&[(&str, Op)]; 7] = [
            &[("||", Op::Or)],
            &[("&&", Op::And)],
            &[("&", Op::BitAnd)],
            &[("==", Op::Eq), ("!=", Op::Ne)],
            &[("<=", Op::Le), (">=", Op::Ge), ("<", Op::Lt), (">", Op::Gt)],
            &[("+", Op::Add), ("-", Op::Sub)],
            &[("%", Op::Rem)],
        ];
        let Some(level) = LEVELS.get(n) else { return self.unary() };
        let mut left = self.level(n + 1)?;
        'more: loop {
            for (sign, op) in *level {
                if self.sign(sign) {
                    left = Expr::Two(*op, Box::new(left), Box::new(self.level(n + 1)?));
                    continue 'more;
                }
            }
            return Ok(left);
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.sign("!") {
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        if self.sign("-") {
            return Ok(Expr::Minus(Box::new(self.unary()?)));
        }
        let mut e = match self.t.get(self.i).cloned() {
            Some(Tok::Sign("(")) => {
                self.i += 1;
                let e = self.whole()?;
                self.need(")")?;
                self.i -= 1;
                e
            }
            Some(Tok::Num(n)) => Expr::Const(Val::Num(n)),
            Some(Tok::Str(s)) => Expr::Const(s.into()),
            Some(Tok::Regex(r)) => {
                // `\w` and `\d` are ASCII in JavaScript.
                let r = r.replace("\\w", "0-9A-Za-z_").replace("\\/", "/");
                Expr::Regex(Regex::new(&r).map_err(|e| e.to_string())?)
            }
            Some(Tok::Word(w)) => match w.as_str() {
                "null" => Expr::Const(Val::Null),
                "true" => Expr::Const(Val::Bool(true)),
                "false" => Expr::Const(Val::Bool(false)),
                _ => Expr::Name(w),
            },
            t => return Err(format!("{t:?} at {}", self.i)),
        };
        self.i += 1;
        while self.sign(".") {
            let Some(Tok::Word(name)) = self.t.get(self.i).cloned() else { return Err("name expected".into()) };
            self.i += 1;
            if !self.sign("(") {
                e = Expr::Member(Box::new(e), name);
                continue;
            }
            let mut args = Vec::new();
            while !self.sign(")") {
                args.push(self.whole()?);
                self.sign(",");
            }
            e = Expr::Call(Box::new(e), name, args);
        }
        Ok(e)
    }
}

pub fn parse(source: &str) -> Result<Expr, String> {
    let mut p = Parser { t: tokens(source)?, i: 0 };
    let e = p.whole()?;
    if p.i == p.t.len() { Ok(e) } else { Err(format!("more than an expression in {source}")) }
}

/// Where names come from: the variables of the profile, then the object.
pub type Names<'a> = &'a dyn Fn(&str) -> Result<Val, String>;

impl Expr {
    pub fn eval(&self, names: Names) -> Result<Val, String> {
        Ok(match self {
            Expr::Const(v) => v.clone(),
            Expr::Name(n) => names(n)?,
            Expr::Not(e) => Val::Bool(!e.eval(names)?.truthy()),
            Expr::Minus(e) => Val::Num(-e.eval(names)?.number()),
            Expr::If(test, yes, no) => if test.eval(names)?.truthy() { yes } else { no }.eval(names)?,
            Expr::Two(op, a, b) => {
                let a = a.eval(names)?;
                match op {
                    Op::Or if a.truthy() => return Ok(a),
                    Op::And if !a.truthy() => return Ok(a),
                    Op::Or | Op::And => return b.eval(names),
                    _ => {}
                }
                let b = b.eval(names)?;
                let (x, y) = (a.number(), b.number());
                match op {
                    Op::Eq => a.same(&b).into(),
                    Op::Ne => (!a.same(&b)).into(),
                    Op::Lt => (x < y).into(),
                    Op::Le => (x <= y).into(),
                    Op::Gt => (x > y).into(),
                    Op::Ge => (x >= y).into(),
                    Op::BitAnd => Val::Num(f64::from(x as i64 as i32 & y as i64 as i32)),
                    Op::Sub => Val::Num(x - y),
                    Op::Rem => Val::Num(x % y),
                    _ => Val::Num(x + y),
                }
            }
            Expr::Member(of, name) => match (of.eval(names)?, name.as_str()) {
                (Val::List(l), "length") => l.len().into(),
                (v, _) => return Err(format!("no {name} of {v:?}")),
            },
            Expr::Call(of, name, args) => {
                if let Expr::Regex(r) = &**of {
                    return Ok(r.is_match(&args[0].eval(names)?.text()).into());
                }
                if matches!(&**of, Expr::Name(n) if n == "Math") {
                    return Ok(Val::Num(args[0].eval(names)?.number().abs()));
                }
                match (of.eval(names)?, name.as_str(), args.as_slice()) {
                    (Val::Str(s), "length", []) => s.encode_utf16().count().into(),
                    (Val::Str(s), "indexOf", [what]) => s.find(&what.eval(names)?.text()).map_or(-1, |i| i as i64).into(),
                    (Val::Str(s), "search", [Expr::Regex(r)]) => r.find(&s).map_or(-1, |m| m.start() as i64).into(),
                    (Val::Str(s), "split", [what]) => {
                        // `String.split` of Java: without the empty ends.
                        let mut parts: Vec<&str> = s.split(&*what.eval(names)?.text()).collect();
                        while parts.len() > 1 && parts.last() == Some(&"") {
                            parts.pop();
                        }
                        Val::List(Rc::new(parts.into_iter().map(Val::from).collect()))
                    }
                    (Val::List(l), "filter", [Expr::Function(arg, body)]) => {
                        let mut left = Vec::new();
                        for v in l.iter() {
                            if body.eval(&|n| if n == arg { Ok(v.clone()) } else { names(n) })?.truthy() {
                                left.push(v.clone());
                            }
                        }
                        Val::List(Rc::new(left))
                    }
                    (v, ..) => return Err(format!("no {name}() of {v:?}")),
                }
            }
            Expr::Regex(_) | Expr::Function(..) => return Err("not a value".into()),
        })
    }
}

pub struct Rule {
    /// `6.1.2-1`
    pub id: &'static str,
    pub deferred: bool,
    pub test: Expr,
    pub description: String,
}

pub struct Variable {
    pub name: &'static str,
    pub value: Expr,
}

/// What there is to do for an object of one type.
#[derive(Default)]
pub struct Type {
    /// Its rules, then those of its parents.
    pub rules: Vec<Rc<Rule>>,
    pub variables: Vec<Rc<Variable>>,
    pub links: Vec<&'static str>,
}

fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match (c, if c == '\\' { it.next() } else { None }) {
            ('\\', Some('n')) => out.push('\n'),
            ('\\', Some('t')) => out.push('\t'),
            ('\\', Some(x)) => out.push(x),
            (c, _) => out.push(c),
        }
    }
    out
}

/// The rules of one flavour (`3a`, `3b`, `3u`, `4f`) by the type of the object, and the names of the variables.
pub fn profile(flavour: &str) -> Result<(HashMap<&'static str, Type>, Vec<&'static str>), String> {
    let mut rules: HashMap<&str, Vec<Rc<Rule>>> = HashMap::new();
    let mut variables: HashMap<&str, Vec<Rc<Variable>>> = HashMap::new();
    let mut names = Vec::new();
    for line in include_str!("../data/rules.tsv").lines() {
        let f: Vec<&'static str> = line.split('\t').collect();
        let [flavours, object, id, kind, test, description] = f[..] else { return Err(line.into()) };
        if !flavours.split(',').any(|x| x == flavour) {
            continue;
        }
        let test = parse(&plain(test)).map_err(|e| format!("{id}: {e}"))?;
        if kind == "variable" {
            names.push(id);
            variables.entry(object).or_default().push(Rc::new(Variable { name: id, value: test }));
        } else {
            let rule = Rule { id, deferred: kind == "deferred", test, description: plain(description) };
            rules.entry(object).or_default().push(Rc::new(rule));
        }
    }
    let model: HashMap<&str, [&'static str; 4]> = include_str!("../data/model.tsv")
        .lines()
        .filter_map(|l| <[&str; 4]>::try_from(l.split('\t').collect::<Vec<_>>()).ok())
        .map(|f| (f[0], f))
        .collect();
    let mut types = HashMap::new();
    for (name, [_, _, _, links]) in &model {
        let mut t = Type { links: links.split(',').filter(|l| !l.is_empty()).collect(), ..Type::default() };
        let mut at = *name;
        while let Some([_, parent, _, _]) = model.get(at) {
            t.rules.extend(rules.get(at).into_iter().flatten().cloned());
            t.variables.extend(variables.get(at).into_iter().flatten().cloned());
            at = parent;
        }
        types.insert(*name, t);
    }
    Ok((types, names))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(s: &str, x: Val) -> Result<Val, String> {
        parse(s).unwrap().eval(&|n| if n == "x" { Ok(x.clone()) } else { Err(n.into()) })
    }

    #[test]
    fn evaluates_as_rhino_does() {
        let yes = |s: &str, x: Val| assert_eq!(eval(s, x), Ok(Val::Bool(true)), "{s}");
        yes("x <= 5 && x >= 0", Val::Null);
        yes("x != 0 && x == null", Val::Null);
        yes("(x & 6) == 4", 5i64.into());
        yes("x == \"2020\"", 2020i64.into());
        yes("x.length() == 2 && x.indexOf(\"\\uFEFF\") == -1", "ab".into());
        yes("x.split('&').filter(elem => elem != 'UR3' && elem != 'DocMDP').length == 0", "UR3&DocMDP".into());
        yes("x.split('&').filter(elem => elem != 'UR3').length == 1", "".into());
        yes("/^[-\\w+\\.]+\\/[-\\w+\\.]+$/.test(x)", "text/x-c++".into());
        yes("/^[-\\w+\\.]+\\/[-\\w+\\.]+$/.test(x) == false", "textxml".into());
        yes("x.search(/[A-Z]{6}\\+/) != 0", "xABCDEF+A".into());
        yes("Math.abs(x - 3) <= 1e-3 ? true : false", 3.0005.into());
        yes("(x) != true || false", Val::Null);
        assert!(eval("x.length() > 0", Val::Null).is_err());
    }

    #[test]
    fn every_profile_reads() {
        for f in ["3a", "3b", "3u", "4f"] {
            let (types, _) = profile(f).unwrap();
            assert!(types["CosDocument"].rules.len() > 5);
            assert_eq!(types["CosFileSpecification"].links, ["EF", "keys", "values", "metadata"]);
        }
    }
}
