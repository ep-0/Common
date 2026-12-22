//! Shell widgets shared by every screen (studio-ui.md §2, §3.2): nav rows, title-strip tabs,
//! caption buttons, status bar, page header and small text helpers.
//!
//! Everything that can be pressed goes through [`pressable`] (or a kit `Button`), so it has a name and a role for
//! screen readers, can be reached with Tab and shows where the keyboard is.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    App, ClickEvent, Div, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Stateful, Styled as _, Window, WindowControlArea, div,
};

use crate::theme::{Token, c, colors, px};

pub fn icon(name: IconName, size: f32, color: Token) -> Icon {
    Icon::from(name).size(px(size)).text_color(c(color))
}

/// Makes a plain box a control: the name and role a screen reader says, Tab reaches it, Enter and Space press it, and
/// a ring shows when the keyboard is on it. Add `.on_click(..)` after it.
pub fn pressable(el: Stateful<Div>, role: Role, name: impl Into<SharedString>) -> Stateful<Div> {
    el.role(role)
        .aria_label(name)
        .tab_index(0)
        .cursor_pointer()
        .focus_visible(|s| s.border_1().border_color(c(colors::SELECTED_BAR)))
}

/// A square button with only an icon. `name` is its tooltip and what a screen reader says.
pub fn icon_button(
    id: impl Into<ElementId>,
    glyph: IconName,
    size: f32,
    color: Token,
    name: impl Into<SharedString>,
) -> Stateful<Div> {
    let name: SharedString = name.into();
    bare_icon_button(id, glyph, size, color, name.clone())
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
}

/// The same without a tooltip, for a place where something would hide it.
pub fn bare_icon_button(
    id: impl Into<ElementId>,
    glyph: IconName,
    size: f32,
    color: Token,
    name: impl Into<SharedString>,
) -> Stateful<Div> {
    pressable(div().id(id), Role::Button, name.into())
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .hover(|s| s.bg(c(colors::HOVER)))
        .child(icon(glyph, 14., color))
}

/// A sidebar destination row (30 px) or, with `sub`, a sub-row (28 px, indent 36).
pub fn nav_row(
    id: impl Into<ElementId>,
    leading: Option<IconName>,
    label: impl Into<SharedString>,
    active: bool,
    sub: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let fg = if active { colors::TEXT_STRONG } else { colors::TEXT_NAV };
    let label: SharedString = label.into();
    pressable(div().id(id), Role::Button, label.clone())
        .aria_selected(active)
        .h(px(if sub { 28. } else { 30. }))
        // A list longer than the window scrolls; its rows are not pressed together.
        .flex_none()
        .pl(px(if sub { 36. } else { 10. }))
        .pr(px(8.))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.))
        .rounded(px(6.))
        .text_size(px(13.))
        .text_color(c(fg))
        .when_some_else(active && sub, |d| d.bg(c(colors::HOVER)))
        .when_some_else(active && !sub, |d| d.font_weight(FontWeight::MEDIUM))
        .hover(|s| s.bg(c(colors::HOVER)))
        .children(leading.map(|i| icon(i, 16., fg)))
        .child(div().flex_1().overflow_hidden().text_ellipsis().whitespace_nowrap().child(label))
        .on_click(on_click)
}

/// One title-strip tab (28 px). The cross and a middle click close it. Without its cross there is room for more words.
pub fn tab(
    id: impl Into<ElementId>,
    leading: IconName,
    title: impl Into<SharedString>,
    active: bool,
    with_cross: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let on_close = std::rc::Rc::new(on_close);
    let on_middle = on_close.clone();
    let id: ElementId = id.into();
    let title: SharedString = title.into();
    let fg = if active { colors::TEXT } else { colors::TEXT_STATUS };
    let close_id = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "close".into());
    let cross = with_cross.then(|| {
        pressable(div().id(close_id), Role::Button, format!("Close {title}"))
            .size(px(18.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .hover(|s| s.bg(c(colors::BORDER)))
            // A tab is not taken hold of by its cross.
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(icon(IconName::X, 12., fg))
            .on_click(move |e, w, cx| {
                cx.stop_propagation();
                on_close(e, w, cx)
            })
    });
    pressable(div().id(id), Role::Tab, title.clone())
        .aria_selected(active)
        .h(px(28.))
        .max_w(px(200.))
        .pl(px(10.))
        .pr(px(6.))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .rounded(px(7.))
        .text_size(px(12.5))
        .text_color(c(fg))
        .when_some_else(active, |d| d.bg(c(colors::HOVER)).font_weight(FontWeight::MEDIUM))
        .hover(|s| s.bg(c(colors::HOVER)))
        // The keyboard stays in the page: the tab may only be taken hold of, or asked for its menu.
        .on_any_mouse_down(|_, window, _| window.prevent_default())
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(icon(leading, 14., fg).flex_none())
        .child(div().flex_grow(1.).overflow_hidden().text_ellipsis().whitespace_nowrap().child(title))
        .children(cross)
        .on_click(on_click)
        .on_aux_click(move |e, w, cx| {
            if e.is_middle_click() {
                on_middle(e, w, cx)
            }
        })
}

/// Minimize / Maximize / Close (46 px each), drawn with Segoe Fluent Icons; Windows handles them
/// through `WindowControlArea`, so snap layouts work.
pub fn caption_buttons() -> Div {
    let button = |id: &'static str, name: &'static str, glyph: &'static str, area: WindowControlArea, close: bool| {
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(name)
            .w(px(46.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .font_family("Segoe Fluent Icons")
            .text_size(px(10.))
            .text_color(c(colors::TEXT_NAV))
            .window_control_area(area)
            .hover(move |s| if close { s.bg(c(colors::CLOSE_HOVER)).text_color(gpui_kit::white()) } else { s.bg(c(colors::HOVER)) })
            .child(glyph)
    };
    div()
        .flex()
        .flex_row()
        .h_full()
        .child(button("caption-min", "Minimize", "\u{E921}", WindowControlArea::Min, false))
        .child(button("caption-max", "Maximize", "\u{E922}", WindowControlArea::Max, false))
        .child(button("caption-close", "Close window", "\u{E8BB}", WindowControlArea::Close, true))
}

/// The 28 px status bar with its two slots.
pub fn status_bar(left: impl IntoElement, right: impl IntoElement) -> Div {
    div()
        .h(px(28.))
        .px(px(12.))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .text_size(px(12.))
        .text_color(c(colors::TEXT_STATUS))
        .child(left)
        .child(right)
}

/// The 44 px page header: breadcrumb left, actions right.
pub fn page_header(breadcrumb: impl IntoElement, actions: impl IntoElement) -> Div {
    div()
        .h(px(44.))
        .pl(px(20.))
        .pr(px(10.))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(c(colors::BORDER))
        .text_size(px(13.))
        .text_color(c(colors::TEXT_NAV))
        .child(breadcrumb)
        .child(div().flex().flex_row().items_center().gap(px(2.)).child(actions))
}

/// A key-cap ("Ctrl P").
pub fn kbd(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .whitespace_nowrap()
        .px(px(5.))
        .py(px(1.))
        .rounded(px(4.))
        .border_1()
        .border_color(c(colors::BORDER))
        .text_size(px(11.))
        .text_color(c(colors::TEXT_MUTED))
        .child(text.into())
}

/// Muted 12.5 px text.
pub fn muted(text: impl Into<SharedString>) -> Div {
    div().text_size(px(12.5)).text_color(c(colors::TEXT_MUTED)).child(text.into())
}

/// A section heading (11 px caps, muted).
pub fn section_title(text: impl Into<SharedString>) -> Div {
    div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(c(colors::TEXT_MUTED)).child(text.into())
}

/// A bordered card on the panel colour.
pub fn card() -> Div {
    div().p(px(14.)).rounded(px(10.)).border_1().border_color(c(colors::BORDER)).bg(c(colors::POPOVER))
}

/// `when` without importing FluentBuilder at every call site.
pub trait WhenExt: Sized {
    fn when_some_else(self, cond: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if cond { f(self) } else { self }
    }
}
impl<T: Sized> WhenExt for T {}
