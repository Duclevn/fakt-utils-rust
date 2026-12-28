//! Recursive-descent parser for XPath 2.0.

use std::collections::HashMap;
use std::rc::Rc;

use crate::ast::*;
use crate::lexer::{Lexer, Tok};
use crate::{FN_NS, XPathError, XS_NS};

/// Prefix bindings used to resolve QNames while parsing.
#[derive(Debug, Clone, Default)]
pub struct Namespaces {
    map: HashMap<String, Rc<str>>,
}

impl Namespaces {
    pub fn new() -> Self {
        let mut n = Namespaces::default();
        n.bind("xs", XS_NS);
        n.bind("fn", FN_NS);
        n.bind("xml", "http://www.w3.org/XML/1998/namespace");
        n
    }

    pub fn bind(&mut self, prefix: &str, uri: &str) {
        self.map.insert(prefix.to_string(), Rc::from(uri));
    }

    pub fn resolve(&self, prefix: &str) -> Result<Rc<str>, XPathError> {
        self.map.get(prefix).cloned().ok_or_else(|| XPathError::Syntax(format!("undeclared namespace prefix '{prefix}'")))
    }
}

pub fn parse(text: &str, ns: &Namespaces) -> Result<Expr, XPathError> {
    let toks = Lexer::new(text).tokenize()?;
    let mut p = Parser { toks, pos: 0, ns };
    let e = p.expr()?;
    if p.peek() != &Tok::Eof {
        return Err(XPathError::Syntax(format!("unexpected {:?} in '{}'", p.peek(), text.trim())));
    }
    Ok(e)
}

struct Parser<'n> {
    toks: Vec<Tok>,
    pos: usize,
    ns: &'n Namespaces,
}

fn b(e: Expr) -> Box<Expr> {
    Box::new(e)
}

impl Parser<'_> {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos]
    }

    fn peek_at(&self, n: usize) -> &Tok {
        self.toks.get(self.pos + n).unwrap_or(&Tok::Eof)
    }

    fn next(&mut self) -> Tok {
        let t = self.toks[self.pos].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn expect(&mut self, t: Tok) -> Result<(), XPathError> {
        if *self.peek() == t {
            self.next();
            Ok(())
        } else {
            Err(XPathError::Syntax(format!("expected {t:?}, found {:?}", self.peek())))
        }
    }

    fn is_keyword(&self, kw: &str) -> bool {
        matches!(self.peek(), Tok::Name(n) if n == kw)
    }

    fn eat_keyword(&mut self, kw: &str) -> bool {
        if self.is_keyword(kw) {
            self.next();
            true
        } else {
            false
        }
    }

    fn expect_keyword(&mut self, kw: &str) -> Result<(), XPathError> {
        if self.eat_keyword(kw) { Ok(()) } else { Err(XPathError::Syntax(format!("expected '{kw}', found {:?}", self.peek()))) }
    }

    // Expr ::= ExprSingle ("," ExprSingle)*
    fn expr(&mut self) -> Result<Expr, XPathError> {
        let first = self.expr_single()?;
        if *self.peek() != Tok::Comma {
            return Ok(first);
        }
        let mut items = vec![first];
        while *self.peek() == Tok::Comma {
            self.next();
            items.push(self.expr_single()?);
        }
        Ok(Expr::Seq(items))
    }

    fn expr_single(&mut self) -> Result<Expr, XPathError> {
        if let Tok::Name(n) = self.peek().clone() {
            let next_is_var = matches!(self.peek_at(1), Tok::Var(_));
            match n.as_str() {
                "for" if next_is_var => return self.for_expr(),
                "some" | "every" if next_is_var => return self.quantified(n == "every"),
                "if" if *self.peek_at(1) == Tok::LParen => return self.if_expr(),
                _ => {}
            }
        }
        self.or_expr()
    }

    fn bindings(&mut self, kw: &str) -> Result<Vec<(Rc<str>, Expr)>, XPathError> {
        let mut out = Vec::new();
        loop {
            let Tok::Var(name) = self.next() else {
                return Err(XPathError::Syntax("expected variable".into()));
            };
            self.expect_keyword(kw)?;
            let e = self.expr_single()?;
            out.push((Rc::from(name.as_str()), e));
            if *self.peek() == Tok::Comma {
                self.next();
            } else {
                return Ok(out);
            }
        }
    }

    fn for_expr(&mut self) -> Result<Expr, XPathError> {
        self.next();
        let binds = self.bindings("in")?;
        self.expect_keyword("return")?;
        let ret = self.expr_single()?;
        Ok(Expr::For(binds, b(ret)))
    }

    fn quantified(&mut self, every: bool) -> Result<Expr, XPathError> {
        self.next();
        let bindings = self.bindings("in")?;
        self.expect_keyword("satisfies")?;
        let test = self.expr_single()?;
        Ok(Expr::Quantified { every, bindings, test: b(test) })
    }

    fn if_expr(&mut self) -> Result<Expr, XPathError> {
        self.next();
        self.expect(Tok::LParen)?;
        let c = self.expr()?;
        self.expect(Tok::RParen)?;
        self.expect_keyword("then")?;
        let t = self.expr_single()?;
        self.expect_keyword("else")?;
        let e = self.expr_single()?;
        Ok(Expr::If(b(c), b(t), b(e)))
    }

    fn or_expr(&mut self) -> Result<Expr, XPathError> {
        let mut l = self.and_expr()?;
        while self.eat_keyword("or") {
            let r = self.and_expr()?;
            l = Expr::Or(b(l), b(r));
        }
        Ok(l)
    }

    fn and_expr(&mut self) -> Result<Expr, XPathError> {
        let mut l = self.comparison()?;
        while self.eat_keyword("and") {
            let r = self.comparison()?;
            l = Expr::And(b(l), b(r));
        }
        Ok(l)
    }

    fn comparison(&mut self) -> Result<Expr, XPathError> {
        let l = self.range()?;
        let general = match self.peek() {
            Tok::Eq => Some(CompOp::Eq),
            Tok::Ne => Some(CompOp::Ne),
            Tok::Lt => Some(CompOp::Lt),
            Tok::Le => Some(CompOp::Le),
            Tok::Gt => Some(CompOp::Gt),
            Tok::Ge => Some(CompOp::Ge),
            _ => None,
        };
        if let Some(op) = general {
            self.next();
            let r = self.range()?;
            return Ok(Expr::General(op, b(l), b(r)));
        }
        if let Tok::Name(n) = self.peek().clone() {
            let value = match n.as_str() {
                "eq" => Some(CompOp::Eq),
                "ne" => Some(CompOp::Ne),
                "lt" => Some(CompOp::Lt),
                "le" => Some(CompOp::Le),
                "gt" => Some(CompOp::Gt),
                "ge" => Some(CompOp::Ge),
                _ => None,
            };
            if let Some(op) = value {
                self.next();
                let r = self.range()?;
                return Ok(Expr::Value(op, b(l), b(r)));
            }
            if n == "is" {
                self.next();
                let r = self.range()?;
                return Ok(Expr::NodeIs(b(l), b(r)));
            }
        }
        match self.peek() {
            Tok::LtLt => {
                self.next();
                let r = self.range()?;
                Ok(Expr::NodeBefore(b(l), b(r)))
            }
            Tok::GtGt => {
                self.next();
                let r = self.range()?;
                Ok(Expr::NodeAfter(b(l), b(r)))
            }
            _ => Ok(l),
        }
    }

    fn range(&mut self) -> Result<Expr, XPathError> {
        let l = self.additive()?;
        if self.eat_keyword("to") {
            let r = self.additive()?;
            return Ok(Expr::Range(b(l), b(r)));
        }
        Ok(l)
    }

    fn additive(&mut self) -> Result<Expr, XPathError> {
        let mut l = self.multiplicative()?;
        loop {
            let op = match self.peek() {
                Tok::Plus => ArithOp::Add,
                Tok::Minus => ArithOp::Sub,
                _ => return Ok(l),
            };
            self.next();
            let r = self.multiplicative()?;
            l = Expr::Arith(op, b(l), b(r));
        }
    }

    fn multiplicative(&mut self) -> Result<Expr, XPathError> {
        let mut l = self.union()?;
        loop {
            let op = match self.peek() {
                Tok::Star => ArithOp::Mul,
                Tok::Name(n) if n == "div" => ArithOp::Div,
                Tok::Name(n) if n == "idiv" => ArithOp::IDiv,
                Tok::Name(n) if n == "mod" => ArithOp::Mod,
                _ => return Ok(l),
            };
            self.next();
            let r = self.union()?;
            l = Expr::Arith(op, b(l), b(r));
        }
    }

    fn union(&mut self) -> Result<Expr, XPathError> {
        let mut l = self.intersect()?;
        while *self.peek() == Tok::Pipe || self.is_keyword("union") {
            self.next();
            let r = self.intersect()?;
            l = Expr::Union(b(l), b(r));
        }
        Ok(l)
    }

    fn intersect(&mut self) -> Result<Expr, XPathError> {
        let mut l = self.instance_of()?;
        loop {
            if self.eat_keyword("intersect") {
                let r = self.instance_of()?;
                l = Expr::Intersect(b(l), b(r));
            } else if self.eat_keyword("except") {
                let r = self.instance_of()?;
                l = Expr::Except(b(l), b(r));
            } else {
                return Ok(l);
            }
        }
    }

    fn instance_of(&mut self) -> Result<Expr, XPathError> {
        let l = self.treat()?;
        if self.is_keyword("instance") && matches!(self.peek_at(1), Tok::Name(n) if n == "of") {
            self.next();
            self.next();
            let t = self.sequence_type()?;
            return Ok(Expr::InstanceOf(b(l), t));
        }
        Ok(l)
    }

    fn treat(&mut self) -> Result<Expr, XPathError> {
        let l = self.castable()?;
        if self.is_keyword("treat") && matches!(self.peek_at(1), Tok::Name(n) if n == "as") {
            self.next();
            self.next();
            let t = self.sequence_type()?;
            return Ok(Expr::Treat(b(l), t));
        }
        Ok(l)
    }

    fn castable(&mut self) -> Result<Expr, XPathError> {
        let l = self.cast()?;
        if self.is_keyword("castable") && matches!(self.peek_at(1), Tok::Name(n) if n == "as") {
            self.next();
            self.next();
            let (t, opt) = self.single_type()?;
            return Ok(Expr::Castable(b(l), t, opt));
        }
        Ok(l)
    }

    fn cast(&mut self) -> Result<Expr, XPathError> {
        let l = self.unary()?;
        if self.is_keyword("cast") && matches!(self.peek_at(1), Tok::Name(n) if n == "as") {
            self.next();
            self.next();
            let (t, opt) = self.single_type()?;
            return Ok(Expr::Cast(b(l), t, opt));
        }
        Ok(l)
    }

    fn single_type(&mut self) -> Result<(AtomicType, bool), XPathError> {
        let Tok::Name(n) = self.next() else {
            return Err(XPathError::Syntax("expected type name".into()));
        };
        let t = self.atomic_type(&n)?;
        let opt = if *self.peek() == Tok::Question {
            self.next();
            true
        } else {
            false
        };
        Ok((t, opt))
    }

    fn atomic_type(&self, qname: &str) -> Result<AtomicType, XPathError> {
        let (prefix, local) = qname.split_once(':').unwrap_or(("", qname));
        let uri = if prefix.is_empty() { Rc::from(XS_NS) } else { self.ns.resolve(prefix)? };
        if &*uri != XS_NS {
            return Err(XPathError::Unsupported(format!("type {qname}")));
        }
        Ok(match local {
            "string" | "normalizedString" | "token" => AtomicType::String,
            "untypedAtomic" => AtomicType::UntypedAtomic,
            "boolean" => AtomicType::Boolean,
            "decimal" => AtomicType::Decimal,
            _ if AtomicType::integer(local).is_some() => AtomicType::integer(local).unwrap(),
            "double" => AtomicType::Double,
            "float" => AtomicType::Float,
            "date" => AtomicType::Date,
            "time" => AtomicType::Time,
            "anyAtomicType" => AtomicType::AnyAtomic,
            _ => return Err(XPathError::Unsupported(format!("type {qname}"))),
        })
    }

    pub(crate) fn sequence_type(&mut self) -> Result<SequenceType, XPathError> {
        if self.is_keyword("empty-sequence") && *self.peek_at(1) == Tok::LParen {
            self.next();
            self.next();
            self.expect(Tok::RParen)?;
            return Ok(SequenceType { item: None, occ: Occurrence::Optional });
        }
        let item = if self.is_keyword("item") && *self.peek_at(1) == Tok::LParen {
            self.next();
            self.next();
            self.expect(Tok::RParen)?;
            ItemType::Item
        } else if let Some(kt) = self.try_kind_test()? {
            ItemType::Node(kt)
        } else {
            let Tok::Name(n) = self.next() else {
                return Err(XPathError::Syntax("expected item type".into()));
            };
            ItemType::Atomic(self.atomic_type(&n)?)
        };
        let occ = match self.peek() {
            Tok::Question => Occurrence::Optional,
            Tok::Star => Occurrence::ZeroOrMore,
            Tok::Plus => Occurrence::OneOrMore,
            _ => Occurrence::One,
        };
        if occ != Occurrence::One {
            self.next();
        }
        Ok(SequenceType { item: Some(item), occ })
    }

    fn unary(&mut self) -> Result<Expr, XPathError> {
        let mut neg = false;
        let mut any = false;
        loop {
            match self.peek() {
                Tok::Minus => {
                    neg = !neg;
                    any = true;
                    self.next();
                }
                Tok::Plus => {
                    any = true;
                    self.next();
                }
                _ => break,
            }
        }
        let e = self.path()?;
        if neg {
            Ok(Expr::Neg(b(e)))
        } else if any {
            // Unary plus atomizes to a number.
            Ok(Expr::Arith(ArithOp::Add, b(Expr::Int(0.into())), b(e)))
        } else {
            Ok(e)
        }
    }

    fn path(&mut self) -> Result<Expr, XPathError> {
        match self.peek() {
            Tok::Slash => {
                self.next();
                if self.starts_step() {
                    let steps = self.relative_steps()?;
                    Ok(Expr::Path(PathStart::Root, steps))
                } else {
                    Ok(Expr::Path(PathStart::Root, vec![]))
                }
            }
            Tok::DSlash => {
                self.next();
                let steps = self.relative_steps()?;
                Ok(Expr::Path(PathStart::RootDescendants, steps))
            }
            _ => {
                let steps = self.relative_steps()?;
                if steps.len() == 1 {
                    if let Step::Filter { primary, preds } = &steps[0] {
                        if preds.is_empty() {
                            return Ok((**primary).clone());
                        }
                    }
                }
                Ok(Expr::Path(PathStart::Relative, steps))
            }
        }
    }

    fn starts_step(&self) -> bool {
        match self.peek() {
            Tok::Name(n) => {
                !matches!(
                    n.as_str(),
                    "and"
                        | "or"
                        | "div"
                        | "mod"
                        | "idiv"
                        | "eq"
                        | "ne"
                        | "lt"
                        | "le"
                        | "gt"
                        | "ge"
                        | "is"
                        | "to"
                        | "union"
                        | "intersect"
                        | "except"
                        | "instance"
                        | "treat"
                        | "castable"
                        | "cast"
                        | "return"
                        | "satisfies"
                        | "then"
                        | "else"
                        | "in"
                ) || matches!(self.peek_at(1), Tok::LParen | Tok::ColonColon)
            }
            Tok::Star | Tok::At | Tok::Dot | Tok::DDot | Tok::LParen | Tok::Var(_) | Tok::Str(_) | Tok::Int(_) | Tok::Dec(_) | Tok::Dbl(_) => true,
            _ => false,
        }
    }

    fn relative_steps(&mut self) -> Result<Vec<Step>, XPathError> {
        let mut steps = vec![self.step()?];
        loop {
            match self.peek() {
                Tok::Slash => {
                    self.next();
                    steps.push(self.step()?);
                }
                Tok::DSlash => {
                    self.next();
                    steps.push(Step::Axis { axis: Axis::DescendantOrSelf, test: NodeTest::AnyNode, preds: vec![] });
                    steps.push(self.step()?);
                }
                _ => return Ok(steps),
            }
        }
    }

    fn predicates(&mut self) -> Result<Vec<Expr>, XPathError> {
        let mut preds = Vec::new();
        while *self.peek() == Tok::LBracket {
            self.next();
            preds.push(self.expr()?);
            self.expect(Tok::RBracket)?;
        }
        Ok(preds)
    }

    fn step(&mut self) -> Result<Step, XPathError> {
        // Abbreviated steps.
        match self.peek() {
            Tok::DDot => {
                self.next();
                let preds = self.predicates()?;
                return Ok(Step::Axis { axis: Axis::Parent, test: NodeTest::AnyNode, preds });
            }
            Tok::At => {
                self.next();
                let test = self.node_test(Axis::Attribute)?;
                let preds = self.predicates()?;
                return Ok(Step::Axis { axis: Axis::Attribute, test, preds });
            }
            _ => {}
        }
        // Explicit axis.
        if let (Tok::Name(n), Tok::ColonColon) = (self.peek().clone(), self.peek_at(1).clone()) {
            let axis = match n.as_str() {
                "child" => Axis::Child,
                "descendant" => Axis::Descendant,
                "attribute" => Axis::Attribute,
                "self" => Axis::SelfAxis,
                "descendant-or-self" => Axis::DescendantOrSelf,
                "following-sibling" => Axis::FollowingSibling,
                "following" => Axis::Following,
                "parent" => Axis::Parent,
                "ancestor" => Axis::Ancestor,
                "preceding-sibling" => Axis::PrecedingSibling,
                "preceding" => Axis::Preceding,
                "ancestor-or-self" => Axis::AncestorOrSelf,
                _ => return Err(XPathError::Unsupported(format!("axis {n}"))),
            };
            self.next();
            self.next();
            let test = self.node_test(axis)?;
            let preds = self.predicates()?;
            return Ok(Step::Axis { axis, test, preds });
        }
        // Name test or kind test on the child axis.
        let is_test = match self.peek() {
            Tok::Star => true,
            Tok::Name(n) => {
                if *self.peek_at(1) == Tok::LParen {
                    is_kind_test_name(n)
                } else {
                    true
                }
            }
            _ => false,
        };
        if is_test {
            let test = self.node_test(Axis::Child)?;
            let axis = match &test {
                NodeTest::Attribute(_) => Axis::Attribute,
                _ => Axis::Child,
            };
            let preds = self.predicates()?;
            return Ok(Step::Axis { axis, test, preds });
        }
        let primary = self.primary()?;
        let preds = self.predicates()?;
        Ok(Step::Filter { primary: b(primary), preds })
    }

    fn name_test(&self, n: &str, axis: Axis) -> Result<NameTest, XPathError> {
        if n == "*" {
            return Ok(NameTest { ns: None, local: None });
        }
        if let Some(local) = n.strip_prefix("*:") {
            return Ok(NameTest { ns: None, local: Some(Rc::from(local)) });
        }
        if let Some((prefix, local)) = n.split_once(':') {
            let ns = self.ns.resolve(prefix)?;
            let local = if local == "*" { None } else { Some(Rc::from(local)) };
            return Ok(NameTest { ns: Some(ns), local });
        }
        // No default element namespace: unprefixed names are in no namespace.
        let _ = axis;
        Ok(NameTest { ns: Some(Rc::from("")), local: Some(Rc::from(n)) })
    }

    fn try_kind_test(&mut self) -> Result<Option<NodeTest>, XPathError> {
        let Tok::Name(n) = self.peek().clone() else { return Ok(None) };
        if *self.peek_at(1) != Tok::LParen || !is_kind_test_name(&n) {
            return Ok(None);
        }
        self.next();
        self.next();
        let arg = if *self.peek() == Tok::RParen {
            None
        } else {
            match self.next() {
                Tok::Name(a) => Some(a),
                Tok::Star => Some("*".to_string()),
                Tok::Str(a) => Some(a),
                t => return Err(XPathError::Syntax(format!("bad kind test argument {t:?}"))),
            }
        };
        // Ignore an optional type annotation: element(x, xs:anyType).
        if *self.peek() == Tok::Comma {
            self.next();
            self.next();
            if *self.peek() == Tok::Question {
                self.next();
            }
        }
        self.expect(Tok::RParen)?;
        let test = match n.as_str() {
            "node" => NodeTest::AnyNode,
            "text" => NodeTest::Text,
            "comment" => NodeTest::Comment,
            "processing-instruction" => NodeTest::Pi(arg.map(|a| Rc::from(a.as_str()))),
            "document-node" => NodeTest::Document,
            "element" => NodeTest::Element(match arg {
                None => None,
                Some(a) => Some(self.name_test(&a, Axis::Child)?),
            }),
            "attribute" => NodeTest::Attribute(match arg {
                None => None,
                Some(a) => Some(self.name_test(&a, Axis::Attribute)?),
            }),
            _ => unreachable!(),
        };
        Ok(Some(test))
    }

    fn node_test(&mut self, axis: Axis) -> Result<NodeTest, XPathError> {
        if let Some(kt) = self.try_kind_test()? {
            return Ok(kt);
        }
        match self.next() {
            Tok::Star => Ok(NodeTest::Name(NameTest { ns: None, local: None })),
            Tok::Name(n) => Ok(NodeTest::Name(self.name_test(&n, axis)?)),
            t => Err(XPathError::Syntax(format!("expected node test, found {t:?}"))),
        }
    }

    fn primary(&mut self) -> Result<Expr, XPathError> {
        match self.next() {
            Tok::Str(s) => Ok(Expr::Str(Rc::from(s.as_str()))),
            Tok::Int(s) => Ok(Expr::Int(s.parse().map_err(|_| XPathError::Syntax(format!("bad integer {s}")))?)),
            Tok::Dec(s) => Ok(Expr::Dec(crate::decimal::Decimal::parse(&s).ok_or_else(|| XPathError::Syntax(format!("bad decimal {s}")))?.stripped())),
            Tok::Dbl(s) => Ok(Expr::Dbl(s.parse().map_err(|_| XPathError::Syntax(format!("bad double {s}")))?)),
            Tok::Var(v) => Ok(Expr::Var(Rc::from(v.as_str()))),
            Tok::Dot => Ok(Expr::ContextItem),
            Tok::LParen => {
                if *self.peek() == Tok::RParen {
                    self.next();
                    return Ok(Expr::Seq(vec![]));
                }
                let e = self.expr()?;
                self.expect(Tok::RParen)?;
                Ok(match e {
                    Expr::Seq(v) => Expr::Seq(v),
                    other => Expr::Seq(vec![other]),
                })
            }
            Tok::Name(n) if *self.peek() == Tok::LParen => {
                self.next();
                let mut args = Vec::new();
                if *self.peek() != Tok::RParen {
                    loop {
                        args.push(self.expr_single()?);
                        if *self.peek() == Tok::Comma {
                            self.next();
                        } else {
                            break;
                        }
                    }
                }
                self.expect(Tok::RParen)?;
                let (ns, local) = match n.split_once(':') {
                    Some((p, l)) => (self.ns.resolve(p)?, l.to_string()),
                    None => (Rc::from(FN_NS), n.clone()),
                };
                Ok(Expr::Call { ns, local: Rc::from(local.as_str()), args })
            }
            t => Err(XPathError::Syntax(format!("unexpected {t:?}"))),
        }
    }
}

fn is_kind_test_name(n: &str) -> bool {
    matches!(n, "node" | "text" | "comment" | "processing-instruction" | "document-node" | "element" | "attribute")
}
