//! Embedded fonts (docs/research/fonts/FONTS.md): Inter for the UI, Source Serif 4 for prose.

use std::borrow::Cow;

use gpui_kit::{App, SharedString};

pub const UI_SANS: &str = "Inter";
pub const PROSE_SERIF: &str = "Source Serif 4";
pub const UI_FALLBACK: &str = "Segoe UI";
pub const PROSE_FALLBACK: &str = "Georgia";
pub const MONO: &str = "Cascadia Mono";

static EMBEDDED: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/Inter[opsz,wght].ttf"),
    include_bytes!("../assets/fonts/SourceSerif4[opsz,wght].ttf"),
    include_bytes!("../assets/fonts/SourceSerif4-Italic[opsz,wght].ttf"),
];

/// License texts to show in Settings > About (OFL 1.1 §2).
pub const LICENSES: [(&str, &str); 2] = [
    ("Inter", include_str!("../assets/fonts/OFL-Inter.txt")),
    ("Source Serif 4", include_str!("../assets/fonts/OFL-SourceSerif4.txt")),
];

#[derive(Clone, Debug)]
pub struct Families {
    pub ui: SharedString,
    pub prose: SharedString,
    pub mono: SharedString,
}

impl Default for Families {
    fn default() -> Self {
        Families { ui: UI_FALLBACK.into(), prose: PROSE_FALLBACK.into(), mono: MONO.into() }
    }
}

/// Registers the embedded fonts. Call once, before the first window lays out text.
pub fn install(cx: &mut App) -> Families {
    let fonts = EMBEDDED.iter().map(|b| Cow::Borrowed(*b)).collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("cb-ui-kit: embedded fonts failed to load, using system fonts: {e:#}");
    }
    let names = cx.text_system().all_font_names();
    let pick = |want: &'static str, fallback: &'static str| -> SharedString {
        if names.iter().any(|n| n == want) { want.into() } else { fallback.into() }
    };
    Families { ui: pick(UI_SANS, UI_FALLBACK), prose: pick(PROSE_SERIF, PROSE_FALLBACK), mono: MONO.into() }
}
