use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The texts of the window in the other languages. The first column is what the `.slint` files say.
const TEXTS: &str = "lang/window.tsv";

fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent-light".into())
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles)
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .with_bundled_translations(translations());
    // A test program looks for things on the screen.
    let config = config.with_debug_info(std::env::var_os("CARGO_FEATURE_DRIVE").is_some());
    slint_build::compile_with_config("ui/app.slint", config).expect("the user interface did not compile");

    // About names the compiler: "rustc 1.95.0 (…)".
    let told = Command::new(std::env::var_os("RUSTC").expect("Cargo names it")).arg("--version").output().expect("the compiler did not run");
    let version = String::from_utf8_lossy(&told.stdout).split(' ').nth(1).unwrap_or_default().to_string();
    println!("cargo::rustc-env=FAKT_RUST={version}");

    #[cfg(windows)]
    describe_the_file();
}

/// What Windows shows of the file itself: its icon in Explorer, its name in the Task Manager, its version.
#[cfg(windows)]
fn describe_the_file() {
    const ICON: &str = "../../packaging/assets/Fakt-utils.ico";
    const PRODUCT: &str = "../fakt-core/Cargo.toml";
    println!("cargo::rerun-if-changed={ICON}\ncargo::rerun-if-changed={PRODUCT}");
    let manifest = std::fs::read_to_string(PRODUCT).expect("fakt-core is beside this crate");
    let version = manifest.lines().find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"')).expect("it has a version");
    let number = version.split(['-', '+']).next().unwrap_or_default().replace('.', ",");
    let icon = std::fs::canonicalize(ICON).expect("the icon is there");
    let icon = icon.to_str().expect("the path is text").trim_start_matches(r"\\?\").replace('\\', "/");
    let about = [
        ("CompanyName", "Fakt-utils"),
        ("FileDescription", "Fakt-utils"),
        ("FileVersion", version),
        ("LegalCopyright", "Copyright Le Minh Duc"),
        ("ProductName", "Fakt-utils"),
        ("ProductVersion", version),
    ];
    let about: String = about.iter().map(|(key, value)| format!("VALUE \"{key}\", \"{value}\"\n")).collect();
    // 0x4: a program; 0x409, 1200: English in Unicode.
    let script = format!(
        "1 ICON \"{icon}\"\n1 VERSIONINFO\nFILEVERSION {number},0\nPRODUCTVERSION {number},0\nFILEOS 0x4\nFILETYPE 0x1\nBEGIN\n\
         BLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"040904B0\"\nBEGIN\n{about}END\nEND\n\
         BLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x409, 1200\nEND\nEND\n"
    );
    let file = Path::new(&std::env::var_os("OUT_DIR").expect("Cargo names it")).join("file.rc");
    std::fs::write(&file, script).expect("the output folder can be written to");
    embed_resource::compile(&file, embed_resource::NONE).manifest_required().expect("the resource compiler of the Windows SDK did not run");
}

/// Writes the table as the files Slint takes translations from, one for each language, and gives their folder.
fn translations() -> PathBuf {
    println!("cargo::rerun-if-changed={TEXTS}");
    let table = std::fs::read_to_string(TEXTS).expect("the table of texts is there");
    // The shortcuts have a Mac's Command key: English has a file too there, for the texts that name one.
    let is_mac = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos");
    let on_mac = |text: &str| text.replace("Ctrl+", "Cmd+").replace("Strg+", "Cmd+");
    let mut rows = table.lines().map(|line| line.split('\t').collect::<Vec<_>>());
    let languages = rows.next().expect("the table has a head");
    let folder = Path::new(&std::env::var_os("OUT_DIR").expect("Cargo names it")).join("lang");
    let rows: Vec<Vec<&str>> = rows.collect();
    for (column, language) in languages.iter().enumerate().skip(if is_mac { 0 } else { 1 }) {
        // French has the singular for 0 too.
        let one = if *language == "fr" { "n > 1" } else { "n != 1" };
        let mut po = format!("msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\"Plural-Forms: nplurals=2; plural=({one});\\n\"\n");
        for row in &rows {
            assert_eq!(row.len(), languages.len(), "{row:?}");
            let named = on_mac(row[column]);
            let its = if is_mac { named.as_str() } else { row[column] };
            let its = if column == 0 { its.split_once(" => ").map_or(its, |(_, text)| text) } else { its };
            // "verb => Edit": one English word can be two in other languages.
            let (context, english) = row[0].split_once(" => ").map_or((None, row[0]), |(context, text)| (Some(context), text));
            if let Some(context) = context {
                let _ = write!(po, "\nmsgctxt \"{context}\"");
            }
            let quoted = |text: &str| format!("\"{}\"", text.replace('"', "\\\""));
            // "{n} error | {n} errors": for one, and for more.
            let _ = match (english.split_once(" | "), its.split_once(" | ")) {
                (Some((one, many)), Some((its_one, its_many))) => {
                    writeln!(po, "\nmsgid {}\nmsgid_plural {}\nmsgstr[0] {}\nmsgstr[1] {}", quoted(one), quoted(many), quoted(its_one), quoted(its_many))
                }
                (None, None) => writeln!(po, "\nmsgid {}\nmsgstr {}", quoted(english), quoted(its)),
                _ => panic!("one of these has no plural: {row:?}"),
            };
        }
        let folder = folder.join(language).join("LC_MESSAGES");
        std::fs::create_dir_all(&folder).expect("the output folder can be written to");
        std::fs::write(folder.join("fakt-slint.po"), po).expect("the output folder can be written to");
    }
    folder
}
