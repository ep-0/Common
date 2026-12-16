//! Embeds the app icon (docs/design/brand/app.ico) as resource 1. A failure only prints a warning: the app still
//! builds, with the default icon.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let icon = manifest.join("../../docs/design/brand/app.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || !icon.exists() {
        return;
    }
    let Ok(out) = std::env::var("OUT_DIR") else {
        return;
    };
    let icon = icon.canonicalize().unwrap_or(icon);
    let icon = icon.display().to_string().replace("\\\\?\\", "").replace('\\', "/");
    let rc = PathBuf::from(out).join("app.rc");
    if std::fs::write(&rc, format!("1 ICON \"{icon}\"\n")).is_err() {
        println!("cargo:warning=could not write app.rc; building without the app icon");
        return;
    }
    if let Err(e) = embed_resource::compile(&rc, embed_resource::NONE).manifest_optional() {
        println!("cargo:warning=app icon not embedded: {e}");
    }
}
