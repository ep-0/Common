//! Opening a YouTube video to watch it beside an essay: the box that asks for its link.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};

use super::*;

pub use cb_types::youtube::{NoVideo, YouTubeLink, youtube_link};

/// The box that asks for the link.
pub struct AskForYouTube {
    input: Entity<InputState>,
    problem: Option<NoVideo>,
    _typed: Subscription,
}

impl AskForYouTube {
    fn new(link: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let link = link.unwrap_or_default();
        let len = link.len();
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Paste a link from youtube.com").default_value(link)
        });
        let typed = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => {
                this.problem = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.open(window, cx),
            _ => {}
        });
        // What is typed or pasted takes the place of the link that was found.
        cx.defer_in(window, move |this, _, cx| {
            this.input.update(cx, |s, cx| s.set_selected_range(0..len, cx));
        });
        AskForYouTube { input, problem: None, _typed: typed }
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    /// Why the link was not opened, as it is shown.
    pub fn problem(&self) -> Option<&'static str> {
        self.problem.map(NoVideo::text)
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match youtube_link(&self.input.read(cx).value()) {
            Ok(link) => window.defer(cx, move |window, cx| {
                let Some(ws) = Workspace::global(cx) else { return };
                ws.update(cx, |ws, cx| {
                    ws.close_overlay(window, cx);
                    ws.open_youtube(link, window, cx);
                });
            }),
            Err(why) => {
                self.problem = Some(why);
                cx.notify();
            }
        }
    }
}

impl Render for AskForYouTube {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = "Open a YouTube video";
        div()
            .id("ask-for-youtube")
            .role(Role::Group)
            .aria_label(title)
            .w(px(480.))
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .child(div().text_size(px(14.)).text_color(c(colors::TEXT_STRONG)).child(title))
            .child(Input::new(&self.input).aria_label("Link to the video"))
            .children(self.problem().map(|problem| {
                div()
                    .id("youtube-problem")
                    .role(Role::Alert)
                    .aria_label(problem)
                    .text_size(px(12.5))
                    .text_color(c(colors::ERROR))
                    .child(problem)
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(6.))
                    .child(Button::new("youtube-no").label("Cancel").small().ghost().on_click(|_, window, cx| {
                        window.defer(cx, |window, cx| {
                            if let Some(ws) = Workspace::global(cx) {
                                ws.update(cx, |ws, cx| ws.close_overlay(window, cx));
                            }
                        });
                    }))
                    .child(
                        Button::new("youtube-yes")
                            .label("Open")
                            .small()
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| this.open(window, cx))),
                    ),
            )
    }
}

impl Workspace {
    /// Asks for a link to a YouTube video and opens that. A link that was copied before stands in the box already.
    pub fn ask_for_youtube(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let copied = cx.read_from_clipboard().and_then(|c| c.text());
        let link = copied.map(|text| text.trim().to_owned()).filter(|text| {
            // Not a page of writing in which a link stands somewhere.
            !text.contains(char::is_whitespace) && youtube_link(text).is_ok()
        });
        let asking = cx.new(|cx| AskForYouTube::new(link, window, cx));
        let focus = asking.read(cx).input.read(cx).focus_handle(cx);
        self.show_overlay(ScreenView { view: asking.into(), focus: Some(focus) }, window, cx);
    }

    /// Opens a YouTube video beside an open essay (or as a tab if nothing is open). One that is open already is shown.
    pub fn open_youtube(&mut self, link: YouTubeLink, window: &mut Window, cx: &mut Context<Self>) {
        let YouTubeLink { video, from_secs: secs } = link;
        let screen = Screen::YouTube { video, title: SharedString::default() };
        self.open_to_read(screen.clone(), window, cx);
        if secs > 0 {
            cx.emit(WorkspaceEvent::VideoAt { screen, secs, play: false });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_youtube_video_has_a_name_an_icon_and_one_tab() {
        let of = |video: &str, title: &'static str| Screen::YouTube { video: video.into(), title: title.into() };
        assert_eq!(of("aqz-KE-bpKQ", "").default_title(), "YouTube video");
        assert_eq!(of("aqz-KE-bpKQ", "Big Buck Bunny").default_title(), "Big Buck Bunny");
        assert_eq!(of("aqz-KE-bpKQ", "").icon(), IconName::Film);
        assert!(of("aqz-KE-bpKQ", "").same_tab(&of("aqz-KE-bpKQ", "Big Buck Bunny")));
        assert!(!of("aqz-KE-bpKQ", "").same_tab(&of("dQw4w9WgXcQ", "")));
        assert!(of("aqz-KE-bpKQ", "").is_video() && !Screen::Book.is_video());
    }
}
