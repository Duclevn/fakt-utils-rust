use std::process::Command;

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-light".into()).embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    // A test program looks for things on the screen.
    let config = config.with_debug_info(std::env::var_os("CARGO_FEATURE_DRIVE").is_some());
    slint_build::compile_with_config("ui/app.slint", config).expect("the user interface did not compile");

    // About names the compiler: "rustc 1.95.0 (…)".
    let told = Command::new(std::env::var_os("RUSTC").expect("Cargo names it")).arg("--version").output().expect("the compiler did not run");
    let version = String::from_utf8_lossy(&told.stdout).split(' ').nth(1).unwrap_or_default().to_string();
    println!("cargo::rustc-env=FAKT_RUST={version}");
}
