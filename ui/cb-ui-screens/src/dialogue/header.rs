//! The line over a dialogue: its name, which a click or F2 changes, and a menu with what else can be done with it.

use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{NameBox, NameBoxDone};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::DialogueScreen;
use crate::{NARROW, with_workspace};

impl DialogueScreen {
    /// Whether it is a dialogue of the writer's, with a name of its own, and not a page on which nothing was said yet.
    pub(super) fn has_name(&self) -> bool {
        self.view.is_some() && !self.nothing_said() && !self.wants_notes()
    }

    fn title(&self) -> String {
        self.view.as_ref().map_or_else(|| cb_types::NEW_DIALOGUE.into(), |v| v.title.clone())
    }

    /// Turns the name over the dialogue into a text box.
    pub fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.view.as_ref().map(|v| v.id).filter(|_| self.has_name() && self.renaming.is_none()) else {
            return;
        };
        let title = self.title();
        let name = cx.new(|cx| NameBox::new(&title, "Name of the dialogue", window, cx));
        let sub = cx.subscribe_in(&name, window, move |s, _, ev: &NameBoxDone, window, cx| {
            s.renaming = None;
            if let Some(name) = ev.name.clone() {
                with_workspace(window, cx, move |ws, _, cx| ws.rename_dialogue(id, name, cx));
            }
            if ev.by_key {
                let text = s.composer.focus_handle(cx);
                window.focus(&text, cx);
            }
            cx.notify();
        });
        self.renaming = Some((name, sub));
        cx.notify();
    }

    /// The text box the name is being changed in.
    pub fn name_box(&self) -> Option<&Entity<NameBox>> {
        self.renaming.as_ref().map(|r| &r.0)
    }

    /// Moves the dialogue to the trash; this tab closes.
    pub fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = &self.view else { return };
        let (id, title) = (v.id, v.title.clone());
        with_workspace(window, cx, move |ws, window, cx| ws.delete_dialogue(id, title.into(), window, cx));
    }

    pub(super) fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let title = self.title();
        let narrow = self.wide < NARROW;
        let name = match &self.renaming {
            Some((name, _)) => {
                div().flex_1().min_w_0().max_w(px(320.)).ml(px(4.)).child(name.clone()).into_any_element()
            }
            None if !self.has_name() => div().min_w_0().truncate().px(px(6.)).child(title).into_any_element(),
            None => shell::pressable(div().id("dialogue-title"), Role::Button, format!("{title}, rename"))
                .aria_keyshortcuts("F2")
                .min_w_0()
                .px(px(6.))
                .py(px(3.))
                .rounded(px(5.))
                .truncate()
                .text_color(c(colors::TEXT))
                .hover(|s| s.bg(c(colors::HOVER)))
                .tooltip(|window, cx| Tooltip::new("Rename (F2)").build(window, cx))
                .child(title)
                .on_click(cx.listener(|s, _, window, cx| s.rename(window, cx)))
                .into_any_element(),
        };
        let where_it_is = div()
            .flex_1()
            .min_w_0()
            .mr(px(if narrow { 4. } else { 12. }))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.));
        let where_it_is = match self.render_where(narrow) {
            // It is called after the idea, unless somebody gave it another name.
            Some((parts, renamed)) => {
                let name = (renamed || self.renaming.is_some()).then_some(name);
                where_it_is.children(parts).children(name)
            }
            // What comes first begins where the words over any page do.
            None if narrow && self.renaming.is_none() => where_it_is.ml(px(-6.)).child(name),
            None => where_it_is.children((!narrow).then_some("Dialogues  ›")).child(name),
        };
        let me = cx.entity().downgrade();
        let (about_an_idea, begun) = (self.is_about_an_idea(), self.is_begun());
        let more = self.has_name().then(|| {
            Button::new("dialogue-more")
                .icon(IconName::Ellipsis)
                .tooltip("More actions")
                .small()
                .ghost()
                .dropdown_menu(move |menu, _, _| {
                    let item = |label: &'static str, f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                        let me = me.clone();
                        PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            me.update(cx, |s, cx| f(s, window, cx)).ok();
                        })
                    };
                    let menu = if about_an_idea {
                        menu.item(item("Go to the chapter", Self::go_to_chapter))
                            .item(item("Write a note", Self::write_note))
                            .item(item("Begin an essay", Self::begin_essay))
                            .item(item("Start again", Self::start_again).disabled(!begun))
                            .separator()
                    } else {
                        menu
                    };
                    menu.item(item("Rename", Self::rename))
                        .item(item("Copy dialogue", Self::copy_dialogue))
                        .item(item("Keep what you worked out…", Self::keep_worked_out))
                        .item(item("Delete", Self::delete))
                })
        });
        shell::page_header(where_it_is, div().children(more))
    }
}
