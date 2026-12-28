//! Writes PDFs that each break (or keep) some veraPDF PDF/A-3 rules, from one valid Factur-X PDF,
//! to compare the Rust port's findings with the Java app's: `vera_corpus BASE.pdf OUTDIR`.
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat, dictionary};

fn s(t: &str) -> Object {
    Object::String(t.as_bytes().to_vec(), StringFormat::Literal)
}
fn rect(a: i64, b: i64, c: i64, d: i64) -> Object {
    Object::Array(vec![a.into(), b.into(), c.into(), d.into()])
}
fn root(doc: &Document) -> ObjectId {
    doc.trailer.get(b"Root").unwrap().as_reference().unwrap()
}
fn page(doc: &Document) -> ObjectId {
    *doc.get_pages().values().next().unwrap()
}
fn ap_stream(doc: &mut Document) -> ObjectId {
    doc.add_object(Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => rect(0, 0, 20, 20) }, Vec::new()))
}
fn add_annot(doc: &mut Document, annot: Dictionary) -> ObjectId {
    let id = doc.add_object(annot);
    let p = page(doc);
    let pd = doc.get_dictionary_mut(p).unwrap();
    let mut annots = match pd.get(b"Annots") {
        Ok(Object::Array(a)) => a.clone(),
        _ => vec![],
    };
    annots.push(id.into());
    pd.set("Annots", annots);
    id
}
fn annot(doc: &mut Document, subtype: &str, f: Option<i64>, with_ap: bool) -> Dictionary {
    let mut d = dictionary! { "Type" => "Annot", "Subtype" => subtype, "Rect" => rect(10, 10, 30, 30) };
    if let Some(f) = f {
        d.set("F", f);
    }
    if with_ap {
        let n = ap_stream(doc);
        d.set("AP", dictionary! { "N" => n });
    }
    d
}
fn set_catalog(doc: &mut Document, key: &str, v: Object) {
    let r = root(doc);
    doc.get_dictionary_mut(r).unwrap().set(key, v);
}
fn set_page(doc: &mut Document, key: &str, v: Object) {
    let p = page(doc);
    doc.get_dictionary_mut(p).unwrap().set(key, v);
}
fn acroform(doc: &mut Document, fields: Vec<Object>, extra: Dictionary) {
    let mut f = dictionary! { "Fields" => fields };
    for (k, v) in extra.into_iter() {
        f.set(k, v);
    }
    let id = doc.add_object(f);
    set_catalog(doc, "AcroForm", id.into());
}
fn append_content(doc: &mut Document, ops: &str) {
    let p = page(doc);
    let id = doc.add_object(Stream::new(Dictionary::new(), ops.as_bytes().to_vec()));
    let pd = doc.get_dictionary_mut(p).unwrap();
    let mut contents = match pd.get(b"Contents") {
        Ok(Object::Array(a)) => a.clone(),
        Ok(o) => vec![o.clone()],
        _ => vec![],
    };
    contents.insert(0, Object::Reference(id));
    contents.push(Object::Reference(id));
    // Only once: at the end.
    contents.remove(0);
    pd.set("Contents", contents);
}
fn page_resource(doc: &mut Document, category: &str, name: &str, v: Object) {
    let p = page(doc);
    let res = doc.get_dictionary(p).unwrap().get(b"Resources").cloned().unwrap();
    let res_id = match res {
        Object::Reference(id) => id,
        Object::Dictionary(d) => {
            let id = doc.add_object(d);
            doc.get_dictionary_mut(p).unwrap().set("Resources", id);
            id
        }
        _ => panic!(),
    };
    let cat = doc.get_dictionary(res_id).unwrap().get(category.as_bytes()).cloned().ok();
    let cat_id = match cat {
        Some(Object::Reference(id)) => id,
        Some(Object::Dictionary(d)) => doc.add_object(d),
        _ => doc.add_object(Dictionary::new()),
    };
    doc.get_dictionary_mut(res_id).unwrap().set(category, cat_id);
    doc.get_dictionary_mut(cat_id).unwrap().set(name, v);
}
fn signature(doc: &mut Document, reference: Option<Object>) -> (ObjectId, ObjectId) {
    let mut v = dictionary! { "Type" => "Sig", "ByteRange" => vec![0.into(), 100.into(), 200.into(), 300.into()] };
    if let Some(r) = reference {
        v.set("Reference", r);
    }
    let value = doc.add_object(v);
    let field = doc.add_object(dictionary! { "FT" => "Sig", "T" => s("Signature1"), "V" => value, "Subtype" => "Widget", "Rect" => rect(0,0,0,0), "F" => 4 });
    let p = page(doc);
    doc.get_dictionary_mut(p).unwrap().set("Annots", vec![Object::Reference(field)]);
    (field, value)
}
fn image(doc: &mut Document, extra: Dictionary) -> ObjectId {
    let mut d = dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1, "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8 };
    for (k, v) in extra.into_iter() {
        d.set(k, v);
    }
    doc.add_object(Stream::new(d, vec![0, 0, 0]))
}

type Edit = fn(&mut Document);

fn variants() -> Vec<(&'static str, Edit)> {
    vec![
        ("a01_text_annot_ok", |d| {
            let a = annot(d, "Text", Some(4), true);
            add_annot(d, a);
        }),
        ("a02_annot_noF", |d| {
            let a = annot(d, "Square", None, true);
            add_annot(d, a);
        }),
        ("a03_annot_F_hidden", |d| {
            let a = annot(d, "Square", Some(6), true);
            add_annot(d, a);
        }),
        ("a04_annot_noAP", |d| {
            let a = annot(d, "Square", Some(4), false);
            add_annot(d, a);
        }),
        ("a05_annot_zero_rect_noAP", |d| {
            let mut a = annot(d, "Square", Some(4), false);
            a.set("Rect", rect(10, 10, 10, 10));
            add_annot(d, a);
        }),
        ("a06_annot_AP_ND", |d| {
            let mut a = annot(d, "Square", Some(4), true);
            let n = ap_stream(d);
            let mut ap = a.get(b"AP").unwrap().as_dict().unwrap().clone();
            ap.set("D", n);
            a.set("AP", ap);
            add_annot(d, a);
        }),
        ("a07_annot_AP_N_dict", |d| {
            let mut a = annot(d, "Square", Some(4), false);
            let n = ap_stream(d);
            a.set("AP", dictionary! { "N" => dictionary! { "On" => n } });
            add_annot(d, a);
        }),
        ("a08_widget_btn_N_stream", |d| {
            let mut a = annot(d, "Widget", Some(4), true);
            a.set("FT", "Btn");
            a.set("T", s("b1"));
            let id = add_annot(d, a);
            acroform(d, vec![id.into()], Dictionary::new());
        }),
        ("a09_unknown_subtype", |d| {
            let a = annot(d, "Foo", Some(4), true);
            add_annot(d, a);
        }),
        ("a10_3d", |d| {
            let a = annot(d, "3D", Some(4), true);
            add_annot(d, a);
        }),
        ("a11_popup_noF", |d| {
            let a = annot(d, "Popup", None, false);
            add_annot(d, a);
        }),
        ("a12_link_js", |d| {
            let mut a = annot(d, "Link", Some(4), false);
            a.set("A", dictionary! { "S" => "JavaScript", "JS" => s("app.alert(1)") });
            add_annot(d, a);
        }),
        ("a13_link_named_print", |d| {
            let mut a = annot(d, "Link", Some(4), false);
            a.set("A", dictionary! { "S" => "Named", "N" => "Print" });
            add_annot(d, a);
        }),
        ("a14_link_uri_next_launch", |d| {
            let mut a = annot(d, "Link", Some(4), false);
            a.set("A", dictionary! { "S" => "URI", "URI" => s("https://example.com"), "Next" => dictionary! { "S" => "Launch", "F" => s("x.exe") } });
            add_annot(d, a);
        }),
        ("a15_widget_A_AA", |d| {
            let mut a = annot(d, "Widget", Some(4), true);
            a.set("FT", "Tx");
            a.set("T", s("t1"));
            a.set("A", dictionary! { "S" => "URI", "URI" => s("https://example.com") });
            a.set("AA", dictionary! { "K" => dictionary! { "S" => "JavaScript", "JS" => s("1") } });
            let id = add_annot(d, a);
            acroform(d, vec![id.into()], Dictionary::new());
        }),
        ("a16_annot_combo1", |d| {
            let mut a = annot(d, "Foo", None, false);
            let n = ap_stream(d);
            a.set("AP", dictionary! { "N" => dictionary! { "On" => n }, "D" => n });
            add_annot(d, a);
        }),
        ("a17_annot_combo2", |d| {
            let a = annot(d, "Foo", Some(2), false);
            add_annot(d, a);
        }),
        ("a18_two_annots", |d| {
            let a = annot(d, "Square", None, false);
            add_annot(d, a);
            let b = annot(d, "Circle", Some(4), false);
            add_annot(d, b);
        }),
        ("a19_link_dest_ok", |d| {
            let p = page(d);
            let mut a = annot(d, "Link", Some(4), false);
            a.set("Dest", vec![p.into(), "Fit".into()]);
            add_annot(d, a);
        }),
        ("f01_acroform_needappearances", |d| acroform(d, vec![], dictionary! { "NeedAppearances" => true })),
        ("f02_acroform_xfa", |d| {
            let x = d.add_object(Stream::new(Dictionary::new(), b"<xdp/>".to_vec()));
            acroform(d, vec![], dictionary! { "XFA" => x });
        }),
        ("f03_field_AA_separate_widget", |d| {
            let mut w = annot(d, "Widget", Some(4), true);
            let wid = d.new_object_id();
            let field = d.add_object(dictionary! { "FT" => "Tx", "T" => s("f"), "Kids" => vec![wid.into()], "AA" => dictionary! { "K" => dictionary! { "S" => "JavaScript", "JS" => s("1") } } });
            w.set("Parent", field);
            d.objects.insert(wid, Object::Dictionary(w));
            let p = page(d);
            d.get_dictionary_mut(p).unwrap().set("Annots", vec![Object::Reference(wid)]);
            acroform(d, vec![field.into()], Dictionary::new());
        }),
        ("f04_acroform_both", |d| {
            let x = d.add_object(Stream::new(Dictionary::new(), b"<xdp/>".to_vec()));
            acroform(d, vec![], dictionary! { "XFA" => x, "NeedAppearances" => true });
        }),
        ("s01_signature", |d| {
            let (f, _) = signature(d, None);
            acroform(d, vec![f.into()], dictionary! { "SigFlags" => 3 });
        }),
        ("s02_perms_extra_keys", |d| {
            let v = d.add_object(dictionary! { "Type" => "Sig" });
            set_catalog(d, "Perms", dictionary! { "UR3" => v, "Foo" => v, "DocMDP" => v }.into());
        }),
        ("s03_sigref_digest", |d| {
            let r =
                vec![Object::Dictionary(dictionary! { "Type" => "SigRef", "TransformMethod" => "DocMDP", "DigestMethod" => "MD5", "DigestValue" => s("x") })];
            let (f, v) = signature(d, Some(r.into()));
            acroform(d, vec![f.into()], dictionary! { "SigFlags" => 3 });
            set_catalog(d, "Perms", dictionary! { "DocMDP" => v }.into());
        }),
        ("c01_catalog_AA", |d| set_catalog(d, "AA", dictionary! { "WC" => dictionary! { "S" => "JavaScript", "JS" => s("1") } }.into())),
        ("c02_catalog_needsrendering", |d| set_catalog(d, "NeedsRendering", true.into())),
        ("c03_catalog_requirements", |d| {
            set_catalog(d, "Requirements", vec![Object::Dictionary(dictionary! { "Type" => "Requirement", "S" => "EnableJavaScripts" })].into())
        }),
        ("c04_names_altpres", |d| {
            let r = root(d);
            let names = d.get_dictionary(r).unwrap().get(b"Names").cloned().unwrap();
            let id = names.as_reference().ok();
            let ap = d.add_object(dictionary! { "Names" => vec![] });
            match id {
                Some(id) => d.get_dictionary_mut(id).unwrap().set("AlternatePresentations", ap),
                None => {
                    let mut n = names.as_dict().unwrap().clone();
                    n.set("AlternatePresentations", ap);
                    set_catalog(d, "Names", n.into());
                }
            }
        }),
        ("c05_page_AA", |d| set_page(d, "AA", dictionary! { "O" => dictionary! { "S" => "JavaScript", "JS" => s("1") } }.into())),
        ("c06_page_presteps", |d| set_page(d, "PresSteps", dictionary! { "Type" => "NavNode" }.into())),
        ("c07_openaction_js", |d| set_catalog(d, "OpenAction", dictionary! { "S" => "JavaScript", "JS" => s("1") }.into())),
        ("c08_outline_launch", |d| {
            let o = d.new_object_id();
            let item = d.add_object(dictionary! { "Title" => s("x"), "Parent" => o, "A" => dictionary! { "S" => "Launch", "F" => s("x") } });
            d.objects.insert(o, Object::Dictionary(dictionary! { "Type" => "Outlines", "First" => item, "Last" => item, "Count" => 1 }));
            set_catalog(d, "Outlines", o.into());
        }),
        ("c09_catalog_all", |d| {
            set_catalog(d, "AA", dictionary! { "WC" => dictionary! { "S" => "JavaScript", "JS" => s("1") } }.into());
            set_catalog(d, "NeedsRendering", true.into());
            set_catalog(d, "Requirements", vec![].into());
            set_page(d, "AA", dictionary! { "O" => dictionary! { "S" => "Launch" } }.into());
            set_page(d, "PresSteps", dictionary! {}.into());
        }),
        ("o01_oc_noname_as", |d| {
            let g = d.add_object(dictionary! { "Type" => "OCG", "Name" => s("L1") });
            set_catalog(d, "OCProperties", dictionary! { "OCGs" => vec![g.into()], "D" => dictionary! { "Order" => vec![], "AS" => vec![] } }.into());
        }),
        ("o02_oc_dup_names", |d| {
            let g = d.add_object(dictionary! { "Type" => "OCG", "Name" => s("L1") });
            set_catalog(d, "OCProperties", dictionary! { "OCGs" => vec![g.into()], "D" => dictionary! { "Name" => s("A") }, "Configs" => vec![Object::Dictionary(dictionary! { "Name" => s("A") })] }.into());
        }),
        ("g01_gs_TR_unused", |d| page_resource(d, "ExtGState", "GSx", dictionary! { "TR" => "Identity" }.into())),
        ("g02_gs_TR_used", |d| {
            page_resource(d, "ExtGState", "GSx", dictionary! { "TR" => "Identity" }.into());
            append_content(d, "q /GSx gs Q\n");
        }),
        ("g03_gs_bm_bad", |d| {
            page_resource(d, "ExtGState", "GSx", dictionary! { "BM" => "Foo" }.into());
            append_content(d, "q /GSx gs Q\n");
        }),
        ("g04_gs_TR2_HTP", |d| {
            page_resource(d, "ExtGState", "GSx", dictionary! { "TR2" => "Identity", "HTP" => "Default" }.into());
            append_content(d, "q /GSx gs Q\n");
        }),
        ("g05_halftone", |d| {
            page_resource(
                d,
                "ExtGState",
                "GSx",
                dictionary! { "HT" => dictionary! { "Type" => "Halftone", "HalftoneType" => 6, "HalftoneName" => s("x"), "Width" => 1, "Height" => 1 } }.into(),
            );
            append_content(d, "q /GSx gs Q\n");
        }),
        ("g06_gs_ri_bad", |d| {
            page_resource(d, "ExtGState", "GSx", dictionary! { "RI" => "Foo" }.into());
            append_content(d, "q /GSx gs Q\n");
        }),
        ("g07_ri_op_bad", |d| append_content(d, "q /Foo ri Q\n")),
        ("i01_image_interpolate", |d| {
            let i = image(d, dictionary! { "Interpolate" => true });
            page_resource(d, "XObject", "Imx", i.into());
            append_content(d, "q 10 0 0 10 0 0 cm /Imx Do Q\n");
        }),
        ("i02_image_alternates_opi_bpc", |d| {
            let i = image(d, dictionary! { "Alternates" => vec![], "OPI" => dictionary! {}, "BitsPerComponent" => 3 });
            page_resource(d, "XObject", "Imx", i.into());
            append_content(d, "q 10 0 0 10 0 0 cm /Imx Do Q\n");
        }),
        ("i03_image_unused", |d| {
            let i = image(d, dictionary! { "Interpolate" => true });
            page_resource(d, "XObject", "Imx", i.into());
        }),
        ("x01_form_PS", |d| {
            let f = d.add_object(Stream::new(
                dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => rect(0,0,1,1), "PS" => s("x"), "Subtype2" => "PS" },
                vec![],
            ));
            page_resource(d, "XObject", "Fx", f.into());
            append_content(d, "q /Fx Do Q\n");
        }),
        ("x02_form_ref", |d| {
            let f = d.add_object(Stream::new(
                dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => rect(0,0,1,1), "Ref" => dictionary! { "F" => s("x.pdf"), "Page" => 0 } },
                vec![],
            ));
            page_resource(d, "XObject", "Fx", f.into());
            append_content(d, "q /Fx Do Q\n");
        }),
        ("x03_postscript_xobject", |d| {
            let f = d.add_object(Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "PS" }, b"x".to_vec()));
            page_resource(d, "XObject", "Px", f.into());
            append_content(d, "q /Px Do Q\n");
        }),
        ("k01_long_string", |d| {
            let t = "x".repeat(40000);
            let info = d.trailer.get(b"Info").and_then(|o| o.as_reference());
            match info {
                Ok(id) => d.get_dictionary_mut(id).unwrap().set("Subject", s(&t)),
                Err(_) => {
                    let id = d.add_object(dictionary! { "Subject" => s(&t) });
                    d.trailer.set("Info", id);
                }
            }
        }),
        ("k02_long_name", |d| set_catalog(d, &"N".repeat(130), true.into())),
        ("k03_big_int", |d| set_catalog(d, "BigNumber", Object::Integer(3_000_000_000))),
        ("k04_stream_F_key", |d| {
            let st = d.add_object(Stream::new(dictionary! { "F" => s("ext.dat") }, b"x".to_vec()));
            set_catalog(d, "Extra", st.into());
        }),
        ("k05_lzw_referenced", |d| {
            let st = d.add_object(Stream::new(dictionary! { "Filter" => "LZWDecode" }, b"\x80\x0b\x60\x50\x22\x0c\x0c\x85\x01".to_vec()));
            set_catalog(d, "Extra", st.into());
        }),
        ("k06_lzw_unreferenced", |d| {
            d.add_object(Stream::new(dictionary! { "Filter" => "LZWDecode" }, b"\x80\x0b\x60\x50\x22\x0c\x0c\x85\x01".to_vec()));
        }),
        ("k07_mediabox_small", |d| set_page(d, "CropBox", rect(0, 0, 2, 2))),
        ("k08_q_nesting", |d| append_content(d, &format!("{}{}\n", "q ".repeat(30), "Q ".repeat(30)))),
        ("k09_undefined_op", |d| append_content(d, "q foo Q\n")),
        ("e01_ef_bad_filespec", |d| {
            let ef = d.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile" }, b"hello".to_vec()));
            let fs = d.add_object(dictionary! { "Type" => "Filespec", "F" => s("a.txt"), "EF" => dictionary! { "F" => ef } });
            let r = root(d);
            let af = d.get_dictionary(r).unwrap().get(b"AF").cloned().unwrap();
            match af {
                Object::Reference(id) => {
                    let mut a = d.get_object(id).unwrap().as_array().unwrap().clone();
                    a.push(fs.into());
                    d.objects.insert(id, Object::Array(a));
                }
                Object::Array(mut a) => {
                    a.push(fs.into());
                    set_catalog(d, "AF", a.into());
                }
                _ => {}
            }
        }),
        ("e02_ef_not_associated", |d| {
            let ef = d.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile", "Subtype" => "text#2Fplain" }, b"hello".to_vec()));
            let fs = d.add_object(
                dictionary! { "Type" => "Filespec", "F" => s("b.txt"), "UF" => s("b.txt"), "AFRelationship" => "Data", "EF" => dictionary! { "F" => ef } },
            );
            set_catalog(d, "Extra", fs.into());
        }),
        ("p01_transparency_no_group", |d| {
            page_resource(d, "ExtGState", "GSx", dictionary! { "ca" => 0.5 }.into());
            append_content(d, "q /GSx gs Q\n");
        }),
        ("y01_form_twice_bad_ri", |d| {
            let f = d.add_object(Stream::new(
                dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => rect(0,0,1,1), "Resources" => dictionary! {} },
                b"/Foo ri".to_vec(),
            ));
            page_resource(d, "XObject", "Fx", f.into());
            append_content(d, "q /Fx Do Q q /Fx Do Q\n");
        }),
        ("y02_appearance_bad_ri", |d| {
            let n = d.add_object(Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => rect(0, 0, 20, 20) }, b"/Foo ri".to_vec()));
            let mut a = annot(d, "Square", Some(4), false);
            a.set("AP", dictionary! { "N" => n });
            add_annot(d, a);
        }),
        ("y03_mask_image_bpc", |d| {
            let i = d.add_object(Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1, "ImageMask" => true, "BitsPerComponent" => 8, "Interpolate" => true }, vec![0]));
            page_resource(d, "XObject", "Imx", i.into());
            append_content(d, "q 10 0 0 10 0 0 cm /Imx Do Q\n");
        }),
        ("y04_gs_indirect_twice", |d| {
            let g = d.add_object(dictionary! { "Type" => "ExtGState", "TR" => "Identity", "BM" => "Foo", "RI" => "Bar" });
            page_resource(d, "ExtGState", "GSx", g.into());
            append_content(d, "q /GSx gs Q q /GSx gs Q\n");
        }),
        ("y05_image_intent_smask", |d| {
            let sm = d.add_object(Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8, "Interpolate" => true }, vec![0]));
            let i = image(d, dictionary! { "Intent" => "Foo", "SMask" => sm });
            page_resource(d, "XObject", "Imx", i.into());
            append_content(d, "q 10 0 0 10 0 0 cm /Imx Do Q\n");
        }),
        ("y06_single_content_undefined", |d| {
            let p = page(d);
            let id = d.add_object(Stream::new(Dictionary::new(), b"q foo Q".to_vec()));
            let old = d.get_dictionary(p).unwrap().get(b"Contents").cloned().unwrap();
            let mut data = Vec::new();
            for o in match &old {
                Object::Array(a) => a.clone(),
                o => vec![o.clone()],
            } {
                if let Ok(s) = d.get_object(o.as_reference().unwrap()).unwrap().as_stream() {
                    let mut s = s.clone();
                    let _ = s.decompress();
                    data.extend(s.content);
                    data.push(b'\n');
                }
            }
            data.extend_from_slice(b"q foo Q\n");
            d.objects.insert(id, Object::Stream(Stream::new(Dictionary::new(), data)));
            d.get_dictionary_mut(p).unwrap().set("Contents", id);
        }),
        ("y07_outline_tree", |d| {
            let o = d.new_object_id();
            let c1 = d.new_object_id();
            let c2 = d.new_object_id();
            let g = d.add_object(dictionary! { "Title" => s("g"), "Parent" => c1, "A" => dictionary! { "S" => "JavaScript" } });
            d.objects.insert(
                c1,
                Object::Dictionary(
                    dictionary! { "Title" => s("a"), "Parent" => o, "Next" => c2, "First" => g, "Last" => g, "A" => dictionary! { "S" => "Launch" } },
                ),
            );
            d.objects.insert(c2, Object::Dictionary(dictionary! { "Title" => s("b"), "Parent" => o, "Prev" => c1, "A" => dictionary! { "S" => "Movie" } }));
            d.objects.insert(o, Object::Dictionary(dictionary! { "Type" => "Outlines", "First" => c1, "Last" => c2, "Count" => 3 }));
            set_catalog(d, "Outlines", o.into());
        }),
        ("y08_acroform_direct_kids", |d| {
            let (f, _) = signature(d, None);
            let p = d.get_dictionary_mut(f).unwrap();
            p.remove(b"T");
            let parent = dictionary! { "T" => s("P"), "Kids" => vec![Object::Reference(f)], "AA" => dictionary! { "K" => dictionary! { "S" => "Launch" } } };
            let r = root(d);
            d.get_dictionary_mut(r).unwrap().set("AcroForm", dictionary! { "Fields" => vec![Object::Dictionary(parent)], "NeedAppearances" => true });
        }),
        ("y09_page_aa_multi", |d| set_page(d, "AA", dictionary! { "O" => dictionary! { "S" => "Launch" }, "C" => dictionary! { "S" => "Movie" } }.into())),
        ("y10_annot_A_AA_markup", |d| {
            let mut a = annot(d, "Square", Some(4), true);
            a.set("A", dictionary! { "S" => "Launch" });
            a.set("AA", dictionary! { "E" => dictionary! { "S" => "Movie" } });
            add_annot(d, a);
        }),
        ("y11_cropbox_inherited", |d| {
            let p = page(d);
            let parent = d.get_dictionary(p).unwrap().get(b"Parent").unwrap().as_reference().unwrap();
            d.get_dictionary_mut(parent).unwrap().set("CropBox", rect(0, 0, 1, 1));
            d.get_dictionary_mut(parent).unwrap().set("ArtBox", rect(0, 0, 1, 1));
        }),
        ("y12_filespec_in_names", |d| {
            let ef = helger_kaltblut::pdf::embedded_files_root(d).unwrap();
            let fs = helger_kaltblut::pdf::name_tree_node(d, ef).0[0].1.as_reference().unwrap();
            let fsd = d.get_dictionary_mut(fs).unwrap();
            fsd.remove(b"UF");
            fsd.remove(b"AFRelationship");
        }),
        ("z01_everything", |d| {
            let a = annot(d, "Foo", None, false);
            add_annot(d, a);
            let mut l = annot(d, "Link", Some(4), false);
            l.set("A", dictionary! { "S" => "JavaScript", "JS" => s("1") });
            add_annot(d, l);
            set_catalog(d, "AA", dictionary! { "WC" => dictionary! { "S" => "JavaScript", "JS" => s("1") } }.into());
            set_catalog(d, "NeedsRendering", true.into());
            set_page(d, "AA", dictionary! { "O" => dictionary! { "S" => "Launch" } }.into());
            page_resource(d, "ExtGState", "GSx", dictionary! { "TR" => "Identity", "BM" => "Foo" }.into());
            append_content(d, "q /GSx gs foo Q\n");
            let x = d.add_object(Stream::new(Dictionary::new(), b"<xdp/>".to_vec()));
            acroform(d, vec![], dictionary! { "XFA" => x, "NeedAppearances" => true });
            set_catalog(d, "OpenAction", dictionary! { "S" => "Named", "N" => "Print" }.into());
        }),
    ]
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let base = std::fs::read(&args[1]).unwrap();
    let out = std::path::Path::new(&args[2]);
    std::fs::create_dir_all(out).unwrap();
    for (name, edit) in variants() {
        let mut doc = Document::load_mem(&base).unwrap();
        edit(&mut doc);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        std::fs::write(out.join(format!("{name}.pdf")), bytes).unwrap();
    }
    // Raw edits after saving.
    let mut eof = base.clone();
    eof.extend_from_slice(b"\ntrailing garbage\n");
    std::fs::write(out.join("r01_post_eof.pdf"), eof).unwrap();
}
