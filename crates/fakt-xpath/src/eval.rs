//! Evaluation of parsed expressions against a roxmltree document.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use num_bigint::BigInt;
use num_traits::{FromPrimitive, ToPrimitive, Zero};

use crate::ast::*;
use crate::decimal::Decimal;
use crate::value::*;
use crate::XPathError;

/// The focus: context item, position and size.
#[derive(Clone)]
pub struct Focus<'d> {
    pub item: Option<Item<'d>>,
    pub pos: usize,
    pub size: usize,
}

impl<'d> Focus<'d> {
    pub fn of(item: Item<'d>) -> Self {
        Focus { item: Some(item), pos: 1, size: 1 }
    }

    pub fn node(n: XNode<'d>) -> Self {
        Focus::of(Item::Node(n))
    }

    pub fn none() -> Self {
        Focus { item: None, pos: 0, size: 0 }
    }
}

/// What the host (for example a compiled stylesheet) provides beyond the core library.
pub trait Host<'d> {
    /// A global variable, evaluated lazily by the host.
    fn global(&self, ev: &mut Evaluator<'d, '_>, name: &str) -> Option<Result<Rc<Seq<'d>>, XPathError>>;
    /// A function the host defines (stylesheet functions, `key()`, ...).
    fn function(
        &self,
        ev: &mut Evaluator<'d, '_>,
        focus: &Focus<'d>,
        ns: &str,
        local: &str,
        args: Vec<Seq<'d>>,
    ) -> Option<Result<Seq<'d>, XPathError>>;
}

/// A host with nothing to add.
pub struct NoHost;

impl<'d> Host<'d> for NoHost {
    fn global(&self, _: &mut Evaluator<'d, '_>, _: &str) -> Option<Result<Rc<Seq<'d>>, XPathError>> {
        None
    }
    fn function(&self, _: &mut Evaluator<'d, '_>, _: &Focus<'d>, _: &str, _: &str, _: Vec<Seq<'d>>) -> Option<Result<Seq<'d>, XPathError>> {
        None
    }
}

pub struct Evaluator<'d, 'h> {
    pub root: XNode<'d>,
    pub vars: Vec<(Rc<str>, Rc<Seq<'d>>)>,
    /// The variables of `vars` whose value could not be computed, by position. Only reading one is an error.
    failed_vars: Vec<(usize, XPathError)>,
    /// The item `current()` returns.
    pub current: Option<Item<'d>>,
    pub host: &'h dyn Host<'d>,
    /// XPath 1.0 conversion of node sets supplied to string functions (JAXP).
    pub first_node_as_string: bool,
    pub document_uri: Rc<str>,
    pub(crate) regex_cache: HashMap<(String, String), Rc<regex::Regex>>,
    /// Elements of the document by local name, in document order; built on first use of `//name`.
    name_index: Option<HashMap<&'d str, Vec<XNode<'d>>>>,
    /// Attributes of the document by local name, in document order; built on first use of `//@name`.
    attr_index: Option<HashMap<&'d str, Vec<XNode<'d>>>>,
    /// Children by local name for elements with many children (an invoice with thousands of lines).
    child_index: HashMap<(usize, usize), Rc<HashMap<&'d str, Vec<XNode<'d>>>>>,
    /// Elements known to have few children, so that they are not counted again.
    small_parents: std::collections::HashSet<(usize, usize)>,
}

impl<'d, 'h> Evaluator<'d, 'h> {
    pub fn new(doc: &'d roxmltree::Document<'d>, host: &'h dyn Host<'d>) -> Self {
        Evaluator {
            root: XNode::new(doc.root()),
            vars: Vec::new(),
            failed_vars: Vec::new(),
            current: None,
            host,
            first_node_as_string: false,
            document_uri: Rc::from(""),
            regex_cache: HashMap::new(),
            name_index: None,
            attr_index: None,
            child_index: HashMap::new(),
            small_parents: std::collections::HashSet::new(),
        }
    }

    pub fn push_var(&mut self, name: Rc<str>, value: Seq<'d>) {
        let at = self.vars.len();
        // Positions from here on belonged to variables that are gone.
        self.failed_vars.retain(|(i, _)| *i < at);
        self.vars.push((name, Rc::new(value)));
    }

    /// A variable whose value raised `error`. An XSLT processor computes a variable when it is first read,
    /// so one that a rule never reads must not end it.
    pub fn push_failed_var(&mut self, name: Rc<str>, error: XPathError) {
        self.push_var(name, Vec::new());
        self.failed_vars.push((self.vars.len() - 1, error));
    }

    pub fn lookup_var(&mut self, name: &str) -> Result<Rc<Seq<'d>>, XPathError> {
        if let Some(at) = self.vars.iter().rposition(|(n, _)| &**n == name) {
            return match self.failed_vars.iter().find(|(i, _)| *i == at) {
                Some((_, error)) => Err(error.clone()),
                None => Ok(self.vars[at].1.clone()),
            };
        }
        match self.host.global(self, name) {
            Some(r) => r,
            None => Err(XPathError::Dynamic(format!("unknown variable ${name}"))),
        }
    }

    /// Evaluates and returns the effective boolean value.
    pub fn eval_bool(&mut self, e: &Expr, f: &Focus<'d>) -> Result<bool, XPathError> {
        let s = self.eval(e, f)?;
        ebv(&s)
    }

    pub fn eval(&mut self, e: &Expr, f: &Focus<'d>) -> Result<Seq<'d>, XPathError> {
        match e {
            Expr::Str(s) => Ok(vec![Item::Atomic(Atomic::Str(s.clone()))]),
            Expr::Int(i) => Ok(vec![Item::Atomic(Atomic::Int(i.clone()))]),
            Expr::Dec(d) => Ok(vec![Item::Atomic(Atomic::Dec(d.clone()))]),
            Expr::Dbl(d) => Ok(vec![Item::Atomic(Atomic::Dbl(*d))]),
            Expr::Var(v) => Ok((*self.lookup_var(v)?).clone()),
            Expr::ContextItem => match &f.item {
                Some(i) => Ok(vec![i.clone()]),
                None => Err(XPathError::Dynamic("context item is undefined".into())),
            },
            Expr::Seq(items) => {
                let mut out = Vec::new();
                for i in items {
                    out.extend(self.eval(i, f)?);
                }
                Ok(out)
            }
            Expr::Range(a, b) => {
                let a = self.single_integer(a, f)?;
                let b = self.single_integer(b, f)?;
                match (a, b) {
                    (Some(a), Some(b)) if a <= b => {
                        let count = (&b - &a).to_usize().unwrap_or(usize::MAX);
                        if count > 10_000_000 {
                            return Err(XPathError::Dynamic("range too large".into()));
                        }
                        Ok((0..=count).map(|i| Item::Atomic(Atomic::Int(&a + i))).collect())
                    }
                    _ => Ok(vec![]),
                }
            }
            Expr::Or(a, b) => Ok(bool_seq(self.eval_bool(a, f)? || self.eval_bool(b, f)?)),
            Expr::And(a, b) => Ok(bool_seq(self.eval_bool(a, f)? && self.eval_bool(b, f)?)),
            Expr::General(op, a, b) => {
                let l = self.eval(a, f)?;
                let r = self.eval(b, f)?;
                Ok(bool_seq(general_compare(*op, &l, &r)?))
            }
            Expr::Value(op, a, b) => {
                let l = self.eval(a, f)?;
                let r = self.eval(b, f)?;
                let (Some(x), Some(y)) = (single_atomic(&l)?, single_atomic(&r)?) else {
                    return Ok(vec![]);
                };
                let x = untyped_to_string(x);
                let y = untyped_to_string(y);
                Ok(bool_seq(apply_comp(*op, &x, &y)?))
            }
            Expr::NodeIs(a, b) | Expr::NodeBefore(a, b) | Expr::NodeAfter(a, b) => {
                let l = self.eval(a, f)?;
                let r = self.eval(b, f)?;
                let (Some(Item::Node(x)), Some(Item::Node(y))) = (l.first(), r.first()) else {
                    return Ok(vec![]);
                };
                let res = match e {
                    Expr::NodeIs(..) => x == y,
                    Expr::NodeBefore(..) => x.order_key() < y.order_key(),
                    _ => x.order_key() > y.order_key(),
                };
                Ok(bool_seq(res))
            }
            Expr::Arith(op, a, b) => {
                let l = self.eval(a, f)?;
                let r = self.eval(b, f)?;
                let (Some(x), Some(y)) = (single_atomic(&l)?, single_atomic(&r)?) else {
                    return Ok(vec![]);
                };
                Ok(vec![Item::Atomic(arith(*op, x, y)?)])
            }
            Expr::Neg(a) => {
                let v = self.eval(a, f)?;
                let Some(x) = single_atomic(&v)? else { return Ok(vec![]) };
                let x = numeric_operand(x)?;
                Ok(vec![Item::Atomic(match x {
                    Atomic::Int(i) => Atomic::Int(-i),
                    Atomic::Dec(d) => Atomic::Dec(-d),
                    Atomic::Dbl(d) => Atomic::Dbl(-d),
                    _ => unreachable!(),
                })])
            }
            Expr::Union(a, b) | Expr::Intersect(a, b) | Expr::Except(a, b) => {
                let l = nodes_of(self.eval(a, f)?)?;
                let r = nodes_of(self.eval(b, f)?)?;
                let mut out: Vec<XNode<'d>> = match e {
                    Expr::Union(..) => l.into_iter().chain(r).collect(),
                    Expr::Intersect(..) => l.into_iter().filter(|n| r.contains(n)).collect(),
                    _ => l.into_iter().filter(|n| !r.contains(n)).collect(),
                };
                sort_dedup(&mut out);
                Ok(out.into_iter().map(Item::Node).collect())
            }
            Expr::InstanceOf(a, t) => {
                let v = self.eval(a, f)?;
                Ok(bool_seq(instance_of(&v, t)))
            }
            Expr::Treat(a, _) => self.eval(a, f),
            Expr::Castable(a, t, opt) => {
                let v = self.eval(a, f)?;
                let atoms: Vec<Atomic> = v.iter().map(Item::atomize).collect();
                Ok(bool_seq(match atoms.len() {
                    0 => *opt,
                    1 => atoms[0].cast(*t).is_ok(),
                    _ => false,
                }))
            }
            Expr::Cast(a, t, opt) => {
                let v = self.eval(a, f)?;
                let atoms: Vec<Atomic> = v.iter().map(Item::atomize).collect();
                match atoms.len() {
                    0 if *opt => Ok(vec![]),
                    1 => Ok(vec![Item::Atomic(atoms[0].cast(*t)?)]),
                    _ => Err(XPathError::Type("cast needs exactly one item".into())),
                }
            }
            Expr::If(c, t, el) => {
                if self.eval_bool(c, f)? {
                    self.eval(t, f)
                } else {
                    self.eval(el, f)
                }
            }
            Expr::For(binds, ret) => {
                let mut out = Vec::new();
                self.for_loop(binds, 0, ret, f, &mut out)?;
                Ok(out)
            }
            Expr::Quantified { every, bindings, test } => Ok(bool_seq(self.quantify(*every, bindings, 0, test, f)?)),
            Expr::Path(start, steps) => self.path(*start, steps, f),
            Expr::Call { ns, local, args } => self.call(ns, local, args, f),
        }
    }

    fn single_integer(&mut self, e: &Expr, f: &Focus<'d>) -> Result<Option<BigInt>, XPathError> {
        let v = self.eval(e, f)?;
        match single_atomic(&v)? {
            None => Ok(None),
            Some(Atomic::Int(i)) => Ok(Some(i)),
            Some(a) => match a.cast(AtomicType::Integer)? {
                Atomic::Int(i) => Ok(Some(i)),
                _ => unreachable!(),
            },
        }
    }

    fn for_loop(&mut self, binds: &[(Rc<str>, Expr)], i: usize, ret: &Expr, f: &Focus<'d>, out: &mut Seq<'d>) -> Result<(), XPathError> {
        if i == binds.len() {
            out.extend(self.eval(ret, f)?);
            return Ok(());
        }
        let seq = self.eval(&binds[i].1, f)?;
        for item in seq {
            self.push_var(binds[i].0.clone(), vec![item]);
            let r = self.for_loop(binds, i + 1, ret, f, out);
            self.vars.pop();
            r?;
        }
        Ok(())
    }

    fn quantify(&mut self, every: bool, binds: &[(Rc<str>, Expr)], i: usize, test: &Expr, f: &Focus<'d>) -> Result<bool, XPathError> {
        if i == binds.len() {
            return self.eval_bool(test, f);
        }
        let seq = self.eval(&binds[i].1, f)?;
        for item in seq {
            self.push_var(binds[i].0.clone(), vec![item]);
            let r = self.quantify(every, binds, i + 1, test, f);
            self.vars.pop();
            let r = r?;
            if every && !r {
                return Ok(false);
            }
            if !every && r {
                return Ok(true);
            }
        }
        Ok(every)
    }

    fn path(&mut self, start: PathStart, steps: &[Step], f: &Focus<'d>) -> Result<Seq<'d>, XPathError> {
        let mut current: Seq<'d>;
        let mut rest = steps;
        // True while `current` is in document order, without duplicates, and no node in it
        // contains another: a child or attribute step then keeps that order without sorting.
        let mut flat = true;
        match start {
            PathStart::Root | PathStart::RootDescendants => {
                let root = match &f.item {
                    Some(Item::Node(n)) => n.root(),
                    _ => self.root,
                };
                current = vec![Item::Node(root)];
                if start == PathStart::RootDescendants {
                    match self.indexed_descendants(root, steps)? {
                        Some(found) => {
                            current = found;
                            rest = &steps[1..];
                            // Attributes never contain one another; elements of one name may.
                            flat = matches!(steps[0], Step::Axis { axis: Axis::Attribute, .. });
                        }
                        None => {
                            current = self.axis_step(&current, Axis::DescendantOrSelf, &NodeTest::AnyNode, &[], true)?;
                            flat = false;
                        }
                    }
                }
            }
            PathStart::Relative => {
                let first = &steps[0];
                rest = &steps[1..];
                current = match first {
                    Step::Filter { primary, preds } => {
                        let v = self.eval(primary, f)?;
                        self.apply_preds(v, preds)?
                    }
                    Step::Axis { axis, test, preds } => {
                        let Some(item) = &f.item else {
                            return Err(XPathError::Dynamic("context item is undefined for path".into()));
                        };
                        flat = matches!(axis, Axis::Child | Axis::Attribute | Axis::SelfAxis | Axis::Parent);
                        self.axis_step(std::slice::from_ref(item), *axis, test, preds, !axis.is_reverse())?
                    }
                };
                if !rest.is_empty() && matches!(first, Step::Filter { .. }) {
                    current = normalize_nodes(current, false)?;
                    flat = false;
                }
            }
        }
        let n = rest.len();
        for (i, step) in rest.iter().enumerate() {
            let last = i + 1 == n;
            current = match step {
                Step::Axis { axis, test, preds } => {
                    let keeps_order = flat && matches!(axis, Axis::Child | Axis::Attribute | Axis::SelfAxis);
                    let r = self.axis_step(&current, *axis, test, preds, keeps_order)?;
                    flat = keeps_order;
                    current = r;
                    continue;
                }
                Step::Filter { primary, preds } => {
                    let size = current.len();
                    let mut out = Vec::new();
                    for (k, item) in current.iter().enumerate() {
                        let focus = Focus { item: Some(item.clone()), pos: k + 1, size };
                        let v = self.eval(primary, &focus)?;
                        out.extend(self.apply_preds(v, preds)?);
                    }
                    flat = false;
                    out
                }
            };
            current = normalize_nodes(current, last)?;
        }
        Ok(current)
    }

    /// `//name[preds]` answered from the name index. `None` when the index cannot answer it,
    /// for example when a predicate depends on the position among siblings.
    fn indexed_descendants(&mut self, root: XNode<'d>, steps: &[Step]) -> Result<Option<Seq<'d>>, XPathError> {
        let Some(Step::Axis { axis: axis @ (Axis::Child | Axis::Attribute), test: NodeTest::Name(nt), preds }) = steps.first() else { return Ok(None) };
        let Some(local) = &nt.local else { return Ok(None) };
        if root != self.root {
            return Ok(None);
        }
        let index = if *axis == Axis::Child {
            if self.name_index.is_none() {
                let mut ix: HashMap<&'d str, Vec<XNode<'d>>> = HashMap::new();
                for d in root.node.descendants().filter(|d| d.is_element()) {
                    ix.entry(d.tag_name().name()).or_default().push(XNode::new(d));
                }
                self.name_index = Some(ix);
            }
            self.name_index.as_ref().unwrap()
        } else {
            if self.attr_index.is_none() {
                let mut ix: HashMap<&'d str, Vec<XNode<'d>>> = HashMap::new();
                for d in root.node.descendants().filter(|d| d.is_element()) {
                    for (i, a) in d.attributes().enumerate() {
                        ix.entry(a.name()).or_default().push(XNode { node: d, attr: Some(i) });
                    }
                }
                self.attr_index = Some(ix);
            }
            self.attr_index.as_ref().unwrap()
        };
        let candidates: Vec<XNode<'d>> = index
            .get(&**local)
            .map(|v| v.iter().copied().filter(|n| nt.ns.as_ref().is_none_or(|ns| n.namespace_uri() == &**ns)).collect())
            .unwrap_or_default();
        let mut out = Vec::with_capacity(candidates.len());
        'cand: for n in candidates {
            let focus = Focus::node(n);
            for p in preds {
                if matches!(p, Expr::Int(_) | Expr::Dec(_) | Expr::Dbl(_)) {
                    return Ok(None);
                }
                let v = self.eval(p, &focus)?;
                if v.len() == 1 && matches!(&v[0], Item::Atomic(a) if a.is_numeric()) {
                    return Ok(None);
                }
                if !ebv(&v)? {
                    continue 'cand;
                }
            }
            out.push(Item::Node(n));
        }
        Ok(Some(out))
    }

    /// `child::name` of an element with many children, answered from a per-element index.
    fn indexed_children(&mut self, n: XNode<'d>, axis: Axis, test: &NodeTest) -> Option<Vec<XNode<'d>>> {
        const MANY: usize = 64;
        let (Axis::Child, NodeTest::Name(nt)) = (axis, test) else { return None };
        let local = nt.local.as_ref()?;
        if n.is_attribute() {
            return None;
        }
        // Keyed by document too: the rules may open other documents (code lists), whose ids overlap.
        let id = (n.node.document() as *const roxmltree::Document<'d> as usize, n.node.id().get() as usize);
        if self.small_parents.contains(&id) {
            return None;
        }
        let ix = match self.child_index.get(&id) {
            Some(ix) => ix.clone(),
            None => {
                if n.node.children().nth(MANY).is_none() {
                    self.small_parents.insert(id);
                    return None;
                }
                let mut ix: HashMap<&'d str, Vec<XNode<'d>>> = HashMap::new();
                for c in n.node.children().filter(|c| c.is_element()) {
                    ix.entry(c.tag_name().name()).or_default().push(XNode::new(c));
                }
                let ix = Rc::new(ix);
                self.child_index.insert(id, ix.clone());
                ix
            }
        };
        Some(ix.get(&**local).map(|v| v.iter().copied().filter(|c| nt.ns.as_ref().is_none_or(|ns| c.namespace_uri() == &**ns)).collect()).unwrap_or_default())
    }

    fn apply_preds(&mut self, mut seq: Seq<'d>, preds: &[Expr]) -> Result<Seq<'d>, XPathError> {
        for p in preds {
            let size = seq.len();
            let mut out = Vec::with_capacity(size);
            for (k, item) in seq.into_iter().enumerate() {
                let focus = Focus { item: Some(item.clone()), pos: k + 1, size };
                if self.predicate_true(p, &focus)? {
                    out.push(item);
                }
            }
            seq = out;
        }
        Ok(seq)
    }

    fn predicate_true(&mut self, p: &Expr, focus: &Focus<'d>) -> Result<bool, XPathError> {
        // Fast path for numeric literals.
        if let Expr::Int(i) = p {
            return Ok(i.to_usize() == Some(focus.pos));
        }
        let v = self.eval(p, focus)?;
        if v.len() == 1 {
            if let Item::Atomic(a) = &v[0] {
                if a.is_numeric() {
                    return Ok(compare_atomic(a, &Atomic::Int(focus.pos.into()))? == Some(Ordering::Equal));
                }
            }
        }
        ebv(&v)
    }

    /// One axis step from every node of `input`. `ordered` says the result is already in document
    /// order without duplicates, so it is not sorted again.
    fn axis_step(&mut self, input: &[Item<'d>], axis: Axis, test: &NodeTest, preds: &[Expr], ordered: bool) -> Result<Seq<'d>, XPathError> {
        let mut out: Vec<XNode<'d>> = Vec::new();
        for item in input {
            let Item::Node(n) = item else {
                return Err(XPathError::Type("path step applied to an atomic value".into()));
            };
            let candidates: Vec<XNode<'d>> = match self.indexed_children(*n, axis, test) {
                Some(c) => c,
                None => axis_nodes(*n, axis).into_iter().filter(|c| node_test(c, test, axis)).collect(),
            };
            if preds.is_empty() {
                out.extend(candidates);
            } else {
                let seq: Seq<'d> = candidates.into_iter().map(Item::Node).collect();
                for it in self.apply_preds(seq, preds)? {
                    if let Item::Node(x) = it {
                        out.push(x);
                    }
                }
            }
        }
        if !(ordered || input.len() <= 1 && !axis.is_reverse()) {
            sort_dedup(&mut out);
        }
        Ok(out.into_iter().map(Item::Node).collect())
    }

    fn call(&mut self, ns: &str, local: &str, args: &[Expr], f: &Focus<'d>) -> Result<Seq<'d>, XPathError> {
        if ns == crate::FN_NS {
            match local {
                "position" => return Ok(vec![Item::Atomic(Atomic::Int(f.pos.into()))]),
                "last" => return Ok(vec![Item::Atomic(Atomic::Int(f.size.into()))]),
                "current" => {
                    return match &self.current {
                        Some(c) => Ok(vec![c.clone()]),
                        None => Err(XPathError::Dynamic("current() is undefined here".into())),
                    };
                }
                "true" if args.is_empty() => return Ok(bool_seq(true)),
                "false" if args.is_empty() => return Ok(bool_seq(false)),
                _ => {}
            }
        }
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.eval(a, f)?);
        }
        if ns == crate::XS_NS {
            return crate::functions::constructor(local, vals);
        }
        if ns == crate::FN_NS {
            if let Some(r) = crate::functions::builtin(self, f, local, vals.clone()) {
                return r;
            }
        }
        match self.host.function(self, f, ns, local, vals) {
            Some(r) => r,
            None => Err(XPathError::Unsupported(format!("function {{{ns}}}{local}#{}", args.len()))),
        }
    }
}

pub fn bool_seq<'d>(b: bool) -> Seq<'d> {
    vec![Item::Atomic(Atomic::Bool(b))]
}

pub fn ebv(s: &[Item<'_>]) -> Result<bool, XPathError> {
    match s.first() {
        None => Ok(false),
        Some(Item::Node(_)) => Ok(true),
        Some(Item::Atomic(a)) => {
            if s.len() > 1 {
                return Err(XPathError::Type("effective boolean value of a sequence of several atomic values".into()));
            }
            Ok(match a {
                Atomic::Bool(b) => *b,
                Atomic::Str(x) | Atomic::Untyped(x) => !x.is_empty(),
                Atomic::Int(i) => !i.is_zero(),
                Atomic::Dec(d) => !d.is_zero(),
                Atomic::Dbl(d) => *d != 0.0 && !d.is_nan(),
                Atomic::Date(_) => return Err(XPathError::Type("effective boolean value of xs:date".into())),
            })
        }
    }
}

pub fn single_atomic(s: &[Item<'_>]) -> Result<Option<Atomic>, XPathError> {
    match s.len() {
        0 => Ok(None),
        1 => Ok(Some(s[0].atomize())),
        n => Err(XPathError::Type(format!("expected at most one item, got {n}"))),
    }
}

fn untyped_to_string(a: Atomic) -> Atomic {
    match a {
        Atomic::Untyped(s) => Atomic::Str(s),
        other => other,
    }
}

fn numeric_operand(a: Atomic) -> Result<Atomic, XPathError> {
    match a {
        Atomic::Untyped(s) => Ok(Atomic::Dbl(parse_double(&s).ok_or_else(|| XPathError::Cast(format!("cannot convert '{s}' to a number")))?)),
        a if a.is_numeric() => Ok(a),
        other => Err(XPathError::Type(format!("arithmetic on {}", type_name(&other)))),
    }
}

fn apply_comp(op: CompOp, a: &Atomic, b: &Atomic) -> Result<bool, XPathError> {
    let ord = compare_atomic(a, b)?;
    Ok(match ord {
        None => op == CompOp::Ne, // NaN
        Some(o) => match op {
            CompOp::Eq => o == Ordering::Equal,
            CompOp::Ne => o != Ordering::Equal,
            CompOp::Lt => o == Ordering::Less,
            CompOp::Le => o != Ordering::Greater,
            CompOp::Gt => o == Ordering::Greater,
            CompOp::Ge => o != Ordering::Less,
        },
    })
}

fn general_pair(op: CompOp, a: &Atomic, b: &Atomic) -> Result<bool, XPathError> {
    use Atomic::*;
    let (x, y) = match (a, b) {
        (Untyped(_), Untyped(_)) => (untyped_to_string(a.clone()), untyped_to_string(b.clone())),
        // Not equal to anything, so that Saxon does not read the other.
        (Dbl(nan), Untyped(_)) | (Untyped(_), Dbl(nan)) if nan.is_nan() => return Ok(op == CompOp::Ne),
        (Untyped(_), o) if o.is_numeric() => (a.cast(AtomicType::Double)?, o.clone()),
        (o, Untyped(_)) if o.is_numeric() => (o.clone(), b.cast(AtomicType::Double)?),
        (Untyped(_), Date(_)) => (a.cast(AtomicType::Date)?, b.clone()),
        (Date(_), Untyped(_)) => (a.clone(), b.cast(AtomicType::Date)?),
        (Untyped(_), Bool(_)) => (a.cast(AtomicType::Boolean)?, b.clone()),
        (Bool(_), Untyped(_)) => (a.clone(), b.cast(AtomicType::Boolean)?),
        (Untyped(s), _) => (Str(s.clone()), b.clone()),
        (_, Untyped(s)) => (a.clone(), Str(s.clone())),
        _ => (a.clone(), b.clone()),
    };
    apply_comp(op, &x, &y)
}

pub fn general_compare(op: CompOp, l: &[Item<'_>], r: &[Item<'_>]) -> Result<bool, XPathError> {
    let la: Vec<Atomic> = l.iter().map(Item::atomize).collect();
    let ra: Vec<Atomic> = r.iter().map(Item::atomize).collect();
    for a in &la {
        for b in &ra {
            if general_pair(op, a, b)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub fn arith(op: ArithOp, a: Atomic, b: Atomic) -> Result<Atomic, XPathError> {
    let a = numeric_operand(a)?;
    let b = numeric_operand(b)?;
    let overflow = || XPathError::Arithmetic("numeric overflow".into());
    let div_zero = || XPathError::Arithmetic("division by zero".into());
    use Atomic::*;
    Ok(match (&a, &b) {
        (Dbl(_), _) | (_, Dbl(_)) => {
            let x = a.to_double();
            let y = b.to_double();
            match op {
                ArithOp::Add => Dbl(x + y),
                ArithOp::Sub => Dbl(x - y),
                ArithOp::Mul => Dbl(x * y),
                ArithOp::Div => Dbl(x / y),
                ArithOp::Mod => Dbl(x % y),
                ArithOp::IDiv => {
                    if y == 0.0 {
                        return Err(div_zero());
                    }
                    let q = (x / y).trunc();
                    if !q.is_finite() {
                        return Err(overflow());
                    }
                    if q.abs() <= i64::MAX as f64 {
                        Int((q as i64).into())
                    } else {
                        Int(BigInt::from_f64(q).ok_or_else(overflow)?)
                    }
                }
            }
        }
        (Int(x), Int(y)) if !matches!(op, ArithOp::Div) => match op {
            ArithOp::Add => Int(x + y),
            ArithOp::Sub => Int(x - y),
            ArithOp::Mul => Int(x * y),
            _ if y.is_zero() => return Err(div_zero()),
            ArithOp::IDiv => Int(x / y),
            ArithOp::Mod => Int(x % y),
            ArithOp::Div => unreachable!(),
        },
        // Two integers of which one is negative or long are decimals first.
        (Int(x), Int(y)) => {
            let is_short = |i: &BigInt| i.to_i32().is_some_and(|i| i >= 0);
            if !y.is_zero() && (x % y).is_zero() && is_short(x) && is_short(y) {
                return Ok(Int(x / y));
            }
            let (x, y): (Decimal, Decimal) = (x.clone().into(), y.clone().into());
            let (x, y) = if [&a, &b].iter().all(|i| matches!(i, Int(i) if is_short(i))) { (x, y) } else { (x.stripped(), y.stripped()) };
            return x.arithmetic(op, y);
        }
        _ => return to_dec(&a)?.arithmetic(op, to_dec(&b)?),
    })
}

pub fn nodes_of(s: Seq<'_>) -> Result<Vec<XNode<'_>>, XPathError> {
    s.into_iter()
        .map(|i| match i {
            Item::Node(n) => Ok(n),
            Item::Atomic(_) => Err(XPathError::Type("expected nodes, found an atomic value".into())),
        })
        .collect()
}

pub fn sort_dedup(v: &mut Vec<XNode<'_>>) {
    v.sort_by_key(|n| n.order_key());
    v.dedup();
}

fn normalize_nodes(seq: Seq<'_>, last: bool) -> Result<Seq<'_>, XPathError> {
    let all_nodes = seq.iter().all(|i| matches!(i, Item::Node(_)));
    if all_nodes {
        let mut nodes: Vec<XNode<'_>> = seq.into_iter().map(|i| if let Item::Node(n) = i { n } else { unreachable!() }).collect();
        sort_dedup(&mut nodes);
        return Ok(nodes.into_iter().map(Item::Node).collect());
    }
    let all_atomic = seq.iter().all(|i| matches!(i, Item::Atomic(_)));
    if all_atomic && last {
        return Ok(seq);
    }
    Err(XPathError::Type("path step mixes nodes and atomic values".into()))
}

fn axis_nodes(n: XNode<'_>, axis: Axis) -> Vec<XNode<'_>> {
    let node = n.node;
    if n.is_attribute() {
        return match axis {
            Axis::SelfAxis | Axis::DescendantOrSelf => vec![n],
            Axis::Parent => vec![XNode::new(node)],
            Axis::Ancestor => node.ancestors().map(XNode::new).collect(),
            Axis::AncestorOrSelf => std::iter::once(n).chain(node.ancestors().map(XNode::new)).collect(),
            Axis::Following => {
                let start = node.id().get() as usize;
                node.document().root().descendants().filter(|d| d.id().get() as usize > start).map(XNode::new).collect()
            }
            Axis::Preceding => {
                let anc: Vec<usize> = node.ancestors().map(|a| a.id().get() as usize).collect();
                let id = node.id().get() as usize;
                let mut v: Vec<XNode<'_>> = node
                    .document()
                    .root()
                    .descendants()
                    .filter(|d| (d.id().get() as usize) < id && !anc.contains(&(d.id().get() as usize)))
                    .map(XNode::new)
                    .collect();
                v.reverse();
                v
            }
            _ => vec![],
        };
    }
    match axis {
        Axis::Child => node.children().map(XNode::new).collect(),
        Axis::Descendant => node.descendants().skip(1).map(XNode::new).collect(),
        Axis::DescendantOrSelf => node.descendants().map(XNode::new).collect(),
        Axis::SelfAxis => vec![n],
        Axis::Attribute => {
            if node.is_element() {
                (0..node.attributes().len()).map(|i| XNode { node, attr: Some(i) }).collect()
            } else {
                vec![]
            }
        }
        Axis::Parent => node.parent().map(XNode::new).into_iter().collect(),
        Axis::Ancestor => node.ancestors().skip(1).map(XNode::new).collect(),
        Axis::AncestorOrSelf => node.ancestors().map(XNode::new).collect(),
        Axis::FollowingSibling => node.next_siblings().skip(1).map(XNode::new).collect(),
        Axis::PrecedingSibling => node.prev_siblings().skip(1).map(XNode::new).collect(),
        Axis::Following => {
            let last = node.descendants().last().map(|d| d.id().get() as usize).unwrap_or(node.id().get() as usize);
            node.document().root().descendants().filter(|d| d.id().get() as usize > last).map(XNode::new).collect()
        }
        Axis::Preceding => {
            let anc: Vec<usize> = node.ancestors().map(|a| a.id().get() as usize).collect();
            let id = node.id().get() as usize;
            let mut v: Vec<XNode<'_>> = node
                .document()
                .root()
                .descendants()
                .filter(|d| (d.id().get() as usize) < id && !anc.contains(&(d.id().get() as usize)))
                .map(XNode::new)
                .collect();
            v.reverse();
            v
        }
    }
}

fn name_matches(n: &XNode<'_>, t: &NameTest) -> bool {
    if let Some(ns) = &t.ns {
        if n.namespace_uri() != &**ns {
            return false;
        }
    }
    if let Some(l) = &t.local {
        if n.local_name() != &**l {
            return false;
        }
    }
    true
}

pub fn node_test(n: &XNode<'_>, t: &NodeTest, axis: Axis) -> bool {
    use roxmltree::NodeType;
    match t {
        NodeTest::AnyNode => true,
        NodeTest::Name(nt) => {
            let principal_ok = if axis == Axis::Attribute { n.is_attribute() } else { n.is_element() };
            principal_ok && name_matches(n, nt)
        }
        NodeTest::Text => !n.is_attribute() && n.node.node_type() == NodeType::Text,
        NodeTest::Comment => !n.is_attribute() && n.node.node_type() == NodeType::Comment,
        NodeTest::Pi(name) => {
            !n.is_attribute() && n.node.node_type() == NodeType::PI && name.as_ref().is_none_or(|x| n.local_name() == &**x)
        }
        NodeTest::Document => !n.is_attribute() && n.node.node_type() == NodeType::Root,
        NodeTest::Element(nt) => n.is_element() && nt.as_ref().is_none_or(|x| name_matches(n, x)),
        NodeTest::Attribute(nt) => n.is_attribute() && nt.as_ref().is_none_or(|x| name_matches(n, x)),
    }
}

pub fn instance_of(v: &[Item<'_>], t: &SequenceType) -> bool {
    let Some(item_type) = &t.item else { return v.is_empty() };
    let count_ok = match t.occ {
        Occurrence::One => v.len() == 1,
        Occurrence::Optional => v.len() <= 1,
        Occurrence::ZeroOrMore => true,
        Occurrence::OneOrMore => !v.is_empty(),
    };
    count_ok
        && v.iter().all(|i| match (item_type, i) {
            (ItemType::Item, _) => true,
            (ItemType::Node(nt), Item::Node(n)) => node_test(n, nt, Axis::Child) || matches!(nt, NodeTest::Attribute(_)) && node_test(n, nt, Axis::Attribute),
            (ItemType::Atomic(at), Item::Atomic(a)) => matches!(
                (at, a),
                (AtomicType::AnyAtomic, _)
                    | (AtomicType::String, Atomic::Str(_))
                    | (AtomicType::UntypedAtomic, Atomic::Untyped(_))
                    | (AtomicType::Boolean, Atomic::Bool(_))
                    | (AtomicType::Integer | AtomicType::IntegerWithin(..), Atomic::Int(_))
                    | (AtomicType::Decimal, Atomic::Int(_) | Atomic::Dec(_))
                    | (AtomicType::Double | AtomicType::Float, Atomic::Dbl(_))
                    | (AtomicType::Date, Atomic::Date(_))
            ),
            _ => false,
        })
}

/// Applies the function conversion rules for a declared parameter or result type.
pub fn convert_to_type<'d>(v: Seq<'d>, t: &SequenceType) -> Result<Seq<'d>, XPathError> {
    let fits = match t.occ {
        _ if t.item.is_none() => v.is_empty(),
        Occurrence::One => v.len() == 1,
        Occurrence::Optional => v.len() <= 1,
        Occurrence::OneOrMore => !v.is_empty(),
        Occurrence::ZeroOrMore => true,
    };
    if !fits {
        return Err(XPathError::Type(format!("a sequence of {} items is not allowed here", v.len())));
    }
    let Some(ItemType::Atomic(at)) = &t.item else { return Ok(v) };
    let mut out = Vec::with_capacity(v.len());
    for i in v {
        let a = i.atomize();
        let conv = match (&a, at) {
            (Atomic::Untyped(_), AtomicType::AnyAtomic) => a,
            (Atomic::Untyped(_), t) => a.cast(*t)?,
            (Atomic::Int(_), AtomicType::Decimal) => a,
            (Atomic::Int(_) | Atomic::Dec(_), AtomicType::Double | AtomicType::Float) => a.cast(AtomicType::Double)?,
            (Atomic::Str(_), AtomicType::String) => a,
            (_, AtomicType::AnyAtomic) => a,
            (_, t) if instance_of(&[Item::Atomic(a.clone())], &SequenceType { item: Some(ItemType::Atomic(*t)), occ: Occurrence::One }) => a,
            (_, t) => {
                return Err(XPathError::Type(format!("value of type {} does not match {:?}", type_name(&a), t)));
            }
        };
        out.push(Item::Atomic(conv));
    }
    Ok(out)
}
