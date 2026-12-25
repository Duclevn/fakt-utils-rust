//! What a reader can act on: annotations, actions, form fields, layers, outlines and signatures.

use crate::color;
use crate::cos::{Key, Kind, Obj};
use crate::ctx::{Ctx, key_text, object_id};
use crate::engine::{Node, NodeRef, Nodes};
use crate::expr::Val;
use crate::hash_order::{hash_order, string_hash};
use crate::model::{Plain, name_node, text_node};
use crate::page::Page;
use crate::resources::Handler;
use crate::signature;
use crate::xobject::Form;
use std::cell::OnceCell;
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

/// `getentries`.
fn entries(o: &Obj) -> String {
    o.entries().iter().map(|(k, _)| k.to_string()).collect::<Vec<_>>().join("&")
}

/// `PDPage.getAnnotations`.
pub fn annotation_objects(page: &Obj) -> Vec<Obj> {
    page.key("Annots").array().map(|a| a.iter().filter(|o| o.is_dict()).cloned().collect()).unwrap_or_default()
}

/// The entry of an appearance dictionary, where there is one.
fn appearance(annotation: &Obj, key: &str) -> Option<Obj> {
    let ap = annotation.key("AP");
    Some(ap.key(key)).filter(|e| ap.is_dict() && e.has_dict())
}

fn streams_of(entry: &Obj) -> Vec<Obj> {
    if entry.is_dict() {
        // Java looks behind the references here, so that the key of a stream counts as its own.
        return entry.entries().into_iter().map(|(_, v)| v.direct()).filter(Obj::is_stream).collect();
    }
    vec![entry.clone()]
}

/// The normal, down and rollover appearances.
pub fn appearance_streams(annotation: &Obj) -> Vec<Obj> {
    ["N", "D", "R"].iter().filter_map(|k| appearance(annotation, k)).flat_map(|e| streams_of(&e)).collect()
}

/// `GFPDAnnot` and its kinds.
struct Annotation {
    object: Obj,
    kind: &'static str,
    appearances: Nodes,
    handler: Rc<Handler>,
}

fn annotation_kind(subtype: Option<&str>) -> &'static str {
    match subtype {
        Some("3D") => "PD3DAnnot",
        Some("FileAttachment") => "PDFileAttachmentAnnot",
        Some("Ink") => "PDInkAnnot",
        Some("Link") => "PDLinkAnnot",
        Some("Movie") => "PDMovieAnnot",
        Some("Popup") => "PDPopupAnnot",
        Some("PrinterMark") => "PDPrinterMarkAnnot",
        Some("RichMedia") => "PDRichMediaAnnot",
        Some("Screen") => "PDScreenAnnot",
        Some("Sound") => "PDSoundAnnot",
        Some("Stamp") => "PDRubberStampAnnot",
        Some("TrapNet") => "PDTrapNetAnnot",
        Some("Watermark") => "PDWatermarkAnnot",
        Some("Widget") => "PDWidgetAnnot",
        Some(
            "Caret" | "Circle" | "FreeText" | "Highlight" | "Line" | "Polygon" | "PolyLine" | "Redact" | "StrikeOut" | "Square" | "Squiggly" | "Text"
            | "Underline",
        ) => "PDMarkupAnnot",
        _ => "PDAnnot",
    }
}

/// The annotations of a page, and whether one of them is transparent.
pub fn annotations(page: &Rc<Page>, cx: &Rc<Ctx>) -> (Nodes, bool) {
    let handler = page.handler();
    let mut is_transparent = false;
    let mut out = Nodes::new();
    for object in annotation_objects(&page.object) {
        let mut appearances = Nodes::new();
        for stream in appearance_streams(&object) {
            let form = Form::new(&stream, &handler, None, cx);
            is_transparent |= form.is_transparent(cx);
            appearances.push(form);
        }
        is_transparent |= !cx.part3() && object.name_key("BM").is_some_and(|b| b != "Normal");
        let kind = annotation_kind(object.name_key("Subtype").as_deref());
        out.push(Rc::new(Annotation { object, kind, appearances, handler: handler.clone() }));
    }
    (out, is_transparent)
}

impl Annotation {
    /// The width or the height of the rectangle.
    fn side(&self, from: usize) -> Option<f64> {
        let rect: Option<Vec<f64>> = self.object.key("Rect").array()?.iter().map(Obj::real).collect();
        let rect = rect?;
        Some(rect.get(from + 2)? - rect[from])
    }

    fn field_type(&self, cx: &Ctx) -> Option<String> {
        let mut met = HashSet::new();
        let mut at = self.object.clone();
        // One that is a loop of unnumbered dictionaries cannot be written.
        while at.has_dict() {
            if at.object_key().is_some_and(|k| !met.insert(k)) {
                cx.fail("LoopedException: Loop in field tree");
                return None;
            }
            if at.known("FT") {
                return at.name_key("FT");
            }
            at = at.key("Parent");
        }
        None
    }
}

fn structure_language(object: &Obj, cx: &Rc<Ctx>) -> Nodes {
    let element = object.integer_key("StructParent").and_then(|n| cx.structure.parent(n, cx));
    element.map(|e| text_node("CosLang", &e.key("Lang"))).unwrap_or_default()
}

impl Node for Annotation {
    fn kind(&self) -> &'static str {
        self.kind
    }

    fn id(&self) -> Option<String> {
        object_id(&self.object, self.kind)
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        let o = &self.object;
        Some(match name {
            "Subtype" => o.name_key("Subtype").into(),
            "F" => o.integer_key("F").into(),
            "FT" => self.field_type(cx).into(),
            "AP" => Some(o.key("AP")).filter(Obj::is_dict).map(|a| entries(&a)).into(),
            "N_type" => appearance(o, "N").map(|n| if n.is_dict() { "Dict" } else { "Stream" }.to_string()).into(),
            "containsAppearances" => {
                let first = ["N", "D", "R"].iter().find_map(|k| appearance(o, k));
                first.is_some_and(|e| !streams_of(&e).is_empty()).into()
            }
            "width" => self.side(0).into(),
            "height" => self.side(1).into(),
            "containsA" => o.known("A").into(),
            "containsAA" => o.known("AA").into(),
            _ => return None,
        })
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let o = &self.object;
        match name {
            "appearance" => self.appearances.clone(),
            "A" if o.key("A").is_dict() => vec![action(&o.key("A"))],
            "AA" if o.key("AA").is_dict() => {
                let parent = if self.kind == "PDWidgetAnnot" { "WidgetAnnot" } else { "Annot" };
                vec![additional_actions(&o.key("AA"), parent)]
            }
            "Lang" => structure_language(o, cx),
            "BM" if !cx.part3() => name_node("CosBM", &o.key("BM")),
            "stream3D" => model_stream(o).map(|object| Rc::new(ModelStream { object, handler: self.handler.clone() }) as NodeRef).into_iter().collect(),
            // The target of a link is without rules.
            _ => Vec::new(),
        }
    }
}

/// `get3DD`: the 3D stream of an annotation, or of the reference it has instead.
fn model_stream(annotation: &Obj) -> Option<Obj> {
    let mut object = annotation.key("3DD");
    if object.is_dict() && object.name_key("Type").as_deref() == Some("3DRef") {
        object = object.key("3DD");
    }
    (object.is_stream() && object.name_key("Type").as_deref() == Some("3D")).then_some(object)
}

/// A 3D stream, which has a rule for its colour space only.
struct ModelStream {
    object: Obj,
    handler: Rc<Handler>,
}

impl Node for ModelStream {
    fn kind(&self) -> &'static str {
        "PD3DStream"
    }

    fn id(&self) -> Option<String> {
        object_id(&self.object, self.kind())
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        (name == "Subtype").then(|| self.object.name_key("Subtype").into())
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let raw = self.object.key("ColorSpace");
        if name != "colorSpace" || raw.is_empty() {
            return Vec::new();
        }
        let only = raw.array().filter(|a| a.items.len() == 1).and_then(|a| a.items[0].name());
        let space = match raw.name().or(only) {
            Some(name) => self.handler.space(&name, true, cx),
            None if raw.array().is_some() => color::space(&raw, None, false, cx),
            None => None,
        };
        space.and_then(|s| color::plain_space_node(Some(&s), cx)).into_iter().collect()
    }
}

struct Action {
    object: Obj,
    kind: &'static str,
}

pub fn action(object: &Obj) -> NodeRef {
    let kind = match object.name_key("S").as_deref() {
        Some("Named") => "PDNamedAction",
        Some("GoTo") => "PDGoToAction",
        Some("GoToR") => "PDGoToRemoteAction",
        Some("Rendition") => "PDRenditionAction",
        _ => "PDAction",
    };
    Rc::new(Action { object: object.clone(), kind })
}

impl Node for Action {
    fn kind(&self) -> &'static str {
        self.kind
    }

    fn id(&self) -> Option<String> {
        object_id(&self.object, self.kind)
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        matches!(name, "S" | "N").then(|| self.object.name_key(name).into())
    }

    fn link(&self, name: &str, _: &Rc<Ctx>) -> Nodes {
        if name != "Next" {
            return Vec::new();
        }
        let next = self.object.key("Next");
        match next.array() {
            Some(a) => a.iter().filter(|o| o.is_dict()).map(action).collect(),
            None if next.is_dict() => vec![action(&next)],
            None => Vec::new(),
        }
    }
}

/// `GFPDAdditionalActions`, with the type of what they belong to.
pub fn additional_actions(object: &Obj, parent: &'static str) -> NodeRef {
    let names: &[&str] = match parent {
        "Catalog" => &["WC", "WS", "DS", "WP", "DP"],
        "Page" => &["O", "C"],
        "FormField" => &["K", "F", "V", "C"],
        _ => &["E", "X", "D", "U", "Fo", "Bl", "PO", "PC", "PV", "PI"],
    };
    let actions = names.iter().map(|n| object.key(n)).filter(Obj::is_dict).map(|a| action(&a)).collect();
    let props = vec![("parentType", parent.into()), ("entries", entries(object).into())];
    let id = object_id(object, "PDAdditionalActions");
    Rc::new(Plain { kind: "PDAdditionalActions", id, props, links: vec![("Actions", actions)] })
}

struct AcroForm(Obj);

pub fn acro_form(object: &Obj) -> NodeRef {
    Rc::new(AcroForm(object.clone()))
}

impl Node for AcroForm {
    fn kind(&self) -> &'static str {
        "PDAcroForm"
    }

    fn id(&self) -> Option<String> {
        object_id(&self.0, "PDAcroForm")
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        Some(match name {
            "containsXFA" => self.0.known("XFA").into(),
            "NeedAppearances" => {
                let need = self.0.key("NeedAppearances");
                // Something else than a boolean counts as true.
                (!need.is_empty()).then(|| need.boolean().unwrap_or(true)).into()
            }
            _ => return None,
        })
    }

    fn link(&self, _: &str, cx: &Rc<Ctx>) -> Nodes {
        let fields = self.0.key("Fields").array();
        fields.iter().flat_map(|a| a.iter()).filter(|f| f.has_dict()).map(|f| field(f, &[], cx)).collect()
    }
}

struct Field {
    object: Obj,
    kind: &'static str,
    /// The keys of the fields above it, and its own.
    above: Vec<Key>,
}

fn field(object: &Obj, above: &[Key], cx: &Rc<Ctx>) -> NodeRef {
    let mut above = above.to_vec();
    if let Some(key) = object.object_key() {
        if above.contains(&key) {
            cx.fail("LoopedException: Loop form field tree");
        }
        above.push(key);
    }
    let mut met = HashSet::new();
    let mut at = object.clone();
    let mut kind = "PDFormField";
    loop {
        let ft = at.key("FT");
        if !ft.is_empty() {
            match ft.name().as_deref() {
                Some("Sig") => kind = "PDSignatureField",
                Some("Tx") => kind = "PDTextField",
                _ => {}
            }
            break;
        }
        met.extend(at.ref_key());
        let parent = at.key("Parent");
        if !parent.has_dict() || parent.ref_key().is_some_and(|k| met.contains(&k)) {
            break;
        }
        at = parent;
    }
    Rc::new(Field { object: object.clone(), kind, above })
}

impl Node for Field {
    fn kind(&self) -> &'static str {
        self.kind
    }

    fn id(&self) -> Option<String> {
        object_id(&self.object, self.kind)
    }

    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        (name == "containsAA").then(|| self.object.known("AA").into())
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let o = &self.object;
        match name {
            "AA" if o.key("AA").has_dict() => vec![additional_actions(&o.key("AA"), "FormField")],
            "Lang" => structure_language(o, cx),
            "Kids" => {
                let kids = o.key("Kids").array();
                let kids = kids.iter().flat_map(|a| a.iter()).filter(|k| k.has_dict() && k.known("T"));
                kids.map(|k| field(k, &self.above, cx)).collect()
            }
            "V" if o.key("V").is_dict() => vec![Rc::new(Signature { reference: o.key("V"), covers: OnceCell::new() })],
            _ => Vec::new(),
        }
    }
}

struct Signature {
    reference: Obj,
    covers: OnceCell<bool>,
}

impl Node for Signature {
    fn kind(&self) -> &'static str {
        "PDSignature"
    }

    fn id(&self) -> Option<String> {
        object_id(&self.reference, "PDSignature")
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        let covers = || *self.covers.get_or_init(|| signature::covers_document(&self.reference, cx));
        (name == "doesByteRangeCoverEntireDocument").then(|| covers().into())
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let o = &self.reference;
        if name == "Contents" {
            return o.key("Contents").text().map(|t| signature::node(&t.bytes)).into_iter().collect();
        }
        let perms = cx.catalog.key("Perms");
        let is_certified = perms.is_dict() && perms.known("DocMDP");
        let refs = o.key("Reference").array();
        let node = |r: &Obj| -> NodeRef {
            let props = vec![("permsContainDocMDP", is_certified.into()), ("entries", entries(r).into())];
            Rc::new(Plain { kind: "PDSigRef", id: object_id(r, "PDSigRef"), props, links: Vec::new() })
        };
        refs.iter().flat_map(|a| a.iter()).filter(|r| r.is_dict()).map(node).collect()
    }
}

pub fn perms(object: &Obj) -> NodeRef {
    Rc::new(Plain { kind: "PDPerms", id: None, props: vec![("entries", entries(object).into())], links: Vec::new() })
}

/// `GFPDOCProperties`: the default configuration, and the others.
pub fn layers(object: &Obj) -> NodeRef {
    let groups = object.key("OCGs").array();
    let groups: BTreeSet<String> =
        groups.iter().flat_map(|a| a.iter()).filter(|g| g.is_dict()).map(|g| g.string_key("Name").unwrap_or_default()).collect();
    let first = Some(object.key("D")).filter(Obj::is_dict);
    let mut names: Vec<String> = first.iter().filter_map(|d| d.string_key("Name")).collect();
    let config = |o: &Obj, is_double: bool| -> NodeRef { Rc::new(Config { object: o.clone(), groups: groups.clone(), is_double }) };
    let first = first.iter().map(|d| config(d, false)).collect();
    let mut others = Nodes::new();
    for c in object.key("Configs").array().iter().flat_map(|a| a.iter()).filter(|c| c.is_dict()) {
        let name = c.string_key("Name");
        others.push(config(c, name.as_ref().is_some_and(|n| names.contains(n))));
        names.extend(name);
    }
    let id = object_id(object, "PDOCProperties");
    Rc::new(Plain { kind: "PDOCProperties", id, props: Vec::new(), links: vec![("D", first), ("Configs", others)] })
}

struct Config {
    object: Obj,
    groups: BTreeSet<String>,
    is_double: bool,
}

fn take_ordered(order: &Obj, groups: &mut BTreeSet<String>, cx: &Rc<Ctx>) {
    cx.deeper(|| {
        for o in order.array()?.iter() {
            if o.is_dict() {
                o.string_key("Name").map(|n| groups.remove(&n));
            } else {
                take_ordered(o, groups, cx);
            }
        }
        Some(())
    });
}

impl Node for Config {
    fn kind(&self) -> &'static str {
        "PDOCConfig"
    }

    fn id(&self) -> Option<String> {
        object_id(&self.object, "PDOCConfig")
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        let o = &self.object;
        Some(match name {
            "Name" => o.string_key("Name").into(),
            "hasDuplicateName" => self.is_double.into(),
            "AS" => {
                let events = o.key("AS");
                let all = events.array();
                let names = all.iter().flat_map(|a| a.iter()).filter(|e| e.is_dict()).filter_map(|e| e.name_key("Event"));
                (!events.is_empty()).then(|| names.collect::<String>()).into()
            }
            "OCGsNotContainedInOrder" => {
                let order = o.key("Order");
                let mut left = self.groups.clone();
                take_ordered(&order, &mut left, cx);
                (order.kind() == Kind::Array && !left.is_empty()).then(|| left.into_iter().collect::<Vec<_>>().join(",")).into()
            }
            _ => return None,
        })
    }
}

/// `OutlinesHelper`: all the entries, in the order of a map by their ids.
pub fn outlines(cx: &Rc<Ctx>) -> Nodes {
    let next = |o: &Obj, key: &str| Some(o.key(key)).filter(Obj::has_dict);
    let id = |o: &Obj| o.ref_key().map(|k| format!("outline {}", key_text(k)));
    let mut found: Vec<(Option<String>, Obj)> = Vec::new();
    let mut met: HashSet<Option<String>> = HashSet::new();
    let mut waiting: std::collections::VecDeque<Obj> = next(&cx.catalog.key("Outlines"), "First").into_iter().collect();
    while let Some(item) = waiting.pop_front() {
        for other in [next(&item, "Next"), next(&item, "First")].into_iter().flatten() {
            if !met.contains(&id(&other)) {
                waiting.push_back(other);
            }
        }
        if met.insert(id(&item)) {
            found.push((id(&item), item));
        } else if let Some(f) = found.iter_mut().find(|(i, _)| *i == id(&item)) {
            f.1 = item;
        }
    }
    let hashes: Vec<i32> = found.iter().map(|(i, _)| i.as_deref().map_or(0, string_hash)).collect();
    hash_order(&hashes, false).into_iter().map(|i| outline(&found[i])).collect()
}

fn outline((id, item): &(Option<String>, Obj)) -> NodeRef {
    let actions = Some(item.key("A")).filter(Obj::has_dict).map(|a| action(&a)).into_iter().collect();
    let links = vec![("A", actions), ("Title", text_node("CosTextString", &item.key("Title")))];
    Rc::new(Plain { kind: "PDOutline", id: id.clone(), props: Vec::new(), links })
}
