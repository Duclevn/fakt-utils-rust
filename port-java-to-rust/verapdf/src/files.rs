//! The files inside the document, and what each belongs to: `FileSpecificationKeysHelper` and the name trees.

use crate::cos::{Key, Obj};
use crate::ctx::Ctx;
use crate::interactive::{annotation_objects, appearance_streams};
use crate::resources::Resources;
use crate::structure::children;
use std::collections::HashSet;
use std::rc::Rc;

/// The keys of all that an `AF` array of the document names. Only PDF/A-3 asks for them.
pub fn register(cx: &Rc<Ctx>) {
    let mut met = HashSet::new();
    of_owner(&cx.catalog, cx);
    let mut elements = vec![(cx.catalog.key("StructTreeRoot"), 0)];
    while let Some((node, depth)) = elements.pop() {
        if depth > 0 {
            of_owner(&node, cx);
        }
        // Java ends here with a stack overflow.
        if depth > 5000 {
            return cx.fail("StackOverflowError");
        }
        elements.extend(children(&node).into_iter().map(|c| (c, depth + 1)));
    }
    for page in cx.pages() {
        of_owner(&page.object, cx);
        for a in annotation_objects(&page.object) {
            of_owner(&a, cx);
            for form in appearance_streams(&a) {
                of_form(&form, &mut met, cx);
            }
        }
        if let Some(r) = page.resources() {
            of_resources(&r, &mut met, cx);
        }
    }
}

fn of_owner(owner: &Obj, cx: &Ctx) {
    associate(&owner.key("AF"), cx);
}

/// `registerFileSpecificationKeys`.
pub fn associate(files: &Obj, cx: &Ctx) {
    if let Some(a) = files.array() {
        cx.associated.borrow_mut().extend(a.iter().filter_map(|f| f.direct().object_key()));
    }
}

fn is_new(o: &Obj, met: &mut HashSet<Key>) -> bool {
    o.ref_key().is_none_or(|k| met.insert(k))
}

fn of_form(form: &Obj, met: &mut HashSet<Key>, cx: &Rc<Ctx>) {
    if is_new(form, met) {
        of_owner(form, cx);
        of_resources(&Resources::of(form), met, cx);
    }
}

fn of_resources(r: &Rc<Resources>, met: &mut HashSet<Key>, cx: &Rc<Ctx>) {
    cx.deeper(|| {
        for (_, x) in r.all("XObject") {
            match x.name_key("Subtype").as_deref() {
                Some("Form") => of_form(&x, met, cx),
                Some("Image" | "PS") if is_new(&x, met) => of_owner(&x, cx),
                _ => {}
            }
        }
        for (_, s) in r.all("ExtGState") {
            of_state(&s, met, cx);
        }
        for (_, p) in r.all("Pattern") {
            match p.integer_key("PatternType").map(|t| t as i32) {
                Some(1) if p.has_dict() && is_new(&p, met) => of_resources(&Resources::of(&p), met, cx),
                Some(2) if p.has_dict() && is_new(&p, met) => {
                    let state = p.key("ExtGState");
                    if state.is_dict() {
                        of_state(&state, met, cx);
                    }
                }
                _ => {}
            }
        }
        for (_, f) in r.all("Font") {
            of_font(&f, met, cx);
        }
        Some(())
    });
}

fn of_state(state: &Obj, met: &mut HashSet<Key>, cx: &Rc<Ctx>) {
    if is_new(state, met) {
        of_font(&state.key("Font").at(0), met, cx);
    }
}

fn of_font(font: &Obj, met: &mut HashSet<Key>, cx: &Rc<Ctx>) {
    if font.has_dict() && is_new(font, met) && font.name_key("Subtype").as_deref() == Some("Type3") {
        of_resources(&Resources::of(font), met, cx);
    }
}

/// The file specifications of the name tree `EmbeddedFiles`.
pub fn embedded(cx: &Rc<Ctx>) -> Vec<Obj> {
    let names = cx.catalog.key("Names");
    let tree = names.key("EmbeddedFiles");
    let mut out = Vec::new();
    if names.is_dict() && tree.is_dict() {
        named(&tree, &mut Vec::new(), &mut out, cx);
    }
    out
}

fn named(node: &Obj, above: &mut Vec<Key>, out: &mut Vec<Obj>, cx: &Rc<Ctx>) {
    let mut found: Vec<(String, Obj)> = Vec::new();
    if let Some(names) = node.key("Names").array() {
        for pair in names.items.chunks(2) {
            let Some(name) = pair[0].string() else { continue };
            let value = pair.get(1).cloned().unwrap_or_default();
            match found.iter_mut().find(|(n, _)| *n == name) {
                Some(f) => f.1 = value,
                None => found.push((name, value)),
            }
        }
    }
    out.extend(found.into_iter().map(|(_, v)| v).filter(Obj::has_dict));
    let own = node.object_key();
    above.extend(own);
    if let Some(kids) = node.key("Kids").array() {
        let kids: Vec<&Obj> = kids.iter().filter(|k| k.has_dict()).collect();
        if kids.iter().any(|k| k.object_key().is_some_and(|k| above.contains(&k))) {
            cx.fail("LoopedException: Loop in name tree");
        } else {
            kids.iter().for_each(|k| named(k, above, out, cx));
        }
    }
    if own.is_some() {
        above.pop();
    }
}
