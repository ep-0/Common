//! Settings, Local AI: related notes are matched by their words until a small extra model is there that matches them
//! by meaning. This says so and gets the model, only when asked. Getting it goes on when Settings is closed.

use cb_types::ModelRole;
use cb_ui_kit::shell;
use cb_ui_kit::theme::px;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Global, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Role, StatefulInteractiveElement as _, Styled as _, Task, Window, div,
};

/// The download size of the model the app comes set up for.
const USUAL: (&str, &str) = ("qwen3-embedding:0.6b", "640 MB");

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Nothing to say: the model is there or not wanted, or the AI is not running.
    Quiet,
    /// The model by this name can be got; `why` the last try failed.
    Missing { name: String, why: Option<String> },
    /// How much of it is there, in percent, once that is known.
    Getting { name: String, percent: Option<u64> },
    /// It was got just now.
    Got,
}

pub struct Meaning {
    pub state: State,
    _get: Option<Task<()>>,
}

struct Shared(Entity<Meaning>);

impl Global for Shared {}

impl Meaning {
    /// The one there is, so that a download outlives the page that shows it.
    pub fn shared(cx: &mut App) -> Entity<Self> {
        if let Some(s) = cx.try_global::<Shared>() {
            return s.0.clone();
        }
        let this = cx.new(|_| Meaning { state: State::Quiet, _get: None });
        cx.set_global(Shared(this.clone()));
        this
    }

    /// Looks whether the model is there.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, State::Getting { .. }) {
            return;
        }
        let core = cb_ui_kit::core(cx);
        let (settings, models) = (core.settings(), core.model_inventory());
        cx.spawn(async move |this, cx| {
            let wanted = settings.await.ok().and_then(|s| s.models.embedding).map(|e| e.name);
            let there = models.await.map(|all| {
                all.iter().any(|m| m.installed && (m.role == Some(ModelRole::Embedding) || Some(&m.name) == wanted.as_ref()))
            });
            this.update(cx, |this, cx| {
                let next = match (wanted, there) {
                    (Some(name), Ok(false)) => State::Missing { name, why: None },
                    _ => State::Quiet,
                };
                let said = matches!((&this.state, &next), (State::Getting { .. }, _) | (State::Got, State::Quiet));
                if !said {
                    this.state = next;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn get(&mut self, cx: &mut Context<Self>) {
        let State::Missing { name, .. } = &self.state else { return };
        let name = name.clone();
        let steps = cb_ui_kit::core(cx).pull_model(name.clone());
        self.state = State::Getting { name: name.clone(), percent: None };
        self._get = Some(cx.spawn(async move |this, cx| {
            // It comes in parts; the largest one is as good as all of it.
            let mut largest = 0;
            while let Some(p) = steps.next().await {
                let state = match (p.done, p.error) {
                    (_, Some(why)) => State::Missing { name: name.clone(), why: Some(why) },
                    (true, None) => State::Got,
                    (false, None) if p.total > 0 && p.total >= largest => {
                        largest = p.total;
                        State::Getting { name: name.clone(), percent: Some(p.completed * 100 / p.total) }
                    }
                    (false, None) => continue,
                };
                let over = !matches!(state, State::Getting { .. });
                let shown = this.update(cx, |this, cx| {
                    if this.state != state {
                        this.state = state;
                        cx.notify();
                    }
                });
                if over || shown.is_err() {
                    return;
                }
            }
            // It ended without a word.
            this.update(cx, |this, cx| {
                this.state = State::Missing { name, why: Some("The download stopped.".into()) };
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Stops getting it. What is there already is used when it is got later.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if let State::Getting { name, .. } = &self.state {
            self.state = State::Missing { name: name.clone(), why: None };
            self._get = None;
            cx.notify();
        }
    }
}

impl Render for Meaning {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut lines = Vec::new();
        let button = match &self.state {
            State::Quiet => return div(),
            State::Got => {
                lines.push("Related notes are matched by meaning from now on.".to_string());
                None
            }
            State::Missing { name, why } => {
                lines.push(
                    "Related notes are found by the words they share. Finding them by meaning needs a small extra model."
                        .to_string(),
                );
                lines.extend(why.as_ref().map(|w| format!("Couldn't get it: {w}")));
                let label = match USUAL {
                    (usual, size) if usual == name => format!("Get it (about {size})"),
                    _ => "Get it".to_string(),
                };
                let get = Button::new("get-meaning").label(label).small().outline();
                Some(get.on_click(cx.listener(|this, _, _, cx| this.get(cx))))
            }
            State::Getting { percent, .. } => {
                lines.push(match percent {
                    Some(p) => format!("Getting the extra model… {p}%"),
                    None => "Getting the extra model…".to_string(),
                });
                let stop = Button::new("stop-meaning").label("Stop").small().outline();
                Some(stop.on_click(cx.listener(|this, _, _, cx| this.stop(cx))))
            }
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .id("meaning")
                    .role(Role::Status)
                    .aria_label(lines.join(" "))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(lines.into_iter().map(shell::muted)),
            )
            .children(button)
    }
}
