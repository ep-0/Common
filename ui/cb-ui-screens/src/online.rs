//! What goes online, and the switch for it: the same on the welcome page and in Settings, where the sites can be chosen
//! too. The reading panels ask here whether it is off.

use cb_types::settings::{Settings, SettingsEdit};
use cb_types::{CoreEvent, SourceId};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::{
    App, Context, FontWeight, Global, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
};

use crate::set_status;

/// What is sent, as `cb_scholar::plan_retrieval` sends it: keywords and names the AI found, and one sentence it wrote.
/// Both the notes' own text and everything about private notes stay here.
const WHAT_GOES_ONLINE: &str = "Your notes, essays and dialogues stay on this PC, and the AI runs here. To find further \
reading, a few search words and one sentence on the topic go to Wikipedia, two encyclopedias of philosophy, OpenAlex and \
Open Library. For a note marked private (the lock where you write it) Common doesn't look online at all. A YouTube video \
comes from YouTube, which can see when you open it, when you watch it, and when Common starts with it open. The web pages \
and PDFs of a lesson come from their own sites in the same way.";

const OFFLINE: &str = "/network/offline";

/// A site as people know it: its name, what it is, and what the settings call it.
type Site = (&'static str, &'static str, &'static [SourceId]);

const SITES: [Site; 7] = [
    ("Wikipedia", "Overviews of almost anything", &[SourceId::Wikipedia]),
    ("Stanford Encyclopedia of Philosophy", "Long articles by philosophers", &[SourceId::Sep]),
    ("Internet Encyclopedia of Philosophy", "Shorter articles, easier to start with", &[SourceId::Iep]),
    ("OpenAlex", "Papers and books from universities", &[SourceId::OpenAlex, SourceId::OpenAlexSemantic]),
    ("Open Library", "Books", &[SourceId::OpenLibrary]),
    ("arXiv", "New papers on physics, mathematics and computing", &[SourceId::Arxiv]),
    ("Europe PMC", "Papers on medicine, biology and the brain", &[SourceId::EuropePmc]),
];

/// What the settings say, kept where every page can ask at once.
#[derive(Default)]
struct Now {
    /// `None` until it is known.
    offline: Option<bool>,
    sites: [bool; SITES.len()],
}

impl Global for Now {}

pub(crate) fn init(cx: &mut App) {
    let hub = cb_ui_kit::events::hub(cx);
    cx.subscribe(&hub, |_, ev, cx| {
        if let CoreEvent::SettingsChanged(s) = ev {
            take(s, cx);
        }
    })
    .detach();
    let settings = cb_ui_kit::core(cx).settings();
    cx.spawn(async move |cx| {
        if let Ok(s) = settings.await {
            cx.update(|cx| {
                if cx.default_global::<Now>().offline.is_none() {
                    take(&s, cx);
                }
            });
        }
    })
    .detach();
}

fn take(s: &Settings, cx: &mut App) {
    let on = |id: &SourceId| s.network.sources.get(id).is_some_and(|t| t.enabled);
    let sites = SITES.map(|(_, _, ids)| ids.iter().any(on));
    let was = cx.default_global::<Now>().offline;
    cx.set_global(Now { offline: Some(s.network.offline), sites });
    if was != Some(s.network.offline) {
        // The reading panels say it.
        cx.refresh_windows();
    }
}

/// Whether it is known if Offline mode is on. Nothing goes online of its own accord before that.
pub fn is_known(cx: &App) -> bool {
    cx.try_global::<Now>().is_some_and(|n| n.offline.is_some())
}

/// Offline mode is on: nothing is sent, and nothing is looked up.
pub fn is_offline(cx: &App) -> bool {
    cx.try_global::<Now>().is_some_and(|n| n.offline == Some(true))
}

/// Turns Offline mode on or off, and then does `after`.
pub(crate) fn set_offline(
    offline: bool,
    after: impl FnOnce(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    save(SettingsEdit::set(OFFLINE, offline.into()), after, window, cx);
}

fn save(edit: SettingsEdit, after: impl FnOnce(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) {
    let saved = cb_ui_kit::core(cx).update_settings(edit);
    window
        .spawn(cx, async move |cx| {
            let saved = saved.await;
            cx.update(|window, cx| match saved {
                Ok(_) => after(window, cx),
                Err(e) => set_status(window, cx, format!("Couldn't save the setting: {}", e.title)),
            })
            .ok();
        })
        .detach();
}

/// In place of readings while Offline mode is on. `after` is done once it is off.
pub(crate) fn offline_note(after: impl Fn(&mut Window, &mut App) + Clone + 'static) -> gpui_kit::Div {
    div().flex().flex_row().gap(px(8.)).child(shell::muted("Offline mode is on.")).child(
        shell::pressable(div().id("turn-offline-off"), Role::Button, "Turn off Offline mode")
            .text_size(px(12.5))
            .text_color(c(colors::ACCENT))
            .hover(|s| s.underline())
            .child("Turn off")
            .on_click(move |_, window, cx| set_offline(false, after.clone(), window, cx)),
    )
}

/// The sentences and the switch, and in Settings the sites.
pub struct Online {
    sites: bool,
    /// What a site is stands under its name.
    pub(crate) narrow: bool,
    _sub: Subscription,
}

impl Online {
    pub fn new(sites: bool, cx: &mut Context<Self>) -> Self {
        Online { sites, narrow: false, _sub: cx.observe_global::<Now>(|_, cx| cx.notify()) }
    }
}

impl Render for Online {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.try_global::<Now>();
        let online = now.is_some_and(|n| n.offline == Some(false));
        let on = now.map(|n| n.sites).unwrap_or_default();
        let sites = SITES.into_iter().zip(on).map(|((name, about, ids), on)| {
            let site = div().flex();
            let site = if self.narrow { site.flex_col() } else { site.flex_row().items_center().gap(px(8.)) };
            let check = Checkbox::new(name).label(name).accessibility_label(format!("{name}: {about}")).checked(on);
            let about = shell::muted(about).min_w_0();
            site.child(check.on_change(move |on: &bool, window, cx| {
                save(SettingsEdit::sources(ids, *on), |_, _| {}, window, cx);
            }))
            .child(if self.narrow { about.pl(px(24.)) } else { about })
        });
        let sites: Vec<_> = if self.sites && online { sites.collect() } else { Vec::new() };
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(self.sites.then(|| {
                div().font_weight(FontWeight::MEDIUM).text_color(c(colors::TEXT)).child("Further reading")
            }))
            .child(shell::muted(WHAT_GOES_ONLINE).line_height(px(19.)))
            .child(
                Checkbox::new("look-online")
                    .label("Look for further reading online")
                    .checked(online)
                    .on_change(|on: &bool, window, cx| set_offline(!on, |_, _| {}, window, cx)),
            )
            .children((!sites.is_empty()).then(|| {
                div().pl(px(24.)).flex().flex_col().gap(px(8.)).children(sites)
            }))
    }
}
