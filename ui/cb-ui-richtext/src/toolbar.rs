//! Public editing API used by the screens (load/save/insert, toolbar commands) and the Studio
//! formatting toolbar (studio-ui.md §5).
//!
//! TODO(prototype): zoom menu, spell squiggles, Insert menu (divider, table, image), icons.

use std::time::Instant;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    div, px, rgb,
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
            ParagraphStyle::Other => return None,
        })
    }
}

impl Palette {
    /// Prose colours for the Studio dark theme (studio-dark.theme.json / studio-ui.md §5.3).
    pub fn studio_dark() -> Self {
        Palette {
            text: rgb(0xDEDEE3).into(),
            muted: rgb(0x8C8C96).into(),
            link: rgb(0xA5A3FF).into(),
            selection: gpui_kit::rgba(0x5250D859).into(),
            caret: rgb(0xA5A3FF).into(),
            quote_bar: rgb(0x3A3B45).into(),
            code_bg: rgb(0x1A1B20).into(),
            rule: rgb(0x2A2B31).into(),
            squiggle: rgb(0xE5534B).into(),
            search: gpui_kit::rgba(0xD9A54A55).into(),
        }
    }
}

impl RichTextView {
    /// Studio look: Source Serif 4 prose on the dark palette.
    pub fn use_studio_style(&mut self, prose_family: impl Into<SharedString>) {
        self.typography.body = prose_family.into();
        self.palette = Palette::studio_dark();
        self.shared.borrow_mut().cache.clear();
    }

    /// Replaces the whole document (new undo history). Emits no `Changed` event.
    pub fn load_markdown(&mut self, markdown: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.editor = Editor::from_markdown(markdown);
        self.mark_saved();
        self.highlights.clear();
        self.bar = None;
        {
            let mut sh = self.shared.borrow_mut();
            sh.cache.clear();
            sh.visible.clear();
            sh.scroll = None;
        }
        window.invalidate_character_coordinates();
        cx.emit(RichTextEvent::SelectionChanged);
        cx.notify();
    }

    /// The document as Markdown (what gets saved).
    pub fn save_markdown(&self) -> String {
        self.markdown()
    }

    /// Inserts a Markdown fragment at the caret as one undo step: a single plain paragraph is
    /// inserted inline, anything else (quotes, several paragraphs) as blocks.
    pub fn insert_at_caret(&mut self, fragment: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        let at = self.editor.selection().head;
        let mut blocks = markdown::parse_fragment(fragment);
        if blocks.is_empty() {
            return;
        }
        if blocks.len() == 1 && blocks[0].0 == BlockKind::Paragraph && blocks[0].1.is_empty() {
            let (_, _, inline) = blocks.remove(0);
            // Markdown trims the paragraph; keep the snippet's own outer spaces.
            let lead = &fragment[..fragment.len() - fragment.trim_start_matches(' ').len()];
            let trail = &fragment[fragment.trim_end_matches(' ').len()..];
            let now = Instant::now();
            let mut inline = inline;
            if !fragment.contains('\n') && !(lead.is_empty() && trail.is_empty()) {
                inline = cb_richtext::Inline::plain(&format!("{lead}{}{trail}", inline.text));
                // TODO(prototype): keep marks of a single-line snippet that also has outer spaces.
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
                return !self.read_only;
            }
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
        if self.read_only {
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
            read_only: self.read_only,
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

/// The 42 px Studio formatting toolbar for `editor` (studio-ui.md §5): history, paragraph-style
/// menu, marks and link, lists and quote, zoom and find. Presses never take focus from the
/// editor (capture-phase `prevent_default`, see tests/toolbar_focus.rs); the style menu
/// dispatches the editor's own actions to its focus handle.
pub fn formatting_toolbar(editor: &Entity<RichTextView>, cx: &App) -> impl IntoElement {
    let view = editor.read(cx);
    let st = view.toolbar_state();
    let focus = view.focus.clone();
    let ro = st.read_only;
    let btn = |id: &'static str, label: &'static str, tip: &'static str, on: bool, cmd: FormatCommand| {
        let ed = editor.clone();
        let b = Button::new(id).label(label).small().tooltip(tip).on_click(move |_, window, cx| {
            ed.update(cx, |v, cx| {
                v.command(cmd, window, cx);
            });
        });
        if on { b.primary() } else { b.ghost() }
    };
    let sep = || div().w(px(1.)).h(px(18.)).mx(px(6.)).bg(rgb(0x1F2026));
    let style = st.style;
    let (title_ok, headings_ok) = (st.title_allowed, st.headings_allowed);
    let style_menu = Button::new("tb-style")
        .label(style.label())
        .small()
        .ghost()
        .dropdown_caret(true)
        .w(px(124.))
        .disabled(ro)
        .dropdown_menu(move |menu, _, _| {
            use crate::{StyleHeading1, StyleHeading2, StyleHeading3, StyleNormal, StyleTitle, ToggleQuote};
            menu.action_context(focus.clone())
                .menu_with_check("Normal text", style == ParagraphStyle::Normal, Box::new(StyleNormal))
                .menu_with_check_and_disabled("Title", style == ParagraphStyle::Title, Box::new(StyleTitle), !title_ok)
                .menu_with_check_and_disabled("Heading 1", style == ParagraphStyle::Heading(1), Box::new(StyleHeading1), !headings_ok)
                .menu_with_check_and_disabled("Heading 2", style == ParagraphStyle::Heading(2), Box::new(StyleHeading2), !headings_ok)
                .menu_with_check_and_disabled("Heading 3", style == ParagraphStyle::Heading(3), Box::new(StyleHeading3), !headings_ok)
                .menu_with_check("Quote", style == ParagraphStyle::Quote, Box::new(ToggleQuote))
        });
    let zoom_label: SharedString = format!("{:.0}%", st.zoom * 100.).into();
    let ed = editor.clone();
    let zoom_reset = Button::new("tb-zoom").label(zoom_label).small().ghost().tooltip("Reset zoom (Ctrl+0)").on_click(move |_, window, cx| {
        ed.update(cx, |v, cx| {
            v.command(FormatCommand::ZoomReset, window, cx);
        });
    });
    let mut undo = btn("tb-undo", "Undo", "Undo (Ctrl+Z)", false, FormatCommand::Undo);
    if !st.can_undo || ro {
        undo = undo.disabled(true);
    }
    let mut redo = btn("tb-redo", "Redo", "Redo (Ctrl+Y)", false, FormatCommand::Redo);
    if !st.can_redo || ro {
        redo = redo.disabled(true);
    }
    let m = st.marks;
    let list = st.list;
    div()
        .id("format-toolbar")
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .h(px(42.))
        .px(px(12.))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.))
        .border_b_1()
        .border_color(rgb(0x1F2026))
        .child(undo)
        .child(redo)
        .child(sep())
        .child(style_menu)
        .child(sep())
        .child(btn("tb-bold", "B", "Bold (Ctrl+B)", m.contains(Marks::BOLD), FormatCommand::Bold))
        .child(btn("tb-italic", "I", "Italic (Ctrl+I)", m.contains(Marks::ITALIC), FormatCommand::Italic))
        .child(btn("tb-underline", "U", "Underline (Ctrl+U)", m.contains(Marks::UNDERLINE), FormatCommand::Underline))
        .child(btn("tb-strike", "S", "Strikethrough (Alt+Shift+5)", m.contains(Marks::STRIKE), FormatCommand::Strikethrough))
        .child(btn("tb-link", "Link", "Link (Ctrl+K)", st.link.is_some(), FormatCommand::Link))
        .child(sep())
        .child(btn("tb-bullets", "• List", "Bulleted list (Ctrl+Shift+8)", list == Some(ListChoice::Bulleted), FormatCommand::BulletedList))
        .child(btn("tb-numbers", "1. List", "Numbered list (Ctrl+Shift+7)", list == Some(ListChoice::Numbered), FormatCommand::NumberedList))
        .child(btn("tb-check", "☐ Tasks", "Checklist (Ctrl+Shift+9)", list == Some(ListChoice::Checklist), FormatCommand::Checklist))
        .child(btn("tb-quote", "“ Quote", "Block quote (Ctrl+Shift+.)", st.in_quote, FormatCommand::Quote))
        .child(div().flex_1())
        .child(btn("tb-zoom-out", "−", "Zoom out (Ctrl+-)", false, FormatCommand::ZoomOut))
        .child(zoom_reset)
        .child(btn("tb-zoom-in", "+", "Zoom in (Ctrl+=)", false, FormatCommand::ZoomIn))
        .child(sep())
        .child(btn("tb-find", "Find", "Find (Ctrl+F)", st.find_open, FormatCommand::Find))
}
