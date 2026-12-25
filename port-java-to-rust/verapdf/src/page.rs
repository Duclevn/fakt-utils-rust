//! The document and its pages: `PDPageTree`, `GFPDDocument`, `GFPDPage` and the output intents.

use crate::color::{self, Group, Profile, SpaceRef, space};
use crate::content::{Content, Parents};
use crate::cos::{Dict, Fault, Key, Kind, Obj};
use crate::ctx::{Ctx, key_text, object_id};
use crate::engine::{Node, NodeRef, Nodes, one};
use crate::expr::Val;
use crate::interactive as forms;
use crate::model::{named, text_node};
use crate::resources::{Handler, Resources, node as resources_node};
use std::cell::{Cell, OnceCell};
use std::collections::HashMap;
use std::rc::Rc;

/// `PDPage`.
pub struct Page {
    pub object: Obj,
    /// The nodes of the tree above it, the nearest first.
    above: Vec<Obj>,
    media_box: Option<Obj>,
    crop_box: Option<Obj>,
    resources: OnceCell<Option<Rc<Resources>>>,
}

impl Page {
    pub fn resources(&self) -> Option<Rc<Resources>> {
        let find = || {
            let mut all = std::iter::once(&self.object).chain(&self.above).map(|o| o.key("Resources"));
            all.find(|r| !r.is_empty()).map(Resources::new)
        };
        self.resources.get_or_init(find).clone()
    }

    pub fn handler(&self) -> Rc<Handler> {
        Handler::of_page(self.resources(), !self.object.known("Resources"))
    }
}

/// `PDPageTreeNode`, before it is known which of them are asked for.
enum Branch {
    Page(Obj),
    Node { object: Obj, children: Vec<Branch>, count: i32, is_terminal: bool },
}

/// Which object it is, for one without a number by its address.
type Which = (Option<Key>, *const Dict);

fn which(o: &Obj) -> Which {
    match (o.object_key(), o.direct()) {
        (None, Obj::Dict(d)) => (None, Rc::as_ptr(&d)),
        (key, _) => (key, std::ptr::null()),
    }
}

/// The page tree as it is when the document is opened, with the parents Java writes into it.
pub struct PageTree {
    root: Branch,
    parents: HashMap<Which, Obj>,
}

/// Fails where the tree is a loop, or holds something else than pages.
pub fn tree(pages: &Obj) -> Result<PageTree, Fault> {
    let mut parents = HashMap::new();
    let root = branch(pages, &mut Vec::new(), &mut parents)?;
    let tree = PageTree { root, parents };
    if tree.root.count() == 0 {
        return Err(Fault::Io("Pages not found".into()));
    }
    Ok(tree)
}

fn branch(node: &Obj, above: &mut Vec<Option<Key>>, parents: &mut HashMap<Which, Obj>) -> Result<Branch, Fault> {
    let looped = || Err(Fault::Fatal("LoopedException: Page tree loop found".into()));
    let kids = node.key("Kids");
    let mut children = Vec::new();
    let mut is_terminal = true;
    if !kids.is_empty() {
        if above.contains(&node.object_key()) {
            return looped();
        }
        above.push(node.object_key());
        if kids.has_dict() && !kids.entries().is_empty() {
            return Err(Fault::Fatal("VeraPDFParserException: Unknown type of page tree node".into()));
        }
        for kid in kids.array().iter().flat_map(|a| a.iter()) {
            if above.contains(&kid.object_key()) {
                return looped();
            }
            children.push(match kid.name_key("Type").as_deref() {
                Some("Page") => Branch::Page(kid.clone()),
                Some("Pages") => {
                    is_terminal = false;
                    branch(kid, above, parents)?
                }
                _ => return Err(Fault::Fatal("VeraPDFParserException: Unknown type of page tree node".into())),
            });
            parents.insert(which(kid), node.clone());
        }
        above.pop();
    }
    let count = node.integer_key("Count").map_or(0, |n| n as i32);
    Ok(Branch::Node { object: node.clone(), children, count, is_terminal })
}

impl Branch {
    fn count(&self) -> i32 {
        match self {
            Branch::Page(_) => 1,
            Branch::Node { count, .. } => *count,
        }
    }

    /// `findTerminalPDPage`. The nodes above the page come out with it.
    fn page(&self, mut index: i32) -> Option<(Obj, Vec<Obj>)> {
        let Branch::Node { object, children, count, is_terminal } = self else { return None };
        let at = if *is_terminal {
            children.get(usize::try_from(index.min(*count)).ok()?)
        } else {
            let mut at = None;
            for child in children {
                if index >= child.count() {
                    index -= child.count();
                } else {
                    at = Some(child);
                    break;
                }
            }
            at.or(children.last())
        };
        let (page, mut above) = match at? {
            Branch::Page(p) if *is_terminal || index == 0 => (p.clone(), Vec::new()),
            Branch::Page(_) => return None,
            node => node.page(index)?,
        };
        above.push(object.clone());
        Some((page, above))
    }
}

/// `PDDocument.getPages`.
pub fn pages(root: &Obj) -> Result<Vec<Rc<Page>>, Fault> {
    let tree = tree(root)?;
    let mut out = Vec::new();
    for i in 0..tree.root.count() {
        let Some((object, above)) = tree.root.page(i) else {
            return Err(Fault::Fatal("IndexOutOfBoundsException: Invalid page tree".into()));
        };
        let boxed = |name| tree.inherited(&object, name);
        let (media_box, crop_box) = (boxed("MediaBox")?, boxed("CropBox")?);
        out.push(Rc::new(Page { object, above, media_box, crop_box, resources: OnceCell::new() }));
    }
    Ok(out)
}

impl PageTree {
    /// `getInheritedCOSBBox`.
    fn inherited(&self, page: &Obj, name: &str) -> Result<Option<Obj>, Fault> {
        let mut at = page.clone();
        for _ in 0..10_000 {
            if !at.has_dict() {
                return Ok(None);
            }
            let found = at.key(name);
            if !found.is_empty() {
                return Ok(Some(found).filter(|f| f.array().is_some()));
            }
            at = self.parents.get(&which(&at)).cloned().unwrap_or_else(|| at.key("Parent"));
        }
        // Java does not come to an end here.
        Err(Fault::Fatal("LoopedException: Page tree loop found".into()))
    }
}

struct Root;

pub fn document() -> NodeRef {
    Rc::new(Root)
}

fn intents(owner: &Obj) -> Option<Intents> {
    let all: Vec<Obj> = owner.key("OutputIntents").array()?.iter().filter(|o| o.has_dict()).cloned().collect();
    (!all.is_empty()).then_some(Intents(all))
}

impl Node for Root {
    fn kind(&self) -> &'static str {
        "PDDocument"
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        let c = &cx.catalog;
        Some(match name {
            "containsStructTreeRoot" => cx.structure.exists().into(),
            "containsAlternatePresentations" => {
                let p = c.key("Names").key("AlternatePresentations");
                (!p.is_empty() && !p.is_null()).into()
            }
            "containsAA" => c.known("AA").into(),
            "containsMetadata" => crate::xmp_model::is_metadata(&c.key("Metadata")).into(),
            "Version" => c.name_key("Version").into(),
            "outputColorSpace" => intents(c).and_then(|i| i.color_space()).into(),
            _ => return None,
        })
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let c = &cx.catalog;
        let when = |o: Obj, ok: fn(&Obj) -> bool| Some(o).filter(ok);
        match name {
            "outputIntents" => one(intents(c)),
            "pages" => cx.pages().iter().map(|p| Rc::new(PageNode::new(p.clone(), cx)) as NodeRef).collect(),
            "metadata" => {
                let meta = c.key("Metadata");
                if crate::xmp_model::is_metadata(&meta) { vec![crate::xmp_model::metadata(meta, true)] } else { Vec::new() }
            }
            "AcroForm" => when(c.key("AcroForm"), Obj::has_dict).map(|f| forms::acro_form(&f)).into_iter().collect(),
            "AA" => when(c.key("AA"), Obj::is_dict).map(|a| forms::additional_actions(&a, "Catalog")).into_iter().collect(),
            "OpenAction" => when(c.key("OpenAction"), Obj::is_dict).map(|a| forms::action(&a)).into_iter().collect(),
            "Outlines" => forms::outlines(cx),
            "OCProperties" => when(c.key("OCProperties"), Obj::is_dict).map(|p| forms::layers(&p)).into_iter().collect(),
            "StructTreeRoot" => crate::structure::root(cx),
            "Lang" => text_node("CosLang", &c.key("Lang")),
            "Perms" => when(c.key("Perms"), Obj::has_dict).map(|p| forms::perms(&p)).into_iter().collect(),
            // No rule looks at a destination.
            _ => Vec::new(),
        }
    }
}

struct PageNode {
    page: Rc<Page>,
    blending: Option<SpaceRef>,
    content: OnceCell<Option<Rc<Content>>>,
    annotations: OnceCell<Nodes>,
    is_transparent: Cell<bool>,
}

impl PageNode {
    fn new(page: Rc<Page>, cx: &Rc<Ctx>) -> PageNode {
        let group = page.object.key("Group");
        let is_blending = group.is_dict() && group.name_key("S").as_deref() == Some("Transparency");
        let blending = if is_blending { space(&group.key("CS"), None, false, cx) } else { None };
        PageNode { page, blending, content: OnceCell::new(), annotations: OnceCell::new(), is_transparent: Cell::new(false) }
    }

    fn content(&self, cx: &Rc<Ctx>) -> &Option<Rc<Content>> {
        self.content.get_or_init(|| {
            cx.visited.borrow_mut().clear();
            let o = &self.page.object;
            let contents = Some(o.key("Contents")).filter(|c| matches!(c.kind(), Kind::Stream | Kind::Array))?;
            let content = Content::new(contents, self.page.handler(), None, Parents::of(o));
            self.is_transparent.set(self.is_transparent.get() | content.is_transparent(cx));
            Some(content)
        })
    }

    fn annotations(&self, cx: &Rc<Ctx>) -> &Nodes {
        self.annotations.get_or_init(|| {
            cx.visited.borrow_mut().clear();
            let (nodes, is_transparent) = forms::annotations(&self.page, cx);
            self.is_transparent.set(self.is_transparent.get() | is_transparent);
            nodes
        })
    }
}

impl Node for PageNode {
    fn kind(&self) -> &'static str {
        "PDPage"
    }

    fn id(&self) -> Option<String> {
        object_id(&self.page.object, "PDPage")
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        let o = &self.page.object;
        Some(match name {
            "containsPresSteps" => (!o.key("PresSteps").is_empty() && !o.key("PresSteps").is_null()).into(),
            "containsGroupCS" => {
                let group = o.key("Group");
                (group.is_dict() && space(&group.key("CS"), None, false, cx).is_some()).into()
            }
            "containsTransparency" => {
                *cx.blending.borrow_mut() = self.blending.clone();
                self.content(cx);
                self.annotations(cx);
                self.is_transparent.get().into()
            }
            "containsAA" => o.known("AA").into(),
            "outputColorSpace" if cx.part3() => Val::Null,
            "outputColorSpace" => intents(o).and_then(|i| i.color_space()).into(),
            _ => return None,
        })
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let o = &self.page.object;
        let boxed = |b: Option<&Obj>| b.filter(|b| b.array().is_some()).map(|b| named("CosBBox", b)).into_iter().collect();
        match name {
            "outputIntents" if !cx.part3() => one(intents(o)),
            "AA" => Some(o.key("AA")).filter(Obj::is_dict).map(|a| forms::additional_actions(&a, "Page")).into_iter().collect(),
            "transparencyColorSpace" => color::into_blending(&self.blending),
            "parentTransparencyColorSpace" => color::out_of_blending(&self.blending, None, cx),
            "contentStream" => self.content(cx).iter().map(|c| c.clone() as NodeRef).collect(),
            "annots" => self.annotations(cx).clone(),
            "Group" => {
                let group = Some(o.key("Group")).filter(Obj::is_dict);
                one(group.map(|object| Group { object, resources: self.page.resources() }))
            }
            "MediaBox" => boxed(self.page.media_box.as_ref()),
            "CropBox" => boxed(self.page.crop_box.as_ref()),
            "BleedBox" | "TrimBox" | "ArtBox" => boxed(Some(&o.key(name))),
            "resources" => self.page.resources().iter().map(resources_node).collect(),
            _ => Vec::new(),
        }
    }
}

/// `GFOutputIntents`.
struct Intents(Vec<Obj>);

fn profile(intent: &Obj) -> Option<Profile> {
    Some(intent.key("DestOutputProfile")).filter(Obj::is_stream).map(Profile)
}

fn profile_key(intent: &Obj) -> Option<String> {
    intent.key("DestOutputProfile").ref_key().map(key_text)
}

impl Intents {
    fn color_space(&self) -> Option<String> {
        let pdfa = self.0.iter().filter(|i| i.name_key("S").as_deref() == Some("GTS_PDFA1"));
        pdfa.filter_map(profile).find_map(|p| p.color_space())
    }
}

impl Node for Intents {
    fn kind(&self) -> &'static str {
        "OutputIntents"
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        let mut keys = self.0.iter().filter_map(profile_key);
        let first = keys.next();
        (name == "sameOutputProfileIndirect").then(|| keys.all(|k| Some(k) == first).into())
    }

    fn link(&self, _: &str, _: &Rc<Ctx>) -> Nodes {
        self.0.iter().map(|i| Rc::new(Intent(i.clone())) as NodeRef).collect()
    }
}

struct Intent(Obj);

impl Node for Intent {
    fn kind(&self) -> &'static str {
        "PDOutputIntent"
    }

    fn id(&self) -> Option<String> {
        object_id(&self.0, "PDOutputIntent")
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        Some(match name {
            "S" => self.0.name_key("S").into(),
            "containsDestOutputProfileRef" => self.0.known("DestOutputProfileRef").into(),
            "destOutputProfileIndirect" => profile_key(&self.0).into(),
            "ICCProfileMD5" => profile(&self.0).and_then(|p| p.md5(cx)).into(),
            _ => return None,
        })
    }

    fn link(&self, _: &str, _: &Rc<Ctx>) -> Nodes {
        profile(&self.0).map(|p| p.node("ICCOutputProfile", self.0.name_key("S"))).into_iter().collect()
    }
}
