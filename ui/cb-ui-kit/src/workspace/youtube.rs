//! Opening a YouTube video to watch it beside an essay: the box that asks for its link, and what a link says.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};

use super::*;

/// A video on YouTube, and where in it to begin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YouTubeLink {
    pub video: String,
    pub from_secs: u32,
}

/// Why something that was pasted opens no video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoVideo {
    NotYouTube,
    /// A list of videos, and none of them.
    Playlist,
    /// Another page of YouTube: a channel, or what was searched for.
    OtherPage,
}

impl NoVideo {
    pub fn text(self) -> &'static str {
        match self {
            NoVideo::NotYouTube => "This is not a link to a YouTube video.",
            NoVideo::Playlist => "This link is to a playlist. Open a video in it and copy the link of that.",
            NoVideo::OtherPage => "This link is to YouTube, but not to a video.",
        }
    }
}

/// Whether this is how YouTube calls a video: `aqz-KE-bpKQ`.
pub(super) fn is_youtube_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// The video that a pasted text is about: a link as a browser or YouTube's "Share" gives it, also with words around it.
pub fn youtube_link(text: &str) -> Result<YouTubeLink, NoVideo> {
    let mut why = NoVideo::NotYouTube;
    for word in text.split_whitespace() {
        let word = word.trim_matches(|c: char| "<>()[]{}\"'“”‘’,.;!".contains(c));
        match in_address(word) {
            Ok(link) => return Ok(link),
            Err(NoVideo::NotYouTube) => {}
            Err(other) => why = other,
        }
    }
    Err(why)
}

fn in_address(address: &str) -> Result<YouTubeLink, NoVideo> {
    // As it stands in the source of a web page.
    let address = address.replace("&amp;", "&");
    let lower = address.to_ascii_lowercase();
    let scheme = ["https://", "http://", "//"].into_iter().find(|s| lower.starts_with(s)).unwrap_or_default();
    let rest = &address[scheme.len()..];
    let (host, rest) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let host = host.to_ascii_lowercase();
    let host = ["www.", "m.", "music."].into_iter().find_map(|s| host.strip_prefix(s)).unwrap_or(&host);
    let (rest, fragment) = rest.split_once('#').unwrap_or((rest, ""));
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    let asked = |name: &str| {
        let mut all = query.split('&').chain(fragment.split('&')).filter_map(|p| p.split_once('='));
        all.find(|(n, _)| *n == name).map(|(_, value)| value)
    };
    let video = match host {
        "youtu.be" => parts.next(),
        "youtube.com" | "youtube-nocookie.com" => match parts.next() {
            Some("shorts" | "live" | "embed" | "v") => parts.next(),
            Some("watch") => asked("v").or(parts.next()),
            _ => None,
        },
        _ => return Err(NoVideo::NotYouTube),
    };
    match video {
        Some(video) if is_youtube_id(video) => {
            let from = asked("t").or(asked("start")).or(asked("time_continue"));
            Ok(YouTubeLink { video: video.to_owned(), from_secs: from.and_then(seconds).unwrap_or_default() })
        }
        _ if asked("list").is_some() => Err(NoVideo::Playlist),
        _ => Err(NoVideo::OtherPage),
    }
}

/// `90`, `90s` or `1h2m3s`.
fn seconds(text: &str) -> Option<u32> {
    let (mut all, mut number) = (0u32, None::<u32>);
    for c in text.chars() {
        if let Some(digit) = c.to_digit(10) {
            number = Some(number.unwrap_or_default().checked_mul(10)?.checked_add(digit)?);
            continue;
        }
        let unit = match c.to_ascii_lowercase() {
            'h' => 3_600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        all = all.checked_add(number.take()?.checked_mul(unit)?)?;
    }
    all.checked_add(number.unwrap_or_default())
}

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

    fn opens(text: &str) -> (String, u32) {
        let link = youtube_link(text).unwrap_or_else(|why| panic!("{text}: {why:?}"));
        (link.video, link.from_secs)
    }

    #[test]
    fn every_form_of_a_link_names_its_video() {
        for text in [
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "http://youtube.com/watch?v=aqz-KE-bpKQ",
            "HTTPS://WWW.YouTube.com/watch?v=aqz-KE-bpKQ",
            "youtube.com/watch?v=aqz-KE-bpKQ",
            "//www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://m.youtube.com/watch?app=desktop&v=aqz-KE-bpKQ",
            "https://music.youtube.com/watch?v=aqz-KE-bpKQ&si=abc",
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ&list=PL1234&index=3",
            "https://www.youtube.com/watch?list=PL1234&amp;v=aqz-KE-bpKQ",
            "https://www.youtube.com/watch/aqz-KE-bpKQ",
            "https://youtu.be/aqz-KE-bpKQ?si=Zx_12",
            "youtu.be/aqz-KE-bpKQ/",
            "https://www.youtube.com/shorts/aqz-KE-bpKQ?feature=share",
            "https://www.youtube.com/live/aqz-KE-bpKQ",
            "https://www.youtube.com/embed/aqz-KE-bpKQ?rel=0",
            "https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ",
            "https://www.youtube.com/v/aqz-KE-bpKQ",
            "  <https://youtu.be/aqz-KE-bpKQ>\n",
            "Big Buck Bunny (https://youtu.be/aqz-KE-bpKQ), worth seeing.",
        ] {
            assert_eq!(opens(text), ("aqz-KE-bpKQ".to_owned(), 0), "{text}");
        }
    }

    #[test]
    fn a_link_may_name_a_place() {
        let at = |rest: &str| opens(&format!("https://www.youtube.com/watch?v=aqz-KE-bpKQ{rest}")).1;
        assert_eq!(at("&t=90"), 90);
        assert_eq!(at("&t=90s"), 90);
        assert_eq!(at("&t=1h2m3s"), 3_723);
        assert_eq!(at("&t=2m"), 120);
        assert_eq!(at("&start=15"), 15);
        assert_eq!(at("#t=1m5s"), 65);
        assert_eq!(opens("https://youtu.be/aqz-KE-bpKQ?t=42").1, 42);
        for nonsense in ["&t=", "&t=soon", "&t=m", "&t=-5", "&t=99999999999", "&t=9999999h"] {
            assert_eq!(at(nonsense), 0, "{nonsense}");
        }
    }

    #[test]
    fn what_is_no_video_says_why() {
        let no = |text: &str| youtube_link(text).expect_err(text);
        for text in [
            "",
            "aqz-KE-bpKQ",
            "Boredom and attention",
            "https://vimeo.com/76979871",
            "https://youtube.com.example.org/watch?v=aqz-KE-bpKQ",
            "https://example.org/?u=https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://someone@example.org/youtu.be/aqz-KE-bpKQ",
            "file:///C:/youtu.be/aqz-KE-bpKQ",
        ] {
            assert_eq!(no(text), NoVideo::NotYouTube, "{text}");
        }
        assert_eq!(no("https://www.youtube.com/playlist?list=PL1234"), NoVideo::Playlist);
        for text in [
            "https://www.youtube.com",
            "https://www.youtube.com/@someone",
            "https://www.youtube.com/results?search_query=hegel",
            "https://www.youtube.com/watch?v=too-short",
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ1",
            "https://youtu.be/",
            "https://youtu.be/\u{e4}qz-KE-bpK",
        ] {
            assert_eq!(no(text), NoVideo::OtherPage, "{text}");
        }
    }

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
