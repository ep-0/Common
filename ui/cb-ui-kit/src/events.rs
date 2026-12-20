//! The UI event pump: the one `CoreApi::subscribe` consumer, re-broadcast inside gpui.
//!
//! `init` starts it. Views subscribe with `cb_ui_kit::events::subscribe(cx, |this, ev, cx| ..)` (or
//! `cx.subscribe(&cb_ui_kit::events::hub(cx), ..)`) and receive every `CoreEvent` on the main thread.
//! A settings change also switches the look (`theme::apply`).
//! TODO(prototype): coalescing per view.

use cb_types::{CoreEvent, SystemStatus};
use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Global, Subscription};

/// Re-emits core events; also keeps the latest `SystemStatus` for late subscribers.
#[derive(Default)]
pub struct CoreEvents {
    pub last_status: Option<SystemStatus>,
    /// Number of events pumped so far (tests, diagnostics).
    pub pumped: u64,
}

impl EventEmitter<CoreEvent> for CoreEvents {}

struct Hub(Entity<CoreEvents>);
impl Global for Hub {}

/// The hub entity. Creates an idle one if the pump was not started (unit tests without `init`).
pub fn hub(cx: &mut App) -> Entity<CoreEvents> {
    if let Some(h) = cx.try_global::<Hub>() {
        return h.0.clone();
    }
    let h = cx.new(|_| CoreEvents::default());
    cx.set_global(Hub(h.clone()));
    h
}

/// Subscribes the calling view to every core event.
pub fn subscribe<T: 'static>(
    cx: &mut Context<T>,
    mut f: impl FnMut(&mut T, &CoreEvent, &mut Context<T>) + 'static,
) -> Subscription {
    let h = hub(cx);
    cx.subscribe(&h, move |this, _, ev, cx| f(this, ev, cx))
}

/// Starts pumping `core.subscribe()` into the hub (called once by `init`).
pub(crate) fn start_pump(cx: &mut App) {
    let core = crate::core(cx);
    let stream = core.subscribe();
    let weak = hub(cx).downgrade();
    cx.spawn(async move |cx| {
        while let Some(ev) = stream.next().await {
            let alive = weak.update(cx, |h, cx| {
                if let CoreEvent::System(s) = &ev {
                    h.last_status = Some(s.clone());
                }
                if let CoreEvent::SettingsChanged(s) = &ev {
                    crate::theme::apply(&s.ui, cx);
                }
                h.pumped += 1;
                cx.emit(ev);
            });
            if alive.is_err() {
                break;
            }
        }
    })
    .detach();
}
