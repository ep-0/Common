//! The moments of a video that paragraphs were written at. In Markdown such a paragraph begins with a link to that place
//! in the video, which any other program can follow:
//!
//! `[14:22](https://youtu.be/aqz-KE-bpKQ?t=862 "At 14:22 in Big Buck Bunny") Why does he say that?`
//!
//! Here the time is no part of the words. It belongs to the paragraph, stands beside it, and goes where its words go.

use super::{Block, BlockKind, Inline, Link, LinkKind, Style};
use crate::inline::Marks;

/// A video as a link names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Video {
    /// The id of a video on YouTube.
    YouTube(String),
    /// Where the file is.
    File(String),
}

/// A place in a video.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VideoTime {
    pub secs: u32,
    pub video: Video,
    /// What the video is called.
    pub name: String,
}

/// `14:22`, or `1:02:03` from an hour on.
pub fn clock(secs: u64) -> String {
    let (hours, mins, secs) = (secs / 3600, secs / 60 % 60, secs % 60);
    if hours > 0 { format!("{hours}:{mins:02}:{secs:02}") } else { format!("{mins}:{secs:02}") }
}

const YOUTUBE: &str = "https://youtu.be/";
const FILE: &str = "file://";
/// A name longer than this says no more.
const LONGEST_NAME: usize = 120;

/// A Windows path as an address: `file:///C:/Lectures/On%20boredom.mp4`, or `file://server/share/...`.
fn address_of(path: &str) -> String {
    let path = path.strip_prefix(r"\\?\UNC\").map_or_else(|| path.strip_prefix(r"\\?\").unwrap_or(path).to_owned(), |p| format!(r"\\{p}"));
    let path = path.replace('\\', "/");
    let (begins, rest) = match path.strip_prefix("//") {
        Some(rest) => (FILE, rest),
        None => ("file:///", path.trim_start_matches('/')),
    };
    let mut out = begins.to_owned();
    for b in rest.bytes() {
        match b {
            b'/' | b':' | b'-' | b'.' | b'_' | b'~' => out.push(b.into()),
            b if b.is_ascii_alphanumeric() => out.push(b.into()),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn path_of(address: &str) -> Option<String> {
    let rest = address.strip_prefix(FILE)?;
    let (begins, rest) = match rest.strip_prefix('/') {
        Some(local) => ("", local),
        None => (r"\\", rest),
    };
    let mut bytes = Vec::with_capacity(rest.len());
    let mut left = rest.bytes();
    while let Some(b) = left.next() {
        bytes.push(match b {
            b'%' => {
                let digit = |b: Option<u8>| char::from(b?).to_digit(16);
                (digit(left.next())? * 16 + digit(left.next())?) as u8
            }
            b'/' => b'\\',
            b => b,
        });
    }
    let path = String::from_utf8(bytes).ok().filter(|p| !p.is_empty() && !p.contains(char::is_control))?;
    Some(format!("{begins}{path}"))
}

impl VideoTime {
    pub fn new(secs: u32, video: Video, name: &str) -> Self {
        let name = name.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        let name: String = name.chars().take(LONGEST_NAME).collect();
        let name = match name.trim_end() {
            "" => "a video".to_owned(),
            name => name.to_owned(),
        };
        VideoTime { secs, video, name }
    }

    /// `14:22`
    pub fn label(&self) -> String {
        clock(self.secs.into())
    }

    /// `At 14:22 in Big Buck Bunny`
    pub fn says(&self) -> String {
        format!("At {} in {}", self.label(), self.name)
    }

    /// The address of this place, for any program.
    pub fn address(&self) -> String {
        match &self.video {
            Video::YouTube(id) => format!("{YOUTUBE}{id}?t={}", self.secs),
            Video::File(path) => format!("{}#t={}", address_of(path), self.secs),
        }
    }

    /// The place that `address` is, in the video called `name`. Only an address as [`VideoTime::address`] writes it.
    pub fn read(name: &str, address: &str) -> Option<VideoTime> {
        let (of, secs) = address.rsplit_once("t=")?;
        let video = match of.strip_prefix(YOUTUBE) {
            Some(id) => Video::YouTube(id.strip_suffix('?').filter(|id| is_id(id))?.to_owned()),
            None => Video::File(path_of(of.strip_suffix('#')?)?),
        };
        let time = VideoTime { secs: secs.parse().ok()?, video, name: name.to_owned() };
        (time.address() == address && !name.trim().is_empty() && !name.contains(char::is_control)).then_some(time)
    }

    /// The time a link stands for. All that it says has to agree: any other link is one like another.
    fn of(text: &str, link: &Link) -> Option<VideoTime> {
        let name = link.title.strip_prefix("At ")?.strip_prefix(text)?.strip_prefix(" in ")?;
        Self::read(name, &link.url).filter(|time| link.kind == LinkKind::Inline && time.label() == text)
    }

    fn link(&self) -> Link {
        Link { url: self.address(), title: self.says(), kind: LinkKind::Inline }
    }
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Whether anything is to be read there.
pub(crate) fn has_words(text: &str) -> bool {
    text.contains(|c: char| !c.is_whitespace())
}

/// The times a paragraph begins with, and where its words begin. None if it begins with its words. What is left always
/// has words: a paragraph that is nothing but a link stays that.
pub(crate) fn opening(inline: &Inline) -> Option<(Vec<VideoTime>, usize)> {
    let (mut times, mut from) = (Vec::new(), 0);
    for (r, style) in inline.spans() {
        if r.start < from {
            // The space after a time.
            if r.end > from {
                break;
            }
            continue;
        }
        let plain = style.marks == Marks::NONE && style.atom.is_none();
        let Some(time) = style.link.as_ref().filter(|_| plain).and_then(|l| VideoTime::of(&inline.text[r.clone()], l)) else { break };
        if !has_words(&inline.text[r.end..]) {
            break;
        }
        times.push(time);
        from = r.end + usize::from(inline.text[r.end..].starts_with(' '));
    }
    (!times.is_empty()).then_some((times, from))
}

/// Takes the times off the beginning of `inline`.
pub(crate) fn lift(inline: &mut Inline) -> Vec<VideoTime> {
    let Some((times, from)) = opening(inline) else { return Vec::new() };
    *inline = inline.slice(from..inline.len());
    times
}

/// The links that stand for `times`, with a space between them and none after them.
pub(crate) fn links(times: &[VideoTime]) -> Inline {
    let mut out = Inline::default();
    for time in times {
        if !out.is_empty() {
            out.push(" ", Style::plain());
        }
        out.push(&time.label(), Style { link: Some(time.link().into()), ..Style::plain() });
    }
    out
}

/// `inline` with its times before it, as a file has them.
pub(crate) fn with_links(times: &[VideoTime], inline: Inline) -> Inline {
    if times.is_empty() {
        return inline;
    }
    let mut out = links(times);
    out.push(" ", Style::plain());
    out.append(&inline);
    out
}

/// Two paragraphs become one: what it says was written at the times of both.
pub(crate) fn joined(first: &[VideoTime], second: &[VideoTime]) -> Vec<VideoTime> {
    let mut all = first.to_vec();
    all.extend(second.iter().filter(|t| !first.contains(t)).cloned());
    all
}

impl BlockKind {
    /// Whether a time can stand beside it.
    pub fn takes_times(&self) -> bool {
        matches!(self, BlockKind::Paragraph | BlockKind::Premise(_))
    }
}

impl Block {
    pub(crate) fn has_words(&self) -> bool {
        has_words(&self.inline.text)
    }

    /// Divides the times of a paragraph that was split: they stay with its beginning, or go with the words if those are
    /// all in the second part.
    pub(crate) fn split_times(&mut self, tail: &mut Block) {
        if !self.has_words() && tail.has_words() {
            tail.times = joined(&std::mem::take(&mut self.times), &tail.times);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown;

    fn youtube(secs: u32) -> VideoTime {
        VideoTime::new(secs, Video::YouTube("aqz-KE-bpKQ".into()), "Big Buck Bunny")
    }

    const AT: &str = "[14:22](https://youtu.be/aqz-KE-bpKQ?t=862 \"At 14:22 in Big Buck Bunny\")";

    #[test]
    fn a_clock_has_hours_only_when_it_needs_them() {
        for (secs, says) in [(0, "0:00"), (5, "0:05"), (862, "14:22"), (3_599, "59:59"), (3_723, "1:02:03"), (36_000, "10:00:00")] {
            assert_eq!(clock(secs), says);
        }
    }

    #[test]
    fn a_path_is_an_address_and_back() {
        for (path, address) in [
            (r"C:\Lectures\one.mp4", "file:///C:/Lectures/one.mp4"),
            (r"C:\My lectures\On (boredom), 50% \u{e9}lan #1.mp4", ""),
            ("D:\\\u{e9}lan \u{2013} \u{3bb}\u{3cc}\u{3b3}\u{3bf}\u{3c2} 100% [x] #t=5 & more.mkv", ""),
            (r"\\server\share\a b.mp4", "file://server/share/a%20b.mp4"),
        ] {
            let to = address_of(path);
            assert!(address.is_empty() || to == address, "{to}");
            assert!(to.is_ascii() && !to.contains([' ', '(', ')', '#']), "{to}");
            assert_eq!(path_of(&to).as_deref(), Some(path), "{to}");
        }
        assert_eq!(address_of(r"\\?\C:\a.mp4"), "file:///C:/a.mp4");
        assert_eq!(address_of(r"\\?\UNC\server\a.mp4"), "file://server/a.mp4");
        for wrong in ["file://", "file:///", "https://a/b", "file:///C:/%4", "file:///C:/%zz", "file:///C:/%FF", "file:///C:/%0A"] {
            assert_eq!(path_of(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_time_is_read_and_is_no_part_of_the_words() {
        let md = format!("{AT} Why does *he* say that?\n");
        let d = markdown::parse(&md);
        assert_eq!((d.blocks[0].text(), &d.blocks[0].times), ("Why does he say that?", &vec![youtube(862)]));
        assert_eq!((d.word_count(), d.plain_text().as_str()), (5, "Why does he say that?"));
        assert_eq!(markdown::serialize(&d), md);
        let mut again = d.clone();
        again.blocks[0].dirty = true;
        assert_eq!(markdown::serialize(&again), md, "written anew it is the same");
        // A line of its own in the file, and several of them.
        let two = AT.replace("862", "900").replace("14:22", "15:00");
        let d = markdown::parse(&format!("{AT}\n{two} Why?\n"));
        assert_eq!((d.blocks[0].text(), d.blocks[0].times.len(), d.blocks[0].times[1].secs), ("Why?", 2, 900));
    }

    #[test]
    fn it_stands_in_lists_quotations_and_premises() {
        let md = format!("# On boredom\n\n- {AT} one\n- [ ] {AT} two\n\n1. {AT} three\n\n> {AT} four\n\n(@p-abcde) {AT} five\n");
        let mut d = markdown::parse(&md);
        let texts: Vec<_> = d.blocks[1..].iter().map(|b| (b.text().to_owned(), b.times.len())).collect();
        assert_eq!(texts, ["one", "two", "three", "four", "five"].map(|t| (t.to_owned(), 1)));
        d.blocks.iter_mut().for_each(|b| b.dirty = true);
        assert_eq!(markdown::serialize(&d), md);
        d.debug_check();
    }

    #[test]
    fn any_other_link_is_left_alone() {
        for md in [
            // Nothing but the link.
            AT.to_owned(),
            format!("# {AT} A title"),
            format!("Why? {AT} he said"),
            format!("**{AT}** he said"),
            format!("{} he said", AT.replace("[14:22]", "[14:22 x]")),
            "[14:22](https://youtu.be/aqz-KE-bpKQ?t=862) he said".into(),
            format!("{} he said", AT.replace("t=862", "t=863")),
            format!("{} he said", AT.replace("[14:22]", "[14:23]")),
            format!("{} he said", AT.replace("youtu.be", "example.org")),
            format!("{} he said", AT.replace("?t=862", "?si=x&t=862")),
            "[0:05](file:///C:/a%2.mp4#t=5 \"At 0:05 in a\") he said".into(),
            "[1:0](https://youtu.be/aqz-KE-bpKQ?t=60 \"At 1:0 in a\") he said".into(),
        ] {
            let d = markdown::parse(&md);
            assert!(d.blocks.iter().all(|b| b.times.is_empty()), "{md}");
            d.debug_check();
        }
    }

    #[test]
    fn any_name_and_any_path_come_back() {
        for name in [
            "Hegel: \"Being\" & Nothing \\ (part 1) [HD] *live* _x_ `y` <b>",
            "&amp; &copy; &#65; 100% \\\\ \\\" ends in \\",
            "\u{3bb}\u{3cc}\u{3b3}\u{3bf}\u{3c2} \u{1f600} \u{201c}so\u{201d}",
            "  two\nlines\tand  more ",
            "'single' ) \" (",
            "",
        ] {
            for video in [Video::YouTube("a_b-C1".into()), Video::File(r"C:\a (b)\&amp; 'x' *y* \u{e9}%20.mp4".into())] {
                let time = VideoTime::new(5, video, name);
                let mut d = markdown::parse("Why?\n");
                d.blocks[0].times = vec![time.clone(), VideoTime { secs: 4_000, ..time.clone() }];
                d.blocks[0].dirty = true;
                let md = markdown::serialize(&d);
                markdown::verify(&d, &md).unwrap_or_else(|e| panic!("{name}: {e}"));
                let back = markdown::parse(&md);
                assert_eq!(back.blocks[0].times, d.blocks[0].times, "{md}");
            }
        }
    }
}
