//! Shell widgets shared by every screen (studio-ui.md §2, §3.2): nav rows, title-strip tabs,
//! caption buttons, status bar, page header and small text helpers.
//!
//! TODO(prototype): tab context menus, tab overflow, collapse animation, accessibility roles.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    App, ClickEvent, Div, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Stateful, Styled as _, Window, WindowControlArea, div, px,
};

use crate::theme::{c, colors};

pub type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub fn icon(name: IconName, size: f32, color: u32) -> Icon {
    Icon::from(name).size(px(size)).text_color(c(color))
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
    div()
        .id(id)
        .h(px(if sub { 28. } else { 30. }))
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
        .cursor_pointer()
        .children(leading.map(|i| icon(i, 16., fg)))
        .child(div().flex_1().overflow_hidden().text_ellipsis().whitespace_nowrap().child(label.into()))
        .on_click(on_click)
}

/// One title-strip tab (28 px).
pub fn tab(
    id: impl Into<ElementId>,
    leading: IconName,
    title: impl Into<SharedString>,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id: ElementId = id.into();
    let fg = if active { colors::TEXT } else { colors::TEXT_STATUS };
    div()
        .id(id.clone())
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
        .cursor_pointer()
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(icon(leading, 14., fg))
        .child(div().overflow_hidden().text_ellipsis().whitespace_nowrap().child(title.into()))
        .child(
            div()
                .id(ElementId::NamedChild(std::sync::Arc::new(id), "close".into()))
                .size(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .hover(|s| s.bg(c(colors::BORDER)))
                .child(icon(IconName::X, 12., fg))
                .on_click(move |e, w, cx| {
                    cx.stop_propagation();
                    on_close(e, w, cx)
                }),
        )
        .on_click(on_click)
}

/// Minimize / Maximize / Close (46 px each), drawn with Segoe Fluent Icons; Windows handles them
/// through `WindowControlArea`, so snap layouts work.
pub fn caption_buttons() -> Div {
    let button = |id: &'static str, glyph: &'static str, area: WindowControlArea, close: bool| {
        div()
            .id(id)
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
        .child(button("caption-min", "\u{E921}", WindowControlArea::Min, false))
        .child(button("caption-max", "\u{E922}", WindowControlArea::Max, false))
        .child(button("caption-close", "\u{E8BB}", WindowControlArea::Close, true))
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
pub fn page_header(breadcrumb: impl Into<SharedString>, actions: impl IntoElement) -> Div {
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
        .child(breadcrumb.into())
        .child(div().flex().flex_row().items_center().gap(px(2.)).child(actions))
}

/// A key-cap ("Ctrl P").
pub fn kbd(text: impl Into<SharedString>) -> Div {
    div()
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

pub type ClickHandler = OnClick;
