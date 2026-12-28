//! `BaseValidator`: goes through the objects of a document from its root and puts each to the rules of its type.

use crate::cos::Document;
use crate::ctx::Ctx;
use crate::expr::{Rule, Type, Val, profile};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// An object of the model (`org.verapdf.model.baselayer.Object`).
pub trait Node {
    /// `getObjectType`.
    fn kind(&self) -> &'static str;

    /// `getID`: an object met again under the same one is passed over.
    fn id(&self) -> Option<String> {
        None
    }

    fn extra(&self) -> Option<String> {
        None
    }

    /// A property some rule asks for. `None` where this port does not know it.
    fn prop(&self, _name: &str, _cx: &Rc<Ctx>) -> Option<Val> {
        None
    }

    fn link(&self, _name: &str, _cx: &Rc<Ctx>) -> Nodes {
        Vec::new()
    }

    /// Whether a pattern paints something transparent.
    fn is_transparent(&self, _cx: &Rc<Ctx>) -> bool {
        false
    }

    /// Whether the glyphs of a Type 3 font for these codes do.
    fn glyphs_transparent(&self, _codes: &[u8], _cx: &Rc<Ctx>) -> bool {
        false
    }
}

pub type NodeRef = Rc<dyn Node>;
pub type Nodes = Vec<NodeRef>;

/// One for a link that holds an object or nothing.
pub fn one<T: Node + 'static>(node: Option<T>) -> Nodes {
    node.map(|n| Rc::new(n) as NodeRef).into_iter().collect()
}

struct Path {
    parent: Option<Rc<Path>>,
    link: &'static str,
    index: usize,
    id: Option<String>,
    extra: Option<String>,
}

impl Path {
    fn text(&self) -> String {
        let mut steps = vec![self];
        while let Some(p) = &steps[steps.len() - 1].parent {
            steps.push(p);
        }
        let mut out = String::from("root");
        for s in steps.iter().rev().skip(1) {
            out.push_str(&format!("/{}[{}]", s.link, s.index));
            if let Some(id) = &s.id {
                out.push_str(&format!("({id})"));
            }
            if let Some(extra) = &s.extra {
                out.push_str(&format!("{{{extra}}}"));
            }
        }
        without_hashes(&out)
    }
}

/// `LocationImpl.fromValues` takes the hash out of the ids of fonts and glyphs, with the four letters after it. All
/// get back the letters of the first.
fn without_hashes(text: &str) -> String {
    static HASH: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let hash = HASH.get_or_init(|| regex::Regex::new(r"\([0-9]+ ([a-zA-Z]{4})").expect("a constant"));
    match hash.captures(text) {
        Some(first) => hash.replace_all(text, regex::NoExpand(&format!("({}", &first[1]))).into_owned(),
        None => text.to_string(),
    }
}

/// A test that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub rule: &'static str,
    pub message: String,
    pub location: String,
}

/// What Java's validator shows of one rule, and of all.
const SHOWN: usize = 100;
const MOST: usize = 10_000;

struct Run {
    cx: Rc<Ctx>,
    variables: RefCell<HashMap<&'static str, Val>>,
    counts: HashMap<&'static str, usize>,
    out: Vec<Failure>,
}

impl Run {
    fn name(&self, node: &dyn Node, name: &str) -> Result<Val, String> {
        if let Some(v) = self.variables.borrow().get(name) {
            return Ok(v.clone());
        }
        let v = node.prop(name, &self.cx).ok_or_else(|| format!("{} has no {name}", node.kind()))?;
        match self.cx.doc.failure() {
            Some(why) => Err(why),
            None => Ok(v),
        }
    }

    fn check(&mut self, rule: &Rc<Rule>, node: &dyn Node, path: &Path) -> Result<(), String> {
        let v = rule.test.eval(&|n| self.name(node, n)).map_err(|e| format!("{}: {e}", rule.id))?;
        // `(test)==true`
        if v == Val::Bool(true) || v == Val::Num(1.0) {
            return Ok(());
        }
        let count = self.counts.entry(rule.id).or_default();
        *count += 1;
        if *count <= SHOWN && (self.out.len() <= MOST || *count <= 1) {
            self.out.push(Failure { rule: rule.id, message: rule.description.clone(), location: path.text() });
        }
        Ok(())
    }
}

/// The failed tests in the order Java finds them, or why the validation came to no end.
pub fn validate(doc: Document, flavour: &'static str) -> Result<Vec<Failure>, String> {
    let (types, variables) = profile(flavour)?;
    let nothing = Type::default();
    let cx = Ctx::new(doc, flavour);
    let mut run =
        Run { cx: cx.clone(), variables: RefCell::new(variables.into_iter().map(|v| (v, Val::Null)).collect()), counts: HashMap::new(), out: Vec::new() };
    let root = crate::model::root(&cx);
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack: Vec<(NodeRef, Rc<Path>)> = vec![(root, Rc::new(Path { parent: None, link: "", index: 0, id: None, extra: None }))];
    let mut deferred: Vec<(Rc<Rule>, NodeRef, Rc<Path>)> = Vec::new();
    while let Some((node, path)) = stack.pop() {
        let t = types.get(node.kind()).unwrap_or(&nothing);
        for rule in &t.rules {
            if rule.deferred {
                deferred.push((rule.clone(), node.clone(), path.clone()));
            } else {
                run.check(rule, &*node, &path)?;
            }
        }
        for v in &t.variables {
            let value = v.value.eval(&|n| run.name(&*node, n))?;
            run.variables.borrow_mut().insert(v.name, value);
        }
        for link in t.links.iter().rev() {
            let objects = node.link(link, &cx);
            for (index, object) in objects.into_iter().enumerate().rev() {
                let id = object.id();
                if id.as_ref().is_some_and(|id| !seen.insert(id.clone())) {
                    continue;
                }
                let extra = object.extra();
                stack.push((object, Rc::new(Path { parent: Some(path.clone()), link, index, id, extra })));
            }
        }
        if let Some(why) = cx.doc.failure() {
            return Err(why);
        }
    }
    // Java keeps them by rule.
    let mut ids: Vec<&str> = Vec::new();
    deferred.iter().for_each(|(r, ..)| {
        if !ids.contains(&r.id) {
            ids.push(r.id)
        }
    });
    for id in ids {
        for (rule, node, path) in deferred.iter().filter(|(r, ..)| r.id == id) {
            run.check(rule, &**node, path)?;
        }
    }
    Ok(run.out)
}
