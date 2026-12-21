//! Spell check for all essays: one dictionary, read when the first essay opens, and whether it is on.

use cb_types::CoreEvent;
use cb_types::settings::SettingsEdit;
use cb_ui_richtext::{Dictionary, RichTextView};
use gpui_kit::{App, AppContext as _, Context, Entity, Global, Subscription, Window};

use crate::set_status;

pub(crate) struct Spelling {
    on: bool,
    dictionary: Option<Dictionary>,
    /// It is being read, or could not be.
    asked: bool,
}

struct Shared(Entity<Spelling>);
impl Global for Shared {}

/// Follows the setting from now on.
pub(crate) fn init(cx: &mut App) {
    let shared = cx.new(|cx: &mut Context<Spelling>| {
        cb_ui_kit::events::subscribe(cx, |s: &mut Spelling, ev, cx| {
            if let CoreEvent::SettingsChanged(settings) = ev {
                s.turn(settings.editor.spellcheck, cx);
            }
        })
        .detach();
        let settings = cb_ui_kit::core(cx).settings();
        cx.spawn(async move |this, cx| {
            if let Ok(settings) = settings.await {
                this.update(cx, |s: &mut Spelling, cx| s.turn(settings.editor.spellcheck, cx)).ok();
            }
        })
        .detach();
        Spelling { on: true, dictionary: None, asked: false }
    });
    cx.set_global(Shared(shared));
}

impl Spelling {
    fn turn(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.on != on {
            self.on = on;
            cx.notify();
        }
    }

    /// Reads the dictionary, once. Without it there is only no spell check.
    fn read(&mut self, cx: &mut Context<Self>) {
        if !self.on || std::mem::replace(&mut self.asked, true) {
            return;
        }
        let config = cb_ui_kit::core(cx).spell_config();
        cx.spawn(async move |this, cx| {
            let Ok(config) = config.await else { return };
            let load = async move { Dictionary::load(config.dictionary, config.user_dict) };
            match cx.background_spawn(load).await {
                Ok(dictionary) => {
                    this.update(cx, |s, cx| {
                        s.dictionary = Some(dictionary);
                        cx.notify();
                    })
                    .ok();
                }
                Err(e) => eprintln!("no spell check: {e}"),
            }
        })
        .detach();
    }

    fn apply(&mut self, editor: &Entity<RichTextView>, cx: &mut Context<Self>) {
        self.read(cx);
        let dictionary = self.dictionary.clone().filter(|_| self.on);
        if editor.read(cx).has_dictionary() != dictionary.is_some() {
            editor.update(cx, |v, cx| v.set_dictionary(dictionary, cx));
        }
    }
}

/// Checks the spelling in `editor` while that is on.
pub(crate) fn follow<T: 'static>(editor: &Entity<RichTextView>, cx: &mut Context<T>) -> Subscription {
    let shared = cx.global::<Shared>().0.clone();
    shared.update(cx, |s, cx| s.apply(editor, cx));
    let editor = editor.clone();
    cx.observe(&shared, move |_, shared, cx| shared.update(cx, |s, cx| s.apply(&editor, cx)))
}

/// The dictionary of the essays, once it was read.
pub(crate) fn dictionary(cx: &App) -> Option<Dictionary> {
    cx.try_global::<Shared>().and_then(|s| s.0.read(cx).dictionary.clone())
}

pub(crate) fn is_on(cx: &App) -> bool {
    cx.try_global::<Shared>().is_some_and(|s| s.0.read(cx).on)
}

pub(crate) fn toggle(window: &mut Window, cx: &mut App) {
    set(!is_on(cx), window, cx);
}

/// Turns spell check on or off, for good.
pub(crate) fn set(on: bool, window: &mut Window, cx: &mut App) {
    let shared = cx.global::<Shared>().0.clone();
    shared.update(cx, |s, cx| s.turn(on, cx));
    set_status(window, cx, if on { "Spell check is on" } else { "Spell check is off" });
    let saved = cb_ui_kit::core(cx).update_settings(SettingsEdit::set("/editor/spellcheck", on.into()));
    window
        .spawn(cx, async move |cx| {
            if let Err(e) = saved.await {
                cx.update(|window, cx| set_status(window, cx, format!("Couldn't save the setting: {}", e.title))).ok();
            }
        })
        .detach();
}
