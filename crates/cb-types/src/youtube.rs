//! What a link to YouTube says.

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
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            NoVideo::NotYouTube => "This is not a link to a YouTube video.",
            NoVideo::Playlist => "This link is to a playlist. Open a video in it and copy the link of that.",
            NoVideo::OtherPage => "This link is to YouTube, but not to a video.",
        }
    }
}

/// Whether this is how YouTube calls a video: `aqz-KE-bpKQ`.
#[must_use]
pub fn is_youtube_id(id: &str) -> bool {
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
}
