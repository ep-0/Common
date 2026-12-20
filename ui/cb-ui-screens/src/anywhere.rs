//! Writing down a thought from any program: the capture box in a small window of its own, and the shortcut that opens
//! it, as Settings shows and changes it. The app registers the shortcut with Windows and opens the window.

use std::rc::Rc;

use cb_types::settings::{Settings, SettingsEdit};
use cb_types::{CoreEvent, Shortcut};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Global, InteractiveElement as _, IntoElement, KeyBinding, KeystrokeEvent,
    ParentElement as _, Render, Styled as _, Subscription, Window, actions, div,
};

use crate::toggle::Toggle;
use crate::{CaptureOverlay, set_status};

actions!(capture_window, [CloseWindow, NextControl, PreviousControl]);

const CONTEXT: &str = "CaptureWindow";

/// The size of the window at the normal text size. It gets higher when the text needs it.
pub const WINDOW_SIZE: (f32, f32) = (688., 232.);

pub(crate) fn keymap() -> Vec<KeyBinding> {
    let mut keys = vec![KeyBinding::new("escape", CloseWindow, Some(CONTEXT))];
    // A text box would indent.
    for context in [CONTEXT, "CaptureWindow > Input"] {
        keys.push(KeyBinding::new("tab", NextControl, Some(context)));
        keys.push(KeyBinding::new("shift-tab", PreviousControl, Some(context)));
    }
    keys
}

/// What the window over another program shows.
pub struct CaptureWindow {
    pub overlay: Entity<CaptureOverlay>,
    close: Rc<dyn Fn(&mut Window, &mut App)>,
}

impl CaptureWindow {
    /// What is selected in the program the person was in.
    pub fn bring_in(&mut self, selected: &cb_text::passage::Selected, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay.update(cx, |o, cx| o.bring_in(selected, window, cx));
    }

    /// `close` closes the window; what is typed in it stays for the next box.
    pub fn new(close: Rc<dyn Fn(&mut Window, &mut App)>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let overlay = cx.new(|cx| CaptureOverlay::in_window(Rc::clone(&close), window, cx));
        let focus = overlay.read(cx).focus(cx);
        window.focus(&focus, cx);
        CaptureWindow { overlay, close }
    }
}

impl Render for CaptureWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("capture-window")
            .key_context(CONTEXT)
            .size_full()
            .bg(c(colors::POPOVER))
            .font_family(cb_ui_kit::families(cx).ui.clone())
            .text_size(px(13.))
            .text_color(c(colors::TEXT))
            .on_action(cx.listener(|w, _: &CloseWindow, window, cx| Rc::clone(&w.close)(window, cx)))
            .on_action(|_: &NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousControl, window, cx| window.focus_prev(cx))
            .child(self.overlay.clone())
    }
}

/// What Windows said about the shortcut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShortcutState {
    /// Nothing yet, or it is turned off.
    #[default]
    Quiet,
    Works,
    /// Another program has it.
    Taken,
}

impl Global for ShortcutState {}

/// A new shortcut is being pressed in Settings.
#[derive(Default)]
struct Choosing(bool);

impl Global for Choosing {}

fn choosing(cx: &App) -> bool {
    cx.try_global::<Choosing>().is_some_and(|c| c.0)
}

/// The app tells what became of the shortcut.
pub fn set_shortcut_state(state: ShortcutState, cx: &mut App) {
    cx.set_global(state);
}

/// The shortcut was pressed while the main window was in front: the box opens over the page.
pub fn open_over_the_page(window: &mut Window, cx: &mut App) {
    // Unless it was meant for the picker below, where it stays as it is.
    if choosing(cx) {
        return cx.set_global(Choosing(false));
    }
    crate::with_workspace(window, cx, |ws, window, cx| ws.open(cb_ui_kit::Screen::Capture, window, cx));
}

/// Settings, Writing: the shortcut on or off, and which one.
pub struct ShortcutPicker {
    /// As the settings write it; `None` until they are loaded.
    pub now: Option<Option<String>>,
    /// What "on" goes back to.
    last: String,
    listening: Option<Subscription>,
    hint: Option<&'static str>,
    /// What is selected in the other program comes along.
    pub selection: Entity<Toggle>,
    _subs: Vec<Subscription>,
}

const FIELD: &str = "/capture/global_hotkey";

impl ShortcutPicker {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let subs = vec![
            cb_ui_kit::events::subscribe(cx, |this: &mut Self, ev, cx| {
                if let CoreEvent::SettingsChanged(s) = ev {
                    this.show(s, cx);
                }
            }),
            cx.observe_global::<ShortcutState>(|_, cx| cx.notify()),
            // The shortcut itself was pressed, which Windows does not pass on.
            cx.observe_global::<Choosing>(|this, cx| {
                if !choosing(cx) && this.listening.take().is_some() {
                    this.hint = None;
                    cx.notify();
                }
            }),
        ];
        let settings = cb_ui_kit::core(cx).settings();
        cx.spawn(async move |this, cx| {
            let Ok(s) = settings.await else { return };
            this.update(cx, |this, cx| {
                if this.now.is_none() {
                    this.show(&s, cx);
                }
            })
            .ok();
        })
        .detach();
        let last = Settings::default().capture.global_hotkey.unwrap_or_default();
        let selection = cx.new(|cx| {
            Toggle::new(
                "Bring in the text that is selected",
                "From a browser, a PDF or Word, with the page or the document it is from. The clipboard is left alone.",
                "/capture/bring_selection",
                |s| s.capture.bring_selection,
                cx,
            )
        });
        ShortcutPicker { now: None, last, listening: None, hint: None, selection, _subs: subs }
    }

    fn show(&mut self, s: &Settings, cx: &mut Context<Self>) {
        self.now = Some(s.capture.global_hotkey.clone());
        if let Some(on) = &s.capture.global_hotkey {
            self.last.clone_from(on);
        }
        cx.notify();
    }

    fn save(&mut self, to: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.stop(cx);
        let saved = cb_ui_kit::core(cx).update_settings(SettingsEdit::set(FIELD, to.into()));
        cx.spawn_in(window, async move |_, cx| {
            let Err(e) = saved.await else { return };
            cx.update(|window, cx| set_status(window, cx, format!("Couldn't save the setting: {}", e.title))).ok();
        })
        .detach();
    }

    /// Takes the next keys pressed as the new shortcut. Escape and Tab leave it as it is.
    pub fn listen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (me, here) = (cx.weak_entity(), window.window_handle());
        self.listening = Some(cx.intercept_keystrokes(move |ev, window, cx| {
            if window.window_handle() == here {
                me.update(cx, |this, cx| this.pressed(ev, window, cx)).ok();
            }
        }));
        self.hint = None;
        cx.set_global(Choosing(true));
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.listening = None;
        self.hint = None;
        if choosing(cx) {
            cx.set_global(Choosing(false));
        }
        cx.notify();
    }

    fn pressed(&mut self, ev: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, held) = (ev.keystroke.key.as_str(), ev.keystroke.modifiers);
        if key == "tab" {
            return self.stop(cx);
        }
        cx.stop_propagation();
        match Shortcut::new(held.control, held.alt, held.shift, held.platform, key) {
            _ if key == "escape" => self.stop(cx),
            Some(new) => self.save(Some(new.setting()), window, cx),
            None => {
                self.hint = Some("Hold two of Ctrl, Alt, Shift and the Windows key, and press a letter or a number.");
                cx.notify();
            }
        }
    }
}

impl Render for ShortcutPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.now.as_ref().is_some_and(Option::is_some);
        let name = Shortcut::parse(&self.last).map_or_else(|| self.last.clone(), |s| s.to_string());
        let taken = on && cx.try_global::<ShortcutState>() == Some(&ShortcutState::Taken);
        let listening = self.listening.is_some();
        let last = self.last.clone();
        let about = if taken {
            div().text_size(px(12.5)).text_color(c(colors::ERROR)).child(format!("Another program uses {name}. Choose another one."))
        } else {
            shell::muted("Opens a small box over the program you are in. Ctrl+Enter keeps the note, Escape closes the box.")
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                Checkbox::new("capture-anywhere")
                    .label("Write down a thought from any program")
                    .checked(on)
                    .on_change(cx.listener(move |this, on: &bool, window, cx| {
                        this.save(on.then(|| last.clone()), window, cx);
                    })),
            )
            .child(div().pl(px(24.)).child(about))
            .children(on.then(|| {
                div()
                    .pl(px(24.))
                    .pt(px(6.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(shell::kbd(if listening { "Press the new shortcut".to_owned() } else { name.clone() }))
                    .child(
                        Button::new("change-shortcut")
                            .label(if listening { "Cancel" } else { "Change" })
                            .accessibility_label(if listening {
                                "Keep the shortcut as it is".to_owned()
                            } else {
                                format!("Change the shortcut, now {name}")
                            })
                            .small()
                            .ghost()
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.listening.is_some() { this.stop(cx) } else { this.listen(window, cx) }
                            })),
                    )
            }))
            .children(self.hint.map(|hint| div().pl(px(24.)).child(shell::muted(hint))))
            .children(on.then(|| div().pl(px(24.)).pt(px(8.)).child(self.selection.clone())))
    }
}
