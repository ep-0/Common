//! Questions and objections about the draft, under the box that asks about a section: what a critical reader would ask
//! about its reasoning. It never writes a word of the essay.

use std::collections::HashSet;

use cb_richtext::{BlockId, Selection};
use cb_types::{BesideKind, CoreEvent, CritiqueComment, DocId, JobId, Seed};
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{WorkingLine, Workspace, shell};
use cb_ui_richtext::RichTextView;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Task, WeakEntity, Window, div,
};

use super::passages::{self, Words};
use super::{EssayScreen, Saying, start_saying};

/// At most so many questions about a section, and about an essay.
const PER_SECTION: usize = 3;
const PER_ESSAY: usize = 8;
/// A quote is shown up to this many characters.
const SHOWN: usize = 72;

/// A question about a passage.
pub struct Point {
    /// The exact words it is about, as they were read.
    pub quote: String,
    pub question: String,
    /// The paragraph they were in.
    block: BlockId,
    /// Whether the essay still says that.
    pub stands: bool,
}

pub struct Critic {
    essay: WeakEntity<EssayScreen>,
    editor: Entity<RichTextView>,
    pub points: Vec<Point>,
    /// What was dismissed is not asked about again.
    dismissed: HashSet<String>,
    reading: Option<Reading>,
    /// What there is to say where nothing was found or it could not be read.
    pub said: Option<SharedString>,
    _told: gpui_kit::Subscription,
}

/// A part is being read. It stops when this is dropped.
struct Reading {
    /// What the core calls the reading of this part.
    job: JobId,
    /// Names the part, and shows how long it has been read.
    line: Entity<WorkingLine>,
    _parts: Task<()>,
}

impl Critic {
    pub(super) fn new(essay: WeakEntity<EssayScreen>, editor: Entity<RichTextView>, cx: &mut Context<Self>) -> Self {
        let told = cb_ui_kit::events::subscribe(cx, |critic: &mut Critic, ev, cx| {
            if let (CoreEvent::Working { job, now }, Some(r)) = (ev, &critic.reading)
                && *job == r.job
            {
                r.line.update(cx, |line, cx| line.tell(*now, cx));
            }
        });
        Critic { essay, editor, points: Vec::new(), dismissed: HashSet::new(), reading: None, said: None, _told: told }
    }

    /// Its part of the side panel was opened, or the text changed while it is open.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.points.is_empty() {
            return;
        }
        let words = Words::of_all(&self.editor.read(cx).editor.doc);
        for p in &mut self.points {
            p.stands = words.find(&p.quote, p.block).is_some();
        }
        cx.notify();
    }

    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// The line that names the part that is being read.
    pub fn working(&self) -> Option<&Entity<WorkingLine>> {
        self.reading.as_ref().map(|r| &r.line)
    }

    /// Reads the section the caret is in, or the whole essay, one part after the other.
    pub fn read(&mut self, whole: bool, cx: &mut Context<Self>) {
        self.reading = None;
        self.said = None;
        cx.notify();
        if let Some(note) = Workspace::global(cx).and_then(|ws| ws.read(cx).ai_note()) {
            self.said = Some(format!("{note}, so nothing can be read. See Local AI in Settings.").into());
            return;
        }
        let editor = &self.editor.read(cx).editor;
        let (parts, most) = if whole {
            (passages::sections(&editor.doc), PER_ESSAY)
        } else {
            (passages::section(&editor.doc, editor.selection().head.block), PER_SECTION)
        };
        let parts: Vec<_> = parts.into_iter().map(|p| (reading(p.name.as_deref()), p.words(&editor.doc))).collect();
        let Some(first) = parts.first().map(|(name, _)| name.clone()) else {
            self.said = Some("There is too little text to read yet.".into());
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            let (count, mut left) = (parts.len(), most);
            for (ix, (name, words)) in parts.into_iter().enumerate() {
                // One at a time: what is asked for elsewhere goes in between.
                let asked = this.update(cx, |c, cx| {
                    let job = JobId::new();
                    if let Some(r) = &mut c.reading {
                        r.job = job;
                        r.line.update(cx, |line, cx| line.begin(name, cx));
                    }
                    cb_ui_kit::core(cx).critique_passage(words.text.clone(), 0, None, job)
                });
                let Ok(asked) = asked else { return };
                let found = asked.await;
                // The later parts have their share, too.
                let room = left.div_ceil(count - ix).min(PER_SECTION);
                let more = this.update(cx, |c, cx| match found {
                    Ok(found) => {
                        left -= c.add(found, &words, room, cx);
                        if left == 0 && ix + 1 < count && whole {
                            let rest = "The last sections were not read. For one of them, choose \u{201c}This section\u{201d}.";
                            c.said = Some(rest.into());
                        }
                        left > 0
                    }
                    Err(e) => {
                        c.said = Some(format!("{}. {}", e.title, e.detail).into());
                        false
                    }
                });
                if !more.unwrap_or(false) {
                    break;
                }
            }
            this.update(cx, |c, cx| {
                c.reading = None;
                if c.said.is_none() && left == most {
                    c.said = Some("No questions came up.".into());
                }
                cx.notify();
            })
            .ok();
        });
        let line = cx.new(|cx| WorkingLine::named(first, cx));
        self.reading = Some(Reading { job: JobId::new(), line, _parts: task });
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.reading = None;
        cx.notify();
    }

    /// Puts the questions about `words` in place of earlier ones, and says how many there are.
    fn add(&mut self, found: Vec<CritiqueComment>, words: &Words, room: usize, cx: &mut Context<Self>) -> usize {
        self.points.retain(|p| !words.has(p.block));
        let points = found.into_iter().filter(|f| !self.dismissed.contains(&f.quote)).filter_map(|f| {
            let block = words.block_at(f.range.0)?;
            Some(Point { quote: f.quote, question: f.comment, block, stands: true })
        });
        let points: Vec<Point> = points.take(room).collect();
        let added = points.len();
        self.points.extend(points);
        // In the order of the essay.
        let doc = &self.editor.read(cx).editor.doc;
        self.points.sort_by_key(|p| doc.index_of(p.block).unwrap_or(usize::MAX));
        self.refresh(cx);
        added
    }

    /// Selects the passage a question is about, wherever it is now.
    pub fn show(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.points.get(ix) else { return };
        let passage = Words::of_all(&self.editor.read(cx).editor.doc).find(&p.quote, p.block);
        match passage {
            Some(passage) => {
                self.editor.update(cx, |v, cx| v.show_passage(passage, window, cx));
                self.essay.update(cx, |e, cx| e.uncover_text(cx)).ok();
            }
            None => self.refresh(cx),
        }
    }

    pub fn dismiss(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.points.len() {
            self.dismissed.insert(self.points.remove(ix).quote);
            cx.notify();
        }
    }

    /// A dialogue about the passage that begins with the question.
    pub fn discuss(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((quote, question, block)) = self.points.get(ix).map(|p| (p.quote.clone(), p.question.clone(), p.block)) else {
            return;
        };
        let essay = self.essay.upgrade().and_then(|e| e.read(cx).doc.as_ref().map(|d| d.id));
        let editor = self.editor.clone();
        let doc = &editor.read(cx).editor.doc;
        discuss_point(essay, &Words::of_all(doc), |w| w.find(&quote, block), &quote, &question, window, cx);
    }

    /// Keeps the question as an objection to answer, with the passage. It is under Argument from then on.
    pub fn keep(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.points.get(ix) else { return };
        let question = p.question.clone();
        let passage = Words::of_all(&self.editor.read(cx).editor.doc).find(&p.quote, p.block);
        let kept = self.essay.update(cx, |e, cx| {
            let about = passage.and_then(|s| e.stands.read(cx).quote(&s, cx));
            e.keep_beside(BesideKind::Objection, question, about, window, cx);
        });
        if kept.is_ok() {
            crate::say(window, cx, "Kept with the objections, under Argument.");
            self.dismiss(ix, cx);
        }
    }

    fn render_start(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(r) = &self.reading {
            return div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().min_w_0().child(r.line.clone()))
                .child(
                    Button::new("critic-stop")
                        .label("Stop")
                        .small()
                        .ghost()
                        .on_click(cx.listener(|critic, _, _, cx| critic.stop(cx))),
                )
                .into_any_element();
        }
        let me = cx.entity().downgrade();
        Button::new("critic-read")
            .icon(IconName::Glasses)
            .label("Read this critically")
            .small()
            .ghost()
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str, whole: bool| {
                    let me = me.clone();
                    PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        me.update(cx, |critic, cx| critic.read(whole, cx)).ok();
                    })
                };
                menu.item(item("This section", false)).item(item("The whole essay", true))
            })
            .into_any_element()
    }

    fn render_point(&self, ix: usize, p: &Point, cx: &mut Context<Self>) -> AnyElement {
        let short = shortened(&p.quote);
        let says = format!("{} About: {short}", p.question);
        let body = || {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(shell::muted(format!("\u{201c}{short}\u{201d}")).line_height(px(17.)))
                .child(div().text_size(px(13.)).line_height(px(19.)).child(p.question.clone()))
        };
        let passage = if p.stands {
            shell::pressable(div().id(("critic-show", ix)), Role::Button, says)
                .rounded(px(5.))
                .child(body())
                .on_click(cx.listener(move |critic, _, window, cx| critic.show(ix, window, cx)))
                .into_any_element()
        } else {
            body().child(shell::muted("This passage has changed")).into_any_element()
        };
        let dismiss = shell::icon_button(("critic-dismiss", ix), IconName::X, 22., colors::TEXT_MUTED, "Dismiss")
            .on_click(cx.listener(move |critic, _, _, cx| critic.dismiss(ix, cx)));
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(4.))
            .pt(px(12.))
            .border_t_1()
            .border_color(c(colors::BORDER))
            .child(
                div().flex_1().min_w_0().flex().flex_col().items_start().gap(px(4.)).child(passage).child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(4.))
                        .ml(px(-4.))
                        .child(
                            Button::new(("critic-discuss", ix))
                                .label("Discuss")
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |critic, _, window, cx| critic.discuss(ix, window, cx))),
                        )
                        .child(
                            Button::new(("critic-keep", ix))
                                .label("Keep")
                                .tooltip("Keep it as an objection to answer")
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |critic, _, window, cx| critic.keep(ix, window, cx))),
                        ),
                ),
            )
            .child(dismiss)
            .into_any_element()
    }
}

/// What the panel says while a part is read.
fn reading(name: Option<&str>) -> SharedString {
    match name {
        Some(name) if !name.is_empty() => format!("Reading \u{201c}{name}\u{201d}…").into(),
        _ => "Reading the beginning…".into(),
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The first words of a passage, as many as are shown of it.
pub(super) fn shortened(passage: &str) -> String {
    let words = one_line(passage);
    let Some((end, _)) = words.char_indices().nth(SHOWN) else { return words };
    let whole_words = words[..end].rfind(' ').unwrap_or(end);
    format!("{}…", words[..whole_words].trim_end_matches([' ', ',', ';', ':']))
}

/// A dialogue about a passage of the essay that begins with a question or an objection. `find` gives the passage with the
/// words `quote`, if it is there still.
pub(super) fn discuss_point(
    essay: Option<DocId>,
    words: &Words,
    find: impl FnOnce(&Words) -> Option<Selection>,
    quote: &str,
    says: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let passage = find(words).map(|s| words.paragraphs(&s)).filter(|t| !t.is_empty());
    let passage = passage.unwrap_or_else(|| quote.to_owned());
    let quote = one_line(quote);
    let says_at_first = if quote.is_empty() || one_line(&passage) == quote { says.to_owned() } else { format!("> {quote}\n\n{says}") };
    let seed = match essay {
        _ if passage.is_empty() => Seed::None,
        Some(doc) => Seed::Selection { doc, text: passage, start: 0 },
        None => Seed::Text(passage),
    };
    let saying = Saying::Ai { title: crate::dialogue::title_from(says), words: says_at_first };
    start_saying(seed, saying, |_, _| {}, window, cx);
}

impl Render for Critic {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut points = Vec::new();
        for (ix, p) in self.points.iter().enumerate() {
            points.push(self.render_point(ix, p, cx));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.render_start(cx))
            .children(self.said.clone().map(|said| shell::muted(said).line_height(px(18.))))
            .children(points)
    }
}
