//! The XPath 2.0 function library subset.

use std::rc::Rc;

use crate::decimal::{Decimal, Round};
use num_traits::{Signed, ToPrimitive};

use crate::ast::AtomicType;
use crate::eval::{bool_seq, ebv, single_atomic, Evaluator, Focus};
use crate::value::*;
use crate::XPathError;

fn s<'d>(v: String) -> Seq<'d> {
    vec![Item::Atomic(Atomic::Str(Rc::from(v.as_str())))]
}

fn int<'d>(i: i128) -> Seq<'d> {
    vec![Item::Atomic(Atomic::Int(i.into()))]
}

/// The string value of an optional single item; the empty sequence gives "".
fn single_string(v: &[Item<'_>]) -> Result<String, XPathError> {
    match v.len() {
        0 => Ok(String::new()),
        1 => Ok(v[0].string_value()),
        n => Err(XPathError::Type(format!("expected a single string, got {n} items"))),
    }
}

fn arity(name: &str, args: &[Seq<'_>], min: usize, max: usize) -> Result<(), XPathError> {
    if args.len() < min || args.len() > max {
        return Err(XPathError::Unsupported(format!("function {name}#{}", args.len())));
    }
    Ok(())
}

/// `xs:type(value)` constructor functions.
pub fn constructor<'d>(local: &str, args: Vec<Seq<'d>>) -> Result<Seq<'d>, XPathError> {
    let t = match local {
        "string" | "normalizedString" | "token" => AtomicType::String,
        "decimal" => AtomicType::Decimal,
        "double" => AtomicType::Double,
        "float" => AtomicType::Float,
        "boolean" => AtomicType::Boolean,
        "date" => AtomicType::Date,
        "untypedAtomic" => AtomicType::UntypedAtomic,
        _ => AtomicType::integer(local).ok_or_else(|| XPathError::Unsupported(format!("constructor xs:{local}")))?,
    };
    if args.len() != 1 {
        return Err(XPathError::Unsupported(format!("xs:{local}#{}", args.len())));
    }
    let Some(a) = single_atomic(&args[0])? else { return Ok(vec![]) };
    let cast = match local {
        "normalizedString" => Atomic::str(&a.to_xs_string().replace(['\t', '\n', '\r'], " ")),
        "token" => Atomic::str(&normalize_space(&a.to_xs_string())),
        _ => a.cast(t)?,
    };
    Ok(vec![Item::Atomic(cast)])
}

fn normalize_space(text: &str) -> String {
    text.split([' ', '\t', '\n', '\r']).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

fn numeric_arg(v: &[Item<'_>]) -> Result<Option<Atomic>, XPathError> {
    match single_atomic(v)? {
        None => Ok(None),
        Some(Atomic::Untyped(x)) => Ok(Some(Atomic::Dbl(parse_double(&x).ok_or_else(|| XPathError::Cast(format!("'{x}' is not a number")))?))),
        Some(a) if a.is_numeric() => Ok(Some(a)),
        Some(a) => Err(XPathError::Type(format!("expected a number, got {}", type_name(&a)))),
    }
}

fn round_numeric(a: Atomic, places: i64, half_even: bool) -> Atomic {
    let mode = if half_even { Round::Even } else { Round::Nearest };
    match a {
        Atomic::Int(i) => Atomic::Int(Decimal::from(i).round(places, mode).integer()),
        Atomic::Dec(d) => Atomic::Dec(d.round(places, mode).stripped()),
        Atomic::Dbl(x) if x == 0.0 || !x.is_finite() => Atomic::Dbl(x),
        // Through the exact decimal, so that 2.675 goes down.
        Atomic::Dbl(x) => {
            let rounded = Decimal::from_double(x).map_or(x, |d| Atomic::Dec(d.round(places, mode)).to_double());
            Atomic::Dbl(if rounded == 0.0 && x < 0.0 { -0.0 } else { rounded })
        }
        other => other,
    }
}

impl<'d> Evaluator<'d, '_> {
    /// The expression for `replace` and `tokenize`, which refuse one that matches nothing at all.
    fn regex_of_something(&mut self, pattern: &str, flags: &str) -> Result<Rc<regex::Regex>, XPathError> {
        let regex = self.regex(pattern, flags)?;
        if regex.is_match("") {
            return Err(XPathError::Dynamic(format!("the regex '{pattern}' matches an empty string")));
        }
        Ok(regex)
    }

    fn regex(&mut self, pattern: &str, flags: &str) -> Result<Rc<regex::Regex>, XPathError> {
        let key = (pattern.to_string(), flags.to_string());
        if let Some(r) = self.regex_cache.get(&key) {
            return Ok(r.clone());
        }
        let wrong = |e: String| XPathError::Dynamic(format!("invalid regex '{pattern}': {e}"));
        if let Some(f) = flags.chars().find(|f| !"ismxq".contains(*f)) {
            return Err(XPathError::Dynamic(format!("unsupported regex flag {f}")));
        }
        let translated = if flags.contains('q') {
            regex::escape(pattern)
        } else {
            fakt_xsd::regexp::translate(pattern, true, flags.contains('s'), flags.contains('x')).map_err(wrong)?
        };
        let compiled = regex::RegexBuilder::new(&translated)
            .case_insensitive(flags.contains('i'))
            .dot_matches_new_line(flags.contains('s'))
            .multi_line(flags.contains('m'))
            .build();
        let r = Rc::new(compiled.map_err(|e| wrong(e.to_string()))?);
        self.regex_cache.insert(key, r.clone());
        Ok(r)
    }
}

fn context_node<'d>(f: &Focus<'d>) -> Result<XNode<'d>, XPathError> {
    match &f.item {
        Some(Item::Node(n)) => Ok(*n),
        _ => Err(XPathError::Dynamic("context item is not a node".into())),
    }
}

fn node_arg<'d>(args: &[Seq<'d>], f: &Focus<'d>) -> Result<Option<XNode<'d>>, XPathError> {
    if args.is_empty() {
        return context_node(f).map(Some);
    }
    match args[0].as_slice() {
        [] => Ok(None),
        [Item::Node(n)] => Ok(Some(*n)),
        _ => Err(XPathError::Type("expected a single node".into())),
    }
}

/// Calls a function in the `fn:` namespace. Returns `None` when the function is unknown.
pub fn builtin<'d>(ev: &mut Evaluator<'d, '_>, f: &Focus<'d>, name: &str, args: Vec<Seq<'d>>) -> Option<Result<Seq<'d>, XPathError>> {
    Some(builtin_inner(ev, f, name, args).transpose()?)
}

fn builtin_inner<'d>(ev: &mut Evaluator<'d, '_>, f: &Focus<'d>, name: &str, args: Vec<Seq<'d>>) -> Result<Option<Seq<'d>>, XPathError> {
    let first_node = ev.first_node_as_string;
    let str_arg = |items: &[Item<'_>]| {
        if first_node && items.len() > 1 && items.iter().all(|i| matches!(i, Item::Node(_))) {
            Ok(items[0].string_value())
        } else {
            single_string(items)
        }
    };
    let r = match name {
        "not" => {
            arity(name, &args, 1, 1)?;
            bool_seq(!ebv(&args[0])?)
        }
        "boolean" => {
            arity(name, &args, 1, 1)?;
            bool_seq(ebv(&args[0])?)
        }
        "exists" => {
            arity(name, &args, 1, 1)?;
            bool_seq(!args[0].is_empty())
        }
        "empty" => {
            arity(name, &args, 1, 1)?;
            bool_seq(args[0].is_empty())
        }
        "count" => {
            arity(name, &args, 1, 1)?;
            int(args[0].len() as i128)
        }
        "string" => {
            arity(name, &args, 0, 1)?;
            if args.is_empty() {
                match &f.item {
                    Some(i) => s(i.string_value()),
                    None => return Err(XPathError::Dynamic("context item is undefined".into())),
                }
            } else {
                s(str_arg(&args[0])?)
            }
        }
        "data" => {
            arity(name, &args, 1, 1)?;
            args[0].iter().map(|i| Item::Atomic(i.atomize())).collect()
        }
        "normalize-space" => {
            arity(name, &args, 0, 1)?;
            let v = if args.is_empty() {
                f.item.as_ref().ok_or_else(|| XPathError::Dynamic("context item is undefined".into()))?.string_value()
            } else {
                str_arg(&args[0])?
            };
            s(normalize_space(&v))
        }
        "string-length" => {
            arity(name, &args, 0, 1)?;
            let v = if args.is_empty() {
                f.item.as_ref().ok_or_else(|| XPathError::Dynamic("context item is undefined".into()))?.string_value()
            } else {
                str_arg(&args[0])?
            };
            int(v.chars().count() as i128)
        }
        "concat" => {
            let mut out = String::new();
            for a in &args {
                out.push_str(&str_arg(a)?);
            }
            s(out)
        }
        "string-join" => {
            arity(name, &args, 1, 2)?;
            let sep = if args.len() == 2 { str_arg(&args[1])? } else { String::new() };
            s(args[0].iter().map(|i| i.string_value()).collect::<Vec<_>>().join(&sep))
        }
        "contains" | "starts-with" | "ends-with" => {
            arity(name, &args, 2, 2)?;
            let a = str_arg(&args[0])?;
            let b = str_arg(&args[1])?;
            bool_seq(match name {
                "contains" => a.contains(&b),
                "starts-with" => a.starts_with(&b),
                _ => a.ends_with(&b),
            })
        }
        "substring-before" | "substring-after" => {
            arity(name, &args, 2, 2)?;
            let a = str_arg(&args[0])?;
            let b = str_arg(&args[1])?;
            s(match a.find(&b) {
                None => String::new(),
                Some(i) => {
                    if name == "substring-before" {
                        a[..i].to_string()
                    } else {
                        a[i + b.len()..].to_string()
                    }
                }
            })
        }
        "substring" => {
            arity(name, &args, 2, 3)?;
            let a = str_arg(&args[0])?;
            let Some(start) = numeric_arg(&args[1])? else { return Ok(Some(s(String::new()))) };
            let start = round_numeric(start, 0, false).to_double();
            let len = if args.len() == 3 {
                match numeric_arg(&args[2])? {
                    Some(l) => round_numeric(l, 0, false).to_double(),
                    None => return Ok(Some(s(String::new()))),
                }
            } else {
                f64::INFINITY
            };
            let end = if args.len() == 3 { start + len } else { f64::INFINITY };
            let out: String = a
                .chars()
                .enumerate()
                .filter(|(i, _)| {
                    let p = (*i + 1) as f64;
                    p >= start && p < end
                })
                .map(|(_, c)| c)
                .collect();
            s(out)
        }
        "upper-case" => {
            arity(name, &args, 1, 1)?;
            s(str_arg(&args[0])?.to_uppercase())
        }
        "lower-case" => {
            arity(name, &args, 1, 1)?;
            s(str_arg(&args[0])?.to_lowercase())
        }
        "translate" => {
            arity(name, &args, 3, 3)?;
            let a = str_arg(&args[0])?;
            let from: Vec<char> = str_arg(&args[1])?.chars().collect();
            let to: Vec<char> = str_arg(&args[2])?.chars().collect();
            let out: String = a
                .chars()
                .filter_map(|c| match from.iter().position(|x| *x == c) {
                    None => Some(c),
                    Some(i) => to.get(i).copied(),
                })
                .collect();
            s(out)
        }
        "string-to-codepoints" => {
            arity(name, &args, 1, 1)?;
            str_arg(&args[0])?.chars().map(|c| Item::Atomic(Atomic::Int((c as u32).into()))).collect()
        }
        "codepoints-to-string" => {
            arity(name, &args, 1, 1)?;
            let mut out = String::new();
            for i in &args[0] {
                let cp = match i.atomize().cast(AtomicType::Integer)? {
                    Atomic::Int(v) => v,
                    _ => unreachable!(),
                };
                out.push(cp.to_u32().and_then(char::from_u32).filter(|c| is_xml_char(*c)).ok_or_else(|| XPathError::Dynamic(format!("invalid codepoint {cp}")))?);
            }
            s(out)
        }
        "matches" => {
            arity(name, &args, 2, 3)?;
            let a = str_arg(&args[0])?;
            let p = str_arg(&args[1])?;
            let fl = if args.len() == 3 { str_arg(&args[2])? } else { String::new() };
            let re = ev.regex(&p, &fl)?;
            bool_seq(re.is_match(&a))
        }
        "replace" => {
            arity(name, &args, 3, 4)?;
            let a = str_arg(&args[0])?;
            let p = str_arg(&args[1])?;
            let rep = str_arg(&args[2])?;
            let fl = if args.len() == 4 { str_arg(&args[3])? } else { String::new() };
            let re = ev.regex_of_something(&p, &fl)?;
            let parts = if fl.contains('q') { vec![Replacement::Text(rep)] } else { replacement(&rep, re.captures_len() - 1)? };
            s(re.replace_all(&a, |found: &regex::Captures<'_>| {
                let part = |part: &Replacement| match part {
                    Replacement::Text(text) => text.clone(),
                    Replacement::Group(n) => found.get(*n).map_or("", |m| m.as_str()).to_string(),
                };
                parts.iter().map(part).collect::<String>()
            })
            .into_owned())
        }
        "tokenize" => {
            arity(name, &args, 1, 3)?;
            let a = str_arg(&args[0])?;
            if args.len() == 1 {
                a.split([' ', '\t', '\r', '\n']).filter(|t| !t.is_empty()).map(|t| Item::Atomic(Atomic::str(t))).collect()
            } else {
                let p = str_arg(&args[1])?;
                let fl = if args.len() == 3 { str_arg(&args[2])? } else { String::new() };
                if a.is_empty() {
                    vec![]
                } else {
                    let re = ev.regex_of_something(&p, &fl)?;
                    re.split(&a).map(|t| Item::Atomic(Atomic::str(t))).collect()
                }
            }
        }
        "number" => {
            arity(name, &args, 0, 1)?;
            let v = if args.is_empty() {
                f.item.as_ref().map(|i| i.atomize())
            } else {
                match args[0].len() {
                    0 => None,
                    1 => Some(args[0][0].atomize()),
                    _ => return Err(XPathError::Type("number() takes one item".into())),
                }
            };
            vec![Item::Atomic(Atomic::Dbl(v.map(|a| a.to_double()).unwrap_or(f64::NAN)))]
        }
        "abs" | "floor" | "ceiling" | "round" | "round-half-to-even" => {
            arity(name, &args, 1, 2)?;
            let Some(a) = numeric_arg(&args[0])? else { return Ok(Some(vec![])) };
            let places = if args.len() == 2 {
                match single_atomic(&args[1])? {
                    Some(Atomic::Int(p)) => p.to_i64().ok_or_else(|| XPathError::Arithmetic("round precision out of range".into()))?,
                    Some(o) => o.to_double() as i64,
                    None => 0,
                }
            } else {
                0
            };
            vec![Item::Atomic(match name {
                "abs" => match a {
                    Atomic::Int(i) => Atomic::Int(i.abs()),
                    Atomic::Dec(d) => Atomic::Dec(d.abs()),
                    Atomic::Dbl(d) => Atomic::Dbl(d.abs()),
                    o => o,
                },
                "floor" => match a {
                    Atomic::Dec(d) => Atomic::Dec(d.round(0, Round::Floor)),
                    Atomic::Dbl(d) => Atomic::Dbl(d.floor()),
                    o => o,
                },
                "ceiling" => match a {
                    Atomic::Dec(d) => Atomic::Dec(d.round(0, Round::Ceiling)),
                    Atomic::Dbl(d) => Atomic::Dbl(d.ceil()),
                    o => o,
                },
                "round" => round_numeric(a, places, false),
                _ => round_numeric(a, places, true),
            })]
        }
        "sum" | "avg" | "max" | "min" => {
            arity(name, &args, 1, 2)?;
            let mut vals = Vec::new();
            for i in &args[0] {
                let a = i.atomize();
                vals.push(match a {
                    Atomic::Untyped(x) => Atomic::Dbl(parse_double(&x).ok_or_else(|| XPathError::Cast(format!("'{x}' is not a number")))?),
                    o => o,
                });
            }
            if vals.is_empty() {
                return Ok(Some(match name {
                    "sum" => {
                        if args.len() == 2 {
                            args[1].clone()
                        } else {
                            int(0)
                        }
                    }
                    _ => vec![],
                }));
            }
            match name {
                "sum" | "avg" => {
                    let mut acc = vals[0].clone();
                    if !acc.is_numeric() {
                        return Err(XPathError::Type(format!("{name} of {}", type_name(&acc))));
                    }
                    for v in vals.iter().skip(1) {
                        acc = crate::eval::arith(crate::ast::ArithOp::Add, acc, v.clone())?;
                    }
                    if name == "avg" {
                        acc = crate::eval::arith(crate::ast::ArithOp::Div, acc, Atomic::Int(vals.len().into()))?;
                    }
                    vec![Item::Atomic(acc)]
                }
                _ => {
                    if vals.iter().any(|v| matches!(v, Atomic::Dbl(x) if x.is_nan())) {
                        return Ok(Some(vec![Item::Atomic(Atomic::Dbl(f64::NAN))]));
                    }
                    let has_double = vals.iter().any(|v| matches!(v, Atomic::Dbl(_)));
                    let mut best = vals[0].clone();
                    for v in vals.iter().skip(1) {
                        let ord = compare_atomic(v, &best)?;
                        let better = match ord {
                            Some(o) => (name == "max" && o.is_gt()) || (name == "min" && o.is_lt()),
                            None => false,
                        };
                        if better {
                            best = v.clone();
                        }
                    }
                    vec![Item::Atomic(if has_double { Atomic::Dbl(best.to_double()) } else { best })]
                }
            }
        }
        "distinct-values" => {
            arity(name, &args, 1, 2)?;
            let mut out: Vec<Atomic> = Vec::new();
            for i in &args[0] {
                let a = i.atomize();
                let dup = out.iter().any(|o| is_same(o, &a));
                if !dup {
                    out.push(a);
                }
            }
            out.into_iter().map(Item::Atomic).collect()
        }
        "reverse" => {
            arity(name, &args, 1, 1)?;
            let mut v = args.into_iter().next().unwrap();
            v.reverse();
            v
        }
        "index-of" => {
            arity(name, &args, 2, 2)?;
            let Some(needle) = single_atomic(&args[1])? else { return Ok(Some(vec![])) };
            let needle = match needle {
                Atomic::Untyped(x) => Atomic::Str(x),
                o => o,
            };
            let mut out = Vec::new();
            for (k, i) in args[0].iter().enumerate() {
                let a = match i.atomize() {
                    Atomic::Untyped(x) => Atomic::Str(x),
                    o => o,
                };
                if matches!(compare_atomic(&a, &needle), Ok(Some(std::cmp::Ordering::Equal))) {
                    out.push(Item::Atomic(Atomic::Int((k + 1).into())));
                }
            }
            out
        }
        "subsequence" => {
            arity(name, &args, 2, 3)?;
            let start = numeric_arg(&args[1])?.map(|a| round_numeric(a, 0, false).to_double()).unwrap_or(f64::NAN);
            let len = if args.len() == 3 {
                numeric_arg(&args[2])?.map(|a| round_numeric(a, 0, false).to_double()).unwrap_or(f64::NAN)
            } else {
                f64::INFINITY
            };
            args[0]
                .iter()
                .enumerate()
                .filter(|(i, _)| {
                    let p = (*i + 1) as f64;
                    p >= start && p < start + len
                })
                .map(|(_, x)| x.clone())
                .collect()
        }
        "insert-before" | "remove" => {
            let is_insert = name == "insert-before";
            arity(name, &args, 2 + usize::from(is_insert), 2 + usize::from(is_insert))?;
            let at = match single_atomic(&args[1])? {
                Some(Atomic::Int(i)) => i,
                Some(Atomic::Untyped(t)) => t.trim().parse().map_err(|_| XPathError::Cast(format!("'{t}' as xs:integer")))?,
                _ => return Err(XPathError::Type(format!("the position of {name}() is no integer"))),
            };
            let length = args[0].len();
            // Counted from 1. What is out of range inserts at an end, and removes nothing.
            let index = if at < 1.into() { 0 } else { (1..=length).find(|i| at == (*i).into()).unwrap_or(length + 1) };
            let mut args = args.into_iter();
            let mut all = args.next().unwrap();
            if is_insert {
                let at = index.max(1) - 1;
                all.splice(at..at, args.nth(1).unwrap());
            } else if (1..=length).contains(&index) {
                all.remove(index - 1);
            }
            all
        }
        "name" | "local-name" | "namespace-uri" => {
            arity(name, &args, 0, 1)?;
            let n = node_arg(&args, f)?;
            s(match n {
                None => String::new(),
                Some(n) => match name {
                    "name" => n.name(),
                    "local-name" => n.local_name().to_string(),
                    _ => n.namespace_uri().to_string(),
                },
            })
        }
        "root" => {
            arity(name, &args, 0, 1)?;
            match node_arg(&args, f)? {
                None => vec![],
                Some(n) => vec![Item::Node(n.root())],
            }
        }
        "document-uri" | "base-uri" => vec![Item::Atomic(Atomic::Str(ev.document_uri.clone()))],
        "deep-equal" => {
            arity(name, &args, 2, 2)?;
            bool_seq(args[0].len() == args[1].len() && args[0].iter().zip(&args[1]).all(|(a, b)| is_deep_equal(a, b)))
        }
        "format-integer" => {
            arity(name, &args, 2, 2)?;
            let Some(v) = single_atomic(&args[0])? else { return Ok(Some(s(String::new()))) };
            let v = match v.cast(AtomicType::Integer)? {
                Atomic::Int(i) => i,
                _ => unreachable!(),
            };
            let pic = str_arg(&args[1])?;
            if !pic.chars().all(|c| c.is_ascii_digit()) || pic.is_empty() {
                return Err(XPathError::Unsupported(format!("format-integer picture '{pic}'")));
            }
            let digits = pic.len();
            let sign = if v.is_negative() { "-" } else { "" };
            s(format!("{sign}{:0width$}", v.abs(), width = digits))
        }
        "year-from-date" | "month-from-date" | "day-from-date" => {
            arity(name, &args, 1, 1)?;
            match single_atomic(&args[0])? {
                None => vec![],
                Some(a) => match a.cast(AtomicType::Date)? {
                    Atomic::Date(d) => int(match name {
                        "year-from-date" => d.year as i128,
                        "month-from-date" => d.month as i128,
                        _ => d.day as i128,
                    }),
                    _ => unreachable!(),
                },
            }
        }
        "exactly-one" | "one-or-more" | "zero-or-one" => {
            arity(name, &args, 1, 1)?;
            let n = args[0].len();
            let ok = match name {
                "exactly-one" => n == 1,
                "one-or-more" => n >= 1,
                _ => n <= 1,
            };
            if !ok {
                return Err(XPathError::Dynamic(format!("{name}() got {n} items")));
            }
            args.into_iter().next().unwrap()
        }
        "unordered" => args.into_iter().next().unwrap_or_default(),
        // `doc()` and `document()` are left to the host, which knows the documents it may open.
        "lang" | "id" | "idref" | "collection" => return Err(XPathError::Unsupported(format!("function {name}"))),
        _ => return Ok(None),
    };
    Ok(Some(r))
}

fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | ' '..='\u{fffd}' | '\u{10000}'..)
}

/// Equal for `distinct-values` and `deep-equal`, to which NaN is itself.
fn is_same(a: &Atomic, b: &Atomic) -> bool {
    matches!((a, b), (Atomic::Dbl(x), Atomic::Dbl(y)) if x.is_nan() && y.is_nan()) || matches!(compare_atomic(a, b), Ok(Some(std::cmp::Ordering::Equal)))
}

fn is_deep_equal(a: &Item<'_>, b: &Item<'_>) -> bool {
    match (a, b) {
        (Item::Atomic(a), Item::Atomic(b)) => is_same(a, b),
        (Item::Node(a), Item::Node(b)) => is_deep_equal_node(a, b),
        _ => false,
    }
}

fn is_deep_equal_node(a: &XNode<'_>, b: &XNode<'_>) -> bool {
    if a.is_attribute() != b.is_attribute() || a.node.node_type() != b.node.node_type() || a.local_name() != b.local_name() || a.namespace_uri() != b.namespace_uri() {
        return false;
    }
    if a.is_attribute() || !(a.node.is_element() || a.node.is_root()) {
        return a.string_value() == b.string_value();
    }
    let (x, y) = (a.node, b.node);
    let children = |n: roxmltree::Node<'_, '_>| n.children().filter(|c| c.is_element() || c.is_text()).count();
    x.attributes().len() == y.attributes().len()
        && x.attributes().all(|p| y.attributes().any(|q| p.name() == q.name() && p.namespace() == q.namespace() && p.value() == q.value()))
        && children(x) == children(y)
        && x.children()
            .filter(|c| c.is_element() || c.is_text())
            .zip(y.children().filter(|c| c.is_element() || c.is_text()))
            .all(|(p, q)| is_deep_equal_node(&XNode { node: p, attr: None }, &XNode { node: q, attr: None }))
}

enum Replacement {
    Text(String),
    Group(usize),
}

/// The replacement string of `replace`: `$12` is group 12, or group 1 and a 2 when there are fewer.
fn replacement(text: &str, groups: usize) -> Result<Vec<Replacement>, XPathError> {
    let wrong = || XPathError::Dynamic(format!("invalid replacement '{text}'"));
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(c @ ('\\' | '$')) => out.push(Replacement::Text(c.into())),
                _ => return Err(wrong()),
            },
            '$' => {
                let mut group = chars.next().and_then(|c| c.to_digit(10)).ok_or_else(wrong)? as usize;
                while let Some(d) = chars.peek().and_then(|c| c.to_digit(10)).filter(|d| group * 10 + *d as usize <= groups) {
                    group = group * 10 + d as usize;
                    chars.next();
                }
                out.push(Replacement::Group(group));
            }
            c => out.push(Replacement::Text(c.into())),
        }
    }
    Ok(out)
}
