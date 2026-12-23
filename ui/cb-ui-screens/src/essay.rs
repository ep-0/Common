//! Write (essay) screen, studio-ui.md §4.1: breadcrumb header, formatting toolbar, prose column and
//! a side panel (Outline | Notes | Reading | Discuss) that stays closed until it is asked for. `saving.rs` says when it is
//! written to its file.

use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use cb_types::{
    Challenge, CoreEvent, DialogueId, DialogueMode, DialogueQuery, DialogueSummary, DocId, DocMeta, EntryKind,
    InsertFormat, InsertPayload, InsertTarget, NoticeLevel, OpenedDoc, RankedResource, ReadingFrom, Resource, SaveReason, Seed,
    StartDialogue, Suggestion,
};
use cb_types::links::{self, LinkKind, SafeLink, SourceLinks};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::workspace::{CloseOverlay, WorkspaceEvent};
use cb_ui_kit::{NameBox, NameBoxDone, PageCommand, Screen, ScreenView, Workspace};
use cb_ui_richtext::{Missing, RichTextEvent, RichTextView, following_bar, formatting_toolbar};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Selectable as _, Sizable as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyView, App, AppContext as _, ClickEvent, Context, Entity, FocusHandle, Focusable as _, FontWeight, Global, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Task, WeakEntity, Window, div,
};

use self::times::Times;
use crate::export::GoingOut;
use crate::insert::InsertPicker;
use crate::{essay_look, spelling};
use crate::{AddBibliography, ExportToPdf, ExportToWord, InsertFromBook, NARROW, PrintEssay, PutAside, RenameEssay, SaveEssay, SetTargetLength, ToggleDimParagraphs, ToggleSpelling, WriteObjection, WriteRemark, WrittenBefore, LeaveNote, ShowEssayBeside, kind_icon, set_status, thousands, with_workspace};

mod argument;
mod aside;
mod asking;
pub mod critic;
mod cuttings;
mod jot;
mod lesson;
mod margin;
mod outline;
mod passages;
mod place;
mod saving;
pub mod second;
mod stands;
pub mod stopped;
mod times;
mod to_book;
mod written;

pub(crate) use asking::bar as asking_for;

pub const CONTEXT: &str = "Essay";
/// The box in the side panel.
pub const ASK: &str = "AskBox";

/// What the palette offers while an essay is in front.
pub(crate) fn palette_commands() -> Vec<PageCommand> {
    fn essay(s: &Screen, _: &App) -> bool {
        matches!(s, Screen::Essay { .. })
    }
    let command = |label, action: Rc<dyn gpui_kit::Action>| PageCommand { label, about: essay, action };
    let spelling = |label, about| PageCommand { label, about, action: Rc::new(ToggleSpelling) };
    let dim = |label, about| PageCommand { label, about, action: Rc::new(ToggleDimParagraphs) };
    vec![
        command("Find", Rc::new(cb_ui_richtext::Find)),
        command("Replace", Rc::new(cb_ui_richtext::Replace)),
        command("Insert footnote", Rc::new(cb_ui_richtext::InsertFootnote)),
        command("Numbered premise", Rc::new(cb_ui_richtext::TogglePremise)),
        command("Mark a gap", Rc::new(cb_ui_richtext::MarkGap)),
        command("Go to the next gap", Rc::new(cb_ui_richtext::NextGap)),
        command("Follow a word", Rc::new(cb_ui_richtext::FollowWord)),
        command("Put aside", Rc::new(PutAside)),
        command("Write a remark", Rc::new(WriteRemark)),
        command("Write an objection", Rc::new(WriteObjection)),
        command("Leave a note for next time", Rc::new(LeaveNote)),
        command("Show this essay beside", Rc::new(ShowEssayBeside)),
        command("What have I written about this?", Rc::new(WrittenBefore)),
        dim("Dim other paragraphs", |s, cx| essay(s, cx) && !essay_look::dims_other_paragraphs(cx)),
        dim("Show all paragraphs clearly", |s, cx| essay(s, cx) && essay_look::dims_other_paragraphs(cx)),
        command("Set target length", Rc::new(SetTargetLength)),
        spelling("Turn off spell check", |s, cx| essay(s, cx) && spelling::is_on(cx)),
        spelling("Turn on spell check", |s, cx| essay(s, cx) && !spelling::is_on(cx)),
        command("Add bibliography", Rc::new(AddBibliography)),
        command("Open the quoted book at its page", Rc::new(cb_ui_richtext::OpenCitedBook)),
        command("Export to Word", Rc::new(ExportToWord)),
        command("Export to PDF", Rc::new(ExportToPdf)),
        command("Print", Rc::new(PrintEssay)),
    ]
}

/// How far the search for reading on a passage got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Looking {
    NotYet,
    Busy,
    Done,
    /// No source answered.
    Unreachable,
}

/// Related notes shown.
const RELATED: usize = 4;

/// Readings shown before "More".
pub(crate) const FIRST_READINGS: usize = 3;

/// How wide the side panel is.
const SIDE: f32 = 320.;
/// The room the text needs beside it. With less the panel lies over the text.
const BESIDE_SIDE: f32 = 380.;

/// The most recently focused/edited essay: target of "Insert in essay" from the Common Book. One that comes in sight
/// takes the place of one that is not.
struct LastEssay(WeakEntity<EssayScreen>);
impl Global for LastEssay {}

/// The essay "Insert in essay" goes to, if one is open: the one in sight, or else the one used last.
pub fn last_essay(cx: &App) -> Option<Entity<EssayScreen>> {
    cx.try_global::<LastEssay>().and_then(|l| l.0.upgrade())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    /// The headings, and the passages put aside.
    Outline,
    /// The steps of the argument, and the objections to it.
    Argument,
    /// The notes set aside for this essay, and those related to the passage.
    Related,
    Sources,
    Discuss,
}

pub struct EssayScreen {
    pub editor: Entity<RichTextView>,
    /// `None` until the file is open, and as long as a new essay has none.
    pub doc: Option<DocMeta>,
    /// What a new essay is called until it has a file and an id of its own.
    draft: Option<DocId>,
    place: place::Place,
    /// The file of a new essay was asked for.
    begun: bool,
    read_only: Option<String>,
    /// Changes made so far, and how many of them are in the file.
    edits: u64,
    /// It holds the notes on a lesson, which go when nothing was written in them.
    sheet: bool,
    saved: u64,
    /// When the oldest change that is not in the file was made.
    unsaved_since: Option<Instant>,
    /// When the core was last told what is not saved.
    told_at: Option<Instant>,
    /// The title offered last from the first line.
    offered: Option<String>,
    /// What the first line gives but is no name for it: a note the essay was begun with.
    not_a_title: Option<String>,
    /// The title is being changed.
    renaming: Option<(Entity<NameBox>, Subscription)>,
    /// Quiet length target for this essay, in words.
    pub target: Option<u32>,
    /// The text was there before the workspace knew the targets: it is asked again.
    target_later: bool,
    /// The target length bar is open above the text.
    setting_target: Option<(Entity<InputState>, Option<&'static str>, Subscription)>,
    error: Option<String>,
    asking: asking::Asking,
    /// The essay was to go out with gaps in it, which is asked about first.
    pub(crate) going_out: Option<GoingOut>,
    pub pane: Pane,
    /// The side panel is open. Nothing is looked up for it while it is closed.
    pub side_open: bool,
    /// The page has no room for it beside the text, so that it lies over that.
    side_over: bool,
    /// Whether the page was wide enough for both when it was last drawn, and whether the panel was open until it no longer
    /// was.
    side_fits: Option<bool>,
    side_gave_way: bool,
    /// "More" was clicked under the readings.
    all_readings: bool,
    pub suggestions: Vec<Suggestion>,
    /// The buttons of each related note, which show when pointed at or when the keyboard is on them.
    related_focus: [FocusHandle; RELATED],
    /// Passages of the other essays about the same.
    pub written: written::Written,
    pub sources: Vec<RankedResource>,
    looking: Looking,
    outline: Entity<outline::Outline>,
    pub cuttings: Entity<cuttings::Cuttings>,
    /// A passage is being stored, and then leaves the text.
    putting_aside: bool,
    put_back: Vec<cuttings::PutBack>,
    aside: Entity<aside::Aside>,
    /// Remarks, objections and steps, with the passages they are about.
    pub stands: Entity<stands::Stands>,
    pub argument: Entity<argument::Argument>,
    pub margin: Entity<margin::Margin>,
    /// The line left for next time.
    pub stopped: stopped::Stopped,
    pub critic: Entity<critic::Critic>,
    pub discuss: Entity<TextareaState>,
    dialogues: Vec<DialogueSummary>,
    autosave: Option<Task<()>>,
    suggest: Option<Task<()>>,
    _sources: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EssayScreen {
    pub fn new(doc: Option<DocId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prose = cb_ui_kit::families(cx).prose;
        let editor = cx.new(|cx| {
            let mut v = RichTextView::new("", window, cx);
            v.use_studio_style(prose);
            v.name = "Essay text".into();
            v.selection_commands = vec![
                ("Put aside".into(), Box::new(PutAside)),
                ("Write a remark".into(), Box::new(WriteRemark)),
                ("Write an objection".into(), Box::new(WriteObjection)),
                ("What have I written about this?".into(), Box::new(WrittenBefore)),
            ];
            v.is_essay = true;
            v.watched = Some(Rc::new(|cx: &App| crate::video::watched_now(cx)));
            // Nothing can be typed over a text that is not there yet.
            v.read_only = doc.is_some();
            v
        });
        let sub = cx.subscribe_in(&editor, window, |this, _, ev: &RichTextEvent, window, cx| {
            match ev {
                RichTextEvent::Changed { composing: false } => this.changed(window, cx),
                // An input method (Chinese, Japanese, Korean) makes no keystrokes, by which the workspace knows that
                // someone types. A lecture beside the essay waits for these words too.
                RichTextEvent::Changed { composing: true } => {
                    with_workspace(window, cx, |_, _, cx| cx.emit(WorkspaceEvent::TypingActivity { in_capture: false }));
                }
                RichTextEvent::SelectionChanged | RichTextEvent::Scrolled => {
                    with_workspace(window, cx, |ws, _, cx| ws.remember(cx));
                }
                RichTextEvent::WordIgnored(word) => this.keep_ignored(word.clone(), cx),
                RichTextEvent::WordLearned(word) => set_status(window, cx, format!("Added \u{201c}{word}\u{201d} to your dictionary")),
                RichTextEvent::WordNotLearned(word, why) => {
                    set_status(window, cx, format!("Couldn't add \u{201c}{word}\u{201d} to your dictionary: {why}"));
                }
                RichTextEvent::PremiseMade(n) => set_status(window, cx, format!("Type ({n}) in the text to refer to this premise.")),
                RichTextEvent::Nothing(Missing::Gap) => set_status(window, cx, "No gaps are left in this essay."),
                RichTextEvent::Nothing(Missing::Word) => set_status(window, cx, "Put the caret in a word to follow it through the essay."),
                _ => {}
            }
        });
        let checked = spelling::follow(&editor, cx);
        let look = essay_look::follow(&editor, cx);
        let note = stopped::follow(&editor, cx);
        // One line that grows with the question. Enter asks, Shift+Enter begins a new line.
        let discuss = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(1, 16).submit_on_enter(true).placeholder("Ask about this section…")
        });
        let sub2 = cx.subscribe_in(&discuss, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { secondary: true, .. } | InputEvent::PressEnter { shift: false, .. } = ev {
                this.discuss_section(window, cx);
            }
        });
        let moved = cb_ui_kit::events::subscribe(cx, |s: &mut Self, ev, cx| {
            if let CoreEvent::DocMoved { doc, to, title, .. } = ev {
                s.moved(*doc, to, title, cx);
            }
            if let CoreEvent::FolderMoved { from, to, .. } = ev {
                s.folder_moved(from, to, cx);
            }
            if let CoreEvent::LessonsChanged = ev {
                s.look_for_chapter(cx);
            }
            // The dialogues listed in the side panel.
            if let CoreEvent::Dialogue(
                cb_types::DialogueEvent::Renamed { .. } | cb_types::DialogueEvent::Trashed { .. },
            ) = ev
                && s.side_open
                && s.pane == Pane::Discuss
            {
                s.load_dialogues(cx);
            }
        });
        // Another program may have changed the essay while the window was behind, or the tab.
        let woken = cx.observe_window_activation(window, |s, window, cx| {
            if window.is_window_active() {
                s.look_outside(window, cx);
            }
        });
        let text = editor.focus_handle(cx);
        let in_front = cx.on_focus_in(&text, window, |s, window, cx| {
            let me = cx.entity().downgrade();
            cx.set_global(LastEssay(me));
            s.look_outside(window, cx);
        });
        // Kept here, because the workspace cannot be asked while it opens a page.
        let in_sight = Workspace::global(cx).map(|ws| {
            cx.observe_in(&ws, window, |s, ws, window, cx| {
                s.look_for_target(&ws, window, cx);
                let (ws, me) = (ws.read(cx), cx.entity_id());
                let last = last_essay(cx).map(|e| e.entity_id()).filter(|e| *e != me);
                // Not beside a lecture or the Common Book: a click there and back would light up the whole text.
                let set_aside = matches!(ws.active_screen(), Some(Screen::Essay { .. })) && !ws.in_use(me);
                if ws.in_use(me) || (ws.in_sight(me) && last.is_none_or(|e| !ws.in_sight(e))) {
                    let me = cx.entity().downgrade();
                    cx.set_global(LastEssay(me));
                }
                if s.editor.read(cx).set_aside != set_aside {
                    s.editor.update(cx, |v, cx| {
                        v.set_aside = set_aside;
                        cx.notify();
                    });
                }
            })
        });
        // Closing the tab stops the timer that would have saved the last words.
        let closed = cx.on_release(|s, cx| {
            for stored in s.store_beside_at_the_end(cx) {
                cx.spawn(async move |_| stored.await.ok()).detach();
            }
            let Some(closing) = s.close(cx) else { return };
            cx.spawn(async move |cx| {
                let closed = closing.await;
                cx.update(|cx| {
                    let Some(ws) = Workspace::global(cx) else { return };
                    ws.update(cx, |ws, cx| match closed {
                        // It may have got its file only now.
                        Ok(()) => ws.refresh_lists(cx),
                        Err(e) if e.is_changed_elsewhere() => {
                            let kept = "An essay was changed in another program. What you wrote is kept: open the essay to choose.";
                            ws.tell(kept, NoticeLevel::Warning, cx);
                        }
                        Err(e) => ws.tell(format!("Not saved: {}", e.title), NoticeLevel::Error, cx),
                    });
                });
            })
            .detach();
        });
        let me = cx.entity().downgrade();
        cx.set_global(LastEssay(me));
        let draft = doc.is_none().then(DocId::new);
        let place = Self::place_it(draft, cx);
        if let Some(id) = doc {
            let opened = cb_ui_kit::core(cx).open_essay(id);
            cx.spawn_in(window, async move |this, cx| {
                let opened = opened.await;
                this.update_in(cx, |s, window, cx| match opened {
                    Ok(o) => s.opened(o, window, cx),
                    Err(e) => {
                        s.error = Some(e.to_string());
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
        let essay = cx.weak_entity();
        let outline = cx.new(|cx| outline::Outline::new(essay.clone(), editor.clone(), cx));
        let critic = cx.new(|cx| critic::Critic::new(essay.clone(), editor.clone(), cx));
        let stands = cx.new(|cx| stands::Stands::new(editor.clone(), cx));
        let argument = cx.new(|cx| argument::Argument::new(essay.clone(), editor.clone(), stands.clone(), window, cx));
        let margin = cx.new(|cx| margin::Margin::new(essay.clone(), editor.clone(), stands.clone(), cx));
        let beside = cx.observe(&margin, |_, _, cx| cx.notify());
        EssayScreen {
            editor,
            doc: None,
            draft,
            place,
            begun: false,
            read_only: None,
            edits: 0,
            sheet: false,
            saved: 0,
            unsaved_since: None,
            told_at: None,
            offered: None,
            not_a_title: None,
            renaming: None,
            target: None,
            target_later: false,
            setting_target: None,
            error: None,
            asking: asking::Asking::default(),
            going_out: None,
            pane: Pane::Related,
            side_open: false,
            side_over: false,
            side_fits: None,
            side_gave_way: false,
            all_readings: false,
            suggestions: Vec::new(),
            related_focus: std::array::from_fn(|_| cx.focus_handle()),
            written: written::Written::new(cx),
            sources: Vec::new(),
            looking: Looking::NotYet,
            outline,
            cuttings: cx.new(|cx| cuttings::Cuttings::new(essay.clone(), cx)),
            putting_aside: false,
            put_back: Vec::new(),
            aside: cx.new(|cx| aside::Aside::new(essay, cx)),
            stands,
            argument,
            margin,
            stopped: stopped::Stopped::default(),
            critic,
            discuss,
            dialogues: Vec::new(),
            autosave: None,
            suggest: None,
            _sources: None,
            _subs: [sub, sub2, moved, woken, in_front, closed, checked, look, beside, note].into_iter().chain(in_sight).collect(),
        }
    }

    fn opened(&mut self, o: OpenedDoc, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |v, cx| {
            if o.sheet { v.load_sheet(&o.text, window, cx) } else { v.load_markdown(&o.text, window, cx) }
            v.read_only = o.read_only.is_some();
        });
        self.read_only = o.read_only;
        self.sheet = o.sheet;
        let id = o.meta.id;
        let me = cx.entity_id();
        if let Some((caret, scrolled)) = Workspace::global(cx).and_then(|ws| ws.update(cx, |ws, _| ws.take_place(me))) {
            self.editor.update(cx, |v, cx| v.go_to_place(caret, scrolled, window, cx));
        }
        self.set_doc(o.meta, window, cx);
        self.refresh_suggestions(cx);
        self.load_ignored(id, cx);
        self.look_for_chapter(cx);
        self.look_for_note(id, cx);
        self.go_where_asked(window, cx);
        self.ask_what_is_left(o.recovery.map(|r| r.journal_text), window, cx);
    }

    /// The words the spell check leaves alone in this essay.
    fn load_ignored(&mut self, doc: DocId, cx: &mut Context<Self>) {
        let words = cb_ui_kit::core(cx).ignored_words(doc);
        cx.spawn(async move |this, cx| {
            let Ok(words) = words.await else { return };
            this.update(cx, |s, cx| s.editor.update(cx, |v, cx| v.ignore_words(words, cx))).ok();
        })
        .detach();
    }

    fn keep_ignored(&mut self, word: String, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref().map(|d| d.id) else { return };
        let kept = cb_ui_kit::core(cx).ignore_word(doc, word);
        cx.spawn(async move |_, _| {
            // It stays ignored while the essay is open, kept or not.
            let _ = kept.await;
        })
        .detach();
    }

    fn set_doc(&mut self, meta: DocMeta, window: &mut Window, cx: &mut Context<Self>) {
        let view: AnyView = cx.entity().into();
        let (id, title) = (meta.id, meta.title.clone());
        self.doc = Some(meta);
        self.cuttings.update(cx, |p, cx| p.belong_to(id, cx));
        self.stands.update(cx, |s, cx| s.belong_to(id, cx));
        let initial_target = self.target;
        if initial_target.is_none()
            && let Some(ws) = Workspace::global(cx)
        {
            let ws = ws.read(cx);
            self.target = ws.doc_target(id);
            self.target_later = self.target.is_none() && ws.is_reopening();
        }
        with_workspace(window, cx, move |ws, _, cx| {
            ws.set_title_for(&view, title, cx);
            ws.set_screen_for(&view, Screen::Essay { doc: Some(id) }, cx);
            if let Some(target) = initial_target {
                ws.set_doc_target(id, Some(target), cx);
            }
        });
        self.update_word_status(window, cx);
        cx.notify();
    }

    /// Asks for the target again, once, when what was open last time has been read after the text of this essay. Not
    /// later: a target that was just cleared would come back before the workspace is told.
    fn look_for_target(&mut self, ws: &Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.target_later || ws.read(cx).is_reopening() {
            return;
        }
        self.target_later = false;
        if self.target.is_none()
            && let Some(id) = self.doc.as_ref().map(|d| d.id)
        {
            self.target = ws.read(cx).doc_target(id);
            self.update_word_status(window, cx);
            cx.notify();
        }
    }

    pub(super) fn update_word_status(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (me, words) = (cx.entity_id(), self.editor.read(cx).word_count());
        crate::set_page_status(window, cx, me, words_label(words, self.target));
    }

    /// Opens the quiet bar above the essay to set or clear a target length in words.
    pub fn edit_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.target.map(|n| n.to_string()).unwrap_or_default();
        let len = current.len();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. 1500").default_value(current));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.apply_target_input(window, cx);
            }
        });
        let box_input = input.clone();
        cx.defer_in(window, move |_, window, cx| {
            box_input.update(cx, |s, cx| s.set_selected_range(0..len, cx));
            let focus = box_input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        });
        self.setting_target = Some((input, None, sub));
        cx.notify();
    }

    pub fn set_target(&mut self, target: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        let target = target.filter(|n| *n > 0);
        self.target = target;
        self.target_later = false;
        self.setting_target = None;
        if let Some(id) = self.doc.as_ref().map(|d| d.id) {
            with_workspace(window, cx, move |ws, _, cx| ws.set_doc_target(id, target, cx));
        }
        self.update_word_status(window, cx);
        let msg = match target {
            Some(n) => format!("Target length set to {} words", thousands(n as usize)),
            None => "Target length cleared".into(),
        };
        set_status(window, cx, msg);
        self.back_to_text(window, cx);
        cx.notify();
    }

    fn apply_target_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _, _)) = &self.setting_target else { return };
        let raw = input.read(cx).value().to_string();
        match parse_target_words(&raw) {
            Ok(target) => self.set_target(target, window, cx),
            Err(why) => {
                if let Some((_, err, _)) = &mut self.setting_target {
                    *err = Some(why);
                }
                cx.notify();
            }
        }
    }

    fn cancel_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.setting_target = None;
        self.back_to_text(window, cx);
        cx.notify();
    }

    fn target_bar(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let (input, err, _) = self.setting_target.as_ref()?;
        let has_target = self.target.is_some();
        Some(
            div()
                .id("target-length-bar")
                .role(Role::Group)
                .aria_label("Target length")
                .flex_none()
                .px(px(20.))
                .py(px(8.))
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_x(px(10.))
                .gap_y(px(6.))
                .bg(c(colors::POPOVER))
                .border_b_1()
                .border_color(c(colors::BORDER))
                // The action, not the key: in focus mode the workspace takes Escape before any key gets here.
                .on_action(cx.listener(|s, _: &CloseOverlay, window, cx| s.cancel_target(window, cx)))
                .child(div().text_size(px(13.)).text_color(c(colors::TEXT)).child("Target length"))
                .child(div().w(px(120.)).child(Input::new(input).small().aria_label("Target length in words")))
                .child(shell::muted("words"))
                .children(err.map(|msg| div().text_size(px(12.)).text_color(c(colors::WARN)).child(msg)))
                .child(div().flex_1())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.))
                        .child(
                            Button::new("target-set")
                                .label("Set")
                                .small()
                                .outline()
                                .on_click(cx.listener(|s, _, window, cx| s.apply_target_input(window, cx))),
                        )
                        .children(has_target.then(|| {
                            Button::new("target-clear")
                                .label("Clear")
                                .small()
                                .ghost()
                                .on_click(cx.listener(|s, _, window, cx| s.set_target(None, window, cx)))
                        }))
                        .child(
                            Button::new("target-cancel")
                                .label("Cancel")
                                .small()
                                .ghost()
                                .on_click(cx.listener(|s, _, window, cx| s.cancel_target(window, cx))),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The essay was renamed, moved or brought back, here or in the sidebar.
    fn moved(&mut self, doc: DocId, to: &Path, title: &str, cx: &mut Context<Self>) {
        let Some(meta) = self.doc.as_mut().filter(|d| d.id == doc) else { return };
        meta.path = to.to_path_buf();
        meta.title = title.to_owned();
        let (view, title): (AnyView, _) = (cx.entity().into(), meta.title.clone());
        cx.defer(move |cx| {
            if let Some(ws) = Workspace::global(cx) {
                ws.update(cx, |ws, cx| ws.set_title_for(&view, title, cx));
            }
        });
        cx.notify();
    }

    /// Turns the title above the text into a text box.
    pub fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if (self.doc.is_none() && self.draft.is_none()) || self.renaming.is_some() {
            return;
        }
        let title = self.title();
        let name = cx.new(|cx| NameBox::new(&title, "Name of the essay", window, cx));
        let sub = cx.subscribe_in(&name, window, |s, _, ev: &NameBoxDone, window, cx| {
            s.renaming = None;
            if let Some(name) = ev.name.clone() {
                s.with_file(window, cx, move |_, doc, window, cx| {
                    with_workspace(window, cx, move |ws, _, cx| ws.rename_essay(doc.path, name, cx));
                });
            }
            if ev.by_key {
                let text = s.editor.focus_handle(cx);
                window.focus(&text, cx);
            }
            cx.notify();
        });
        self.renaming = Some((name, sub));
        cx.notify();
    }

    /// The text box the title is being changed in.
    pub fn name_box(&self) -> Option<&Entity<NameBox>> {
        self.renaming.as_ref().map(|r| &r.0)
    }

    /// Moves the essay to the trash; this tab closes.
    pub fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drop_untouched(window, cx) {
            return;
        }
        self.with_file(window, cx, |s, doc, window, cx| {
            let title = s.title();
            with_workspace(window, cx, move |ws, window, cx| ws.delete_essay(doc.id, title, doc.path, window, cx));
        });
    }

    fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saved != self.edits {
            self.save(SaveReason::Autosave, window, cx);
        }
        let Some(d) = self.doc.clone() else { return };
        with_workspace(window, cx, move |ws, window, cx| {
            ws.open(Screen::History { doc: d.id, title: d.title }, window, cx)
        });
    }

    /// The paragraph the caret rests in, else the whole text (trimmed to a passage).
    fn passage(&self, cx: &App) -> String {
        let (_, para) = self.editor.read(cx).editor.caret_paragraph();
        if para.split_whitespace().count() >= 3 {
            return para;
        }
        // Only the words: a link to a video on this PC would tell what the folders are called.
        cb_text::md::strip_markup(&self.editor.read(cx).save_markdown()).chars().take(1200).collect()
    }

    fn wants_suggestions(&self) -> bool {
        self.side_open && self.pane == Pane::Related
    }

    fn refresh_suggestions(&mut self, cx: &mut Context<Self>) {
        if !self.wants_suggestions() {
            return;
        }
        let passage = self.passage(cx);
        if passage.split_whitespace().count() < 3 {
            return;
        }
        let doc = self.doc.as_ref().map(|d| d.id);
        self.look_in_essays(doc, passage.clone(), cx);
        let pending = cb_ui_kit::core(cx).suggest_for_passage(doc, passage);
        self.suggest = Some(cx.spawn(async move |this, cx| {
            if let Ok(s) = pending.await {
                this.update(cx, |e, cx| {
                    e.suggestions = s;
                    cx.notify();
                })
                .ok();
            }
        }));
    }

    fn find_sources(&mut self, cx: &mut Context<Self>) {
        let passage = self.passage(cx);
        if passage.split_whitespace().count() < 3 {
            if self.sources.is_empty() {
                self.looking = Looking::NotYet;
            }
            return;
        }
        self.looking = Looking::Busy;
        self.all_readings = false;
        let stream = cb_ui_kit::core(cx).find_sources_for_text(passage);
        self._sources = Some(cx.spawn(async move |this, cx| {
            let mut answered = false;
            while let Some(list) = stream.next().await {
                answered = true;
                if this
                    .update(cx, |e, cx| {
                        e.sources = list;
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            this.update(cx, |e, cx| {
                e.looking = if answered { Looking::Done } else { Looking::Unreachable };
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn load_dialogues(&mut self, cx: &mut Context<Self>) {
        let q = DialogueQuery { text: None, include_archived: false, offset: 0, limit: 3 };
        let pending = cb_ui_kit::core(cx).list_dialogues(q);
        cx.spawn(async move |this, cx| {
            if let Ok(page) = pending.await {
                this.update(cx, |e, cx| {
                    e.dialogues = page.items;
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// Opens or closes the side panel.
    pub fn toggle_side(&mut self, cx: &mut Context<Self>) {
        if self.side_open {
            self.side_open = false;
            cx.notify();
        } else {
            self.set_pane(self.pane, cx);
        }
    }

    /// Closes the side panel if it lies over the text, where something is to be seen now.
    pub(crate) fn uncover_text(&mut self, cx: &mut Context<Self>) {
        if self.side_open && self.side_over {
            self.side_open = false;
            cx.notify();
        }
    }

    /// The panel gives way when the page becomes too narrow for it beside the text, and comes back with the room. When it
    /// is opened on a page that is narrow already, it lies over the text.
    fn fit_side(&mut self, fits: bool, cx: &mut Context<Self>) {
        if self.side_fits.replace(fits).is_none_or(|before| before == fits) {
            return;
        }
        if fits {
            if std::mem::take(&mut self.side_gave_way) {
                self.open_side(cx);
            }
        } else {
            self.side_gave_way = std::mem::take(&mut self.side_open);
        }
    }

    /// Shows one part of the side panel, opening it when it is closed.
    pub fn set_pane(&mut self, pane: Pane, cx: &mut Context<Self>) {
        self.pane = pane;
        // From now on it is as somebody left it, and does not come back by itself.
        self.side_gave_way = false;
        self.open_side(cx);
        if pane == Pane::Sources {
            self.find_sources(cx);
        }
    }

    /// Opens the side panel with the readings it had: looking for others goes online, and only when somebody asks.
    fn open_side(&mut self, cx: &mut Context<Self>) {
        self.side_open = true;
        match self.pane {
            Pane::Outline | Pane::Argument | Pane::Sources => {}
            Pane::Related => self.refresh_suggestions(cx),
            Pane::Discuss => self.load_dialogues(cx),
        }
        self.refresh_panel(cx);
        cx.notify();
    }

    /// Tells the part of the side panel that is open that it was opened or that the text changed.
    fn refresh_panel(&mut self, cx: &mut Context<Self>) {
        if !self.side_open {
            return;
        }
        match self.pane {
            Pane::Outline => {
                self.outline.update(cx, |p, cx| p.refresh(cx));
                self.cuttings.update(cx, |p, cx| p.refresh(cx));
            }
            Pane::Related => self.aside.update(cx, |p, cx| p.refresh(cx)),
            // It is told of every change.
            Pane::Argument | Pane::Sources => {}
            Pane::Discuss => self.critic.update(cx, |p, cx| p.refresh(cx)),
        }
    }

    fn discuss_section(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = self.discuss.read(cx).value().trim().to_string();
        let mut passage = self.editor.read(cx).editor.premises_meant();
        passage.push(self.passage(cx));
        let passage = passage.join("\n\n");
        let seed = match self.doc.as_ref() {
            Some(d) => Seed::Selection { doc: d.id, text: passage, start: 0 },
            None => Seed::Text(passage),
        };
        self.discuss.update(cx, |i, cx| i.set_value("", window, cx));
        let (input, typed) = (self.discuss.clone(), question.clone());
        let give_back = move |window: &mut Window, cx: &mut App| {
            input.update(cx, |i, cx| {
                let text = crate::put_back(&typed, &i.value(), " ");
                let end = text.len();
                i.set_value(text, window, cx);
                i.set_selected_range(end..end, cx);
            });
        };
        start_and_open(seed, (!question.is_empty()).then_some(question), give_back, window, cx);
    }

    pub fn open_insert_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let essay = cx.entity();
        let picker = cx.new(|cx| InsertPicker::new(essay, window, cx));
        let focus = picker.read(cx).focus(cx);
        with_workspace(window, cx, move |ws, window, cx| {
            ws.show_overlay(ScreenView { view: picker.into(), focus: Some(focus) }, window, cx)
        });
    }

    /// Inserts a note at this essay's caret in the default format for its kind.
    pub fn insert_note(&mut self, id: cb_types::EntryId, kind: EntryKind, window: &mut Window, cx: &mut Context<Self>) {
        self.uncover_text(cx);
        crate::insert::insert_entry(cx.entity(), InsertTarget::Entry(id), default_format(kind), window, cx);
    }

    /// Records that what `payload` holds is in the essay now.
    pub(crate) fn inserted(&mut self, payload: InsertPayload, window: &mut Window, cx: &mut Context<Self>) {
        self.with_file(window, cx, move |_, doc, _, cx| {
            let recorded = cb_ui_kit::core(cx).record_insertion(doc.id, payload);
            cx.spawn(async move |_, _| recorded.await.ok()).detach();
        });
    }

    pub fn title(&self) -> SharedString {
        self.doc.as_ref().map(|d| d.title.clone()).unwrap_or_else(|| "Untitled".into()).into()
    }

    fn render_related(&self, window: &Window, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let prose = cb_ui_kit::families(cx).prose;
        if self.suggestions.is_empty() {
            let nothing = self.written.found.is_empty();
            return nothing.then(|| shell::muted("Notes related to the paragraph you are in appear here.").into_any_element());
        }
        // Those that stand above are not shown twice.
        let aside = self.aside.read(cx);
        let shown: Vec<&Suggestion> = self.suggestions.iter().filter(|s| !aside.has(s.entry.id)).take(RELATED).collect();
        let items = shown.into_iter().enumerate().map(|(ix, s)| {
            let (id, kind) = (s.entry.id, s.entry.kind);
            let quote = matches!(kind, EntryKind::Quote | EntryKind::Excerpt);
            let group: SharedString = format!("related-{ix}").into();
            let short: String = s.entry.display_text.chars().take(80).collect();
            let has_focus = self.related_focus[ix].contains_focused(window, cx);
            let text = div()
                .flex_1()
                .min_w_0()
                .line_clamp(4)
                .text_color(c(colors::TEXT_BODY))
                .child(s.entry.display_text.clone());
            let text = if quote {
                text.font_family(prose.clone()).italic().text_size(px(15.)).line_height(px(22.))
            } else {
                text.text_size(px(13.)).line_height(px(19.))
            };
            div()
                .id(("related", ix))
                .relative()
                .group(group.clone())
                .p(px(8.))
                .rounded(px(7.))
                .hover(|s| s.bg(c(colors::HOVER)))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.))
                        .child(shell::icon(kind_icon(kind), 14., colors::TEXT_MUTED))
                        .child(text),
                )
                .children(s.entry.author.clone().filter(|a| quote && !s.entry.display_text.contains(a.as_str())).map(|a| shell::muted(format!("— {a}")).pl(px(22.))))
                .child(
                    // Over the card's corner, so a card that is not pointed at leaves no gap for them.
                    div()
                        .absolute()
                        .right(px(4.))
                        .bottom(px(4.))
                        .flex()
                        .flex_row()
                        .rounded(px(6.))
                        .bg(c(colors::POPOVER))
                        .border_1()
                        .border_color(c(colors::BORDER))
                        .track_focus(&self.related_focus[ix])
                        .opacity(if has_focus { 1. } else { 0. })
                        .group_hover(group, |s| s.opacity(1.))
                        .child(
                            Button::new(("rel-insert", ix))
                                .icon(IconName::CornerDownLeft)
                                .label("Insert")
                                .accessibility_label(format!("Insert: {short}"))
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |e, _, window, cx| e.insert_note(id, kind, window, cx))),
                        )
                        .child(
                            Button::new(("rel-aside", ix))
                                .icon(IconName::Bookmark)
                                .label("Set aside")
                                .accessibility_label(format!("Set aside for this essay: {short}"))
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |e, _, window, cx| e.set_aside(vec![id], window, cx))),
                        )
                        .child(
                            Button::new(("rel-discuss", ix))
                                .icon(IconName::MessageCircle)
                                .label("Discuss")
                                .accessibility_label(format!("Discuss: {short}"))
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    start_and_open(Seed::Entry(id), None, |_, _| {}, window, cx)
                                })),
                        ),
                )
        });
        let list = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().pb(px(6.)).text_size(px(12.)).text_color(c(colors::TEXT_MUTED)).child("Related to this passage"))
            .children(items)
            .child(
                shell::pressable(div().id("more-in-book"), Role::Link, "More in Common Book")
                    .pt(px(8.))
                    .text_size(px(12.5))
                    .text_color(c(colors::ACCENT))
                    .child("More in Common Book")
                    .on_click(|_, window, cx| with_workspace(window, cx, |ws, window, cx| ws.open(Screen::Book, window, cx))),
            );
        Some(list.into_any_element())
    }

    fn render_sources(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        if self.sources.is_empty() && crate::online::is_offline(cx) {
            let me = cx.weak_entity();
            let look = move |_: &mut Window, cx: &mut App| {
                me.update(cx, |e, cx| e.find_sources(cx)).ok();
            };
            return crate::online::offline_note(look).into_any_element();
        }
        if self.looking == Looking::Unreachable {
            return unreachable_note(cx.listener(|e, _, _, cx| e.find_sources(cx))).into_any_element();
        }
        if self.sources.is_empty() {
            let msg = match self.looking {
                Looking::Busy => "Looking for further reading…",
                Looking::NotYet => "Put the cursor in a paragraph to find reading on it.",
                Looking::Done | Looking::Unreachable => "Nothing to read further here.",
            };
            return shell::muted(msg).into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(readings_with(
                &self.sources,
                None,
                self.all_readings,
                cx.listener(|e, _, _, cx| {
                    e.all_readings = !e.all_readings;
                    cx.notify();
                }),
                |ix, r| {
                    let reading = r.resource.clone();
                    let cite = shell::pressable(div().id(("cite", ix)), Role::Button, format!("Cite in a footnote: {}", r.resource.title))
                        .text_size(px(11.5))
                        .text_color(c(colors::ACCENT))
                        .hover(|s| s.underline())
                        .tooltip(|window, cx| Tooltip::new("Cite it in a footnote where the cursor is").build(window, cx))
                        .child("Cite")
                        .on_click(cx.listener(move |e, _, window, cx| e.cite_reading(reading.clone(), window, cx)));
                    Some(cite.into_any_element())
                },
            ))
            .children((self.looking == Looking::Busy).then(|| shell::muted("Finding more…")))
            .into_any_element()
    }

    fn render_discuss(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let rows = self.dialogues.iter().enumerate().map(|(ix, d)| {
            let id: DialogueId = d.id;
            shell::pressable(div().id(("essay-dlg", ix)), Role::Button, d.title.clone())
                .p(px(8.))
                .rounded(px(7.))
                .hover(|s| s.bg(c(colors::HOVER)))
                .flex()
                .flex_row()
                .gap(px(8.))
                .child(shell::icon(IconName::MessageCircle, 14., colors::TEXT_MUTED))
                .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).child(d.title.clone()))
                .on_click(move |_, window, cx| {
                    with_workspace(window, cx, move |ws, window, cx| ws.open(Screen::Dialogue { id: Some(id) }, window, cx))
                })
        });
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().key_context(ASK).child(Textarea::new(&self.discuss).aria_label("Ask about this section")))
            .child(
                Button::new("discuss-start")
                    .icon(IconName::MessageCircle)
                    .label("Discuss this passage")
                    .small()
                    .ghost()
                    .on_click(cx.listener(|e, _, window, cx| e.discuss_section(window, cx))),
            )
            .child(self.critic.clone())
            .children((!self.dialogues.is_empty()).then(|| shell::section_title("Recent dialogues")))
            .children(rows)
            .into_any_element()
    }
}

/// What a source row may open: the title's link (the primary page) and one quiet secondary link (the free copy, or a
/// "Find in library" catalog search when there is no primary page). Links come from `RankedResource::links`
/// (`cb_types::links::resolve_links`) and are re-checked here and again on click; raw source URLs are never opened.
pub fn source_actions(r: &RankedResource) -> (Option<SafeLink>, Option<SafeLink>) {
    actions_of(&r.resource, &r.links)
}

fn actions_of(res: &Resource, found: &SourceLinks) -> (Option<SafeLink>, Option<SafeLink>) {
    let ok = |l: &Option<SafeLink>| l.clone().filter(|l| links::recheck(l).is_some());
    let primary = ok(&found.primary);
    let secondary = ok(&found.free_copy)
        .or_else(|| if primary.is_none() { links::library_search(res) } else { None });
    (primary, secondary)
}

/// Opens a link only if it still passes the link policy (defense in depth).
fn open_checked(link: &SafeLink, cx: &mut App) {
    if let Some(url) = links::recheck(link) {
        cx.open_url(&url);
    }
}

/// Shown where reading would be when no source answered.
pub(crate) fn unreachable_note(on_retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(shell::muted("Couldn't reach the places reading comes from. Are you online?"))
        .child(
            div().flex().child(
                shell::pressable(div().id("look-again"), Role::Button, "Look for reading again")
                    .text_size(px(12.5))
                    .text_color(c(colors::ACCENT))
                    .hover(|s| s.underline())
                    .child("Try again")
                    .on_click(on_retry),
            ),
        )
}

/// "Used in: On time", for a note that is in an essay already.
pub(crate) fn used_in(placements: &[cb_types::Placement]) -> Option<String> {
    let mut titles: Vec<&str> = Vec::new();
    for p in placements {
        if !titles.contains(&p.doc_title.as_str()) {
            titles.push(&p.doc_title);
        }
    }
    (!titles.is_empty()).then(|| format!("Used in: {}", titles.join(", ")))
}

/// The first three readings, and a "More" link when there are others.
pub(crate) fn readings(
    list: &[RankedResource],
    from: Option<ReadingFrom>,
    all: bool,
    on_more: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui_kit::Div {
    readings_with(list, from, all, on_more, |_, _| None)
}

/// `readings` with something to do with each of them, after its links. `from` is the note they were found for.
fn readings_with(
    list: &[RankedResource],
    from: Option<ReadingFrom>,
    all: bool,
    on_more: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    more: impl Fn(usize, &RankedResource) -> Option<gpui_kit::AnyElement>,
) -> gpui_kit::Div {
    let shown = if all { list.len() } else { FIRST_READINGS };
    let label = if all { "Fewer" } else { "More" };
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .children(list.iter().take(shown).enumerate().map(|(ix, r)| {
            let later = crate::reading::Later { ix, reading: r.resource.clone(), from: from.clone() };
            source_row(ix, &r.resource, &r.links, more(ix, r).into_iter().chain([later.into_any_element()]).collect())
        }))
        .children((list.len() > FIRST_READINGS).then(|| {
            div().flex().child(
                shell::pressable(div().id("more-readings"), Role::Button, format!("{label} readings"))
                    .text_size(px(12.5))
                    .text_color(c(colors::ACCENT))
                    .hover(|s| s.underline())
                    .child(label)
                    .on_click(on_more),
            )
        }))
}

/// One source: title (opens the primary page) + byline ("Sirois & Pychyl · 2013 · Paper") + a quiet line with the
/// destination domain and "Free to read" / "Find in library", and then what else can be done with it.
pub(crate) fn source_row(ix: usize, res: &Resource, links: &SourceLinks, more: Vec<gpui_kit::AnyElement>) -> gpui_kit::Div {
    let mut by = Vec::new();
    if !res.authors.is_empty() {
        by.push(res.authors.iter().take(2).cloned().collect::<Vec<_>>().join(" & "));
    }
    if let Some(y) = res.year {
        by.push(y.to_string());
    }
    by.push(format!("{:?}", res.kind));
    let (primary, secondary) = actions_of(res, links);
    let title = div()
        .id(("source-title", ix))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(c(colors::TEXT))
        .line_clamp(2)
        .child(res.title.clone());
    let title = match primary.clone() {
        Some(link) => shell::pressable(title, Role::Link, res.title.clone())
            .hover(|s| s.underline())
            .on_click(move |_, _, cx| open_checked(&link, cx)),
        None => title,
    };
    let quiet = |t: String| div().text_size(px(11.5)).text_color(c(colors::TEXT_MUTED)).child(t);
    let host = primary.as_ref().map(|p| p.host.clone());
    let second = secondary.map(|link| {
        let label = match link.kind {
            LinkKind::LibrarySearch => "Find in library".to_string(),
            _ if host.as_deref() == Some(link.host.as_str()) => "Free to read".to_string(),
            _ => format!("Free to read · {}", link.host),
        };
        shell::pressable(div().id(("source-more", ix)), Role::Link, format!("{label}: {}", res.title))
            .text_size(px(11.5))
            .text_color(c(colors::ACCENT))
            .hover(|s| s.underline())
            .child(label)
            .on_click(move |_, _, cx| open_checked(&link, cx))
    });
    let links_line = (host.is_some() || second.is_some() || !more.is_empty()).then(|| {
        div().flex().flex_row().flex_wrap().gap_x(px(10.)).children(host.map(quiet)).children(second).children(more)
    });
    div().flex().flex_col().gap(px(2.)).child(title).child(shell::muted(by.join(" · "))).children(links_line)
}

/// Parses a quiet essay target in words. Blank or zero clears the target.
pub fn parse_target_words(raw: &str) -> Result<Option<u32>, &'static str> {
    let clean: String = raw.chars().filter(|c| !matches!(c, ' ' | ',' | '_' | '\t')).collect();
    if clean.is_empty() {
        return Ok(None);
    }
    let n: u32 = clean.parse().map_err(|_| "Enter a whole number of words, or leave it blank to clear.")?;
    if n == 0 {
        return Ok(None);
    }
    if n > 1_000_000 {
        return Err("Choose a target up to 1,000,000 words.");
    }
    Ok(Some(n))
}

/// "1,284 words", or "420 of 1,500 words" / "1,500 of 1,500 words · reached" when a target is set.
pub(super) fn words_label(words: usize, target: Option<u32>) -> String {
    match target.filter(|n| *n > 0) {
        None => {
            if words == 1 {
                "1 word".into()
            } else {
                format!("{} words", thousands(words))
            }
        }
        Some(goal) => {
            let goal_n = goal as usize;
            if words >= goal_n {
                format!("{} of {} words · reached", thousands(words), thousands(goal_n))
            } else {
                format!("{} of {} words", thousands(words), thousands(goal_n))
            }
        }
    }
}

pub(crate) fn default_format(kind: EntryKind) -> InsertFormat {
    if matches!(kind, EntryKind::Quote | EntryKind::Excerpt) {
        InsertFormat::BlockQuote
    } else {
        InsertFormat::OwnWords { force_original: false }
    }
}

/// A dialogue is being started.
#[derive(Default)]
struct Starting(bool);

impl Global for Starting {}

/// Starts a dialogue in the open mode and opens it as a tab; `failed` runs when it could not start. While one is
/// being started nothing else is: Enter pressed twice would start two.
pub(crate) fn start_and_open(
    seed: Seed,
    first_message: Option<String>,
    failed: impl FnOnce(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    start_saying(seed, Saying::Author(first_message), failed, window, cx);
}

/// Who says the first words of a dialogue.
pub(crate) enum Saying {
    /// The author, or nobody yet.
    Author(Option<String>),
    /// The AI: something it has said already.
    Ai { title: String, words: String },
}

pub(crate) fn start_saying(
    seed: Seed,
    saying: Saying,
    failed: impl FnOnce(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if std::mem::replace(&mut cx.default_global::<Starting>().0, true) {
        failed(window, cx);
        return;
    }
    let (title, first_message, point) = match saying {
        Saying::Author(first) => (first.as_deref().map(crate::dialogue::title_from), first, None),
        Saying::Ai { title, words } => (Some(title), None, Some(words)),
    };
    let start = StartDialogue {
        mode: DialogueMode::Open,
        seed,
        // Without a question the core names it after what is discussed.
        title,
        first_message,
        challenge: Challenge::Gentle,
        use_book: true,
        depth: None,
    };
    let core = cb_ui_kit::core(cx);
    let pending = match point {
        Some(point) => core.discuss_point(start, point),
        None => core.start_dialogue(start),
    };
    window
        .spawn(cx, async move |cx| {
            let r = pending.await;
            cx.update(|window, cx| {
                cx.default_global::<Starting>().0 = false;
                match r {
                    Ok(d) => with_workspace(window, cx, move |ws, window, cx| {
                        ws.open(Screen::Dialogue { id: Some(d.id) }, window, cx)
                    }),
                    Err(e) => {
                        let why = if e.detail.is_empty() { &e.title } else { &e.detail };
                        set_status(window, cx, format!("Couldn't start a dialogue: {why}"));
                        failed(window, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
}

impl Render for EssayScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity().downgrade();
        let wide = crate::page_width(cx.entity_id(), window, cx);
        let narrow = wide < NARROW;
        let name = match &self.renaming {
            Some((name, _)) => {
                div().flex_1().min_w_0().max_w(px(320.)).ml(px(4.)).child(name.clone()).into_any_element()
            }
            None => shell::pressable(div().id("essay-title"), Role::Button, format!("{}, rename", self.title()))
                .aria_keyshortcuts("F2")
                .min_w_0()
                .px(px(6.))
                .py(px(3.))
                .rounded(px(5.))
                .truncate()
                .text_color(c(colors::TEXT))
                .hover(|s| s.bg(c(colors::HOVER)))
                .tooltip(|window, cx| Tooltip::new("Rename (F2)").build(window, cx))
                .child(self.title())
                .on_click(cx.listener(|s, _, window, cx| s.rename(window, cx)))
                .into_any_element(),
        };
        let place = self.render_place(narrow);
        let first = place.is_none() && self.renaming.is_none();
        let breadcrumb = div()
            .flex_1()
            .min_w_0()
            // What comes first begins where the words over any page do.
            .ml(px(if first { -6. } else { 0. }))
            .mr(px(if narrow { 4. } else { 12. }))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .children(place)
            .child(name);
        let listed = self.editor.read(cx).editor.bibliography().is_some();
        let has_chapter =
            self.doc.as_ref().is_some_and(|d| crate::from_lesson::has_chapter(cb_types::WorkRef::Essay(d.id), cx));
        let insert = Button::new("essay-insert")
            .icon(IconName::CornerDownLeft)
            .tooltip("Insert from Common Book (Ctrl+;)")
            .small()
            .ghost()
            .on_click(cx.listener(|s, _, window, cx| s.open_insert_picker(window, cx)));
        let header_actions = div()
            .flex()
            .flex_row()
            .flex_none()
            .gap(px(4.))
            .child(if narrow { insert.accessibility_label("Insert") } else { insert.label("Insert") })
            .child(
                Button::new("essay-save")
                    .label(if self.saved == self.edits { "Saved" } else { "Save" })
                    .tooltip("Save now (Ctrl+S)")
                    .small()
                    .ghost()
                    .on_click(cx.listener(|s, _, window, cx| s.save(SaveReason::Explicit, window, cx))),
            )
            .child(
                Button::new("essay-more")
                    .icon(IconName::Ellipsis)
                    .tooltip("Rename, move, versions, bibliography, export, print, delete")
                    .small()
                    .ghost()
                    .dropdown_menu(move |menu, _, cx| {
                        let item = |label: &'static str, f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                            let me = me.clone();
                            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                me.update(cx, |s, cx| f(s, window, cx)).ok();
                            })
                        };
                        let menu = if has_chapter {
                            menu.item(item("Go to the chapter", Self::go_to_chapter)).separator()
                        } else {
                            menu
                        };
                        menu.item(item("Rename", Self::rename))
                            .item(item("Move to…", Self::move_to))
                            .item(item("Version history", Self::open_history))
                            .item(PopupMenuItem::new("Focus mode").action(Box::new(cb_ui_kit::ToggleFocusMode)))
                            .item(
                                PopupMenuItem::new("Dim other paragraphs")
                                    .checked(essay_look::dims_other_paragraphs(cx))
                                    .action(Box::new(ToggleDimParagraphs)),
                            )
                            .item(item("Show this essay beside", Self::show_beside))
                            .item(item("Target length…", Self::edit_target))
                            .item(item("Leave a note for next time", Self::leave_note))
                            .separator()
                            .item(item(if listed { "Update bibliography" } else { "Add bibliography" }, Self::add_bibliography))
                            .item(item("Export to Word…", Self::export_to_word))
                            .item(item("Export to PDF…", Self::export_to_pdf))
                            .item(item("Print…", Self::print))
                            .separator()
                            .item(item("Delete essay", Self::delete))
                    }),
            )
            .child(
                Button::new("essay-side")
                    .icon(IconName::PanelRight)
                    .tooltip(if self.side_open {
                        "Close the side panel"
                    } else {
                        "Outline, argument, notes, reading and discussion"
                    })
                    .small()
                    .ghost()
                    .selected(self.side_open)
                    .aria_expanded(self.side_open)
                    .on_click(cx.listener(|s, _, _, cx| s.toggle_side(cx))),
            );
        let banner = self.read_only.clone().or_else(|| self.error.clone()).map(|msg| {
            div().px(px(20.)).py(px(6.)).text_size(px(12.)).text_color(c(colors::WARN)).child(msg)
        });
        let segs = [
            (Pane::Outline, "Outline"),
            (Pane::Argument, "Argument"),
            (Pane::Related, "Notes"),
            (Pane::Sources, "Reading"),
            (Pane::Discuss, "Discuss"),
        ]
        .map(|(p, label)| {
            let on = p == self.pane;
            shell::pressable(div().id(label), Role::Tab, label)
                .aria_selected(on)
                // As much room as its word needs: there are five of them.
                .flex_auto()
                .px(px(4.))
                .h(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .text_size(px(12.5))
                .text_color(c(if on { colors::TEXT } else { colors::TEXT_STATUS }))
                .when_on(on)
                .child(label)
                .on_click(cx.listener(move |e, _, _, cx| e.set_pane(p, cx)))
        });
        // In focus mode only the text is left, and the title while it is being changed.
        let alone = cb_ui_kit::page_alone(cx);
        self.editor.update(cx, |v, cx| v.keep_in_middle = alone && essay_look::keeps_the_middle(cx));
        let fits = wide >= SIDE + BESIDE_SIDE;
        self.fit_side(fits, cx);
        let side_shown = self.side_open && !alone;
        self.side_over = side_shown && !fits;
        let over = self.side_over;
        let page = if side_shown && !over { wide - SIDE } else { wide };
        let around = crate::around_text(page);
        // Remarks and times stand in what is free of the page beside the lines.
        let mut times = Times::of(&self.editor, cx);
        let (width, free) = times::room(&self.editor, times.as_mut(), page, around, cx);
        let side = side_shown.then(|| {
            let parts = || div().flex().flex_col().gap(px(14.));
            let pane = match self.pane {
                Pane::Outline => parts().child(self.outline.clone()).child(self.cuttings.clone()).into_any_element(),
                Pane::Argument => self.argument.clone().into_any_element(),
                Pane::Related => parts()
                    .child(self.aside.clone())
                    .children(self.render_related(window, cx))
                    .children(self.render_earlier(cx))
                    .into_any_element(),
                Pane::Sources => self.render_sources(cx),
                Pane::Discuss => self.render_discuss(cx),
            };
            let panel = div().id("inspector").role(Role::Complementary).aria_label("Side panel");
            let panel = if over {
                panel.absolute().top_0().right_0().max_w_full().occlude().shadow_lg()
            } else {
                panel.flex_none()
            };
            let inside = div()
                .id("inspector-body")
                .size_full()
                .p(px(14.))
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(
                    div()
                        .id("inspector-tabs")
                        .role(Role::TabList)
                        .aria_label("Side panel")
                        .p(px(2.))
                        .flex()
                        .flex_row()
                        .rounded(px(7.))
                        .bg(c(colors::POPOVER))
                        .border_1()
                        .border_color(c(colors::BORDER))
                        .children(segs),
                )
                .child(pane);
            let inside = cb_ui_kit::scrolls(inside);
            let inside = if self.pane == Pane::Related { inside.tracked(&self.written.scroll) } else { inside };
            panel
                .w(px(SIDE))
                .h_full()
                .bg(c(colors::RIGHT_PANEL))
                .border_l_1()
                .border_color(c(colors::BORDER))
                .child(inside)
        });
        let above = match (alone, narrow) {
            (true, _) => 72.,
            (_, true) => 16.,
            _ => 40.,
        };
        let top = px(above);
        let beside = self.margin.update(cx, |m, cx| m.draw(page, free, above, alone, times, cx));
        let text = div()
            .relative()
            // A click on what is seen of the text beside the panel goes back to it.
            .on_mouse_down(MouseButton::Left, cx.listener(|s, _, _, cx| s.uncover_text(cx)))
            // Beside the text too, where there is nothing but the page.
            .on_scroll(cx.listener(|s, e, window, cx| s.editor.update(cx, |v, cx| v.wheel(e, window, cx))))
            .flex_1()
            .min_w_0()
            .h_full()
            .pt(top)
            .px(px(around))
            .flex()
            .justify_center()
            .child(div().w_full().max_w(px(width)).h_full().child(self.editor.clone()))
            // After the text: they look for its lines.
            .children(beside)
            .children(self.note_box());
        let text = cb_ui_kit::around("essay-text", &self.editor.read(cx).scroll_handle(), text).free(top).shy(alone);
        div()
            .id("essay")
            .key_context(CONTEXT)
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|s, _: &SaveEssay, window, cx| s.save(SaveReason::Explicit, window, cx)))
            .on_action(cx.listener(|s, _: &InsertFromBook, window, cx| s.open_insert_picker(window, cx)))
            .on_action(cx.listener(|s, _: &RenameEssay, window, cx| s.rename(window, cx)))
            .on_action(cx.listener(|s, _: &crate::GoToChapter, window, cx| s.go_to_chapter(window, cx)))
            .on_action(cx.listener(|s, _: &PutAside, window, cx| s.put_aside(window, cx)))
            .on_action(cx.listener(|s, _: &WriteRemark, window, cx| s.write_remark(window, cx)))
            .on_action(cx.listener(|s, _: &LeaveNote, window, cx| s.leave_note(window, cx)))
            .on_action(cx.listener(|s, _: &ShowEssayBeside, window, cx| s.show_beside(window, cx)))
            .on_action(cx.listener(|s, _: &WriteObjection, window, cx| s.write_objection(window, cx)))
            .on_action(cx.listener(|s, _: &WrittenBefore, window, cx| s.written_before(window, cx)))
            .on_action(cx.listener(|s, _: &AddBibliography, window, cx| s.add_bibliography(window, cx)))
            .on_action(cx.listener(|s, _: &cb_ui_richtext::OpenCitedBook, window, cx| s.open_cited_book(window, cx)))
            .on_action(cx.listener(|s, _: &ExportToWord, window, cx| s.export_to_word(window, cx)))
            .on_action(cx.listener(|s, _: &ExportToPdf, window, cx| s.export_to_pdf(window, cx)))
            .on_action(cx.listener(|s, _: &PrintEssay, window, cx| s.print(window, cx)))
            .on_action(|_: &ToggleSpelling, window, cx| spelling::toggle(window, cx))
            .on_action(|_: &ToggleDimParagraphs, window, cx| essay_look::toggle_dim_other_paragraphs(window, cx))
            .on_action(cx.listener(|s, _: &SetTargetLength, window, cx| s.edit_target(window, cx)))
            .children((!alone || self.renaming.is_some()).then(|| shell::page_header(breadcrumb, header_actions)))
            .children((!alone).then(|| formatting_toolbar(&self.editor, wide, cx)))
            .children(banner)
            .children(self.asking_bar(cx))
            .children(self.target_bar(cx))
            .children(self.gaps_bar(cx))
            .children(following_bar(&self.editor, cx))
            .children(self.note_line(width, around, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(text)
                    .children(side),
            )
    }
}

trait OnExt: Sized {
    fn when_on(self, on: bool) -> Self;
}
impl OnExt for gpui_kit::Stateful<gpui_kit::Div> {
    fn when_on(self, on: bool) -> Self {
        if on { self.bg(c(colors::SEGMENT)).font_weight(FontWeight::MEDIUM) } else { self }
    }
}

impl gpui_kit::Focusable for EssayScreen {
    fn focus_handle(&self, cx: &App) -> gpui_kit::FocusHandle {
        self.editor.focus_handle(cx)
    }
}

#[cfg(test)]
mod source_link_tests {
    use super::source_actions;
    use cb_types::links::{LinkKind, SafeLink, resolve_links};
    use cb_types::{RankedResource, Resource, ResourceId, ResourceKind, ScoreFeatures, SuggestionState};

    fn ranked(kind: ResourceKind, url: &str, doi: Option<&str>, oa: Option<&str>) -> RankedResource {
        let resource = Resource {
            id: ResourceId::new(),
            kind,
            title: "Akrasia".into(),
            authors: Vec::new(),
            year: None,
            venue: None,
            doi: doi.map(Into::into),
            url: url.into(),
            oa_url: oa.map(Into::into),
            snippet: None,
            citations: None,
            hits: Vec::new(),
        };
        RankedResource {
            links: resolve_links(&resource),
            resource,
            score: 0.5,
            features: ScoreFeatures {
                semantic: None,
                lexical: 0.0,
                rrf: 0.0,
                llm: None,
                authority: 0.0,
                impact: 0.0,
                access: 0.0,
            },
            relation: None,
            why: None,
            state: SuggestionState::Suggested,
        }
    }

    #[test]
    fn rows_open_only_checked_links() {
        let (p, s) = source_actions(&ranked(ResourceKind::Encyclopedia, "https://iep.utm.edu/akrasia/", None, None));
        assert_eq!(p.unwrap().url, "https://iep.utm.edu/akrasia/");
        assert_eq!(s, None);

        let (p, s) = source_actions(&ranked(
            ResourceKind::Paper,
            "https://openalex.org/W1",
            Some("10.3389/fpsyg.2014.00611"),
            Some("https://www.frontiersin.org/articles/10.3389/fpsyg.2014.00611/pdf"),
        ));
        assert_eq!(p.unwrap().host, "doi.org");
        assert_eq!(s.unwrap().kind, LinkKind::FreeCopy);

        // Nothing trusted: no primary link, only our own catalog search.
        let (p, s) = source_actions(&ranked(ResourceKind::Paper, "javascript:alert(1)", Some("nope"), Some("https://evil.example/x.pdf")));
        assert_eq!(p, None);
        assert_eq!(s.unwrap().kind, LinkKind::LibrarySearch);

        // A tampered stored link is dropped before display.
        let mut r = ranked(ResourceKind::Encyclopedia, "https://iep.utm.edu/akrasia/", None, None);
        r.links.primary = Some(SafeLink { url: "https://evil.example/".into(), host: "iep.utm.edu".into(), kind: LinkKind::Entry });
        let (p, s) = source_actions(&r);
        assert_eq!(p, None);
        assert_eq!(s.unwrap().kind, LinkKind::LibrarySearch);
    }

    #[test]
    fn target_words_parsing_and_label() {
        use super::{parse_target_words, words_label};

        assert_eq!(parse_target_words(""), Ok(None));
        assert_eq!(parse_target_words("   "), Ok(None));
        assert_eq!(parse_target_words("0"), Ok(None));
        assert_eq!(parse_target_words("1,500"), Ok(Some(1500)));
        assert_eq!(parse_target_words(" 2 000 "), Ok(Some(2000)));
        assert!(parse_target_words("abc").is_err());
        assert!(parse_target_words("2000000").is_err());

        assert_eq!(words_label(1, None), "1 word");
        assert_eq!(words_label(1284, None), "1,284 words");
        assert_eq!(words_label(420, Some(1500)), "420 of 1,500 words");
        assert_eq!(words_label(1500, Some(1500)), "1,500 of 1,500 words · reached");
        assert_eq!(words_label(1720, Some(1500)), "1,720 of 1,500 words · reached");
    }
}
