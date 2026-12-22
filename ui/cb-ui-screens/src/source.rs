//! Where a note is from, in its panel: the page a passage was taken from, with a link to it, or the reading the note is
//! about.
//!
//! The address of a page was captured by the person, not found by the AI. It may lead anywhere, so one that the link
//! policy does not know is shown in full before it opens.

use cb_richtext::VideoTime;
use cb_text::quotation;
use cb_types::{EntryDetail, EntryOrigin, StatedSource};
use cb_types::links::{OwnAddress, own_address};
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{ScreenView, shell};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Role, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use crate::with_workspace;

/// The text of a note without the line that names the page it is from: that line is shown below it, with a link.
pub(crate) fn words(text: &str) -> String {
    split(text).unwrap_or_else(|| text.to_owned())
}

fn split(text: &str) -> Option<String> {
    let q = quotation::read(text)?;
    let address = q.address?;
    let close = text[q.words.end..].chars().find(|c| !c.is_whitespace())?;
    let at = q.words.end + text[q.words.end..].find(&address)? + address.len();
    let rest = text[at..].split_once('\n').map_or("", |(_, rest)| rest.trim());
    let quoted = format!("{}{close}", text[..q.words.end].trim_start());
    Some(if rest.is_empty() { quoted } else { format!("{quoted}\n\n{rest}") })
}

/// The place in a video at which a note was begun. A click plays the video from there.
pub(crate) fn watched(d: &EntryDetail) -> Option<AnyElement> {
    let time = watched_at(d)?;
    let says = time.says();
    let link = shell::pressable(div().id("source-video"), Role::Link, says.clone())
        .text_size(px(12.5))
        .text_color(c(colors::ACCENT))
        .hover(|s| s.underline())
        .child(says)
        .on_click(move |_, window, cx| crate::video::watch(&time, window, cx));
    Some(div().flex().child(link).into_any_element())
}

fn watched_at(d: &EntryDetail) -> Option<VideoTime> {
    let EntryOrigin::Video { at } = &d.origin else { return None };
    VideoTime::read(&at.name, &at.address)
}

/// The line under a note that says where it is from. `None` when there is nothing to say, or the note says it itself.
pub(crate) fn line(d: &EntryDetail) -> Option<AnyElement> {
    // A note begun in the video's own page has it for a source, "Big Buck Bunny [14:22]": the link says the same.
    let of_video = |time: &VideoTime| d.source.author.is_none() && d.source.work == Some(format!("{} [{}]", time.name, time.label()));
    if watched_at(d).as_ref().is_some_and(of_video) {
        return None;
    }
    match from(&d.summary.display_text, &d.source, d.user_source.as_deref())? {
        (title, Some(address)) => page(&title, &address),
        (source, None) => Some(quiet(format!("— {source}")).into_any_element()),
    }
}

/// What the line says, and the address its link opens. The stored source comes first: it follows the text of the note,
/// and the person may have corrected it. The text names the page only where that says nothing else, since [`words`]
/// leaves the line with the address out.
fn from(text: &str, source: &StatedSource, in_words: Option<&str>) -> Option<(String, Option<String>)> {
    let in_text = quotation::read(text).filter(|q| q.address.is_some());
    let is_web = |p: &&String| quotation::split_address(p).is_some_and(|(title, _)| title.is_empty());
    let parts: Vec<&String> = [&source.author, &source.work, &source.place].into_iter().flatten().collect();
    let stored = parts.iter().copied().find(is_web).cloned();
    if let Some(address) = stored.or_else(|| in_text.as_ref()?.address.clone()) {
        let title = match in_text {
            Some(q) if parts.is_empty() => q.work.unwrap_or_default(),
            _ => parts.into_iter().filter(|p| **p != address).cloned().collect::<Vec<_>>().join(", "),
        };
        return Some((title, Some(address)));
    }
    let source = in_words?;
    if let Some((title, address)) = quotation::split_address(source) {
        return Some((title.to_owned(), Some(address.to_owned())));
    }
    let parts = quotation::split_source(source);
    (!parts.iter().all(|p| text.contains(p.as_str()))).then(|| (parts.join(", "), None))
}

fn quiet(text: String) -> gpui_kit::Div {
    div().text_size(px(13.)).line_height(px(20.)).text_color(c(colors::TEXT_STATUS)).child(text)
}

fn page(title: &str, address: &str) -> Option<AnyElement> {
    let address = own_address(address)?;
    let full = address.url.clone();
    let host = address.host.clone();
    let link = shell::pressable(div().id("source-page"), Role::Link, format!("Open the page: {host}"))
        .text_size(px(12.5))
        .text_color(c(colors::ACCENT))
        .hover(|s| s.underline())
        .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
        .child(host)
        .on_click(move |_, window, cx| open(&address, window, cx));
    let title = (!title.is_empty()).then(|| quiet(format!("— {title}")));
    Some(div().flex().flex_col().gap(px(2.)).children(title).child(div().flex().child(link)).into_any_element())
}

/// Opens a page in the browser, after a question if the link policy does not know it.
pub(crate) fn open(address: &OwnAddress, window: &mut Window, cx: &mut App) {
    if address.trusted {
        cx.open_url(&address.url);
        return;
    }
    let asking = cx.new(|cx| Asking { url: address.url.clone(), focus: cx.focus_handle() });
    let focus = asking.read(cx).focus.clone();
    with_workspace(window, cx, move |ws, window, cx| {
        ws.show_overlay(ScreenView { view: asking.into(), focus: Some(focus) }, window, cx)
    });
}

/// The question before a page opens that Common does not know.
struct Asking {
    url: String,
    focus: FocusHandle,
}

impl Render for Asking {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("open-page")
            .track_focus(&self.focus)
            .w(px(480.))
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .child(div().text_size(px(14.)).text_color(c(colors::TEXT_STRONG)).child("Open this page in your browser?"))
            .child(shell::muted(breakable(&self.url)))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(6.))
                    .child(
                        Button::new("open-page-no")
                            .label("Cancel")
                            .small()
                            .ghost()
                            .on_click(|_, window, cx| with_workspace(window, cx, |ws, window, cx| ws.close_overlay(window, cx))),
                    )
                    .child(Button::new("open-page-yes").label("Open").small().primary().on_click(cx.listener(
                        |this, _, window, cx| {
                            cx.open_url(&this.url);
                            with_workspace(window, cx, |ws, window, cx| ws.close_overlay(window, cx));
                        },
                    ))),
            )
    }
}

/// An address with places where its line may end, so that all of it can be seen.
fn breakable(url: &str) -> String {
    url.chars().flat_map(|c| [Some(c), matches!(c, '/' | '?' | '&' | '-' | '=').then_some('\u{200B}')]).flatten().collect()
}

#[cfg(test)]
mod tests {
    use cb_types::StatedSource;

    #[test]
    fn the_line_below_a_passage_says_what_they_corrected_it_to() {
        let text = "\u{201C}What does it take?\u{201D}\n\u{2014} Page title, https://old.example/x";
        let from = |text: &str, author: &str, work: &str, place: &str| {
            let source = StatedSource { author: Some(author.into()), work: Some(work.into()), place: Some(place.into()) }.tidy();
            super::from(text, &source, source.in_words().as_deref()).map(|(title, address)| (title, address.unwrap_or_default()))
        };
        let (old, new) = ("https://old.example/x", "https://new.example/y");
        let says = |title: &str, address: &str| Some((title.to_owned(), address.to_owned()));
        assert_eq!(from(text, "", "", ""), says("Page title", old));
        assert_eq!(from(text, "", "Page title", old), says("Page title", old));
        assert_eq!(from(text, "", "The right title", new), says("The right title", new));
        assert_eq!(from(text, "", new, ""), says("", new));
        // The line with the address is not shown in the text, so it is not gone when they name a book.
        assert_eq!(from(text, "Derek Parfit", "Reasons and Persons", "12"), says("Derek Parfit, Reasons and Persons, 12", old));
        let quote = "\u{201C}What does it take?\u{201D} \u{2014} Derek Parfit, Reasons and Persons";
        assert_eq!(from(quote, "Derek Parfit", "Reasons and Persons", ""), None, "the note says it itself");
        assert_eq!(from(quote, "Derek Parfit", "On What Matters", ""), says("Derek Parfit, On What Matters", ""));
    }

    #[test]
    fn a_passage_is_shown_without_its_address_and_nothing_else_is_lost() {
        let text = "\u{201C}What does it take?\u{201D}\n\u{2014} Personal Identity, https://example.org/a\n\nNothing, perhaps.";
        assert_eq!(super::words(text), "\u{201C}What does it take?\u{201D}\n\nNothing, perhaps.");
        for own in ["A thought \u{2014} see https://example.org/a", "\u{201C}Know thyself\u{201D} \u{2014} Socrates"] {
            assert_eq!(super::words(own), own);
        }
    }
}
