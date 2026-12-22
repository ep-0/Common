//! How essays look and what typing does in them: the font, text size and line width chosen in Settings, the marks put in
//! while typing, and the line kept in the middle. One state, which every open essay and the preview of earlier versions
//! follows.

use cb_types::CoreEvent;
use cb_types::settings::{EditorSettings, SettingsEdit};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_richtext::{PageLook, RichTextView};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FontWeight, Global, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
};

use crate::set_status;
use crate::settings::{choice, choices};
use crate::toggle::Toggle;

/// The fonts offered, each with its name and whether every Windows has it. The first comes with the app.
const FONTS: [(&str, &str, bool); 8] = [
    ("Source Serif", "Source Serif 4", true),
    ("Georgia", "Georgia", true),
    ("Cambria", "Cambria", true),
    ("Palatino", "Palatino Linotype", true),
    ("Segoe UI", "Segoe UI", true),
    ("Constantia", "Constantia", false),
    ("Garamond", "Garamond", false),
    ("EB Garamond", "EB Garamond", false),
];
const SIZES: [(&str, f32); 4] = [("Small", 15.), ("Normal", 17.), ("Large", 19.), ("Larger", 21.5)];
/// In characters.
const WIDTHS: [(&str, u32); 3] = [("Narrow", 62), ("Normal", 75), ("Wide", 92)];

/// The width of a line of 75 characters in letters of the normal size.
const NORMAL_WIDTH: f32 = 604.;

const SAMPLE: [&str; 2] =
    ["Take one grain away and it is still a heap.", "Nobody has ever found the grain that made it one."];

struct Look {
    settings: EditorSettings,
    /// The font that is there for the one in the settings.
    font: SharedString,
}

struct Shared(Entity<Look>);
impl Global for Shared {}

/// Follows the settings from now on.
pub(crate) fn init(cx: &mut App) {
    let shared = cx.new(|cx: &mut Context<Look>| {
        cb_ui_kit::events::subscribe(cx, |s: &mut Look, ev, cx| {
            if let CoreEvent::SettingsChanged(settings) = ev {
                s.turn(settings.editor.clone(), cx);
            }
        })
        .detach();
        let settings = cb_ui_kit::core(cx).settings();
        cx.spawn(async move |this, cx| {
            if let Ok(settings) = settings.await {
                this.update(cx, |s: &mut Look, cx| s.turn(settings.editor, cx)).ok();
            }
        })
        .detach();
        Look { settings: EditorSettings::default(), font: cb_ui_kit::families(cx).prose }
    });
    cx.set_global(Shared(shared));
}

impl Look {
    fn turn(&mut self, settings: EditorSettings, cx: &mut Context<Self>) {
        if self.settings == settings {
            return;
        }
        if self.settings.font_family != settings.font_family {
            // The one that comes with the app also stands in for a font that was uninstalled.
            let wanted = &settings.font_family;
            let there = *wanted != FONTS[0].1 && is_there(wanted, &cx.text_system().all_font_names());
            self.font = if there { wanted.clone().into() } else { cb_ui_kit::families(cx).prose };
        }
        self.settings = settings;
        cx.notify();
    }

    fn apply(&self, editor: &Entity<RichTextView>, cx: &mut App) {
        let s = &self.settings;
        let measure = NORMAL_WIDTH * s.measure_chars as f32 / WIDTHS[1].1 as f32;
        let look = PageLook { font: self.font.clone(), size: s.font_size, measure };
        editor.update(cx, |v, cx| {
            v.smart_punctuation = s.smart_punctuation;
            if v.dim_inactive != s.dim_other_paragraphs {
                v.dim_inactive = s.dim_other_paragraphs;
                cx.notify();
            }
            v.set_look(look, cx);
        });
    }
}

fn is_there(font: &str, installed: &[String]) -> bool {
    FONTS.iter().any(|(_, name, always)| *always && *name == font) || installed.iter().any(|n| n == font)
}

/// Gives `editor` the look of essays, now and whenever it changes.
pub(crate) fn follow<T: 'static>(editor: &Entity<RichTextView>, cx: &mut Context<T>) -> Subscription {
    let shared = cx.global::<Shared>().0.clone();
    shared.update(cx, |s, cx| s.apply(editor, cx));
    let editor = editor.clone();
    cx.observe(&shared, move |_, shared, cx| shared.update(cx, |s, cx| s.apply(&editor, cx)))
}

/// How essays look, for other pages that are there to be read.
pub(crate) fn look(cx: &App) -> PageLook {
    let shared = cx.global::<Shared>().0.read(cx);
    let s = &shared.settings;
    let measure = NORMAL_WIDTH * s.measure_chars as f32 / WIDTHS[1].1 as f32;
    PageLook { font: shared.font.clone(), size: s.font_size, measure }
}

/// Draws a page again whenever that changes.
pub(crate) fn drawn_again<T: 'static>(cx: &mut Context<T>) -> Subscription {
    let shared = cx.global::<Shared>().0.clone();
    cx.observe(&shared, |_, _, cx| cx.notify())
}

/// Whether focus mode keeps the line one writes in the middle of the screen.
pub(crate) fn keeps_the_middle(cx: &App) -> bool {
    cx.try_global::<Shared>().is_some_and(|s| s.0.read(cx).settings.typewriter)
}

/// Whether paragraphs other than the one being written are dimmed.
pub(crate) fn dims_other_paragraphs(cx: &App) -> bool {
    cx.try_global::<Shared>().is_some_and(|s| s.0.read(cx).settings.dim_other_paragraphs)
}

/// Turns dimming of other paragraphs on or off, for good.
pub(crate) fn toggle_dim_other_paragraphs(window: &mut Window, cx: &mut App) {
    let on = !dims_other_paragraphs(cx);
    if let Some(shared) = cx.try_global::<Shared>().map(|s| s.0.clone()) {
        shared.update(cx, |l, cx| {
            let mut next = l.settings.clone();
            next.dim_other_paragraphs = on;
            l.turn(next, cx);
        });
    }
    set_status(
        window,
        cx,
        if on { "Dimming other paragraphs" } else { "Showing all paragraphs clearly" },
    );
    let saved = cb_ui_kit::core(cx).update_settings(SettingsEdit::set("/editor/dim_other_paragraphs", on.into()));
    window
        .spawn(cx, async move |cx| {
            if let Err(e) = saved.await {
                cx.update(|window, cx| set_status(window, cx, format!("Couldn't save the setting: {}", e.title))).ok();
            }
        })
        .detach();
}

/// Settings, Writing: the group about essays.
pub struct EssayLookPage {
    look: Entity<Look>,
    fonts: Vec<(&'static str, &'static str)>,
    pub marks: Entity<Toggle>,
    pub middle: Entity<Toggle>,
    pub dim_other: Entity<Toggle>,
    _sub: Subscription,
}

impl EssayLookPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let look = cx.global::<Shared>().0.clone();
        let sub = cx.observe(&look, |_, _, cx| cx.notify());
        let installed = cx.text_system().all_font_names();
        let fonts = FONTS.iter().filter(|(_, name, _)| is_there(name, &installed)).map(|(label, name, _)| (*label, *name));
        EssayLookPage {
            look,
            fonts: fonts.collect(),
            marks: cx.new(|cx| {
                Toggle::new(
                    "Curly quotation marks and proper dashes",
                    "Straight quotes, -- and ... change as you type. Backspace right after gives back what you typed.",
                    "/editor/smart_punctuation",
                    |s| s.editor.smart_punctuation,
                    cx,
                )
            }),
            middle: cx.new(|cx| {
                Toggle::new(
                    "Keep the line you write in the middle of the screen",
                    "In focus mode, F11.",
                    "/editor/typewriter",
                    |s| s.editor.typewriter,
                    cx,
                )
            }),
            dim_other: cx.new(|cx| {
                Toggle::new(
                    "Dim other paragraphs while writing",
                    "Keeps the paragraph you are writing in full contrast (Ctrl+Shift+D).",
                    "/editor/dim_other_paragraphs",
                    |s| s.editor.dim_other_paragraphs,
                    cx,
                )
            }),
            _sub: sub,
        }
    }

    /// Saves a choice. Essays follow when the core confirms it.
    pub fn set(&mut self, edit: SettingsEdit, window: &mut Window, cx: &mut Context<Self>) {
        let saved = cb_ui_kit::core(cx).update_settings(edit);
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            this.update_in(cx, |this, window, cx| match saved {
                Ok(s) => this.look.update(cx, |l, cx| l.turn(s.editor.clone(), cx)),
                Err(e) => set_status(window, cx, format!("Couldn't save the setting: {}", e.title)),
            })
            .ok();
        })
        .detach();
    }
}

impl Render for EssayLookPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.look.read(cx);
        let (now, font) = (look.settings.clone(), look.font.clone());
        let prose = cb_ui_kit::families(cx).prose;
        let fonts = self.fonts.iter().map(|&(label, name)| {
            let shown = if name == FONTS[0].1 { prose.clone() } else { name.into() };
            choice(label, "Font", now.font_family == name)
                .font_family(shown)
                .on_click(cx.listener(move |s, _, window, cx| {
                    s.set(SettingsEdit::set("/editor/font_family", name.into()), window, cx);
                }))
        });
        let fonts: Vec<_> = fonts.collect();
        let sizes = SIZES.map(|(label, size)| {
            choice(label, "Text size of essays", (now.font_size - size).abs() < 0.01).on_click(cx.listener(
                move |s, _, window, cx| s.set(SettingsEdit::set("/editor/font_size", size.into()), window, cx),
            ))
        });
        let widths = WIDTHS.map(|(label, chars)| {
            choice(label, "Line width", now.measure_chars == chars).on_click(cx.listener(
                move |s, _, window, cx| s.set(SettingsEdit::set("/editor/measure_chars", chars.into()), window, cx),
            ))
        });
        let sample = shell::card()
            .px(px(20.))
            .py(px(14.))
            .overflow_hidden()
            .font_family(font)
            .text_size(px(now.font_size))
            .line_height(px(now.font_size * 30. / 17.))
            .text_color(c(colors::TEXT_BODY))
            .children(SAMPLE.map(|line| div().truncate().child(line)));
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(c(colors::TEXT_STRONG)).child("Essays"))
            .child(choices("Font", fonts))
            .child(choices("Text size", sizes.into()))
            .child(choices("Line width", widths.into()))
            .child(sample)
            .child(self.marks.clone())
            .child(self.middle.clone())
            .child(self.dim_other.clone())
    }
}
