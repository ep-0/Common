//! Two unrelated notes set side by side so the author can see what sits between them. Part of the Common Book page.

use std::rc::Rc;

use cb_text::pair::{canonical_pair, pick_unrelated_pair};
use cb_types::{EntryId, EntryKind, EntryQuery, EntrySummary, Seed, Timestamp};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    App, Context, EntityId, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Render, Role, StatefulInteractiveElement as _, Styled as _, Task, Window, div,
};

use crate::essay::start_and_open;
use crate::{kind_icon, kind_name, relative_date};

type Close = Rc<dyn Fn(&mut Window, &mut App)>;
type OpenNote = Rc<dyn Fn(EntryId, &mut Window, &mut App)>;
type MakeEssay = Rc<dyn Fn(Vec<EntrySummary>, &mut Window, &mut App)>;

/// All unarchived notes are read, however old: `pick_unrelated_pair` takes a sample of them for each draw.
const POOL_FETCH: u32 = 20_000;

pub struct PairView {
    page: EntityId,
    focus: FocusHandle,
    close: Close,
    open_note: OpenNote,
    make_essay: MakeEssay,
    pool: Vec<EntrySummary>,
    loading: bool,
    shown: Option<(EntryId, EntryId)>,
    seen: Vec<(EntryId, EntryId)>,
    salt: u64,
    _load: Option<Task<()>>,
}

impl PairView {
    pub fn new(
        page: EntityId,
        focus: FocusHandle,
        initial: Vec<EntrySummary>,
        close: Close,
        open_note: OpenNote,
        make_essay: MakeEssay,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = PairView {
            page,
            focus,
            close,
            open_note,
            make_essay,
            pool: initial,
            loading: true,
            shown: None,
            seen: Vec::new(),
            salt: Timestamp::now().as_second().unsigned_abs(),
            _load: None,
        };
        if view.pool.len() >= 2 {
            view.draw(cx);
        }
        view.load_pool(cx);
        view
    }

    fn load_pool(&mut self, cx: &mut Context<Self>) {
        let q = EntryQuery { limit: POOL_FETCH, ..EntryQuery::default() };
        let pending = cb_ui_kit::core(cx).query_entries(q);
        self._load = Some(cx.spawn(async move |this, cx| {
            let items = pending.await.map(|page| page.items).unwrap_or_default();
            this.update(cx, |this, cx| {
                this.loading = false;
                if !items.is_empty() {
                    this.pool = items;
                }
                // Nothing was drawn yet, or one of the two is no longer there.
                if this.pair().is_none() {
                    this.draw(cx);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn draw(&mut self, cx: &mut Context<Self>) {
        self.salt = self.salt.wrapping_add(1);
        if let Some((a, b)) = pick_unrelated_pair(&self.pool, &self.seen, self.salt) {
            let (id_a, id_b) = (self.pool[a].id, self.pool[b].id);
            let key = canonical_pair(id_a, id_b);
            if self.seen.contains(&key) {
                self.seen.clear();
            }
            self.seen.push(key);
            self.shown = Some((id_a, id_b));
        } else {
            self.shown = None;
        }
        cx.notify();
    }

    /// The two notes that are shown.
    pub fn pair(&self) -> Option<(&EntrySummary, &EntrySummary)> {
        let (a, b) = self.shown?;
        let left = self.pool.iter().find(|e| e.id == a)?;
        let right = self.pool.iter().find(|e| e.id == b)?;
        Some((left, right))
    }

    pub(crate) fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.modifiers.modified() || ev.is_held {
            return;
        }
        match ev.keystroke.key.as_str() {
            "escape" => {
                (self.close)(window, cx);
                cx.stop_propagation();
            }
            "r" => {
                self.draw(cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    fn card(&self, ix: usize, e: &EntrySummary, now: Timestamp, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let prose = cb_ui_kit::families(cx).prose;
        let quote = matches!(e.kind, EntryKind::Quote | EntryKind::Excerpt);
        let id = e.id;
        let open = self.open_note.clone();
        let text = div()
            .font_family(prose)
            .text_size(px(if quote { 18. } else { 16.5 }))
            .line_height(px(27.))
            .text_color(c(colors::TEXT_STRONG))
            .child(e.display_text.clone());
        let text = if quote { text.italic() } else { text };
        let tags: Vec<_> = e
            .tags
            .iter()
            .take(4)
            .map(|t| {
                div()
                    .px(px(7.))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .bg(c(colors::TAG))
                    .text_size(px(11.5))
                    .text_color(c(colors::TEXT_MUTED))
                    .child(format!("#{}", t.name))
            })
            .collect();
        shell::pressable(
            div().id(("pair-card", ix)),
            Role::Button,
            // The whole note: its text on the card is not read out by itself.
            format!("Open {}: {}", kind_name(e.kind), e.display_text),
        )
        .flex_1()
        .min_w_0()
        .p(px(22.))
        .rounded(px(10.))
        .bg(c(colors::RIGHT_PANEL))
        .border_1()
        .border_color(c(colors::BORDER))
        .hover(|s| s.border_color(c(colors::TEXT_MUTED)))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(shell::icon(kind_icon(e.kind), 14., colors::TEXT_STATUS))
                .child(div().text_size(px(12.)).text_color(c(colors::TEXT_NAV)).child(kind_name(e.kind)))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(c(colors::TEXT_MUTED))
                        .child(format!("· {}", relative_date(e.created_at, now))),
                ),
        )
        .child(text)
        .children(
            e.author
                .clone()
                .filter(|a| !e.display_text.contains(a.as_str()))
                .map(|a| div().text_size(px(13.5)).text_color(c(colors::TEXT_STATUS)).child(format!("— {a}"))),
        )
        .children((!tags.is_empty()).then(|| div().pt(px(2.)).flex().flex_row().flex_wrap().gap(px(6.)).children(tags)))
        .on_click(move |_, window, cx| open(id, window, cx))
        .into_any_element()
    }
}

fn pair_seed(a: &EntrySummary, b: &EntrySummary) -> Seed {
    let format_one = |e: &EntrySummary| match &e.author {
        Some(author) if !e.display_text.contains(author.as_str()) => format!("{}\n— {author}", e.display_text),
        _ => e.display_text.clone(),
    };
    Seed::Text(format!("{}\n\n---\n\n{}", format_one(a), format_one(b)))
}

impl Render for PairView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = crate::page_width(self.page, window, cx);
        let stacked = wide < 680.;
        let close = self.close.clone();
        let now = Timestamp::now();
        let pair = self.pair().map(|(a, b)| (a.clone(), b.clone()));

        let body = match pair {
            Some((a, b)) => {
                let cards = if stacked {
                    div().flex().flex_col().gap(px(16.))
                } else {
                    div().flex().flex_row().items_stretch().gap(px(16.))
                }
                .child(self.card(0, &a, now, cx))
                .child(self.card(1, &b, now, cx));

                let make_essay = self.make_essay.clone();
                let (ea, eb) = (a.clone(), b.clone());
                let seed = pair_seed(&a, &b);

                div()
                    .w_full()
                    .max_w(px(900.))
                    .mx_auto()
                    .px(px(28.))
                    .py(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(shell::muted("Two notes from different corners of your Common Book. Click either to open it."))
                    .child(cards)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                Button::new("pair-essay")
                                    .icon(IconName::CornerDownLeft)
                                    .label("New essay from these")
                                    .small()
                                    .primary()
                                    .on_click(move |_, window, cx| make_essay(vec![ea.clone(), eb.clone()], window, cx)),
                            )
                            .child(
                                Button::new("pair-discuss")
                                    .icon(IconName::MessageCircle)
                                    .label("Discuss together")
                                    .small()
                                    .outline()
                                    .on_click(move |_, window, cx| start_and_open(seed.clone(), None, |_, _| {}, window, cx)),
                            )
                            .child(
                                Button::new("pair-another")
                                    .icon(IconName::RotateCcw)
                                    .label("Draw another")
                                    .tooltip("Draw two other notes (R)")
                                    .small()
                                    .ghost()
                                    .on_click(cx.listener(|p, _, _, cx| p.draw(cx))),
                            ),
                    )
                    .into_any_element()
            }
            None => div()
                .w_full()
                .max_w(px(640.))
                .mx_auto()
                .px(px(28.))
                .py(px(40.))
                .child(shell::muted(if self.loading {
                    "Looking through your Common Book…"
                } else {
                    "Keep at least two notes in your Common Book to set them side by side."
                }))
                .into_any_element(),
        };

        let close_btn = Button::new("pair-close")
            .icon(IconName::X)
            .label("Done")
            .tooltip("Back to Common Book (Esc)")
            .small()
            .ghost()
            .on_click(move |_, window, cx| close(window, cx));

        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .child(shell::page_header("Two notes together", close_btn))
            .child(cb_ui_kit::scrolls(div().id("pair-body").flex_1().min_h_0().child(body)))
    }
}
