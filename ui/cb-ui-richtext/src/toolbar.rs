//! Public editing API used by the screens (load/save/insert, toolbar commands) and the Studio
//! formatting toolbar (studio-ui.md §5).
//!
//! TODO(prototype): zoom menu, Insert menu (divider, table, image).

use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::{
    Action, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Rems, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, rems, rgb, rgba,
};

use cb_richtext::edit::ListChoice;
use cb_richtext::{BlockKind, Editor, ListKind, Marks, markdown};

use crate::layout::Palette;
use crate::{BarKind, RichTextEvent, RichTextView};

/// Paragraph style shown in (and set from) the toolbar's style menu. `Quote` is a Normal paragraph
/// inside a block quote; setting it toggles the quote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParagraphStyle {
    Normal,
    Title,
    Heading(u8),
    Quote,
    /// A paragraph with a number the text can refer to.
    Premise,
    Footnote,
    /// Code, Rule and verbatim (Raw) blocks: shown, not settable in the prototype.
    Other,
}

impl ParagraphStyle {
    pub fn label(self) -> &'static str {
        match self {
            ParagraphStyle::Normal => "Normal text",
            ParagraphStyle::Title => "Title",
            ParagraphStyle::Heading(1) => "Heading 1",
            ParagraphStyle::Heading(2) => "Heading 2",
            ParagraphStyle::Heading(_) => "Heading 3",
            ParagraphStyle::Quote => "Quote",
            ParagraphStyle::Premise => "Premise (1)",
            ParagraphStyle::Footnote => "Footnote",
            ParagraphStyle::Other => "Other",
        }
    }
}

/// Everything a toolbar renders: pressed marks, current style, enabled states, zoom.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarState {
    /// Marks on across the whole selection (or the typing style at a caret).
    pub marks: Marks,
    pub style: ParagraphStyle,
    pub list: Option<ListChoice>,
    pub in_quote: bool,
    /// Target of the link under the caret.
    pub link: Option<String>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub read_only: bool,
    pub title_allowed: bool,
    pub headings_allowed: bool,
    pub zoom: f32,
    pub words: usize,
    pub dirty: bool,
    pub find_open: bool,
}

/// Every command the formatting toolbar (and other screens) can run on the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatCommand {
    Bold,
    Italic,
    Underline,
    Strikethrough,
    Normal,
    Title,
    Heading(u8),
    /// Toggles a block quote around the selected paragraphs.
    Quote,
    /// Makes the selected paragraphs numbered premises, or plain ones again.
    Premise,
    BulletedList,
    NumberedList,
    Checklist,
    /// Ticks or clears the task item at the caret.
    ToggleChecked,
    Indent,
    Outdent,
    /// Opens the link bar (Ctrl+K); `RichTextView::set_link` sets a link directly.
    Link,
    RemoveLink,
    /// A new footnote at the caret; in a note, back to the text.
    Footnote,
    /// Marks what is still to be written.
    Gap,
    Undo,
    Redo,
    SelectAll,
    Copy,
    Cut,
    Paste,
    PastePlain,
    PasteMarkdown,
    Find,
    FindNext,
    FindPrevious,
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

impl FormatCommand {
    /// The paragraph-style command for `style` (None for `Other`).
    pub fn for_style(style: ParagraphStyle) -> Option<FormatCommand> {
        Some(match style {
            ParagraphStyle::Normal => FormatCommand::Normal,
            ParagraphStyle::Title => FormatCommand::Title,
            ParagraphStyle::Heading(n) => FormatCommand::Heading(n),
            ParagraphStyle::Quote => FormatCommand::Quote,
            ParagraphStyle::Premise => FormatCommand::Premise,
            ParagraphStyle::Footnote | ParagraphStyle::Other => return None,
        })
    }
}

impl Palette {
    /// Prose colours of the Studio look (docs/design/studio-tokens.json; light: cb-ui-kit's `theme::colors`).
    pub fn studio(light: bool) -> Self {
        if light {
            Palette {
                text: rgb(0x1E1E23).into(),
                muted: rgb(0x63636E).into(),
                link: rgb(0x4A48C4).into(),
                selection: rgba(0x5250D833).into(),
                caret: rgb(0x4A48C4).into(),
                quote_bar: rgb(0xC9C9D3).into(),
                code_bg: rgb(0xF0F0F4).into(),
                rule: rgb(0xDCDCE4).into(),
                squiggle: rgb(0xC0322A).into(),
                search: rgba(0xE5B64A66).into(),
                gap: rgba(0xD9773A2E).into(),
                remark: rgba(0x00000059).into(),
            }
        } else {
            Palette {
                text: rgb(0xDEDEE3).into(),
                muted: rgb(0x8C8C96).into(),
                link: rgb(0xA5A3FF).into(),
                selection: rgba(0x5250D859).into(),
                caret: rgb(0xA5A3FF).into(),
                quote_bar: rgb(0x3A3B45).into(),
                code_bg: rgb(0x1A1B20).into(),
                rule: rgb(0x2A2B31).into(),
                squiggle: rgb(0xE5534B).into(),
                search: rgba(0xD9A54A55).into(),
                gap: rgba(0xE08A503D).into(),
                remark: rgba(0xFFFFFF59).into(),
            }
        }
    }
}

/// A length that grows with the app's text size (the theme's font size is the rem).
pub(crate) fn u(v: f32) -> Rems {
    rems(v / 16.)
}

impl RichTextView {
    /// Studio look: Source Serif 4 prose; the colours follow the app's light or dark theme.
    pub fn use_studio_style(&mut self, prose_family: impl Into<SharedString>) {
        self.typography.body = prose_family.into();
        self.palette = Palette::studio(false);
        self.studio = Some(false);
        self.shared.borrow_mut().cache.clear();
    }

    /// Replaces the whole document (new undo history). Emits no `Changed` event.
    pub fn load_markdown(&mut self, markdown: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.stop_following();
        self.editor = Editor::from_markdown(markdown);
        self.mark_saved();
        self.highlights.clear();
        self.forget_spelling();
        self.typed_at = None;
        self.bar = None;
        {
            let mut sh = self.shared.borrow_mut();
            sh.cache.clear();
            sh.visible.clear();
            sh.scroll = None;
            sh.numbers.forget();
        }
        window.invalidate_character_coordinates();
        cx.emit(RichTextEvent::SelectionChanged);
        cx.notify();
    }

    /// Puts another text in place of this one, as one step that Ctrl+Z takes back, and stays about where it was. Emits no
    /// `Changed` event: whoever replaces it knows what it is.
    pub fn replace_text(&mut self, markdown: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.stop_following();
        let scroll = self.shared.borrow().scroll;
        let top = scroll.map(|s| self.editor.anchor_at(cb_richtext::edit::Position { block: s.block, offset: 0 }));
        self.editor.replace_text(markdown, Instant::now());
        self.highlights.clear();
        self.typed_at = None;
        {
            let mut sh = self.shared.borrow_mut();
            sh.visible.clear();
            if let (Some(scroll), Some(top)) = (&mut sh.scroll, top) {
                scroll.block = self.editor.resolve_anchor(top).block;
            }
            sh.autoscroll = false;
        }
        self.refresh_find(cx);
        window.invalidate_character_coordinates();
        cx.emit(RichTextEvent::SelectionChanged);
        cx.notify();
    }

    /// Shows `doc` in place of the text, for a view that only shows what is written elsewhere and has no history of its
    /// own. The numbers of notes and premises are counted again, what is found is looked for again, and the view stays
    /// about where it was: if the paragraph at its top is gone, the one that is now in its place is at the top.
    pub fn show_document(&mut self, doc: cb_richtext::Document, cx: &mut Context<Self>) {
        let top = self.shared.borrow().scroll.map(|s| (s.block, self.editor.doc.blocks.iter().position(|b| b.id == s.block)));
        let old = std::mem::replace(&mut self.editor.doc, doc);
        // Its version does not change with a document put in whole: what a screen reader is given is made again.
        self.spoken = None;
        {
            let mut sh = self.shared.borrow_mut();
            sh.numbers.forget();
            let blocks = &self.editor.doc.blocks;
            if let (Some(scroll), Some((block, Some(ix)))) = (&mut sh.scroll, top)
                && !blocks.iter().any(|b| b.id == block)
            {
                // The paragraph at the top went (merged, cut, or deleted with others): the first one after it that is still
                // there, which the reader had not reached; else the last one before it; else the one now at its place.
                let still: std::collections::HashSet<cb_richtext::BlockId> = blocks.iter().map(|b| b.id).collect();
                let after = old.blocks.get(ix + 1..).and_then(|rest| rest.iter().find(|b| still.contains(&b.id)));
                let before = || old.blocks[..ix.min(old.blocks.len())].iter().rev().find(|b| still.contains(&b.id));
                let at = || blocks.get(ix.min(blocks.len().saturating_sub(1))).map(|b| b.id);
                if let Some(now) = after.or_else(before).map(|b| b.id).or_else(at) {
                    scroll.block = now;
                    scroll.offset = scroll.offset.min(gpui_kit::px(0.));
                }
            }
        }
        self.refresh_find(cx);
        cx.notify();
    }

    /// Takes the selection out of the text, as one undo step.
    pub fn delete_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.editor.history.barrier();
        self.editor.delete_selection_now(Instant::now());
        self.edited(window, cx);
    }

    /// The document as Markdown (what gets saved).
    pub fn save_markdown(&self) -> String {
        self.markdown()
    }

    /// Inserts a Markdown fragment at the caret as one undo step: a single plain paragraph is
    /// inserted inline, anything else (quotes, several paragraphs) as blocks. Its footnotes go to the notes.
    pub fn insert_at_caret(&mut self, fragment: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        let at = self.editor.selection().head;
        let mut blocks = markdown::parse_fragment(fragment);
        if blocks.is_empty() {
            return;
        }
        if blocks.iter().any(|(kind, ..)| kind.is_note()) {
            self.editor.insert_fragment_at(at, blocks, Instant::now());
        } else if blocks.len() == 1 && blocks[0].0 == BlockKind::Paragraph && blocks[0].1.is_empty() {
            let (_, _, inline) = blocks.remove(0);
            // Markdown trims the paragraph; keep the snippet's own outer spaces.
            let lead = &fragment[..fragment.len() - fragment.trim_start_matches(' ').len()];
            let trail = &fragment[fragment.trim_end_matches(' ').len()..];
            let now = Instant::now();
            let mut inline = inline;
            if !fragment.contains('\n') && !(lead.is_empty() && trail.is_empty()) {
                let end = inline.len();
                inline.replace(end..end, &cb_richtext::Inline::plain(trail));
                inline.replace(0..0, &cb_richtext::Inline::plain(lead));
            }
            self.editor.insert_inline_at(at, inline, now);
        } else {
            self.editor.insert_blocks_at(at, blocks, Instant::now());
        }
        self.edited(window, cx);
    }

    /// Runs one toolbar command (edits are one undo step each). Returns false when the command
    /// does not apply (read-only document, nothing selected to copy, Tab outside a list).
    pub fn command(&mut self, cmd: FormatCommand, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.commit_composition();
        let now = Instant::now();
        use FormatCommand as C;
        // Commands that do not edit, or edit through their own path.
        match cmd {
            C::Copy => return self.copy(cx),
            C::Cut => {
                self.cut(window, cx);
                return true;
            }
            C::Paste => {
                self.paste(false, false, window, cx);
                return true;
            }
            C::PastePlain => {
                self.paste(true, false, window, cx);
                return true;
            }
            C::PasteMarkdown => {
                self.paste(true, true, window, cx);
                return true;
            }
            C::Find => {
                self.open_bar(BarKind::Find, window, cx);
                return true;
            }
            C::FindNext | C::FindPrevious => {
                self.find_step(cmd == C::FindNext, window, cx);
                return true;
            }
            C::Link => {
                self.open_bar(BarKind::Link, window, cx);
                return !self.locked();
            }
            C::Footnote => return self.insert_footnote(window, cx),
            C::Premise => return self.toggle_premise(window, cx),
            C::Gap => return self.mark_gap(window, cx),
            C::ZoomIn | C::ZoomOut | C::ZoomReset => {
                let z = match cmd {
                    C::ZoomIn => self.zoom() + 0.1,
                    C::ZoomOut => self.zoom() - 0.1,
                    _ => 1.0,
                };
                self.set_zoom(z, cx);
                return true;
            }
            C::SelectAll => {
                self.editor.select_all();
                cx.emit(RichTextEvent::SelectionChanged);
                cx.notify();
                return true;
            }
            _ => {}
        }
        if self.locked() {
            return false;
        }
        let ed = &mut self.editor;
        match cmd {
            C::Bold => ed.toggle_mark(Marks::BOLD, now),
            C::Italic => ed.toggle_mark(Marks::ITALIC, now),
            C::Underline => ed.toggle_mark(Marks::UNDERLINE, now),
            C::Strikethrough => ed.toggle_mark(Marks::STRIKE, now),
            C::Normal => {
                // Normal text also leaves a block quote (the Quote style is a quoted paragraph).
                ed.set_block_kind(BlockKind::Paragraph, now);
                if ed.in_quote() {
                    ed.toggle_quote(now);
                }
            }
            C::Title => ed.set_block_kind(BlockKind::Title, now),
            C::Heading(n) => ed.set_block_kind(BlockKind::Heading(n.clamp(1, 3)), now),
            C::Quote => {
                if !ed.in_quote() {
                    ed.set_block_kind(BlockKind::Paragraph, now);
                }
                ed.toggle_quote(now)
            }
            C::BulletedList => ed.toggle_list(ListChoice::Bulleted, now),
            C::NumberedList => ed.toggle_list(ListChoice::Numbered, now),
            C::Checklist => ed.toggle_list(ListChoice::Checklist, now),
            C::ToggleChecked => {
                let id = ed.selection().head.block;
                if !ed.toggle_checked_at(id, now) {
                    return false;
                }
            }
            C::Indent => {
                if !ed.indent(now) {
                    return false;
                }
            }
            C::Outdent => {
                if !ed.outdent(now) {
                    return false;
                }
            }
            C::RemoveLink => ed.set_link(None, now),
            C::Undo => {
                ed.undo();
            }
            C::Redo => {
                ed.redo();
            }
            _ => {}
        }
        self.edited(window, cx);
        true
    }

    /// The state a toolbar renders (cheap; call from render).
    pub fn toolbar_state(&self) -> ToolbarState {
        let st = self.editor.active_state();
        let in_quote = self.editor.in_quote();
        let style = match st.block {
            BlockKind::Paragraph if in_quote => ParagraphStyle::Quote,
            BlockKind::Paragraph => ParagraphStyle::Normal,
            BlockKind::Title => ParagraphStyle::Title,
            BlockKind::Heading(n) => ParagraphStyle::Heading(n.min(3)),
            BlockKind::Note(_) => ParagraphStyle::Footnote,
            BlockKind::Premise(_) => ParagraphStyle::Premise,
            _ => ParagraphStyle::Other,
        };
        let list = match (st.list, st.task) {
            (_, true) => Some(ListChoice::Checklist),
            (Some(ListKind::Bullet(_)), _) => Some(ListChoice::Bulleted),
            (Some(ListKind::Ordered(_)), _) => Some(ListChoice::Numbered),
            (None, _) => None,
        };
        ToolbarState {
            marks: st.marks,
            style,
            list,
            in_quote,
            link: self.editor.link_at_caret().map(|(_, _, l)| l.url.clone()),
            can_undo: st.can_undo,
            can_redo: st.can_redo,
            read_only: self.locked(),
            title_allowed: st.title_allowed,
            headings_allowed: st.headings_allowed,
            zoom: self.zoom(),
            words: self.word_count(),
            dirty: self.is_dirty(),
            find_open: self.open_bar_kind() == Some(BarKind::Find),
        }
    }

    /// Words in the document (status bar).
    pub fn word_count(&self) -> usize {
        self.editor.doc.word_count()
    }

    /// Words in the selection (0 when collapsed).
    pub fn selected_word_count(&self) -> usize {
        if self.editor.selection().is_collapsed() { 0 } else { self.editor.selected_text().split_whitespace().count() }
    }
}

/// A format that has a button of its own, or an entry in the menu at the end of the row where that has no room.
struct Format {
    id: &'static str,
    icon: IconName,
    /// Its name, with the keys after it.
    tip: &'static str,
    /// Whether it is on at the caret. `None` if it is not something that can be on.
    on: Option<bool>,
    cmd: FormatCommand,
    action: fn() -> Box<dyn Action>,
}

impl Format {
    /// The menu shows the keys in its own way.
    fn name(&self) -> &'static str {
        self.tip.split(" (").next().unwrap_or(self.tip)
    }
}

/// How much of the row a button takes, and a line between two groups, each with the gap after it.
const BUTTON: f32 = 26.;
const LINE: f32 = 15.;
/// What is always there: the edges, undo and redo, the style and the search.
const ALWAYS: f32 = 24. + 3. * BUTTON + 2. * LINE + 126.;
const ZOOM: f32 = 2. * BUTTON + 50. + LINE;
/// So many of the formats are marks; the others are for paragraphs, behind a line.
const MARKS: usize = 6;

/// How many of `all` formats have a button in a row of this width, and whether the zoom has its buttons. What has none
/// is in a menu, which takes the room of a button itself.
fn that_fit(width: f32, all: usize) -> (usize, bool) {
    let takes = |n: usize| n as f32 * BUTTON + if n > MARKS { LINE } else { 0. };
    let room = width - ALWAYS;
    if room >= takes(all) + ZOOM {
        return (all, true);
    }
    ((0..=all).rev().find(|n| takes(*n) <= room - BUTTON).unwrap_or(0), false)
}

/// The 42 px Studio formatting toolbar for `editor` (studio-ui.md §5): history, paragraph-style
/// menu, marks and link, lists and quote, zoom and find. Every button is an icon whose tooltip is
/// also its name for screen readers. Presses never take focus from the editor (capture-phase
/// `prevent_default`, see tests/toolbar_focus.rs); the menus dispatch the editor's own actions to its
/// focus handle. `width` is how wide the row is, at text size 1: what stands at its end and has no room
/// is in a menu.
pub fn formatting_toolbar(editor: &Entity<RichTextView>, width: f32, cx: &App) -> impl IntoElement {
    let view = editor.read(cx);
    let st = view.toolbar_state();
    let focus = view.focus.clone();
    let ro = st.read_only;
    let line = cx.theme().border;
    let btn = |id: &'static str, icon: IconName, tip: &'static str, cmd: FormatCommand| {
        let ed = editor.clone();
        Button::new(id).icon(icon).small().ghost().tooltip(tip).on_click(move |_, window, cx| {
            ed.update(cx, |v, cx| {
                v.command(cmd, window, cx);
            });
        })
    };
    let sep = || div().flex_none().w(px(1.)).h(u(18.)).mx(u(6.)).bg(line);
    let style = st.style;
    let (title_ok, headings_ok) = (st.title_allowed, st.headings_allowed);
    let premise_ok = !matches!(style, ParagraphStyle::Title | ParagraphStyle::Footnote | ParagraphStyle::Other);
    let there = focus.clone();
    let style_menu = Button::new("tb-style")
        .label(style.label())
        .small()
        .ghost()
        .dropdown_caret(true)
        .w(u(124.))
        .accessibility_label(format!("Paragraph style: {}", style.label()))
        .disabled(ro)
        .dropdown_menu(move |menu, _, _| {
            use crate::{StyleHeading1, StyleHeading2, StyleHeading3, StyleNormal, StyleTitle, TogglePremise, ToggleQuote};
            menu.action_context(focus.clone())
                .menu_with_check("Normal text", style == ParagraphStyle::Normal, Box::new(StyleNormal))
                .menu_with_check_and_disabled("Title", style == ParagraphStyle::Title, Box::new(StyleTitle), !title_ok)
                .menu_with_check_and_disabled("Heading 1", style == ParagraphStyle::Heading(1), Box::new(StyleHeading1), !headings_ok)
                .menu_with_check_and_disabled("Heading 2", style == ParagraphStyle::Heading(2), Box::new(StyleHeading2), !headings_ok)
                .menu_with_check_and_disabled("Heading 3", style == ParagraphStyle::Heading(3), Box::new(StyleHeading3), !headings_ok)
                .menu_with_check("Quote", style == ParagraphStyle::Quote, Box::new(ToggleQuote))
                .menu_with_check_and_disabled("Premise (1)", style == ParagraphStyle::Premise, Box::new(TogglePremise), !premise_ok)
        });
    let zoom_label: SharedString = format!("{:.0}%", st.zoom * 100.).into();
    let ed = editor.clone();
    let zoom_reset = Button::new("tb-zoom").label(zoom_label).small().ghost().tooltip("Reset zoom (Ctrl+0)").on_click(move |_, window, cx| {
        ed.update(cx, |v, cx| {
            v.command(FormatCommand::ZoomReset, window, cx);
        });
    });
    let undo = btn("tb-undo", IconName::Undo2, "Undo (Ctrl+Z)", FormatCommand::Undo).disabled(!st.can_undo || ro);
    let redo = btn("tb-redo", IconName::Redo2, "Redo (Ctrl+Y)", FormatCommand::Redo).disabled(!st.can_redo || ro);
    let formats = formats(&st);
    let (fit, zoom) = that_fit(width, formats.len());
    let mut buttons = Vec::new();
    for (ix, f) in formats.iter().enumerate().take(fit) {
        if ix == MARKS {
            buttons.push(sep().into_any_element());
        }
        let button = btn(f.id, f.icon.clone(), f.tip, f.cmd).disabled(ro);
        buttons.push(match f.on {
            Some(on) => button.selected(on).toggled(on).into_any_element(),
            None => button.into_any_element(),
        });
    }
    let more = (!zoom).then(|| {
        let rest: Vec<_> = formats[fit..].iter().map(|f| (f.name(), f.on == Some(true), f.action)).collect();
        Button::new("tb-more")
            .icon(IconName::Ellipsis)
            .small()
            .ghost()
            .tooltip("More")
            .selected(rest.iter().any(|(_, on, _)| *on))
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu.action_context(there.clone());
                for (ix, (name, on, action)) in rest.iter().enumerate() {
                    if ix > 0 && fit + ix == MARKS {
                        menu = menu.separator();
                    }
                    menu = menu.menu_with_check_and_disabled(*name, *on, action(), ro);
                }
                let menu = if rest.is_empty() { menu } else { menu.separator() };
                menu.menu("Zoom in", Box::new(crate::ZoomIn))
                    .menu("Zoom out", Box::new(crate::ZoomOut))
                    .menu("Reset zoom", Box::new(crate::ZoomReset))
            })
    });
    let row = div()
        .id("format-toolbar")
        .role(Role::Toolbar)
        .aria_label("Formatting")
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .h(u(42.))
        .flex_none()
        .px(u(12.))
        .flex()
        .flex_row()
        .items_center()
        .gap(u(2.))
        .border_b_1()
        .border_color(line)
        .child(undo)
        .child(redo)
        .child(sep())
        .child(style_menu)
        .child(sep())
        .children(buttons)
        .children(more)
        .child(div().flex_1());
    let row = if zoom {
        row.child(btn("tb-zoom-out", IconName::Minus, "Zoom out (Ctrl+-)", FormatCommand::ZoomOut))
            .child(zoom_reset)
            .child(btn("tb-zoom-in", IconName::Plus, "Zoom in (Ctrl+=)", FormatCommand::ZoomIn))
            .child(sep())
    } else {
        row
    };
    let find = btn("tb-find", IconName::Search, "Find in this essay (Ctrl+F)", FormatCommand::Find);
    row.child(find.selected(st.find_open))
}

/// The formats in the order of the row.
fn formats(st: &ToolbarState) -> [Format; 10] {
    use FormatCommand as C;
    let mark = |m: Marks| Some(st.marks.contains(m));
    let list = |l: ListChoice| Some(st.list == Some(l));
    [
        Format {
            id: "tb-bold",
            icon: IconName::Bold,
            tip: "Bold (Ctrl+B)",
            on: mark(Marks::BOLD),
            cmd: C::Bold,
            action: || Box::new(crate::ToggleBold),
        },
        Format {
            id: "tb-italic",
            icon: IconName::Italic,
            tip: "Italic (Ctrl+I)",
            on: mark(Marks::ITALIC),
            cmd: C::Italic,
            action: || Box::new(crate::ToggleItalic),
        },
        Format {
            id: "tb-underline",
            icon: IconName::Underline,
            tip: "Underline (Ctrl+U)",
            on: mark(Marks::UNDERLINE),
            cmd: C::Underline,
            action: || Box::new(crate::ToggleUnderline),
        },
        Format {
            id: "tb-strike",
            icon: IconName::Strikethrough,
            tip: "Strikethrough (Alt+Shift+5)",
            on: mark(Marks::STRIKE),
            cmd: C::Strikethrough,
            action: || Box::new(crate::ToggleStrikethrough),
        },
        Format {
            id: "tb-link",
            icon: IconName::Link,
            tip: "Link (Ctrl+K)",
            on: Some(st.link.is_some()),
            cmd: C::Link,
            action: || Box::new(crate::EditLink),
        },
        Format {
            id: "tb-footnote",
            icon: IconName::Superscript,
            tip: "Footnote (Ctrl+Alt+F)",
            on: None,
            cmd: C::Footnote,
            action: || Box::new(crate::InsertFootnote),
        },
        Format {
            id: "tb-bullets",
            icon: IconName::List,
            tip: "Bulleted list (Ctrl+Shift+8)",
            on: list(ListChoice::Bulleted),
            cmd: C::BulletedList,
            action: || Box::new(crate::BulletedList),
        },
        Format {
            id: "tb-numbers",
            icon: IconName::ListOrdered,
            tip: "Numbered list (Ctrl+Shift+7)",
            on: list(ListChoice::Numbered),
            cmd: C::NumberedList,
            action: || Box::new(crate::NumberedList),
        },
        Format {
            id: "tb-check",
            icon: IconName::ListChecks,
            tip: "Checklist (Ctrl+Shift+9)",
            on: list(ListChoice::Checklist),
            cmd: C::Checklist,
            action: || Box::new(crate::Checklist),
        },
        Format {
            id: "tb-quote",
            icon: IconName::TextQuote,
            tip: "Block quote (Ctrl+Shift+.)",
            on: Some(st.in_quote),
            cmd: C::Quote,
            action: || Box::new(crate::ToggleQuote),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::that_fit;

    #[test]
    fn what_stands_last_in_the_row_gives_way_first() {
        assert_eq!(that_fit(900., 10), (10, true));
        assert_eq!(that_fit(640., 10), (10, false));
        assert_eq!(that_fit(520., 10), (8, false));
        assert_eq!(that_fit(360., 10), (2, false));
        assert_eq!(that_fit(100., 10), (0, false));
    }
}
