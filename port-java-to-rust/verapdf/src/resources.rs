//! `PDResources` and `PDResourcesHandler`: what the names in a content stream stand for.

use crate::color::{Space, SpaceRef, default_name, device_name, space};
use crate::cos::Obj;
use crate::ctx::{Ctx, object_id};
use crate::engine::{Node, NodeRef, Nodes};
use crate::font::{self, Font};
use crate::model::name_node;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

pub struct Resources {
    pub object: Obj,
    spaces: RefCell<HashMap<String, Option<SpaceRef>>>,
    patterns: RefCell<HashMap<String, Option<SpaceRef>>>,
    fonts: RefCell<HashMap<String, Option<Rc<Font>>>>,
}

impl Resources {
    pub fn new(object: Obj) -> Rc<Resources> {
        Rc::new(Resources { object, spaces: RefCell::default(), patterns: RefCell::default(), fonts: RefCell::default() })
    }

    /// The resources of a form or a pattern: none where they are no dictionary.
    pub fn of(owner: &Obj) -> Rc<Resources> {
        let r = owner.key("Resources");
        Resources::new(if r.is_dict() { r } else { Obj::Empty })
    }

    pub fn raw(&self, kind: &str, name: &str) -> Obj {
        self.object.key(kind).key(name)
    }

    /// The entries of one kind, in Java's order.
    pub fn all(&self, kind: &str) -> Vec<(Rc<str>, Obj)> {
        let d = self.object.key(kind);
        if d.is_dict() { d.entries() } else { Vec::new() }
    }

    pub fn has_space(&self, name: &str) -> bool {
        !self.raw("ColorSpace", name).is_empty()
    }

    pub fn space(self: &Rc<Resources>, name: &str, was_default: bool, cx: &Rc<Ctx>) -> Option<SpaceRef> {
        if let Some(s) = self.spaces.borrow().get(name) {
            return s.clone();
        }
        let raw = self.raw("ColorSpace", name);
        let raw = if raw.is_empty() { Obj::name_of(name) } else { raw };
        let s = space(&raw, Some(self), was_default, cx);
        self.spaces.borrow_mut().insert(name.to_string(), s.clone());
        s
    }

    pub fn pattern(&self, name: &str, cx: &Rc<Ctx>) -> Option<SpaceRef> {
        if let Some(s) = self.patterns.borrow().get(name) {
            return s.clone();
        }
        let s = space(&self.raw("Pattern", name), None, false, cx).filter(|s| s.is_pattern());
        self.patterns.borrow_mut().insert(name.to_string(), s.clone());
        s
    }

    pub fn font(&self, name: &str, cx: &Rc<Ctx>) -> Option<Rc<Font>> {
        if let Some(f) = self.fonts.borrow().get(name) {
            return f.clone();
        }
        let f = font::get(&self.raw("Font", name), cx);
        self.fonts.borrow_mut().insert(name.to_string(), f.clone());
        f
    }

    fn some(&self, kind: &str, name: &str) -> Option<Obj> {
        Some(self.raw(kind, name)).filter(|o| !o.is_empty())
    }
}

/// An external object with the resources it was found in.
#[derive(Clone)]
pub struct XObject {
    pub object: Obj,
    pub from: Option<Rc<Resources>>,
}

pub struct Handler {
    pub page: Option<Rc<Resources>>,
    inherited: bool,
    pub own: Option<Rc<Resources>>,
    borrowed: RefCell<BTreeSet<String>>,
    undefined: RefCell<BTreeSet<String>>,
}

impl Handler {
    pub fn of_page(page: Option<Rc<Resources>>, inherited: bool) -> Rc<Handler> {
        Rc::new(Handler { page, inherited, own: None, borrowed: RefCell::default(), undefined: RefCell::default() })
    }

    pub fn empty() -> Rc<Handler> {
        Handler::of_page(Some(Resources::new(Obj::Empty)), false)
    }

    pub fn extended(&self, own: Rc<Resources>) -> Rc<Handler> {
        let page = self.page.clone();
        Rc::new(Handler { page, inherited: false, own: Some(own), borrowed: RefCell::default(), undefined: RefCell::default() })
    }

    fn find<T>(&self, name: &str, get: impl Fn(&Rc<Resources>) -> Option<T>) -> Option<T> {
        let mut found = self.own.as_ref().and_then(&get);
        if found.is_none()
            && let Some(page) = &self.page
        {
            found = get(page);
            if found.is_some() && (self.own.is_some() || self.inherited) {
                self.borrowed.borrow_mut().insert(name.to_string());
            }
        }
        if found.is_none() {
            self.undefined.borrow_mut().insert(name.to_string());
        }
        found
    }

    pub fn font(&self, name: &str, cx: &Rc<Ctx>) -> Option<Rc<Font>> {
        self.find(name, |r| r.font(name, cx))
    }

    pub fn pattern(&self, name: &str, cx: &Rc<Ctx>) -> Option<SpaceRef> {
        self.find(name, |r| r.pattern(name, cx))
    }

    pub fn shading(&self, name: &str) -> Option<(Obj, Rc<Resources>)> {
        self.find(name, |r| r.some("Shading", name).map(|o| (o, r.clone())))
    }

    pub fn state(&self, name: &str) -> Option<Obj> {
        self.find(name, |r| r.some("ExtGState", name))
    }

    pub fn properties(&self, name: &str) -> Option<Obj> {
        self.find(name, |r| r.some("Properties", name))
    }

    pub fn xobject(&self, name: &str) -> Option<XObject> {
        self.find(name, |r| {
            let object = r.some("XObject", name)?;
            matches!(object.name_key("Subtype").as_deref(), Some("Image" | "Form" | "PS")).then(|| XObject { object, from: Some(r.clone()) })
        })
    }

    /// `isDefaultColorSpaceUsed`.
    pub fn uses_default(&self, name: &str) -> bool {
        device_name(name) && self.own.as_ref().or(self.page.as_ref()).is_some_and(|r| default_name(r, name).is_some())
    }

    pub fn space(&self, name: &str, note: bool, cx: &Rc<Ctx>) -> Option<SpaceRef> {
        let found = if self.uses_default(name) {
            let r = self.own.as_ref().or(self.page.as_ref())?;
            default_name(r, name).and_then(|d| r.space(d, true, cx))
        } else {
            let mut found = self.own.as_ref().and_then(|r| r.space(name, false, cx));
            if found.is_none() {
                if let Some(page) = &self.page {
                    found = page.space(name, false, cx);
                    // A device colour space is another one when inherited, and its name is not noted.
                    if (self.own.is_some() || self.inherited) && found.as_ref().is_some_and(|s| !s.is_device()) {
                        self.borrowed.borrow_mut().insert(name.to_string());
                    }
                } else if self.own.is_none() {
                    found = Space::device(name);
                }
            }
            found
        };
        if found.is_none() && note {
            self.undefined.borrow_mut().insert(name.to_string());
        }
        found
    }

    pub fn borrowed_names(&self) -> String {
        self.borrowed.borrow().iter().cloned().collect::<Vec<_>>().join(",")
    }

    pub fn undefined_names(&self) -> String {
        self.undefined.borrow().iter().cloned().collect::<Vec<_>>().join(",")
    }
}

/// `GFPDResources`.
struct Names(Rc<Resources>);

pub fn node(r: &Rc<Resources>) -> NodeRef {
    Rc::new(Names(r.clone()))
}

impl Node for Names {
    fn kind(&self) -> &'static str {
        "PDResources"
    }

    fn id(&self) -> Option<String> {
        object_id(&self.0.object, "PDResources")
    }

    fn link(&self, _: &str, cx: &Rc<Ctx>) -> Nodes {
        let mut out = Vec::new();
        for (name, _) in self.0.all("Font") {
            if let Some(f) = self.0.font(&name, cx) {
                out.extend(name_node("CosUnicodeName", &f.base_font()));
            }
        }
        for (name, _) in self.0.all("ColorSpace") {
            if let Some(s) = self.0.space(&name, false, cx) {
                out.extend(s.colorants().iter().flat_map(|c| name_node("CosUnicodeName", c)));
            }
        }
        out
    }
}
