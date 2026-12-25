//! The objects as they are written in the file: `org.verapdf.gf.model.impl.cos`.

use crate::cos::{Array, Key, Kind, Obj, Text};
use crate::ctx::{Ctx, key_text, object_id};
use crate::engine::{Node, NodeRef, Nodes, one};
use crate::expr::Val;
use std::rc::Rc;

/// `GFCosObject.getFromValue`.
pub fn cos(o: &Obj, cx: &Rc<Ctx>) -> NodeRef {
    let kind = match o {
        // Every numbered object of the file is a link of the document, and met there first. What is left here is a
        // reference to nothing.
        Obj::Ref(key, _) => return Rc::new(Indirect { key: *key, object: Obj::Null, spacing: cx.doc.0.spacing(*key) }),
        Obj::Empty | Obj::Null => "CosNull",
        Obj::Bool(_) => "CosBool",
        Obj::Int(_) => "CosInteger",
        Obj::Real(_) => "CosReal",
        Obj::Str(_) => "CosString",
        Obj::Name(_) => "CosName",
        Obj::Array(_) => "CosArray",
        Obj::Dict(d) if d.get("Type").name().as_deref() == Some("Filespec") => "CosFileSpecification",
        Obj::Dict(_) => "CosDict",
        Obj::Stream(_) => "CosStream",
    };
    Rc::new(Cos { kind, object: o.clone() })
}

/// The object under another name than its own: `CosUnicodeName`, `CosLang`, `CosBBox`...
pub fn named(kind: &'static str, o: &Obj) -> NodeRef {
    Rc::new(Cos { kind, object: o.direct() })
}

/// A name as `kind`, or nothing where it is none.
pub fn name_node(kind: &'static str, o: &Obj) -> Nodes {
    if o.kind() == Kind::Name { vec![named(kind, o)] } else { Vec::new() }
}

pub fn text_node(kind: &'static str, o: &Obj) -> Nodes {
    if o.kind() == Kind::Str { vec![named(kind, o)] } else { Vec::new() }
}

/// A `GFPDObject` without links of its own: its kind, its object and some properties.
pub struct Plain {
    pub kind: &'static str,
    pub id: Option<String>,
    pub props: Vec<(&'static str, Val)>,
    pub links: Vec<(&'static str, Nodes)>,
}

impl Plain {
    pub fn of(kind: &'static str) -> Plain {
        Plain { kind, id: None, props: Vec::new(), links: Vec::new() }
    }
}

impl Node for Plain {
    fn kind(&self) -> &'static str {
        self.kind
    }
    fn id(&self) -> Option<String> {
        self.id.clone()
    }
    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        self.props.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone())
    }
    fn link(&self, name: &str, _: &Rc<Ctx>) -> Nodes {
        self.links.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone()).unwrap_or_default()
    }
}

struct Indirect {
    key: Key,
    object: Obj,
    spacing: bool,
}

impl Node for Indirect {
    fn kind(&self) -> &'static str {
        "CosIndirect"
    }
    fn id(&self) -> Option<String> {
        Some(key_text(self.key))
    }
    fn prop(&self, name: &str, _: &Rc<Ctx>) -> Option<Val> {
        (name == "spacingCompliesPDFA").then(|| self.spacing.into())
    }
    fn link(&self, _: &str, cx: &Rc<Ctx>) -> Nodes {
        vec![cos(&self.object, cx)]
    }
}

struct Cos {
    kind: &'static str,
    object: Obj,
}

/// `PUAHelper.containPUA`.
pub fn private_use(s: &str) -> bool {
    s.chars().any(|c| matches!(c as u32, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD))
}

fn is_utf8(name: &str) -> bool {
    let bytes: Vec<u8> = name.chars().map(|c| u8::try_from(c).unwrap_or(b'?')).collect();
    std::str::from_utf8(&bytes).is_ok()
}

fn text_prop(t: &Text, name: &str) -> Option<Val> {
    Some(match name {
        "value" => String::from_utf8_lossy(&t.bytes).into_owned().into(),
        "isHex" => t.hex.into(),
        "containsOnlyHex" => t.only_hex.into(),
        "hexCount" => t.hex_count.into(),
        "containsPUA" => private_use(&t.string()).into(),
        "unicodeValue" => t.string().into(),
        _ => return None,
    })
}

fn side(a: &Array, i: usize) -> Val {
    // Java takes the number itself, and not what a reference leads to.
    match a.items.get(i) {
        Some(Obj::Int(n)) => (*n).into(),
        Some(Obj::Real(r)) => (*r).into(),
        _ => Val::Null,
    }
}

impl Cos {
    fn dict_prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        let o = &self.object;
        Some(match name {
            "size" => o.entries().len().into(),
            "containsEF" => o.known("EF").into(),
            "F" if self.kind == "CosFileSpecification" => o.string_key("F").into(),
            "UF" => o.string_key("UF").into(),
            "AFRelationship" => o.name_key("AFRelationship").into(),
            "isAssociatedFile" => o.object_key().is_some_and(|k| cx.associated.borrow().contains(&k)).into(),
            "ModDate" => o.string_key("ModDate").into(),
            "isEncrypted" => o.known("Encrypt").into(),
            "Length" => o.key("Length").direct().number().into(),
            "realLength" => o.stream()?.real_size.into(),
            "streamKeywordCRLFCompliant" => o.stream()?.stream_eol.into(),
            "endstreamKeywordEOLCompliant" => o.stream()?.endstream_eol.into(),
            // What it is does not matter to any rule, only that there is something.
            "F" | "FDecodeParms" => o.known(name).then_some("").into(),
            "FFilter" => match o.key("FFilter") {
                f @ Obj::Ref(..) if f.kind() == Kind::Array => {
                    cx.fail("ClassCastException");
                    Val::Null
                }
                Obj::Array(a) if a.items.iter().all(|x| x.kind() != Kind::Name) => {
                    cx.fail("StringIndexOutOfBoundsException");
                    Val::Null
                }
                f if matches!(f.kind(), Kind::Name | Kind::Array) => "".into(),
                _ => Val::Null,
            },
            _ => return None,
        })
    }

    /// `GFCosStream.getFilters`. With several filters the parameters of the first are taken for all of them, so that
    /// the others are left out.
    fn filters(&self) -> Nodes {
        let node = |name: &Option<String>, params: &Obj| -> NodeRef {
            let parms: Val = match (name.as_deref(), params) {
                (Some("Crypt"), Obj::Dict(d)) => d.get("Name").name().into(),
                (Some("Crypt"), _) => "Identity".into(),
                (_, Obj::Dict(_)) => "Custom".into(),
                _ => "Default".into(),
            };
            let name = name.clone();
            Rc::new(Plain { kind: "CosFilter", id: None, props: vec![("internalRepresentation", name.into()), ("decodeParms", parms)], links: Vec::new() })
        };
        let names = crate::filters::names(&self.object.key("Filter"));
        let mut params = self.object.key("DecodeParms");
        if let [name] = &names[..] {
            if let Obj::Array(a) = &params {
                params = a.items.first().cloned().unwrap_or_default();
            }
            return vec![node(name, &params)];
        }
        let mut out = Vec::new();
        for (i, name) in names.iter().enumerate() {
            if params.is_empty() {
                out.push(node(name, &Obj::Empty));
            } else if params.len() > i {
                params = params.at(i);
                out.push(node(name, &params));
            }
        }
        out
    }
}

impl Node for Cos {
    fn kind(&self) -> &'static str {
        self.kind
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        match &self.object {
            Obj::Str(t) => text_prop(t, name),
            Obj::Name(n) => Some(match name {
                "internalRepresentation" => (&**n).into(),
                "isValidUtf8" => is_utf8(n).into(),
                "unicodeValue" => crate::cos::unicode_name(n).into(),
                _ => return None,
            }),
            Obj::Int(_) | Obj::Real(_) => Some(match name {
                "intValue" => self.object.integer().into(),
                "realValue" => self.object.real().into(),
                _ => return None,
            }),
            Obj::Array(a) => Some(match name {
                "left" => side(a, 0),
                "bottom" => side(a, 1),
                "right" => side(a, 2),
                "top" => side(a, 3),
                "size" => a.items.len().into(),
                _ => return None,
            }),
            Obj::Dict(_) | Obj::Stream(_) => self.dict_prop(name, cx),
            _ => None,
        }
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let o = &self.object;
        match name {
            "elements" => o.array().map(|a| a.iter().map(|x| cos(x, cx)).collect()).unwrap_or_default(),
            "keys" => o.entries().iter().map(|(k, _)| cos(&Obj::Name(k.clone()), cx)).collect(),
            "values" => o.entries().iter().map(|(_, v)| cos(v, cx)).collect(),
            "metadata" => {
                let meta = o.key("Metadata");
                if crate::xmp_model::is_metadata(&meta) && o.name_key("Type").as_deref() != Some("Catalog") {
                    vec![crate::xmp_model::metadata(meta, false)]
                } else {
                    Vec::new()
                }
            }
            "filters" => self.filters(),
            "EF" => ["F", "UF", "DOS", "Mac", "Unix"].iter().map(|k| o.key("EF").key(k)).filter(Obj::is_stream).map(|s| embedded_file(&s)).collect(),
            "Info" => {
                let info = o.key("Info");
                if info.is_dict() { vec![named("CosInfo", &info)] } else { Vec::new() }
            }
            _ => Vec::new(),
        }
    }
}

fn embedded_file(stream: &Obj) -> NodeRef {
    let props = vec![("Subtype", stream.name_key("Subtype").into())];
    Rc::new(Plain { kind: "EmbeddedFile", id: object_id(stream, "EmbeddedFile"), props, links: Vec::new() })
}

/// `GFCosDocument`.
struct Root {
    indirects: usize,
}

pub fn root(cx: &Rc<Ctx>) -> NodeRef {
    let indirects = cx.doc.0.objects().len();
    if cx.part3() {
        crate::files::register(cx);
    }
    Rc::new(Root { indirects })
}

fn trailer_id(trailer: &Obj) -> Option<String> {
    let ids = trailer.key("ID").array()?;
    Some(ids.iter().filter_map(Obj::text).flat_map(|t| t.bytes.iter().map(|&b| char::from(b)).collect::<Vec<_>>()).collect())
}

impl Node for Root {
    fn kind(&self) -> &'static str {
        "CosDocument"
    }

    fn prop(&self, name: &str, cx: &Rc<Ctx>) -> Option<Val> {
        let (doc, catalog) = (&cx.doc, &cx.catalog);
        let is_dict = catalog.is_dict();
        Some(match name {
            "nrIndirects" => self.indirects.into(),
            "headerOffset" => doc.header.offset.into(),
            "header" => doc.header.text.as_str().into(),
            "headerByte1" => i64::from(doc.header.comment[0]).into(),
            "headerByte2" => i64::from(doc.header.comment[1]).into(),
            "headerByte3" => i64::from(doc.header.comment[2]).into(),
            "headerByte4" => i64::from(doc.header.comment[3]).into(),
            "postEOFDataSize" => i64::from(doc.post_eof).into(),
            "lastID" if !doc.trailer_is_last && doc.linearized.get() => trailer_id(&doc.first_trailer).into(),
            "lastID" => trailer_id(&doc.last_trailer).into(),
            "containsPieceInfo" => (is_dict && catalog.known("PieceInfo")).into(),
            "containsInfo" => doc.trailer.known("Info").into(),
            "Marked" => catalog.key("MarkInfo").direct().when(Obj::is_dict).and_then(|m| m.key("Marked").boolean()).into(),
            "NeedsRendering" if !catalog.known("NeedsRendering") => false.into(),
            "NeedsRendering" => catalog.key("NeedsRendering").boolean().into(),
            "containsEmbeddedFiles" => (is_dict && catalog.key("Names").is_dict() && catalog.key("Names").known("EmbeddedFiles")).into(),
            "Requirements" => {
                let r = catalog.key("Requirements");
                match r.kind() {
                    Kind::Array => "".into(),
                    Kind::Dict => r.name_key("S").into(),
                    _ => Val::Null,
                }
            }
            _ => return None,
        })
    }

    fn link(&self, name: &str, cx: &Rc<Ctx>) -> Nodes {
        let doc = &cx.doc;
        match name {
            "trailer" => vec![named("CosTrailer", &doc.trailer)],
            "xref" => {
                let props = vec![("xrefEOLMarkersComplyPDFA", doc.xref_eol.into()), ("subsectionHeaderSpaceSeparated", doc.xref_spaces.into())];
                one(Some(Plain { kind: "CosXRef", id: None, props, links: Vec::new() }))
            }
            "indirectObjects" => {
                let node = |(key, object, spacing)| -> NodeRef { Rc::new(Indirect { key, object, spacing }) };
                doc.0.objects().into_iter().map(node).collect()
            }
            "EmbeddedFiles" => crate::files::embedded(cx).iter().map(|f| named("CosFileSpecification", f)).collect(),
            "document" => vec![crate::page::document()],
            _ => Vec::new(),
        }
    }
}

impl Obj {
    fn when(self, test: impl Fn(&Obj) -> bool) -> Option<Obj> {
        test(&self).then_some(self)
    }

    fn number(&self) -> Option<i64> {
        if self.is_number() { self.integer() } else { None }
    }
}
