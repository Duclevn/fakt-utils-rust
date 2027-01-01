//! Builds the embedded rule data of helger-phive-rules.
//!
//! Input: a registry dump written by `port-java-to-rust/helger-phive-rules/tools/DumpRegistry.java`
//! (every VES that phive-rules registers, with its executors), and a folder holding the unpacked
//! `external/` and `schemas/` resources of the phive-rules jars and the schema jars they depend on.
//!
//! Output: `data/frames/*.zst` (the rule files, zstd-compressed, grouped so that the versions of one
//! rule set share a frame) and `src/generated.rs` (the registry and the file index).

use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

type Res<T> = Result<T, String>;

struct Ves {
    group: String,
    artifact: String,
    version: String,
    name: String,
    deprecated: bool,
    valid_from: Option<(u16, u8, u8)>,
    executors: Vec<Exec>,
    partials: BTreeMap<usize, (String, BTreeMap<String, String>)>,
}

enum Exec {
    Xsd { resource: String, files: Vec<String> },
    Schematron { resource: String, levels: Vec<(String, String)>, prerequisite: Option<(String, Vec<(String, String)>)> },
}

pub fn run(registry: &Path, tree: &Path, crate_dir: &Path) -> Res<()> {
    let text = fs::read_to_string(registry).map_err(|e| format!("{}: {e}", registry.display()))?;
    let json: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let schemas = SchemaTree::scan(tree)?;

    let mut all = Vec::new();
    for v in json.as_array().ok_or("registry: expected an array")? {
        let id = v["id"].as_str().ok_or("registry: id")?;
        let mut parts = id.splitn(3, ':');
        let (group, artifact, version) = (parts.next().unwrap(), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let mut executors = Vec::new();
        let mut partials = BTreeMap::new();
        for e in v["executors"].as_array().ok_or("registry: executors")? {
            let resource = e["resource"].as_str().unwrap_or_default().to_string();
            let path = resource.trim_start_matches('/').to_string();
            if !tree.join(&path).is_file() {
                return Err(format!("{id}: {path} is not in {}", tree.display()));
            }
            if let Some(xpath) = e["partial"].as_str() {
                let bindings = serde_json::from_value(e["bindings"].clone()).map_err(|e| format!("{id}: {e}"))?;
                partials.insert(executors.len(), (xpath.to_string(), bindings));
            }
            match e["type"].as_str() {
                Some("xsd") => executors.push(Exec::Xsd { files: schemas.closure(&path)?, resource }),
                Some("schematron-xslt2") => executors.push(Exec::Schematron {
                    resource,
                    levels: custom_levels(e["customErrors"].as_str().unwrap_or("{}")),
                    prerequisite: e["prerequisite"].as_str().map(prerequisite),
                }),
                other => return Err(format!("{id}: executor type {other:?} is not supported")),
            }
        }
        all.push(Ves {
            group: group.into(),
            artifact: artifact.into(),
            version: version.into(),
            name: v["name"].as_str().unwrap_or_default().into(),
            deprecated: v["deprecated"].as_bool().unwrap_or(false),
            valid_from: v["validFrom"].as_str().and_then(date),
            executors,
            partials,
        });
    }

    // Frames: the Schematron files of one rule set (all its versions, newest first, so that the
    // default version is found near the start), and the schemas of one family. A file goes into
    // the first frame that names it.
    let mut frames: Vec<(String, Vec<String>)> = Vec::new();
    let mut placed: HashSet<String> = HashSet::new();
    let mut by_artifact: BTreeMap<(String, String), Vec<&Ves>> = BTreeMap::new();
    for v in &all {
        by_artifact.entry((v.group.clone(), v.artifact.clone())).or_default().push(v);
    }
    for ((g, a), mut list) in by_artifact {
        list.sort_by(|x, y| version_cmp(&y.version, &x.version));
        let mut files = Vec::new();
        for v in list {
            for e in &v.executors {
                if let Exec::Schematron { resource, .. } = e {
                    let path = resource.trim_start_matches('/').to_string();
                    for f in std::iter::once(path.clone()).chain(document_refs(tree, &path)?) {
                        if placed.insert(f.clone()) {
                            files.push(f);
                        }
                    }
                }
            }
        }
        if !files.is_empty() {
            frames.push((format!("{g}:{a}"), files));
        }
    }
    let mut xsd_groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for v in &all {
        for e in &v.executors {
            if let Exec::Xsd { files, .. } = e {
                for f in files {
                    if placed.insert(f.clone()) {
                        let family = f.split('/').take(if f.starts_with("external/") { 3 } else { 1 }).collect::<Vec<_>>().join("/");
                        xsd_groups.entry(family).or_default().push(f.clone());
                    }
                }
            }
        }
    }
    frames.extend(xsd_groups);

    let frame_dir = crate_dir.join("data/frames");
    let _ = fs::remove_dir_all(&frame_dir);
    fs::create_dir_all(&frame_dir).map_err(|e| e.to_string())?;
    let mut index: Vec<(String, usize, usize, usize)> = Vec::new();
    let (mut raw_total, mut packed_total) = (0usize, 0usize);
    for (n, (_, files)) in frames.iter().enumerate() {
        let mut raw = Vec::new();
        for f in files {
            let bytes = fs::read(tree.join(f)).map_err(|e| format!("{f}: {e}"))?;
            index.push((f.clone(), n, raw.len(), bytes.len()));
            raw.extend_from_slice(&bytes);
        }
        let packed = zstd::bulk::compress(&raw, 19).map_err(|e| e.to_string())?;
        raw_total += raw.len();
        packed_total += packed.len();
        fs::write(frame_dir.join(format!("{n:03}.zst")), packed).map_err(|e| e.to_string())?;
    }
    index.sort();
    let file_no: HashMap<&str, usize> = index.iter().enumerate().map(|(i, f)| (f.0.as_str(), i)).collect();

    let mut out = String::from("// @generated by `cargo xtask rules-pack`; do not edit.\n// Source: phive-rules ");
    out += &format!("registry dump with {} rule sets, {} files in {} frames.\n\n", all.len(), index.len(), frames.len());
    out += "use crate::{Executor, FileEntry, Level, Prerequisite, VesDef};\n\n";
    out += "pub(crate) static FRAMES: &[&[u8]] = &[\n";
    for n in 0..frames.len() {
        writeln!(out, "    include_bytes!(\"../data/frames/{n:03}.zst\"),").unwrap();
    }
    out += "];\n\n/// Sorted by path.\npub(crate) static FILES: &[FileEntry] = &[\n";
    for (p, frame, offset, len) in &index {
        writeln!(out, "    FileEntry {{ path: {p:?}, frame: {frame}, offset: {offset}, len: {len} }},").unwrap();
    }
    out += "];\n\npub(crate) static VES: &[VesDef] = &[\n";
    for v in &all {
        writeln!(
            out,
            "    VesDef {{ group: {:?}, artifact: {:?}, version: {:?}, name: {:?}, deprecated: {}, valid_from: {}, executors: &[",
            v.group,
            v.artifact,
            v.version,
            v.name,
            v.deprecated,
            match v.valid_from {
                Some((y, m, d)) => format!("Some(({y}, {m}, {d}))"),
                None => "None".into(),
            }
        )
        .unwrap();
        for (index, e) in v.executors.iter().enumerate() {
            out += "        ";
            let partial = v.partials.get(&index);
            if let Some((xpath, bindings)) = partial {
                let ns: Vec<_> = bindings.iter().map(|(p, u)| format!("({p:?}, {u:?})")).collect();
                write!(out, "Executor::Partial {{ selector: Prerequisite {{ xpath: {xpath:?}, namespaces: &[{}] }}, inner: &", ns.join(", ")).unwrap();
            }
            match e {
                Exec::Xsd { resource, files } => {
                    let nos: Vec<String> = files.iter().map(|f| file_no[f.as_str()].to_string()).collect();
                    write!(out, "Executor::Xsd {{ resource: {resource:?}, files: &[{}] }}", nos.join(", ")).unwrap();
                }
                Exec::Schematron { resource, levels, prerequisite } => {
                    let lv: Vec<String> = levels.iter().map(|(id, l)| format!("({id:?}, Level::{l})")).collect();
                    let pre = match prerequisite {
                        None => "None".to_string(),
                        Some((xpath, ns)) => {
                            let ns: Vec<String> = ns.iter().map(|(p, u)| format!("({p:?}, {u:?})")).collect();
                            format!("Some(Prerequisite {{ xpath: {xpath:?}, namespaces: &[{}] }})", ns.join(", "))
                        }
                    };
                    write!(out, "Executor::Schematron {{ resource: {resource:?}, levels: &[{}], prerequisite: {pre} }}", lv.join(", ")).unwrap();
                }
            }
            out += if partial.is_some() { " },\n" } else { ",\n" };
        }
        out += "    ] },\n";
    }
    out += "];\n";
    fs::create_dir_all(crate_dir.join("src")).map_err(|e| e.to_string())?;
    fs::write(crate_dir.join("src/generated.rs"), out).map_err(|e| e.to_string())?;
    eprintln!("{} rule sets; {} files, {raw_total} bytes, packed into {} frames of {packed_total} bytes", all.len(), index.len(), frames.len());
    Ok(())
}

/// `{BR-CL-21=[ErrorLevel=WARN], ...}` (a Java map's toString) as (id, level) pairs, sorted.
fn custom_levels(s: &str) -> Vec<(String, String)> {
    let mut v = Vec::new();
    for part in s.trim_matches(|c| c == '{' || c == '}').split("], ") {
        if let Some((id, rest)) = part.split_once("=[ErrorLevel=") {
            let level = match rest.trim_end_matches(']') {
                "SUCCESS" => "Success",
                "INFO" => "Info",
                "WARN" => "Warn",
                "ERROR" => "Error",
                _ => "FatalError",
            };
            v.push((id.trim().to_string(), level.to_string()));
        }
    }
    v.sort();
    v
}

/// `[XPath=...; NamespaceContext=[...: Prefix2NS={p=uri, ...}; ...]]` as the XPath and its namespaces.
fn prerequisite(s: &str) -> (String, Vec<(String, String)>) {
    let body = s.strip_prefix("[XPath=").unwrap_or(s);
    let (xpath, rest) = body.split_once("; NamespaceContext=").unwrap_or((body, ""));
    let mut ns = Vec::new();
    if let Some(start) = rest.find("Prefix2NS={") {
        let list = &rest[start + 11..];
        let list = &list[..list.find('}').unwrap_or(list.len())];
        for pair in list.split(", ") {
            if let Some((p, u)) = pair.split_once('=') {
                ns.push((p.to_string(), u.to_string()));
            }
        }
    }
    ns.sort();
    (xpath.to_string(), ns)
}

fn date(s: &str) -> Option<(u16, u8, u8)> {
    let d = s.get(..10)?;
    Some((d[..4].parse().ok()?, d[5..7].parse().ok()?, d[8..10].parse().ok()?))
}

/// Helger's version order: numeric major.minor.micro, then the qualifier, none first.
fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn key(v: &str) -> ([u64; 3], Option<String>) {
        let mut nums = [0u64; 3];
        let mut rest = v;
        for n in nums.iter_mut() {
            let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            *n = rest[..end].parse().unwrap_or(0);
            rest = &rest[end..];
            match rest.strip_prefix('.') {
                Some(r) if r.starts_with(|c: char| c.is_ascii_digit()) => rest = r,
                _ => break,
            }
        }
        let q = rest.trim_start_matches(['.', '-']);
        (nums, (!q.is_empty()).then(|| q.to_string()))
    }
    key(a).cmp(&key(b))
}

/// Documents an XSLT opens with document('...') or doc('...'), as paths in the tree.
fn document_refs(tree: &Path, xslt: &str) -> Res<Vec<String>> {
    let text = fs::read_to_string(tree.join(xslt)).map_err(|e| format!("{xslt}: {e}"))?;
    let dir = Path::new(xslt).parent().unwrap_or(Path::new(""));
    let mut out = Vec::new();
    for marker in ["document(", "doc("] {
        let mut s = text.as_str();
        while let Some(i) = s.find(marker) {
            s = &s[i + marker.len()..];
            let q = s.chars().next();
            if let Some(q @ ('\'' | '"')) = q
                && let Some(end) = s[1..].find(q)
            {
                let name = &s[1..1 + end];
                let p = normalize(&dir.join(name));
                if tree.join(&p).is_file() && !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    Ok(out)
}

fn normalize(p: &Path) -> String {
    let mut parts: Vec<&str> = Vec::new();
    // Joined on Windows, a path has both kinds of slashes.
    for c in p.to_str().unwrap_or_default().split(['/', '\\']) {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    parts.join("/")
}

/// Every schema document in the tree, by target namespace, to follow imports that name none.
struct SchemaTree {
    root: PathBuf,
    by_namespace: HashMap<String, Vec<String>>,
}

const XS: &str = "http://www.w3.org/2001/XMLSchema";

impl SchemaTree {
    fn scan(root: &Path) -> Res<Self> {
        let mut by_namespace: HashMap<String, Vec<String>> = HashMap::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for e in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
                let p = e.map_err(|e| e.to_string())?.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "xsd") {
                    let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                    let text = fs::read_to_string(&p).map_err(|e| format!("{rel}: {e}"))?;
                    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
                    if let Ok(doc) = roxmltree::Document::parse_with_options(&text, opts) {
                        let tns = doc.root_element().attribute("targetNamespace").unwrap_or_default().to_string();
                        by_namespace.entry(tns).or_default().push(rel);
                    }
                }
            }
        }
        for v in by_namespace.values_mut() {
            v.sort();
        }
        Ok(SchemaTree { root: root.to_path_buf(), by_namespace })
    }

    /// The schema documents `main` needs: those its imports and includes name, followed
    /// transitively. An import without a usable location takes the one document of that namespace
    /// in the shared schema jars (`schemas/`), as phive's schema providers do, or those beside `main`, which KSeF
    /// hands over as a list.
    fn closure(&self, main: &str) -> Res<Vec<String>> {
        let mut seen: Vec<String> = Vec::new();
        let mut todo = vec![main.to_string()];
        while let Some(p) = todo.pop() {
            if seen.contains(&p) {
                continue;
            }
            let text = fs::read_to_string(self.root.join(&p)).map_err(|e| format!("{p}: {e}"))?;
            let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
            let doc = roxmltree::Document::parse_with_options(&text, opts).map_err(|e| format!("{p}: {e}"))?;
            seen.push(p.clone());
            let dir = Path::new(&p).parent().unwrap_or(Path::new("")).to_path_buf();
            for c in doc.root_element().children().filter(|c| c.tag_name().namespace() == Some(XS)) {
                let kind = c.tag_name().name();
                if !matches!(kind, "import" | "include" | "redefine") {
                    continue;
                }
                let local =
                    c.attribute("schemaLocation").filter(|l| !l.contains("://")).map(|l| normalize(&dir.join(l))).filter(|l| self.root.join(l).is_file());
                if let Some(l) = local {
                    todo.push(l);
                } else if kind == "import" {
                    let ns = c.attribute("namespace").unwrap_or_default();
                    let documents = self.by_namespace.get(ns).map_or(&[][..], Vec::as_slice);
                    let shared: Vec<&String> = documents.iter().filter(|f| f.starts_with("schemas/")).collect();
                    let beside: Vec<&String> = documents.iter().filter(|f| Path::new(f).parent() == Some(&dir)).collect();
                    match (shared.as_slice(), beside.as_slice()) {
                        ([one], _) => todo.push((*one).clone()),
                        ([], [_, ..]) => todo.extend(beside.into_iter().cloned()),
                        _ => return Err(format!("{p}: cannot resolve the import of namespace {ns}")),
                    }
                } else {
                    return Err(format!("{p}: cannot resolve {kind} {:?}", c.attribute("schemaLocation")));
                }
            }
        }
        Ok(seen)
    }
}
