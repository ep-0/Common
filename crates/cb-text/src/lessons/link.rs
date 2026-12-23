//! The lines of a chapter that are a video to watch or a document to read: "- [Title](https://…) (4 min)".

use cb_types::youtube::youtube_link;

use super::tidy::plain;

pub(super) struct Link {
    pub title: String,
    pub address: String,
    /// What stands in brackets after it.
    pub after: String,
}

/// The link that this line of a list is, with nothing else on the line but something short in brackets. A link in a
/// sentence is part of the sentence.
pub(super) fn in_a_list(line: &str) -> Option<Link> {
    let line = line.trim();
    let numbered = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let bullet = if numbered.len() < line.len() { &[". ", ") "][..] } else { &["- ", "* ", "+ "][..] };
    let link = bullet.iter().find_map(|b| numbered.strip_prefix(b))?.trim_start().strip_prefix('[')?;
    let (title, rest) = link.split_once("](")?;
    let mut open = 0usize;
    let end = rest.char_indices().find_map(|(at, c)| match c {
        '(' => {
            open += 1;
            None
        }
        ')' if open == 0 => Some(at),
        ')' => {
            open -= 1;
            None
        }
        _ => None,
    })?;
    let address = rest[..end].trim().trim_start_matches('<').trim_end_matches('>');
    let after = rest[end + 1..].trim().trim_end_matches('.');
    let after = if after.is_empty() { "" } else { after.strip_prefix('(')?.strip_suffix(')').filter(|a| a.chars().count() <= 40)? };
    let title = plain(title, &mut Vec::new()).replace('\n', " ");
    (!title.is_empty()).then(|| Link { title, address: address.to_owned(), after: after.to_owned() })
}

/// Whether this line is meant to be a video or a document, but isn't, because there are other words on it: a line of a
/// list that begins with a link or, where there are videos, any with the address of one.
pub(super) fn is_meant(line: &str, videos: bool) -> bool {
    let line = line.trim();
    let begins = ["- [", "* [", "+ ["].iter().any(|b| line.starts_with(b)) && line.contains("](http");
    begins || videos && ["youtube.com/", "youtu.be/"].iter().any(|site| line.contains(site))
}

/// The video that `address` is the link of, and where in it to begin.
pub(super) fn youtube(address: &str) -> Option<(String, u32)> {
    youtube_link(address).ok().map(|link| (link.video, link.from_secs))
}

/// `address` as it is opened, if it is that of a page on the web and what is read there can't be changed on the way.
pub(super) fn to_open(address: &str) -> Option<String> {
    cb_types::links::own_address(address).map(|a| a.url).filter(|url| url.starts_with("https://"))
}

/// How long "4 min" or "1 h 13 min" is.
pub(super) fn minutes(after: &str) -> Option<u32> {
    let (mut all, mut number) = (None, None::<u32>);
    for word in after.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()) {
        let digits = word.len() - word.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits > 0 {
            number = word[..digits].parse().ok();
        }
        let each = match word[digits..].to_ascii_lowercase().trim_end_matches('.') {
            "" => continue,
            "h" | "hr" | "hour" | "hours" => 60,
            "min" | "mins" | "minute" | "minutes" => 1,
            _ => return None,
        };
        all = Some(number.take()?.checked_mul(each)?.checked_add(all.unwrap_or(0))?);
    }
    all.filter(|m| (1..=24 * 60).contains(m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_is_only_a_link_is_one() {
        let of = |line: &str| in_a_list(line).map(|l| (l.title, l.address, l.after));
        let is = |title: &str, address: &str, after: &str| Some((title.to_owned(), address.to_owned(), after.to_owned()));
        assert_eq!(of("- [Third law](https://a.org/b) (7 min)"), is("Third law", "https://a.org/b", "7 min"));
        assert_eq!(of("  2. [*Third* law](<https://a.org/b>)."), is("Third law", "https://a.org/b", ""));
        assert_eq!(of("* [Law](https://a.org/Law_(physics)) (PDF)"), is("Law", "https://a.org/Law_(physics)", "PDF"));
        for text in [
            "[Third law](https://a.org/b)",
            "- [Third law](https://a.org/b) to the third figure",
            "- See [Third law](https://a.org/b)",
            "- [Third law]",
            "- [](https://a.org/b)",
            "- a sentence",
            "3 apples",
            "",
        ] {
            assert_eq!(of(text), None, "{text}");
        }
    }

    #[test]
    fn a_length_is_in_minutes() {
        for (text, is) in [
            ("4 min", Some(4)),
            ("4min.", Some(4)),
            ("1 h 13 min", Some(73)),
            ("1h, 5 minutes", Some(65)),
            ("2 hours", Some(120)),
            ("", None),
            ("PDF", None),
            ("min", None),
            ("0 min", None),
            ("99999999999 h", None),
        ] {
            assert_eq!(minutes(text), is, "{text}");
        }
    }

    #[test]
    fn only_a_safe_page_is_opened() {
        assert_eq!(to_open("https://ocw.mit.edu/a.pdf").as_deref(), Some("https://ocw.mit.edu/a.pdf"));
        for address in ["http://ocw.mit.edu/", "file:///c:/x", "javascript:alert(1)", "notes.pdf", "https://me:pw@a.org/", ""] {
            assert_eq!(to_open(address), None, "{address}");
        }
    }
}
