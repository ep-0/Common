//! Citations in an essay: a reading cited in a footnote, the bibliography at the end, and the style they are written in.

use cb_types::settings::{Settings, SettingsEdit};
use cb_types::{Bibliography, CiteStyle, CoreEvent, Resource};
use gpui_kit::{Context, IntoElement, Render, StatefulInteractiveElement as _, Subscription, Window};

use crate::settings::{choice, choices};
use crate::{EssayScreen, set_status};

impl EssayScreen {
    /// Cites a reading from the side panel in a footnote at the caret.
    pub fn cite_reading(&mut self, reading: Resource, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.editor.read(cx).labels_before_caret();
        let cited = cb_ui_kit::core(cx).cite_reading(reading, before);
        cx.spawn_in(window, async move |this, cx| {
            let cited = cited.await;
            this.update_in(cx, |s, window, cx| match cited {
                Ok(text) => {
                    s.editor.update(cx, |v, cx| v.insert_at_caret(&text, window, cx));
                    s.uncover_text(cx);
                }
                Err(e) => set_status(window, cx, format!("Couldn't cite it: {}", e.title)),
            })
            .ok();
        })
        .detach();
    }

    /// Puts the works this essay cites at its end, or brings the list that is there up to date.
    pub fn add_bibliography(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.doc.is_none() && self.editor.read(cx).save_markdown().trim().is_empty() {
            return set_status(window, cx, NOTHING_CITED);
        }
        self.with_file(window, cx, |s, doc, window, cx| {
            let text = s.editor.read(cx).save_markdown();
            let made = cb_ui_kit::core(cx).bibliography(doc.id, text);
            cx.spawn_in(window, async move |this, cx| {
                let made = made.await;
                this.update_in(cx, |s, window, cx| match made {
                    Ok(b) => s.show_bibliography(b, window, cx),
                    Err(e) => set_status(window, cx, format!("Couldn't make the bibliography: {}", e.title)),
                })
                .ok();
            })
            .detach();
        });
    }

    fn show_bibliography(&mut self, b: Bibliography, window: &mut Window, cx: &mut Context<Self>) {
        let there = self.editor.read(cx).editor.bibliography().is_some();
        if b.works.is_empty() && !there {
            return set_status(window, cx, NOTHING_CITED);
        }
        let works = b.works.into_iter().map(|w| (w.text, w.known_by)).collect();
        let changed = self.editor.update(cx, |v, cx| v.set_bibliography(works, &b.written, window, cx));
        set_status(window, cx, match (there, changed) {
            (false, _) => "Bibliography added",
            (true, true) => "Bibliography updated",
            (true, false) => "The bibliography is up to date",
        });
    }
}

const NOTHING_CITED: &str = "Nothing is cited in this essay yet";

/// The styles offered, and what else counts as the first: in-text styles have no footnotes.
const STYLES: [(&str, &str, &[CiteStyle]); 3] = [
    ("Chicago", "chicago", &[CiteStyle::Chicago, CiteStyle::AuthorYear, CiteStyle::Pandoc]),
    ("MLA", "mla", &[CiteStyle::Mla]),
    ("APA", "apa", &[CiteStyle::Apa]),
];

/// The choice of citation style in Settings.
pub struct CitationStyle {
    /// `None` until the settings are loaded.
    style: Option<CiteStyle>,
    _sub: Subscription,
}

impl CitationStyle {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let sub = cb_ui_kit::events::subscribe(cx, |this: &mut Self, ev, cx| {
            if let CoreEvent::SettingsChanged(s) = ev {
                this.read(s, cx);
            }
        });
        let pending = cb_ui_kit::core(cx).settings();
        cx.spawn(async move |this, cx| {
            if let Ok(s) = pending.await {
                this.update(cx, |this, cx| this.read(&s, cx)).ok();
            }
        })
        .detach();
        CitationStyle { style: None, _sub: sub }
    }

    fn read(&mut self, s: &Settings, cx: &mut Context<Self>) {
        self.style = Some(s.editor.cite_style);
        cx.notify();
    }

    fn set(&mut self, style: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let saved = cb_ui_kit::core(cx).update_settings(SettingsEdit::set("/editor/cite_style", style.into()));
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            this.update_in(cx, |this, window, cx| match saved {
                Ok(s) => this.read(&s, cx),
                Err(e) => set_status(window, cx, format!("Couldn't save the setting: {}", e.title)),
            })
            .ok();
        })
        .detach();
    }
}

impl Render for CitationStyle {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let options = STYLES.map(|(label, value, is)| {
            choice(label, "Citations", self.style.is_some_and(|s| is.contains(&s)))
                .on_click(cx.listener(move |this, _, window, cx| this.set(value, window, cx)))
        });
        choices("Citations", options.into())
    }
}
