//! The look of the app: the colour tokens every screen paints with, in a dark and a light value, the theme for the
//! gpui-kit components, and the text size. [`apply`] switches both while the app runs.
//!
//! Painting goes through [`c`] and [`px`], so one setting changes every screen at once.

use std::cell::Cell;

use cb_types::settings::{ThemeChoice, UiSettings};
use gpui_kit::component::scroll::{ScrollbarMode, ScrollbarStyles};
use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Global, Hsla, Pixels, WindowAppearance, rgb, rgba};

pub const DARK_JSON: &str = include_str!("../assets/themes/studio-dark.json");
pub const LIGHT_JSON: &str = include_str!("../assets/themes/studio-light.json");
pub const DARK_NAME: &str = "Studio Dark";
pub const LIGHT_NAME: &str = "Studio Light";

/// A colour by its role, as 0xRRGGBB in the dark and the light look. Use [`c`] to paint with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub dark: u32,
    pub light: u32,
}

const fn t(dark: u32, light: u32) -> Token {
    Token { dark, light }
}

/// The colour tokens (dark values: docs/design/studio-tokens.json).
pub mod colors {
    use super::{Token, t};

    /// Behind everything: sidebar, title strip, status bar.
    pub const APP_BG: Token = t(0x0C0D10, 0xF3F3F6);
    /// The page.
    pub const PANEL: Token = t(0x131418, 0xFFFFFF);
    /// The side panel next to the page.
    pub const RIGHT_PANEL: Token = t(0x101115, 0xFAFAFC);
    /// Cards, dialogs and menus.
    pub const POPOVER: Token = t(0x17181C, 0xFFFFFF);
    /// The version list inside a dialog.
    pub const WELL: Token = t(0x141519, 0xF7F7FA);
    pub const BORDER: Token = t(0x1F2026, 0xE3E3E9);
    /// Lines inside dialogs and around text boxes.
    pub const BORDER_STRONG: Token = t(0x26272D, 0xD9D9E1);
    pub const HOVER: Token = t(0x1A1B20, 0xECECF1);
    /// The bar that shows how far something is scrolled, and the same under the mouse.
    pub const SCROLL: Token = t(0x464751, 0xB6B6C1);
    pub const SCROLL_HOVER: Token = t(0x72737F, 0x82828E);
    /// The selected row of a list.
    pub const SELECTED: Token = t(0x1F1F35, 0xE9E8FC);
    /// The bar at the edge of the selected row.
    pub const SELECTED_BAR: Token = t(0x7B79FF, 0x5E5CE6);
    /// The chosen segment of a switcher.
    pub const SEGMENT: Token = t(0x2A2B31, 0xE4E4EB);
    pub const TAG: Token = t(0x1D1E23, 0xEFEFF4);
    pub const TEXT: Token = t(0xECECEF, 0x1E1E23);
    pub const TEXT_STRONG: Token = t(0xF2F2F4, 0x111115);
    /// Longer running text.
    pub const TEXT_BODY: Token = t(0xD4D4DA, 0x2C2C33);
    pub const TEXT_NAV: Token = t(0xB4B4BD, 0x484852);
    pub const TEXT_MUTED: Token = t(0x8C8C96, 0x63636E);
    pub const TEXT_STATUS: Token = t(0x9A9AA4, 0x5A5A65);
    pub const ACCENT: Token = t(0xA5A3FF, 0x4A48C4);
    pub const PRIMARY: Token = t(0x5250D8, 0x5250D8);
    pub const BRAND: Token = t(0x5E5CE6, 0x5E5CE6);
    /// Text and icons on `BRAND`.
    pub const ON_BRAND: Token = t(0xFFFFFF, 0xFFFFFF);
    pub const OK: Token = t(0x3FB984, 0x14704A);
    pub const WARN: Token = t(0xD9A441, 0x8A5A00);
    pub const ERROR: Token = t(0xEC6A63, 0xC0322A);
    pub const CLOSE_HOVER: Token = t(0xC42B1C, 0xC42B1C);
}

thread_local! {
    // gpui renders on one thread; a thread-local keeps painting a plain function call (and keeps tests apart).
    static LIGHT: Cell<bool> = const { Cell::new(false) };
    static SCALE: Cell<f32> = const { Cell::new(1.0) };
}

/// True while the light look is on.
pub fn is_light() -> bool {
    LIGHT.get()
}

/// How much larger than normal everything is drawn (Settings, Text size).
pub fn scale() -> f32 {
    SCALE.get()
}

/// A token as a colour in the current look.
pub fn c(token: Token) -> Hsla {
    rgb(if is_light() { token.light } else { token.dark }).into()
}

/// The shade over the page behind a dialog.
pub fn scrim() -> Hsla {
    rgba(if is_light() { 0x1A1A2248 } else { 0x040407B8 }).into()
}

/// A length that grows with the text size. Every screen uses this instead of gpui's own `px`.
pub fn px(v: f32) -> Pixels {
    gpui_kit::px(v * scale())
}

/// The choices last passed to [`apply`].
#[derive(Clone, Copy, PartialEq)]
struct Look {
    theme: ThemeChoice,
    scale: f32,
}
impl Global for Look {}

/// Loads both Studio themes and switches to the dark one.
pub fn install(cx: &mut App) -> Result<(), String> {
    for json in [DARK_JSON, LIGHT_JSON] {
        ThemeRegistry::global_mut(cx).load_themes_from_str(json).map_err(|e| format!("{e:#}"))?;
    }
    let named = |cx: &App, name: &str| {
        ThemeRegistry::global(cx)
            .themes()
            .iter()
            .find(|(n, _)| n.as_ref() == name)
            .map(|(_, c)| c.clone())
            .ok_or_else(|| format!("theme {name:?} not found"))
    };
    let (dark, light) = (named(cx, DARK_NAME)?, named(cx, LIGHT_NAME)?);
    let theme = Theme::global_mut(cx);
    theme.dark_theme = dark;
    theme.light_theme = light;
    set_look(Look { theme: ThemeChoice::Dark, scale: 1.0 }, cx);
    Ok(())
}

/// Switches the running app to the theme and text size in `ui`. Does nothing when neither changed.
pub fn apply(ui: &UiSettings, cx: &mut App) {
    let scale = if ui.ui_scale.is_finite() { ui.ui_scale.clamp(0.8, 1.6) } else { 1.0 };
    let look = Look { theme: ui.theme, scale };
    if cx.try_global::<Look>() != Some(&look) {
        set_look(look, cx);
    }
}

/// Windows switched between light and dark: follow it when the user asked for that.
pub fn system_changed(cx: &mut App) {
    if let Some(look) = cx.try_global::<Look>().copied().filter(|l| l.theme == ThemeChoice::System) {
        set_look(look, cx);
    }
}

fn set_look(look: Look, cx: &mut App) {
    let light = match look.theme {
        ThemeChoice::Dark => false,
        ThemeChoice::Light => true,
        ThemeChoice::System => {
            matches!(cx.window_appearance(), WindowAppearance::Light | WindowAppearance::VibrantLight)
        }
    };
    LIGHT.set(light);
    SCALE.set(look.scale);
    cx.set_global(look);
    Theme::change(if light { ThemeMode::Light } else { ThemeMode::Dark }, None, cx);
    // The components size themselves in rems; the kit sets the rem to this every frame.
    Theme::update(cx, |theme| {
        theme.font_size = gpui_kit::px(16. * look.scale);
        // Windows hides them until the mouse is there; then nothing shows that there is more.
        theme.scrollbar_mode = ScrollbarMode::Always;
    });
    let bar = gpui_kit::base::Theme::global_mut(cx);
    bar.scrollbar = bar.scrollbar.clone().with_styles(scroll_bar());
    cx.refresh_windows();
}

/// A thin bar without a track, which gets wider under the mouse.
fn scroll_bar() -> ScrollbarStyles {
    ScrollbarStyles::default()
        .track(|bar| bar.width(px(12.)))
        .thumb(|thumb| thumb.bg(c(colors::SCROLL)).width(px(6.)).inset(px(2.)).radius(px(3.)).min_length(px(36.)))
        .thumb_hover(|thumb| thumb.bg(c(colors::SCROLL_HOVER)).width(px(8.)).radius(px(4.)))
        .thumb_active(|thumb| thumb.bg(c(colors::SCROLL_HOVER)).width(px(8.)).radius(px(4.)))
}

#[cfg(test)]
mod tests {
    use super::{Token, colors};

    /// WCAG 2 contrast ratio of two 0xRRGGBB colours.
    fn contrast(a: u32, b: u32) -> f64 {
        let lum = |hex: u32| {
            let ch = |shift: u32| {
                let v = f64::from((hex >> shift) & 0xFF) / 255.0;
                if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
        };
        let (a, b) = (lum(a), lum(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_in_both_looks() {
        let texts: [(&str, Token); 10] = [
            ("text", colors::TEXT),
            ("strong", colors::TEXT_STRONG),
            ("body", colors::TEXT_BODY),
            ("nav", colors::TEXT_NAV),
            ("muted", colors::TEXT_MUTED),
            ("status", colors::TEXT_STATUS),
            ("accent", colors::ACCENT),
            ("ok", colors::OK),
            ("warn", colors::WARN),
            ("error", colors::ERROR),
        ];
        let grounds: [(&str, Token); 7] = [
            ("app", colors::APP_BG),
            ("panel", colors::PANEL),
            ("side", colors::RIGHT_PANEL),
            ("popover", colors::POPOVER),
            ("well", colors::WELL),
            ("hover", colors::HOVER),
            ("selected", colors::SELECTED),
        ];
        let mut bad = Vec::new();
        for (tn, text) in texts {
            for (gn, ground) in grounds {
                for (look, t, g) in [("dark", text.dark, ground.dark), ("light", text.light, ground.light)] {
                    let r = contrast(t, g);
                    if r < 4.5 {
                        bad.push(format!("{look}: {tn} on {gn} is {r:.2}"));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "below 4.5:1\n{}", bad.join("\n"));
        assert!(contrast(colors::ON_BRAND.light, colors::BRAND.light) >= 4.5);
        assert!(contrast(colors::ON_BRAND.dark, colors::PRIMARY.dark) >= 4.5);
    }

    #[test]
    fn the_scroll_bar_is_seen_on_every_ground() {
        for ground in [colors::APP_BG, colors::PANEL, colors::RIGHT_PANEL, colors::POPOVER, colors::WELL] {
            for (bar, least) in [(colors::SCROLL, 1.8), (colors::SCROLL_HOVER, 3.)] {
                for (bar, ground) in [(bar.dark, ground.dark), (bar.light, ground.light)] {
                    let r = contrast(bar, ground);
                    assert!(r >= least, "{bar:06X} on {ground:06X} is {r:.2}");
                }
            }
        }
    }
}
