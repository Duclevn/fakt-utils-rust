//! The structure tree: its elements, the types they stand for, and the way from content to its element.

use crate::cos::{Key, Kind, Obj};
use crate::ctx::{Ctx, object_id};
use crate::engine::{Node, NodeRef, Nodes};
use crate::expr::Val;
use crate::model::{name_node, text_node};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub struct Tree {
    root: Obj,
    roles: HashMap<String, String>,
    parents: RefCell<HashMap<i64, Option<Obj>>>,
}

/// The standard types of PDF 1.7, as veraPDF lists them.
const STANDARD: &[&str] = &[
    "Document",
    "Part",
    "Div",
    "Caption",
    "Sect",
    "NonStruct",
    "H",
    "P",
    "L",
    "LI",
    "Lbl",
    "LBody",
    "Table",
    "TR",
    "TH",
    "TD",
    "Span",
    "Link",
    "Figure",
    "Formula",
    "Form",
    "Art",
    "BlockQuote",
    "TOC",
    "TOCI",
    "Index",
    "Private",
    "Quote",
    "Note",
    "Reference",
    "BibEntry",
    "Code",
    "H1",
    "H2",
    "H3",
    "H4",
    "H5",
    "H6",
    "THead",
    "TBody",
    "TFoot",
    "Annot",
    "Ruby",
    "Warichu",
    "RB",
    "RT",
    "RP",
    "WT",
    "WP",
];

fn is_standard(name: &str) -> bool {
    STANDARD.contains(&name)
}

impl Tree {
    pub fn new(catalog: &Obj) -> Tree {
        let root = Some(catalog.key("StructTreeRoot")).filter(Obj::is_dict).unwrap_or_default();
        let roles = root.key("RoleMap");
        let roles = if roles.is_dict() { roles.entries() } else { Vec::new() };
        let roles = roles.into_iter().filter_map(|(k, v)| Some((k.to_string(), v.name()?))).collect();
        Tree { root, roles, parents: RefCell::default() }
    }

    pub fn exists(&self) -> bool {
        !self.root.is_empty()
    }

    /// The object of the parent tree under that number.
    pub fn parent(&self, n: i64, cx: &Rc<Ctx>) -> Option<Obj> {
        let tree = self.root.key("ParentTree");
        if !tree.has_dict() {
            return None;
        }
        if let Some(found) = self.parents.borrow().get(&n) {
            return found.clone();
        }
        let found = numbered(&tree, n, &mut Vec::new(), cx);
        self.parents.borrow_mut().insert(n, found.clone());
        found
    }

    /// `TaggedPDFRoleMapHelper.getStandardType`.
    fn standard(&self, name: &str) -> Option<String> {
        let mut met = HashSet::from([name.to_string()]);
        let mut to = self.roles.get(name);
        if to.is_none_or(|t| met.contains(t)) && is_standard(name) {
            return Some(name.to_string());
        }
        while let Some(t) = to {
            if met.contains(t) {
                return None;
            }
            if is_standard(t) {
                return Some(t.clone());
            }
            met.insert(t.clone());
            to = self.roles.get(t);
        }
        None
    }

    fn goes_round(&self, name: &str) -> bool {
        let mut met = HashSet::from([name.to_string()]);
        let mut to = self.roles.get(name);
        while let Some(t) = to {
            if !met.insert(t.clone()) {
                return true;
            }
            to = self.roles.get(t);
        }
        false
    }
}

/// `PDNumberTreeNode.getObject`.
fn numbered(node: &Obj, n: i64, above: &mut Vec<Key>, cx: &Rc<Ctx>) -> Option<Obj> {
    let limits = node.key("Limits");
    if limits.len() >= 2 && limits.at(0).kind() == Kind::Int && limits.at(1).kind() == Kind::Int {
        let (from, to) = (limits.at(0).integer()?, limits.at(1).integer()?);
        if n < from || n > to {
            return None;
        }
    }
    if node.known("Nums") {
        let nums = node.key("Nums").array()?;
        let pairs = nums.items.chunks_exact(2);
        return pairs.rev().find(|p| p[0].kind() == Kind::Int && p[0].integer() == Some(n)).map(|p| p[1].clone());
    }
    let own = node.object_key();
    above.extend(own);
    let kids = node.key("Kids").array();
    let kids = kids.as_ref().map_or(&[][..], |k| &k.items);
    let mut found = None;
    if kids.iter().any(|k| k.object_key().is_some_and(|k| above.contains(&k))) {
        cx.fail("LoopedException: Loop inside number tree");
    } else {
        found = kids.iter().find_map(|k| numbered(k, n, above, cx));
    }
    if own.is_some() {
        above.pop();
    }
    found
}

/// `TaggedPDFHelper.getStructNodeStructChildren`.
pub fn children(node: &Obj) -> Vec<Obj> {
    let is_element = |o: &Obj| o.is_dict() && o.name_key("Type").is_none_or(|t| t == "StructElem");
    if !node.is_dict() {
        return Vec::new();
    }
    let k = node.key("K");
    match k.array() {
        Some(a) => a.iter().filter(|o| is_element(o)).cloned().collect(),
        None if is_element(&k) => vec![k],
        None => Vec::new(),
    }
}

struct Root(Option<String>);

pub fn root(cx: &Rc<Ctx>) -> Nodes {
    if cx.structure.exists() { vec![Rc::new(Root(object_id(&cx.structure.root, "PDStructTreeRoot")))] } else { Vec::new() }
}

fn elements(node: &Obj, cx: &Rc<Ctx>) -> Nodes {
    children(node).into_iter().map(|e| Rc::new(Element::new(e, cx)) as NodeRef).collect()
}

impl Node for Root {
    fn kind(&self) -> &'static str {
        "PDStructTreeRoot"
    }

    fn id(&self) -> Option<String> {
        self.0.clone()
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let root = &cx.structure.root;
        if name == "K" {
            return elements(root, cx);
        }
        let roles = root.key("RoleMap");
        let roles = if roles.is_dict() { roles.entries() } else { Vec::new() };
        let pairs = roles.into_iter().filter(|(_, v)| v.kind() == Kind::Name);
        pairs.flat_map(|(k, v)| [Obj::Name(k), v]).flat_map(|n| name_node("CosUnicodeName", &n)).collect()
    }
}

struct Element {
    object: Obj,
    kind: &'static str,
}

impl Element {
    fn new(object: Obj, cx: &Rc<Ctx>) -> Element {
        let kind = object.name_key("S").and_then(|s| cx.structure.standard(&s)).map_or("SENonStandard", |s| kind_of(&s));
        Element { object, kind }
    }
}

fn kind_of(standard: &str) -> &'static str {
    const KINDS: &[&str] = &[
        "SEDocument",
        "SEPart",
        "SEDiv",
        "SECaption",
        "SESect",
        "SENonStruct",
        "SEH",
        "SEP",
        "SEL",
        "SELI",
        "SELbl",
        "SELBody",
        "SETable",
        "SETR",
        "SETH",
        "SETD",
        "SESpan",
        "SELink",
        "SEFigure",
        "SEFormula",
        "SEForm",
        "SEArt",
        "SEBlockQuote",
        "SETOC",
        "SETOCI",
        "SEIndex",
        "SEPrivate",
        "SEQuote",
        "SENote",
        "SEReference",
        "SEBibEntry",
        "SECode",
        "SETHead",
        "SETBody",
        "SETFoot",
        "SEAnnot",
        "SERuby",
        "SEWarichu",
        "SERB",
        "SERT",
        "SERP",
        "SEWT",
        "SEWP",
    ];
    KINDS.iter().find(|k| &k[2..] == standard).copied().unwrap_or("SEHn")
}

impl Node for Element {
    fn kind(&self) -> &'static str {
        self.kind
    }

    fn id(&self) -> Option<String> {
        let id = object_id(&self.object, self.kind);
        match self.object.name_key("S") {
            Some(s) => Some(format!("{} {}", id.as_deref().unwrap_or("0 0 obj"), crate::cos::unicode_name(&s))),
            None => id,
        }
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        let own = self.object.name_key("S");
        let round = own.as_ref().map(|s| cx.structure.goes_round(s));
        // Only what stands for no standard type is asked, so that a standard one here was mapped away.
        let remapped = own.filter(|s| is_standard(s));
        Some(match name {
            "isNotMappedToStandardType" => (remapped.is_none() && round != Some(true)).into(),
            "circularMappingExist" => round.into(),
            "remappedStandardType" => remapped.into(),
            _ => return None,
        })
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let o = &self.object;
        match name {
            "K" => elements(o, cx),
            "S" => name_node("CosUnicodeName", &o.key("S")),
            "Lang" => text_node("CosLang", &o.key("Lang")),
            "actualText" => text_node("CosActualText", &o.key("ActualText")),
            "alt" => text_node("CosAlt", &o.key("Alt")),
            _ => Vec::new(),
        }
    }
}
