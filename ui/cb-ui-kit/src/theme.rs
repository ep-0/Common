//! Studio Dark theme install (studio-dark.theme.json `_comment`) and the colour tokens the shell
//! paints itself.

use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Hsla, rgb};

pub const THEME_JSON: &str = include_str!("../assets/themes/studio-dark.json");
pub const THEME_NAME: &str = "Studio Dark";

/// Studio colour tokens (docs/design/studio-tokens.json), as 0xRRGGBB.
pub mod colors {
    pub const APP_BG: u32 = 0x0C0D10;
    pub const PANEL: u32 = 0x131418;
    pub const RIGHT_PANEL: u32 = 0x101115;
    pub const POPOVER: u32 = 0x17181C;
    pub const BORDER: u32 = 0x1F2026;
    pub const HOVER: u32 = 0x1A1B20;
    pub const TEXT: u32 = 0xECECEF;
    pub const TEXT_STRONG: u32 = 0xF2F2F4;
    pub const TEXT_NAV: u32 = 0xB4B4BD;
    pub const TEXT_MUTED: u32 = 0x8C8C96;
    pub const TEXT_STATUS: u32 = 0x9A9AA4;
    pub const ACCENT: u32 = 0xA5A3FF;
    pub const PRIMARY: u32 = 0x5250D8;
    pub const BRAND: u32 = 0x5E5CE6;
    pub const OK: u32 = 0x3FB984;
    pub const WARN: u32 = 0xD9A441;
    pub const ERROR: u32 = 0xE5534B;
    pub const CLOSE_HOVER: u32 = 0xC42B1C;
}

/// A token as a colour.
pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// Loads the Studio theme set and switches to Studio Dark.
pub fn install(cx: &mut App) -> Result<(), String> {
    ThemeRegistry::global_mut(cx).load_themes_from_str(THEME_JSON).map_err(|e| format!("{e:#}"))?;
    let config = ThemeRegistry::global(cx)
        .themes()
        .iter()
        .find(|(name, _)| name.as_ref() == THEME_NAME)
        .map(|(_, c)| c.clone())
        .ok_or_else(|| format!("theme {THEME_NAME:?} not found"))?;
    Theme::global_mut(cx).dark_theme = config;
    Theme::change(ThemeMode::Dark, None, cx);
    Ok(())
}
