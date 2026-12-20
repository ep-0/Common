//! Embeds the app icon (docs/design/brand/app.ico) as resource 1 and the version information Windows shows in the
//! file's properties, Task Manager and "Open with". A failure only prints a warning: the app still builds without them.

use std::path::PathBuf;

/// Keep in step with `cb_types::APP_NAME` (a build script cannot use it without building that crate twice).
const APP_NAME: &str = "Common";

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
    if std::fs::write(&rc, format!("1 ICON \"{icon}\"\n{}", version_info())).is_err() {
        println!("cargo:warning=could not write app.rc; building without the app icon");
        return;
    }
    if let Err(e) = embed_resource::compile(&rc, embed_resource::NONE).manifest_optional() {
        println!("cargo:warning=app icon not embedded: {e}");
    }
}

/// The `VERSIONINFO` resource (US English, Unicode).
fn version_info() -> String {
    let part = |key: &str| std::env::var(key).unwrap_or_else(|_| "0".into());
    let version = format!(
        "{},{},{},0",
        part("CARGO_PKG_VERSION_MAJOR"),
        part("CARGO_PKG_VERSION_MINOR"),
        part("CARGO_PKG_VERSION_PATCH")
    );
    let text = part("CARGO_PKG_VERSION");
    format!(
        "1 VERSIONINFO\nFILEVERSION {version}\nPRODUCTVERSION {version}\nFILEOS 0x40004\nFILETYPE 0x1\n\
         BEGIN\n  BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904B0\"\n    BEGIN\n\
         \x20     VALUE \"FileDescription\", \"{APP_NAME}\"\n      VALUE \"ProductName\", \"{APP_NAME}\"\n\
         \x20     VALUE \"OriginalFilename\", \"{APP_NAME}.exe\"\n      VALUE \"FileVersion\", \"{text}\"\n\
         \x20     VALUE \"ProductVersion\", \"{text}\"\n    END\n  END\n\
         \x20 BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x409, 1200\n  END\nEND\n"
    )
}
