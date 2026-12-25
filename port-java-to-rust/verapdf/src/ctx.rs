//! What veraPDF keeps in `StaticContainers` and `StaticResources` while it validates one document.

use crate::color::SpaceRef;
use crate::cos::{Document, Fault, Key, Obj};
use crate::engine::NodeRef;
use crate::page::Page;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub struct Ctx {
    pub doc: Document,
    pub flavour: &'static str,
    pub catalog: Obj,
    pages: OnceCell<Vec<Rc<Page>>>,
    /// The file specifications some `AF` array names (part 3 only).
    pub associated: RefCell<HashSet<Key>>,
    /// The colour space of the transparency group last gone into.
    pub blending: RefCell<Option<SpaceRef>>,
    /// The content streams that are being read, one within the other.
    pub visited: RefCell<Vec<Key>>,
    /// The nodes of colour spaces: one for each space, and for a CMYK profile one for each overprint mode.
    pub spaces: RefCell<HashMap<(usize, i32, bool), (SpaceRef, NodeRef)>>,
    pub separations: RefCell<HashMap<Option<String>, Vec<SpaceRef>>>,
    pub inconsistent: RefCell<HashSet<Option<String>>>,
    pub structure: crate::structure::Tree,
    pub fonts: crate::font::Cache,
    pub schemas: crate::xmp_model::MainSchemas,
    depth: Cell<usize>,
}

impl Ctx {
    pub fn new(doc: Document, flavour: &'static str) -> Rc<Ctx> {
        let catalog = doc.trailer.key("Root");
        let structure = crate::structure::Tree::new(&catalog);
        Rc::new(Ctx {
            doc,
            flavour,
            catalog,
            structure,
            pages: OnceCell::new(),
            associated: RefCell::default(),
            blending: RefCell::default(),
            visited: RefCell::default(),
            spaces: RefCell::default(),
            separations: RefCell::default(),
            inconsistent: RefCell::default(),
            fonts: Default::default(),
            schemas: Default::default(),
            depth: Cell::new(0),
        })
    }

    /// PDF/A-3, and not PDF/A-4.
    pub fn part3(&self) -> bool {
        self.flavour.starts_with('3')
    }

    /// A runtime exception.
    pub fn fail(&self, why: &str) {
        self.doc.fail(why.to_string());
    }

    /// Goes one step into something that may lie in itself. Java ends there with a stack overflow.
    pub fn deeper<T>(&self, f: impl FnOnce() -> Option<T>) -> Option<T> {
        if self.depth.get() > 400 {
            self.fail("StackOverflowError");
            return None;
        }
        self.depth.set(self.depth.get() + 1);
        let r = f();
        self.depth.set(self.depth.get() - 1);
        r
    }

    pub fn pages(self: &Rc<Ctx>) -> &[Rc<Page>] {
        self.pages.get_or_init(|| match crate::page::pages(&self.catalog.key("Pages")) {
            Ok(p) => p,
            Err(Fault::Io(why) | Fault::Fatal(why)) => {
                self.fail(&why);
                Vec::new()
            }
        })
    }
}

/// `n g`: `GFIDGenerator.generateID(COSKey)`.
pub fn key_text(key: Key) -> String {
    format!("{} {}", key.0, key.1)
}

/// The id of a `GFPDObject`: of a numbered object only.
pub fn object_id(o: &Obj, kind: &str) -> Option<String> {
    o.object_key().map(|k| format!("{} obj {kind}", key_text(k)))
}
