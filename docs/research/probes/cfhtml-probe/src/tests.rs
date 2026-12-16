//! Fixtures are reconstructed from the documented/observed layouts of each producer (Chromium's
//! `HtmlToCFHtml`, Word/Office, Firefox, LibreOffice), not byte-for-byte captures from this
//! machine (the task forbids touching the clipboard). Offsets are computed by `fixup` exactly as
//! the producer would (or deliberately wrongly, for the bug variants).

use super::*;

/// Template language: header tokens `{SH} {EH} {SF} {EF}` become `width`-digit offsets; body
/// sentinels \u{1}=StartHTML \u{2}=StartFragment \u{3}=EndFragment \u{4}=EndHTML mark positions.
/// `utf16 = true` reproduces the classic bug of counting UTF-16 units instead of UTF-8 bytes.
fn fixup(template: &str, width: usize, utf16: bool) -> Vec<u8> {
    let zeros = "0".repeat(width);
    let mut s = template.to_owned();
    for t in ["{SH}", "{EH}", "{SF}", "{EF}"] {
        s = s.replace(t, &zeros);
    }
    let mut clean = String::new();
    let mut pos: [Option<usize>; 4] = [None; 4];
    for ch in s.chars() {
        let slot = match ch {
            '\u{1}' => 0,
            '\u{2}' => 1,
            '\u{3}' => 2,
            '\u{4}' => 3,
            _ => {
                clean.push(ch);
                continue;
            }
        };
        pos[slot] = Some(if utf16 { clean.encode_utf16().count() } else { clean.len() });
    }
    for (key, slot) in [("StartHTML:", 0), ("StartFragment:", 1), ("EndFragment:", 2), ("EndHTML:", 3)] {
        if let Some(p) = pos[slot] {
            let needle = format!("{key}{zeros}");
            let at = clean.find(&needle).expect("header token") + key.len();
            clean.replace_range(at..at + width, &format!("{p:0width$}"));
        }
    }
    clean.into_bytes()
}

fn s(b: &[u8]) -> &str {
    std::str::from_utf8(b).unwrap()
}

// ---------------------------------------------------------------------------------------------
// Encode
// ---------------------------------------------------------------------------------------------

#[test]
fn encode_exact_bytes() {
    let got = encode("<b>Hi</b>", None);
    let want = "Version:0.9\r\n\
                StartHTML:0000000105\r\n\
                EndHTML:0000000186\r\n\
                StartFragment:0000000141\r\n\
                EndFragment:0000000150\r\n\
                <html>\r\n<body>\r\n<!--StartFragment--><b>Hi</b><!--EndFragment-->\r\n</body>\r\n</html>";
    assert_eq!(s(&got), want);
    assert_eq!(got.len(), 186);
    assert_eq!(&got[105..111], b"<html>");
    assert_eq!(&got[121..141], b"<!--StartFragment-->");
    assert_eq!(&got[141..150], b"<b>Hi</b>");
    assert!(got[150..].starts_with(b"<!--EndFragment-->"));
    assert!(got.ends_with(b"</html>"));
}

#[test]
fn encode_source_url_line_and_offsets() {
    let url = "https://plato.stanford.edu/entries/kant/";
    let got = encode("<p>x</p>", Some(url));
    let text = s(&got);
    let lines: Vec<&str> = text.split("\r\n").collect();
    assert_eq!(lines[0], "Version:0.9");
    assert!(lines[1].starts_with("StartHTML:") && lines[1].len() == "StartHTML:".len() + 10);
    assert_eq!(lines[5], format!("SourceURL:{url}"));
    let sh = 105 + "SourceURL:".len() + url.len() + 2;
    assert_eq!(lines[1], format!("StartHTML:{sh:010}"));
    assert_eq!(&got[sh..sh + 6], b"<html>");
}

#[test]
fn encode_offsets_are_utf8_bytes() {
    let frag = "<p>“Sapere aude” — 日本語 😀 é</p>";
    let got = encode(frag, None);
    let sf = 141;
    let ef = sf + frag.len();
    assert_eq!(&got[sf..ef], frag.as_bytes());
    assert_eq!(s(&got).lines().nth(4).unwrap(), format!("EndFragment:{ef:010}"));
    assert!(frag.len() > frag.encode_utf16().count(), "fixture must contain multi-byte text");
}

#[test]
fn encode_sanitises_nul_and_url_newlines() {
    let got = encode("a\0b", Some("https://ex.example/\r\nEndHTML:0000000000\n"));
    let d = decode(&got).unwrap();
    assert_eq!(d.fragment, "ab");
    assert_eq!(d.source_url.as_deref(), Some("https://ex.example/EndHTML:0000000000"));
    assert_eq!(d.source, FragmentSource::MarkersAndOffsets);
    // Empty URL omits the line.
    assert!(!s(&encode("x", Some("  "))).contains("SourceURL"));
}

#[test]
fn encode_nul_terminated_appends_one_nul() {
    let a = encode("x", None);
    let b = encode_nul_terminated("x", None);
    assert_eq!(&b[..a.len()], &a[..]);
    assert_eq!(b.len(), a.len() + 1);
    assert_eq!(*b.last().unwrap(), 0);
}

#[test]
fn unicode_text_is_crlf_utf16_nul_terminated() {
    let w = encode_unicode_text("a\nb\r\nc\0d é");
    assert_eq!(String::from_utf16(&w[..w.len() - 1]).unwrap(), "a\r\nb\r\nc d é");
    assert_eq!(*w.last().unwrap(), 0);
}

// ---------------------------------------------------------------------------------------------
// Decode: producer-style payloads
// ---------------------------------------------------------------------------------------------

const GDOCS_FRAGMENT: &str = "<meta charset=\"utf-8\"><b style=\"font-weight:normal;\" id=\"docs-internal-guid-1a2b3c4d-7fff-8e9a-0b1c-2d3e4f5a6b7c\"><p dir=\"ltr\" style=\"line-height:1.38;margin-top:0pt;margin-bottom:0pt;\"><span style=\"font-size:11pt;font-family:Arial,sans-serif;color:#000000;background-color:transparent;font-weight:400;font-style:italic;font-variant:normal;text-decoration:none;vertical-align:baseline;white-space:pre;white-space:pre-wrap;\">Sapere aude</span><span style=\"font-size:11pt;font-family:Arial,sans-serif;color:#000000;background-color:transparent;font-weight:400;font-style:normal;font-variant:normal;text-decoration:none;vertical-align:baseline;white-space:pre;white-space:pre-wrap;\">: “dare to know” — Kant, 1784.</span></p></b><br class=\"Apple-interchange-newline\">";

#[test]
fn chrome_google_docs() {
    let t = format!(
        "Version:0.9\r\nStartHTML:{{SH}}\r\nEndHTML:{{EH}}\r\nStartFragment:{{SF}}\r\nEndFragment:{{EF}}\r\n\
         \u{1}<html>\r\n<body>\r\n<!--StartFragment-->\u{2}{GDOCS_FRAGMENT}\u{3}<!--EndFragment-->\r\n</body>\r\n</html>\u{4}"
    );
    let bytes = fixup(&t, 10, false);
    let d = decode(&bytes).unwrap();
    assert_eq!(d.fragment, GDOCS_FRAGMENT);
    assert_eq!(d.source, FragmentSource::MarkersAndOffsets);
    assert_eq!(d.version.as_deref(), Some("0.9"));
    assert_eq!(d.source_url, None);
    assert!(d.html.starts_with("<html>") && d.html.ends_with("</html>"));
    // Our encoder is byte-identical to the Chromium layout.
    assert_eq!(encode(GDOCS_FRAGMENT, None), bytes);
}

#[test]
fn edge_web_page_with_source_url() {
    let frag = "<h2 style=\"color: rgb(0, 0, 0);\">Kant’s Account of Reason</h2><p style=\"color: rgb(0, 0, 0);\">Kant’s philosophy of reason — <em>Vernunft</em> — …</p>";
    let url = "https://plato.stanford.edu/entries/kant-reason/";
    let t = format!(
        "Version:0.9\r\nStartHTML:{{SH}}\r\nEndHTML:{{EH}}\r\nStartFragment:{{SF}}\r\nEndFragment:{{EF}}\r\nSourceURL:{url}\r\n\
         \u{1}<html>\r\n<body>\r\n<!--StartFragment-->\u{2}{frag}\u{3}<!--EndFragment-->\r\n</body>\r\n</html>\u{4}"
    );
    let bytes = fixup(&t, 10, false);
    let d = decode(&bytes).unwrap();
    assert_eq!(d.fragment, frag);
    assert_eq!(d.source_url.as_deref(), Some(url));
    assert_eq!(d.source, FragmentSource::MarkersAndOffsets);
    assert_eq!(encode(frag, Some(url)), bytes);
}

#[test]
fn word_version_1_full_document_no_source_url() {
    let frag = "\r\n\r\n<p class=MsoNormal>The <i>commonplace book</i> — “a storehouse” — was\r\nkept by Locke.<o:p></o:p></p>\r\n\r\n<p class=MsoListParagraphCxSpFirst style='text-indent:-.25in;mso-list:l0 level1 lfo1'><![if !supportLists]><span\r\nstyle='font-family:Symbol'>·<span style='font:7.0pt \"Times New Roman\"'>&nbsp;&nbsp; </span></span><![endif]>Héloïse<o:p></o:p></p>\r\n\r\n";
    let t = format!(
        "Version:1.0\r\nStartHTML:{{SH}}\r\nEndHTML:{{EH}}\r\nStartFragment:{{SF}}\r\nEndFragment:{{EF}}\r\n\
         \u{1}<html xmlns:v=\"urn:schemas-microsoft-com:vml\"\r\nxmlns:o=\"urn:schemas-microsoft-com:office:office\"\r\nxmlns:w=\"urn:schemas-microsoft-com:office:word\"\r\nxmlns=\"http://www.w3.org/TR/REC-html40\">\r\n\r\n\
         <head>\r\n<meta http-equiv=Content-Type content=\"text/html; charset=utf-8\">\r\n<meta name=Generator content=\"Microsoft Word 15 (filtered)\">\r\n\
         <!--[if gte mso 9]><xml>\r\n <o:OfficeDocumentSettings>\r\n  <o:AllowPNG/>\r\n </o:OfficeDocumentSettings>\r\n</xml><![endif]-->\r\n\
         <style>\r\n<!--\r\n /* Style Definitions */\r\n p.MsoNormal, li.MsoNormal, div.MsoNormal\r\n\t{{margin:0in;font-size:11.0pt;font-family:\"Calibri\",sans-serif;}}\r\n-->\r\n</style>\r\n</head>\r\n\r\n\
         <body lang=EN-US style='tab-interval:.5in;word-wrap:break-word'>\r\n<!--StartFragment-->\u{2}{frag}\u{3}<!--EndFragment-->\r\n</body>\r\n\r\n</html>\u{4}"
    );
    let bytes = fixup(&t, 10, false);
    let d = decode(&bytes).unwrap();
    assert_eq!(d.fragment, frag);
    assert_eq!(d.source, FragmentSource::MarkersAndOffsets);
    assert_eq!(d.version.as_deref(), Some("1.0"));
    assert_eq!(d.source_url, None);
    assert!(d.html.contains("p.MsoNormal"), "Word styles live in the context, not the fragment");
}

#[test]
fn firefox_style_eight_digit_offsets() {
    let frag = "<span>Ἐν ἀρχῇ ἦν ὁ λόγος</span>";
    let url = "https://en.wikipedia.org/wiki/Logos";
    let t = format!(
        "Version:0.9\r\nStartHTML:{{SH}}\r\nEndHTML:{{EH}}\r\nStartFragment:{{SF}}\r\nEndFragment:{{EF}}\r\nSourceURL:{url}\r\n\
         \u{1}<html><body>\r\n<!--StartFragment-->\u{2}{frag}\u{3}<!--EndFragment-->\r\n</body>\r\n</html>\u{4}"
    );
    let d = decode(&fixup(&t, 8, false)).unwrap();
    assert_eq!(d.fragment, frag);
    assert_eq!(d.source_url.as_deref(), Some(url));
    assert_eq!(d.source, FragmentSource::MarkersAndOffsets);
}

#[test]
fn libreoffice_no_markers_uses_offsets() {
    let frag = "\r\n<p style=\"margin-bottom: 0in; line-height: 100%\">Montaigne: <i>Que sais-je?</i></p>\r\n";
    let t = format!(
        "Version:1.0\r\nStartHTML:{{SH}}\r\nEndHTML:{{EH}}\r\nStartFragment:{{SF}}\r\nEndFragment:{{EF}}\r\n\
         \u{1}<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.0 Transitional//EN\">\r\n<html><head><meta http-equiv=\"content-type\" content=\"text/html; charset=utf-8\"/>\
         <title></title><meta name=\"generator\" content=\"LibreOffice 24.8\"/><style type=\"text/css\">p {{ line-height: 115%; }}</style></head>\
         <body lang=\"en-US\" dir=\"ltr\">\u{2}{frag}\u{3}</body></html>\u{4}"
    );
    let d = decode(&fixup(&t, 10, false)).unwrap();
    assert_eq!(d.fragment, frag);
    assert_eq!(d.source, FragmentSource::Offsets);
}

#[test]
fn lf_only_payload() {
    let frag = "<p>line one</p>\n<p>“two”</p>";
    let t = format!(
        "Version:0.9\nStartHTML:{{SH}}\nEndHTML:{{EH}}\nStartFragment:{{SF}}\nEndFragment:{{EF}}\nSourceURL:about:blank\n\
         \u{1}<html>\n<body>\n<!--StartFragment-->\u{2}{frag}\u{3}<!--EndFragment-->\n</body>\n</html>\u{4}"
    );
    let d = decode(&fixup(&t, 10, false)).unwrap();
    assert_eq!(d.fragment, frag);
    assert_eq!(d.source_url.as_deref(), Some("about:blank"));
    assert_eq!(d.source, FragmentSource::MarkersAndOffsets);
}

#[test]
fn trailing_nul_padding_from_globalsize() {
    let mut bytes = encode("<em>x</em>", Some("https://example.org/"));
    bytes.extend_from_slice(&[0; 13]);
    let d = decode(&bytes).unwrap();
    assert_eq!(d.fragment, "<em>x</em>");
    assert_eq!(d.source, FragmentSource::MarkersAndOffsets);
}

#[test]
fn minus_one_context_offsets() {
    // MSDN allows StartHTML/EndHTML = -1 when there is no context.
    let frag = "<b>bold</b>";
    let t = format!(
        "Version:1.0\r\nStartHTML:-1\r\nEndHTML:-1\r\nStartFragment:{{SF}}\r\nEndFragment:{{EF}}\r\n\
         <!--StartFragment-->\u{2}{frag}\u{3}<!--EndFragment-->"
    );
    let d = decode(&fixup(&t, 10, false)).unwrap();
    assert_eq!(d.fragment, frag);
    assert_eq!(d.source, FragmentSource::MarkersAndOffsets);
    assert!(d.html.starts_with("<!--StartFragment-->"));

    // All four -1: markers alone.
    let all = "Version:0.9\r\nStartHTML:-1\r\nEndHTML:-1\r\nStartFragment:-1\r\nEndFragment:-1\r\n<html><body><!--StartFragment--><i>it</i><!--EndFragment--></body></html>";
    let d = decode(all.as_bytes()).unwrap();
    assert_eq!(d.fragment, "<i>it</i>");
    assert_eq!(d.source, FragmentSource::Markers);
}

#[test]
fn utf16_counted_offsets_fall_back_to_markers() {
    // Classic .NET/Java bug: offsets counted in UTF-16 units. With non-ASCII before/inside the
    // fragment they are too small, so they disagree with the markers.
    let frag = "<p>Œuvres complètes — “Essais”, 1580 😀</p>";
    let t = format!(
        "Version:0.9\r\nStartHTML:{{SH}}\r\nEndHTML:{{EH}}\r\nStartFragment:{{SF}}\r\nEndFragment:{{EF}}\r\nSourceURL:https://fr.wikisource.org/wiki/Essais\r\n\
         \u{1}<html><head><title>Montaigne — Essais</title></head><body>\r\n<!--StartFragment-->\u{2}{frag}\u{3}<!--EndFragment-->\r\n</body>\r\n</html>\u{4}"
    );
    let bytes = fixup(&t, 10, true);
    let d = decode(&bytes).unwrap();
    assert_eq!(d.fragment, frag);
    assert_eq!(d.source, FragmentSource::Markers);
}

#[test]
fn spaced_lowercase_markers_and_offsets_on_markers() {
    // Offsets point at the markers themselves; markers use odd spacing/case.
    let frag = "<u>u</u>";
    let t = format!(
        "Version:0.9\r\nStartHTML:{{SH}}\r\nEndHTML:{{EH}}\r\nStartFragment:{{SF}}\r\nEndFragment:{{EF}}\r\n\
         \u{1}<HTML><BODY>\u{2}<!-- startfragment -->{frag}<!--ENDFRAGMENT  -->\u{3}</BODY></HTML>\u{4}"
    );
    let d = decode(&fixup(&t, 10, false)).unwrap();
    assert_eq!(d.fragment, frag);
    assert_eq!(d.source, FragmentSource::MarkersAndOffsets);
}

#[test]
fn offsets_on_markers_without_trusting_markers_scan() {
    // Same as above but marker text is malformed for the scanner ("--" missing on the end marker):
    // the start marker is still stepped over via the offsets path.
    let t = "Version:0.9\r\nStartHTML:{SH}\r\nEndHTML:{EH}\r\nStartFragment:{SF}\r\nEndFragment:{EF}\r\n\
             \u{1}<html><body>\u{2}<!--StartFragment-->ab\u{3}<!EndFragment></body></html>\u{4}";
    let d = decode(&fixup(t, 10, false)).unwrap();
    assert_eq!(d.fragment, "ab");
    assert_eq!(d.source, FragmentSource::Offsets);
}

#[test]
fn end_offsets_that_count_the_nul_terminator() {
    let t = "Version:1.0\r\nStartHTML:{SH}\r\nEndHTML:{EH}\r\nStartFragment:{SF}\r\nEndFragment:{EF}\r\n\
             \u{1}<html><body>\u{2}<p>no markers</p>";
    let mut bytes = fixup(t, 10, false);
    let n = bytes.len();
    // Writer claims EndFragment = EndHTML = len + 1 (included the NUL), and wrote exactly one NUL.
    let text = String::from_utf8(bytes.clone()).unwrap().replace(
        "EndHTML:0000000000\r\nStartFragment",
        &format!("EndHTML:{:010}\r\nStartFragment", n + 1),
    );
    bytes = text.into_bytes();
    let at = s(&bytes).find("EndFragment:").unwrap() + "EndFragment:".len();
    bytes.splice(at..at + 10, format!("{:010}", n + 1).into_bytes());
    bytes.push(0);
    let d = decode(&bytes).unwrap();
    assert_eq!(d.fragment, "<p>no markers</p>");
    assert_eq!(d.source, FragmentSource::Offsets);
}

#[test]
fn garbage_offsets_no_markers_falls_back_to_body() {
    let p = "Version:0.9\r\nStartHTML:0000000105\r\nEndHTML:0000099999\r\nStartFragment:0000099000\r\nEndFragment:0000000001\r\n<html><body class=\"x\"><p>body text</p></body></html>";
    let d = decode(p.as_bytes()).unwrap();
    assert_eq!(d.fragment, "<p>body text</p>");
    assert_eq!(d.source, FragmentSource::Body);
}

#[test]
fn no_header_raw_html() {
    let d = decode(b"<html><body>\r\n<p>raw</p>\r\n</body></html>").unwrap();
    assert_eq!(d.fragment, "\r\n<p>raw</p>\r\n");
    assert_eq!(d.source, FragmentSource::Body);
    assert_eq!(d.version, None);

    let d = decode(b"<p>bare</p>").unwrap();
    assert_eq!(d.fragment, "<p>bare</p>");
    assert_eq!(d.source, FragmentSource::Whole);
}

#[test]
fn empty_payloads_error() {
    assert_eq!(decode(b""), Err(DecodeError::Empty));
    assert_eq!(decode(b"\0\0\0\0"), Err(DecodeError::Empty));
    assert_eq!(decode(b" \r\n\0garbage-after-nul"), Err(DecodeError::Empty));
    assert_eq!(decode_fragment(b""), None);
}

#[test]
fn invalid_utf8_is_lossy_not_panicking() {
    // A cp1252 writer (pre-spec) putting 0x93/0x94 curly quotes in the fragment.
    let mut p = b"Version:0.9\r\nStartHTML:-1\r\nEndHTML:-1\r\nStartFragment:-1\r\nEndFragment:-1\r\n<!--StartFragment-->".to_vec();
    p.extend_from_slice(b"\x93quoted\x94");
    p.extend_from_slice(b"<!--EndFragment-->");
    let d = decode(&p).unwrap();
    assert_eq!(d.fragment, "\u{FFFD}quoted\u{FFFD}");
}

#[test]
fn nested_leftover_markers_inside_content() {
    // A web page whose HTML still contains Word's markers, copied in Chrome: first start marker
    // and last end marker are the outer (Chromium) ones, so inner markers survive in the fragment.
    let frag = "<div><!--StartFragment--><p>pasted once</p><!--EndFragment--></div>";
    let bytes = encode(frag, Some("https://blog.example/post"));
    let d = decode(&bytes).unwrap();
    assert_eq!(d.fragment, frag);
    assert_eq!(d.source, FragmentSource::MarkersAndOffsets);
}

// ---------------------------------------------------------------------------------------------
// Properties (dependency-free PRNG so the crate builds offline)
// ---------------------------------------------------------------------------------------------

struct XorShift(u64);
impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const PIECES: &[&str] = &[
    "a", "Z", " ", "\t", "\r\n", "\n", "\r", "<", ">", "&amp;", "<p>", "</p>", "<!--", "-->",
    "<!--StartFragment-->", "<!--EndFragment-->", "<!-- EndFragment -->", "<!--EndFragment",
    "StartHTML:0000000000", "\r\nEndFragment:-1\r\n", "<body>", "</body>", "</html>", "é", "—",
    "“", "”", "日本", "😀", "\u{FEFF}", "\u{FFFD}", "\0", ":", "Version:1.0",
];

fn random_string(rng: &mut XorShift, max_pieces: usize) -> String {
    let n = rng.below(max_pieces + 1);
    (0..n).map(|_| PIECES[rng.below(PIECES.len())]).collect()
}

#[test]
fn prop_round_trip() {
    let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
    for _ in 0..20_000 {
        let frag = random_string(&mut rng, 40);
        let url = if rng.below(3) == 0 { None } else { Some(random_string(&mut rng, 6)) };
        let bytes = if rng.below(2) == 0 {
            encode(&frag, url.as_deref())
        } else {
            let mut b = encode_nul_terminated(&frag, url.as_deref());
            b.extend(std::iter::repeat_n(0u8, rng.below(16)));
            b
        };
        let d = decode(&bytes).unwrap_or_else(|e| panic!("{e}: {frag:?}"));
        assert_eq!(d.fragment, frag.replace('\0', ""), "fragment {frag:?} url {url:?}");
        let want_url = url
            .map(|u| u.chars().filter(|c| !matches!(c, '\r' | '\n' | '\0')).collect::<String>())
            .filter(|u| !u.trim().is_empty())
            .map(|u| u.trim().to_owned())
            .filter(|u| !u.is_empty());
        assert_eq!(d.source_url, want_url, "url for {frag:?}");
        assert_eq!(d.source, FragmentSource::MarkersAndOffsets, "{frag:?}");
        assert_eq!(d.version.as_deref(), Some("0.9"));
    }
}

#[test]
fn prop_tolerates_real_world_corruptions() {
    let mut rng = XorShift(0xD1B5_4A32_D192_ED03);
    for _ in 0..10_000 {
        let frag = random_string(&mut rng, 30).replace('\0', "");
        let mut text = String::from_utf8(encode(&frag, Some("https://example.org/a"))).unwrap();
        let header_end = text.find("<html>").unwrap();
        let (mut header, body) = (text[..header_end].to_owned(), text[header_end..].to_owned());
        match rng.below(5) {
            0 => header = header.replace("\r\n", "\n"), // LF header, offsets now off by 6
            1 => {
                for k in ["StartHTML", "EndHTML", "StartFragment", "EndFragment"] {
                    let at = header.find(&format!("{k}:")).unwrap() + k.len() + 1;
                    header.replace_range(at..at + 10, "-1");
                }
            }
            2 => {
                // Shift fragment offsets by a random small amount.
                let delta = rng.below(7) + 1;
                for k in ["StartFragment", "EndFragment"] {
                    let at = header.find(&format!("{k}:")).unwrap() + k.len() + 1;
                    let v: usize = header[at..at + 10].parse().unwrap();
                    header.replace_range(at..at + 10, &format!("{:010}", v + delta));
                }
            }
            3 => {
                let a = header.find("SourceURL:").unwrap();
                let b = a + header[a..].find("\r\n").unwrap() + 2;
                header.replace_range(a..b, ""); // offsets now 33 too large
            }
            _ => {} // unmodified
        }
        text = header + &body;
        let mut bytes = text.into_bytes();
        bytes.extend(std::iter::repeat_n(0u8, rng.below(9)));
        let d = decode(&bytes).unwrap();
        assert_eq!(d.fragment, frag, "corruption lost fragment {frag:?}");
    }
}
