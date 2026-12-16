//! Pure codec for the Windows `CF_HTML` clipboard payload (registered name `"HTML Format"`).
//!
//! No Win32 calls live here. The caller owns `OpenClipboard`/`SetClipboardData`/`GetClipboardData`
//! (see `NOTES.md`); this crate only turns an HTML fragment into the exact bytes to put in the
//! `HGLOBAL`, and turns the bytes read from an `HGLOBAL` back into a fragment.
//!
//! Format reference: "HTML Clipboard Format" (MSDN). Offsets are **byte** offsets into the UTF-8
//! payload, counted from the first byte of `Version:`.

use std::borrow::Cow;
use std::fmt::Write as _;

/// Name to pass to `RegisterClipboardFormatW`.
pub const FORMAT_NAME: &str = "HTML Format";

const START_KW: &[u8] = b"StartFragment";
const END_KW: &[u8] = b"EndFragment";

/// Context wrapper written around the fragment. Byte-identical to Chromium's `HtmlToCFHtml`.
const PREFIX: &str = "<html>\r\n<body>\r\n<!--StartFragment-->";
const SUFFIX: &str = "<!--EndFragment-->\r\n</body>\r\n</html>";

/// Largest value a 10-digit offset field can hold.
const MAX_OFFSET: u64 = 9_999_999_999;

// ---------------------------------------------------------------------------------------------
// Encode
// ---------------------------------------------------------------------------------------------

/// Encode an HTML fragment as a `CF_HTML` payload (no trailing NUL; see [`encode_nul_terminated`]).
///
/// Layout (CRLF line endings, 10-digit zero-padded byte offsets):
///
/// ```text
/// Version:0.9
/// StartHTML:0000000105
/// EndHTML:0000000186
/// StartFragment:0000000141
/// EndFragment:0000000150
/// [SourceURL:<url>]
/// <html>\r\n<body>\r\n<!--StartFragment-->FRAGMENT<!--EndFragment-->\r\n</body>\r\n</html>
/// ```
///
/// * NUL characters are removed from the fragment (readers treat the payload as a C string).
/// * CR, LF and NUL are removed from `source_url` (it must stay on one header line); an empty or
///   `None` URL omits the `SourceURL:` line entirely.
pub fn encode(html_fragment: &str, source_url: Option<&str>) -> Vec<u8> {
    let fragment: Cow<'_, str> = if html_fragment.contains('\0') {
        Cow::Owned(html_fragment.replace('\0', ""))
    } else {
        Cow::Borrowed(html_fragment)
    };
    let url: Option<String> = source_url
        .map(|u| u.chars().filter(|c| !matches!(c, '\r' | '\n' | '\0')).collect::<String>())
        .filter(|u| !u.trim().is_empty());

    // Fixed part: "Version:0.9\r\n" (13) + "StartHTML:" (10+10+2) + "EndHTML:" (8+10+2)
    //           + "StartFragment:" (14+10+2) + "EndFragment:" (12+10+2) = 105 bytes.
    let mut header_len = 105usize;
    if let Some(u) = &url {
        header_len += "SourceURL:".len() + u.len() + 2;
    }
    let start_html = header_len;
    let start_fragment = start_html + PREFIX.len();
    let end_fragment = start_fragment + fragment.len();
    let end_html = end_fragment + SUFFIX.len();
    assert!(
        end_html as u64 <= MAX_OFFSET,
        "CF_HTML payload exceeds the 10-digit offset field"
    );

    let mut out = String::with_capacity(end_html);
    // `write!` into a String cannot fail.
    let _ = write!(
        out,
        "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\n\
         StartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
    );
    if let Some(u) = &url {
        let _ = write!(out, "SourceURL:{u}\r\n");
    }
    debug_assert_eq!(out.len(), start_html);
    out.push_str(PREFIX);
    out.push_str(&fragment);
    out.push_str(SUFFIX);
    debug_assert_eq!(out.len(), end_html);
    out.into_bytes()
}

/// [`encode`] plus one trailing NUL: the exact byte count to `GlobalAlloc` and copy.
/// (Chromium writes the NUL too; the offsets do not include it.)
pub fn encode_nul_terminated(html_fragment: &str, source_url: Option<&str>) -> Vec<u8> {
    let mut v = encode(html_fragment, source_url);
    v.push(0);
    v
}

/// Plain text for `CF_UNICODETEXT`: NUL -> space, line endings normalised to CRLF, UTF-16,
/// NUL-terminated. Mirrors what gpui's Windows `write_string` produces.
pub fn encode_unicode_text(text: &str) -> Vec<u16> {
    text.replace('\0', " ")
        .replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Decode
// ---------------------------------------------------------------------------------------------

/// How the fragment was located.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FragmentSource {
    /// `<!--StartFragment-->`/`<!--EndFragment-->` markers and the header offsets agree.
    MarkersAndOffsets,
    /// Markers used; offsets missing, `-1`, out of range or disagreeing (markers win, as in Chromium).
    Markers,
    /// No markers (e.g. LibreOffice); valid `StartFragment`/`EndFragment` offsets used.
    Offsets,
    /// Neither usable: inner HTML of `<body>` in the context.
    Body,
    /// Nothing recognisable: the whole context after the header.
    Whole,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// The HTML fragment the source app considered "selected".
    pub fragment: String,
    /// `SourceURL:` header value, if present and non-empty.
    pub source_url: Option<String>,
    /// `Version:` header value, if present (`0.9` from browsers, `1.0` from Office/LibreOffice).
    pub version: Option<String>,
    /// The context document (`StartHTML..EndHTML`, else everything after the header). Word puts its
    /// `<style>` block (`MsoNormal`, list definitions) here, outside the fragment.
    pub html: String,
    pub source: FragmentSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// Empty, NUL-only, or whitespace-only payload.
    Empty,
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::Empty => f.write_str("empty CF_HTML payload"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// Convenience: just the fragment.
pub fn decode_fragment(bytes: &[u8]) -> Option<String> {
    decode(bytes).ok().map(|d| d.fragment)
}

/// Decode a `CF_HTML` payload as read from the clipboard `HGLOBAL` (pass all `GlobalSize` bytes;
/// trailing NUL padding is expected and ignored).
///
/// Tolerates: CRLF / LF / CR header lines, missing `SourceURL`, `-1` offsets, any digit width,
/// trailing NULs, offsets that count the NUL terminator, offsets that are simply wrong (e.g. counted
/// in UTF-16 units), markers written with spaces or in another case, no header at all, and
/// invalid UTF-8 (lossy).
pub fn decode(bytes: &[u8]) -> Result<Decoded, DecodeError> {
    let raw_len = bytes.len();
    let len = bytes.iter().position(|&b| b == 0).unwrap_or(raw_len);
    let data = &bytes[..len];
    if data.iter().all(u8::is_ascii_whitespace) {
        return Err(DecodeError::Empty);
    }

    let header = parse_header(data);
    let hdr_end = header.end;

    // An offset may legitimately point one past the text if the writer counted the NUL terminator.
    let slack = (raw_len - len).max(1);
    let clamp = |x: usize| if x > len && x <= len + slack { len } else { x };
    let valid_range = |s: Option<usize>, e: Option<usize>| -> Option<(usize, usize)> {
        let (s, e) = (s?, clamp(e?));
        (hdr_end <= s && s <= e && e <= len && is_boundary(data, s) && is_boundary(data, e))
            .then_some((s, e))
    };

    let context = valid_range(header.start_html, header.end_html).unwrap_or((hdr_end, len));

    let raw_offsets = valid_range(header.start_fragment, header.end_fragment);
    let offsets = raw_offsets.map(|(mut s, mut e)| {
        // Some writers point StartFragment at the marker rather than after it (and EndFragment
        // after the end marker). Step over a marker sitting exactly at either edge.
        if let Some(after) = marker_at(data, s, START_KW).filter(|&a| a <= e) {
            s = after;
        }
        if let Some(p) = rfind(&data[s..e], b"<!--").map(|p| p + s)
            && marker_at(data, p, END_KW) == Some(e)
        {
            e = p;
        }
        (s, e)
    });

    let markers = find_markers(data, hdr_end);
    let agree = markers.is_some() && (markers == raw_offsets || markers == offsets);

    let (range, source) = match (markers, offsets) {
        (Some(m), Some(_)) if agree => (m, FragmentSource::MarkersAndOffsets),
        (Some(m), _) => (m, FragmentSource::Markers),
        (None, Some(o)) => (o, FragmentSource::Offsets),
        (None, None) => match body_inner(data, context) {
            Some(b) => (b, FragmentSource::Body),
            None => (context, FragmentSource::Whole),
        },
    };

    Ok(Decoded {
        fragment: lossy(&data[range.0..range.1]),
        source_url: header.source_url,
        version: header.version,
        html: lossy(&data[context.0..context.1]),
        source,
    })
}

#[derive(Default)]
struct Header {
    version: Option<String>,
    source_url: Option<String>,
    start_html: Option<usize>,
    end_html: Option<usize>,
    start_fragment: Option<usize>,
    end_fragment: Option<usize>,
    /// Byte index of the first non-header byte.
    end: usize,
}

fn parse_header(data: &[u8]) -> Header {
    let mut h = Header::default();
    let mut pos = if data.starts_with(b"\xEF\xBB\xBF") { 3 } else { 0 };
    while pos < data.len() {
        let line_end = data[pos..]
            .iter()
            .position(|&b| b == b'\r' || b == b'\n')
            .map_or(data.len(), |i| pos + i);
        let line = &data[pos..line_end];
        let Some(colon) = line.iter().position(|&b| b == b':') else { break };
        let key = &line[..colon];
        if key.is_empty() || !key.iter().all(u8::is_ascii_alphanumeric) {
            break;
        }
        let value = lossy(&line[colon + 1..]);
        let value = value.trim();
        let offset = || value.parse::<i64>().ok().and_then(|v| usize::try_from(v).ok());
        match key.to_ascii_lowercase().as_slice() {
            b"version" => h.version = Some(value.to_owned()),
            b"sourceurl" => h.source_url = Some(value.to_owned()).filter(|v| !v.is_empty()),
            b"starthtml" => h.start_html = offset(),
            b"endhtml" => h.end_html = offset(),
            b"startfragment" => h.start_fragment = offset(),
            b"endfragment" => h.end_fragment = offset(),
            _ => {} // StartSelection/EndSelection (old IE) and anything else: ignored.
        }
        pos = match data.get(line_end) {
            Some(b'\r') if data.get(line_end + 1) == Some(&b'\n') => line_end + 2,
            Some(_) => line_end + 1,
            None => line_end,
        };
    }
    h.end = pos;
    h
}

/// `(after first StartFragment marker, start of last EndFragment marker after it)`.
fn find_markers(data: &[u8], from: usize) -> Option<(usize, usize)> {
    let start = comment_positions(data, from).find_map(|p| marker_at(data, p, START_KW))?;
    let end = comment_positions(data, start)
        .filter(|&p| marker_at(data, p, END_KW).is_some())
        .last()?;
    Some((start, end))
}

/// If a `<!-- KW -->` marker (any ASCII case, optional whitespace) starts at `i`, return the index
/// just past its `-->`.
fn marker_at(data: &[u8], i: usize, kw: &[u8]) -> Option<usize> {
    let rest = data.get(i..)?;
    if !rest.starts_with(b"<!--") {
        return None;
    }
    let mut j = i + 4;
    while data.get(j).is_some_and(u8::is_ascii_whitespace) {
        j += 1;
    }
    if !data.get(j..j + kw.len())?.eq_ignore_ascii_case(kw) {
        return None;
    }
    j += kw.len();
    while data.get(j).is_some_and(u8::is_ascii_whitespace) {
        j += 1;
    }
    data.get(j..)?.starts_with(b"-->").then_some(j + 3)
}

fn comment_positions(data: &[u8], from: usize) -> impl Iterator<Item = usize> + '_ {
    let from = from.min(data.len());
    data[from..].windows(4).enumerate().filter(|(_, w)| *w == b"<!--").map(move |(i, _)| from + i)
}

/// Inner HTML of `<body ...>` ... `</body>` within `range`.
fn body_inner(data: &[u8], (s, e): (usize, usize)) -> Option<(usize, usize)> {
    let hay = &data[s..e];
    let open = (0..hay.len()).find(|&i| {
        hay[i..].len() > 5
            && hay[i..i + 5].eq_ignore_ascii_case(b"<body")
            && matches!(hay[i + 5], b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/')
    })?;
    let gt = hay[open..].iter().position(|&b| b == b'>')? + open + 1;
    let close = (gt..hay.len().saturating_sub(5))
        .rev()
        .find(|&i| hay[i..i + 6].eq_ignore_ascii_case(b"</body"))?;
    Some((s + gt, s + close))
}

fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).rposition(|w| w == needle)
}

/// UTF-8 boundary test that also works on invalid UTF-8 (never splits a continuation run).
fn is_boundary(data: &[u8], i: usize) -> bool {
    i >= data.len() || (data[i] & 0xC0) != 0x80
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[cfg(test)]
mod tests;
