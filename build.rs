use std::hash::{DefaultHasher, Hash, Hasher};

#[path = "src/mix.rs"]
mod mix;

/// Writes `LIBRETRV_FILES` for `src/hidden.rs`, mixed.
fn hide_files() {
    println!("cargo:rerun-if-env-changed=LIBRETRV_FILES");
    println!("cargo:rerun-if-changed=src/mix.rs");
    let files = std::env::var("LIBRETRV_FILES").unwrap_or_default();
    let files = files.trim().trim_end_matches('/');
    assert!(
        files.is_empty() || files.starts_with("https://"),
        "LIBRETRV_FILES is no https address"
    );
    let mut seed = DefaultHasher::new();
    files.hash(&mut seed);
    let seed = seed.finish();
    let mixed = mix::mix(seed, files.as_bytes());
    let text = format!("const SEED: u64 = {seed:#x};\nconst MIXED: &[u8] = &{mixed:?};\n");
    let to = std::env::var_os("OUT_DIR").expect("cargo names a folder");
    std::fs::write(std::path::Path::new(&to).join("files.rs"), text).expect("it can be written to");
}

fn main() {
    hide_files();
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-env-changed=LIBRETRV_SERVER");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resources = winresource::WindowsResource::new();
    resources.set_icon("assets/icon.ico");
    resources.set("ProductName", "LibreTRV Launcher");
    resources.set("FileDescription", "LibreTRV Launcher");
    resources.set("OriginalFilename", "LibreTRV-Launcher.exe");
    resources.compile().expect("the Windows resources compile");
}
