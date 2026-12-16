//! Text encoding facts that a save preserves (BOM, line endings), and the decoder behind `Library::read`.
//!
//! Text in memory is always UTF-8 with LF line breaks and no BOM: [`decode`] strips the BOM and turns each CRLF into
//! LF, [`encode`] puts them back as the file's [`TextFormat`] says. Every other CR is content and is never changed: a
//! lone CR, and a stray CR before a CRLF (CR CR LF, left by a double line-ending conversion), which decodes to CR LF
//! (the CR, then the line break) and encodes back to CR CR LF in a CRLF file. So decode then encode in the file's own
//! format gives back the file's bytes; only a mixed file has its minority line breaks normalized.

/// The UTF-8 byte order mark.
const UTF8_BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// Text encoding facts preserved on save.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextFormat {
    /// The file started with a byte order mark.
    pub bom: bool,
    /// The file uses CRLF line endings.
    pub crlf: bool,
}

/// What the first bytes of a file say about its encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bom {
    None,
    Utf8,
    Utf16Le,
    Utf16Be,
    Utf32Le,
    Utf32Be,
}

impl Bom {
    /// Sniffs the byte order mark at the start of `bytes` (UTF-32 is checked before UTF-16, whose LE mark is a
    /// prefix of UTF-32 LE's).
    fn sniff(bytes: &[u8]) -> Self {
        match bytes {
            [0xFF, 0xFE, 0x00, 0x00, ..] => Bom::Utf32Le,
            [0x00, 0x00, 0xFE, 0xFF, ..] => Bom::Utf32Be,
            [0xEF, 0xBB, 0xBF, ..] => Bom::Utf8,
            [0xFF, 0xFE, ..] => Bom::Utf16Le,
            [0xFE, 0xFF, ..] => Bom::Utf16Be,
            _ => Bom::None,
        }
    }

    /// Length of the mark in bytes.
    fn len(self) -> usize {
        match self {
            Bom::None => 0,
            Bom::Utf16Le | Bom::Utf16Be => 2,
            Bom::Utf8 => 3,
            Bom::Utf32Le | Bom::Utf32Be => 4,
        }
    }
}

/// Detects the [`TextFormat`] of a file's raw bytes.
///
/// `bom` is true for a UTF-8, UTF-16 or UTF-32 byte order mark. `crlf` is true when more line breaks are CRLF than
/// bare LF (counted in the file's code units, so UTF-16 files, with or without a BOM, are measured correctly); a file
/// without line breaks is LF.
#[must_use]
pub fn detect_format(bytes: &[u8]) -> TextFormat {
    let bom = Bom::sniff(bytes);
    let body = bytes.get(bom.len()..).unwrap_or_default();
    let crlf = match bom {
        Bom::None => match utf16_without_bom(body) {
            Some(unit) => {
                crlf_majority(body.as_chunks::<2>().0.iter().map(|&c| u32::from(unit(c))))
            }
            None => crlf_majority(body.iter().map(|&b| u32::from(b))),
        },
        Bom::Utf8 => crlf_majority(body.iter().map(|&b| u32::from(b))),
        Bom::Utf16Le => crlf_majority(
            body.as_chunks::<2>()
                .0
                .iter()
                .map(|&c| u32::from(u16::from_le_bytes(c))),
        ),
        Bom::Utf16Be => crlf_majority(
            body.as_chunks::<2>()
                .0
                .iter()
                .map(|&c| u32::from(u16::from_be_bytes(c))),
        ),
        Bom::Utf32Le => crlf_majority(
            body.as_chunks::<4>()
                .0
                .iter()
                .map(|&c| u32::from_le_bytes(c)),
        ),
        Bom::Utf32Be => crlf_majority(
            body.as_chunks::<4>()
                .0
                .iter()
                .map(|&c| u32::from_be_bytes(c)),
        ),
    };
    TextFormat {
        bom: bom != Bom::None,
        crlf,
    }
}

/// True when CRLF line breaks outnumber bare LF ones among `units` (code units of any width).
fn crlf_majority(units: impl Iterator<Item = u32>) -> bool {
    const CR: u32 = 0x0D;
    const LF: u32 = 0x0A;
    let (mut crlf, mut lf) = (0_usize, 0_usize);
    let mut prev_cr = false;
    for unit in units {
        if unit == LF {
            if prev_cr {
                crlf += 1;
            } else {
                lf += 1;
            }
        }
        prev_cr = unit == CR;
    }
    crlf > lf
}

/// Encodes `text` for disk in format `f` (UTF-8; a BOM and CRLF line endings when `f` says so).
///
/// `text` is in-memory text, whose line breaks are LF (as [`crate::Library::read`] returns it; the editor keeps it so,
/// normalizing pasted CRLF). With `crlf` every LF is written as CRLF; without it LF stays LF. Every CR is content and
/// is written as it is, a CR right before an LF included (the stray CR of a CR CR LF file), so this is the exact
/// inverse of the decoding behind `Library::read` for a file in its own format. A caller holding text that may
/// still contain CRLF line breaks must turn them into LF first, or a CRLF file gets CR CR LF. With `bom`, a U+FEFF
/// already at the start of `text` is not doubled.
#[must_use]
pub fn encode(text: &str, f: TextFormat) -> Vec<u8> {
    let body = if f.bom {
        text.strip_prefix('\u{FEFF}').unwrap_or(text)
    } else {
        text
    };
    let extra = if f.crlf { body.len() / 32 + 3 } else { 3 };
    let mut out = Vec::with_capacity(body.len() + extra);
    if f.bom {
        out.extend_from_slice(&UTF8_BOM);
    }
    if f.crlf {
        for b in body.bytes() {
            if b == b'\n' {
                out.push(b'\r');
            }
            out.push(b);
        }
    } else {
        out.extend_from_slice(body.as_bytes());
    }
    out
}

/// A decoded file: LF line endings, no BOM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Decoded {
    pub(crate) text: String,
    /// A save would not give back the file's text and encoding (see [`decode`]): the editor opens it read-only.
    pub(crate) lossy: bool,
}

/// Decodes a file's bytes.
///
/// - UTF-8, with or without a BOM, is decoded exactly (`lossy: false`), except that UTF-8 without a BOM holding a
///   NUL character is marked lossy: text never contains NUL, so the file is damaged (a crash can leave a run of zero
///   bytes) or is not UTF-8 at all, and saving over it must not look routine.
/// - UTF-16 LE or BE with a BOM is decoded exactly; an odd trailing byte or an unpaired surrogate makes it lossy.
/// - UTF-16 without a BOM is recognized when most of its code units have a zero byte on the same side (text in the
///   ASCII and Latin ranges). It is decoded as UTF-16 but marked lossy: a save would write UTF-8, which readers of
///   that file would no longer understand. (Its ASCII text is valid UTF-8 with NULs between the letters, so without
///   this check it would open as editable garbage.)
/// - UTF-32 with a BOM is decoded, but marked lossy: a save could not write it back as UTF-32.
/// - Anything else is lossy. If the invalid UTF-8 looks like a few damaged bytes in a UTF-8 file (more valid
///   multi-byte sequences than invalid ones), it is decoded as UTF-8 with U+FFFD for the damage; otherwise as
///   Windows-1252, the ANSI code page of Western Windows systems, so an old Notepad file stays readable.
///
/// CRLF becomes LF in every case; any other CR is kept (see the module documentation).
pub(crate) fn decode(bytes: &[u8]) -> Decoded {
    let bom = Bom::sniff(bytes);
    let body = bytes.get(bom.len()..).unwrap_or_default();
    let (text, lossy) = match bom {
        Bom::Utf8 => match std::str::from_utf8(body) {
            Ok(s) => (s.to_owned(), false),
            Err(_) => (String::from_utf8_lossy(body).into_owned(), true),
        },
        Bom::Utf16Le => decode_utf16(body, u16::from_le_bytes),
        Bom::Utf16Be => decode_utf16(body, u16::from_be_bytes),
        Bom::Utf32Le => (decode_utf32(body, u32::from_le_bytes), true),
        Bom::Utf32Be => (decode_utf32(body, u32::from_be_bytes), true),
        Bom::None => match utf16_without_bom(body) {
            Some(unit) => (decode_utf16(body, unit).0, true),
            None => match std::str::from_utf8(body) {
                Ok(s) => (s.to_owned(), s.contains('\0')),
                Err(_) if looks_like_damaged_utf8(body) => {
                    (String::from_utf8_lossy(body).into_owned(), true)
                }
                Err(_) => (decode_windows_1252(body), true),
            },
        },
    };
    Decoded {
        text: normalize_newlines(text),
        lossy,
    }
}

/// CRLF -> LF (no allocation when there is none).
fn normalize_newlines(text: String) -> String {
    if text.contains("\r\n") {
        text.replace("\r\n", "\n")
    } else {
        text
    }
}

/// How a two-byte code unit is read.
type Utf16Unit = fn([u8; 2]) -> u16;

/// The byte order of `body` (no BOM) if it looks like UTF-16 text: at least 30% of its code units have a zero high
/// byte, and at most 5% have a zero low byte (so a run of zero bytes, which is zero on both sides, does not count).
fn utf16_without_bom(body: &[u8]) -> Option<Utf16Unit> {
    if body.len() < 2 || !body.contains(&0) {
        return None;
    }
    let units = body.as_chunks::<2>().0;
    let n = units.len();
    let first_zero = units.iter().filter(|u| u[0] == 0).count();
    let second_zero = units.iter().filter(|u| u[1] == 0).count();
    let mostly = |zeros: usize| zeros * 10 >= n * 3;
    let rarely = |zeros: usize| zeros * 20 <= n;
    if mostly(second_zero) && rarely(first_zero) {
        Some(u16::from_le_bytes)
    } else if mostly(first_zero) && rarely(second_zero) {
        Some(u16::from_be_bytes)
    } else {
        None
    }
}

fn decode_utf16(body: &[u8], unit: Utf16Unit) -> (String, bool) {
    let (chunks, remainder) = body.as_chunks::<2>();
    let mut lossy = !remainder.is_empty();
    let units = chunks.iter().map(|&c| unit(c));
    let text = char::decode_utf16(units)
        .map(|r| {
            r.unwrap_or_else(|_| {
                lossy = true;
                char::REPLACEMENT_CHARACTER
            })
        })
        .collect();
    (text, lossy)
}

fn decode_utf32(body: &[u8], unit: fn([u8; 4]) -> u32) -> String {
    body.chunks(4)
        .map(|c| match c {
            [a, b, c, d] => {
                char::from_u32(unit([*a, *b, *c, *d])).unwrap_or(char::REPLACEMENT_CHARACTER)
            }
            _ => char::REPLACEMENT_CHARACTER,
        })
        .collect()
}

/// More valid multi-byte UTF-8 sequences than invalid ones: a UTF-8 file with some damage, not a legacy code page.
fn looks_like_damaged_utf8(mut bytes: &[u8]) -> bool {
    let (mut valid_multibyte, mut invalid) = (0_usize, 0_usize);
    loop {
        match std::str::from_utf8(bytes) {
            Ok(s) => {
                valid_multibyte += s.chars().filter(|c| c.len_utf8() > 1).count();
                break;
            }
            Err(e) => {
                let (valid, rest) = bytes.split_at(e.valid_up_to());
                valid_multibyte += std::str::from_utf8(valid)
                    .map(|s| s.chars().filter(|c| c.len_utf8() > 1).count())
                    .unwrap_or(0);
                invalid += 1;
                let skip = e.error_len().unwrap_or(rest.len()).max(1);
                bytes = rest.get(skip..).unwrap_or_default();
                if bytes.is_empty() {
                    break;
                }
            }
        }
    }
    valid_multibyte > invalid
}

/// Windows-1252 (the WHATWG mapping: 0x80-0x9F per the code page, the five unassigned bytes as C1 controls, every
/// other byte as the Latin-1 code point).
fn decode_windows_1252(bytes: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}',
        '\u{017D}', '\u{008F}', '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
        '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}',
        '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
    ];
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => HIGH[usize::from(b - 0x80)],
            _ => char::from(b),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16le(s: &str) -> Vec<u8> {
        let mut out = vec![0xFF, 0xFE];
        for u in s.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out
    }

    fn utf16be(s: &str) -> Vec<u8> {
        let mut out = vec![0xFE, 0xFF];
        for u in s.encode_utf16() {
            out.extend_from_slice(&u.to_be_bytes());
        }
        out
    }

    #[test]
    fn detect_format_table() {
        let cases: [(&[u8], TextFormat); 9] = [
            (b"", TextFormat::default()),
            (b"no line breaks", TextFormat::default()),
            (
                b"a\nb\n",
                TextFormat {
                    bom: false,
                    crlf: false,
                },
            ),
            (
                b"a\r\nb\r\n",
                TextFormat {
                    bom: false,
                    crlf: true,
                },
            ),
            (
                b"\xEF\xBB\xBFa\r\nb",
                TextFormat {
                    bom: true,
                    crlf: true,
                },
            ),
            (
                b"\xEF\xBB\xBFa\nb",
                TextFormat {
                    bom: true,
                    crlf: false,
                },
            ),
            // Mixed: the majority wins; a tie is LF.
            (
                b"a\r\nb\r\nc\nd",
                TextFormat {
                    bom: false,
                    crlf: true,
                },
            ),
            (
                b"a\r\nb\n",
                TextFormat {
                    bom: false,
                    crlf: false,
                },
            ),
            // A lone CR is not a line break.
            (
                b"a\rb\rc",
                TextFormat {
                    bom: false,
                    crlf: false,
                },
            ),
        ];
        for (bytes, want) in cases {
            assert_eq!(detect_format(bytes), want, "{bytes:?}");
        }
        assert_eq!(
            detect_format(&utf16le("one\r\ntwo\r\n")),
            TextFormat {
                bom: true,
                crlf: true
            }
        );
        assert_eq!(
            detect_format(&utf16be("one\ntwo")),
            TextFormat {
                bom: true,
                crlf: false
            }
        );
    }

    #[test]
    fn encode_writes_the_format() {
        let text = "a\nb\nc\rd";
        assert_eq!(encode(text, TextFormat::default()), b"a\nb\nc\rd");
        assert_eq!(
            encode(
                text,
                TextFormat {
                    bom: false,
                    crlf: true
                }
            ),
            b"a\r\nb\r\nc\rd"
        );
        assert_eq!(
            encode(
                text,
                TextFormat {
                    bom: true,
                    crlf: false
                }
            ),
            b"\xEF\xBB\xBFa\nb\nc\rd"
        );
        // A CR before a line break is content (the stray CR of a CR CR LF file) and is written as it is.
        assert_eq!(
            encode(
                "one\r\ntwo\n",
                TextFormat {
                    bom: false,
                    crlf: true
                }
            ),
            b"one\r\r\ntwo\r\n"
        );
        assert_eq!(
            encode("one\r\ntwo\n", TextFormat::default()),
            b"one\r\ntwo\n"
        );
        assert_eq!(
            encode(
                "\u{FEFF}x",
                TextFormat {
                    bom: true,
                    crlf: false
                }
            ),
            b"\xEF\xBB\xBFx",
            "a BOM character already in the text is not doubled"
        );
        assert_eq!(
            encode(
                "",
                TextFormat {
                    bom: true,
                    crlf: true
                }
            ),
            b"\xEF\xBB\xBF"
        );
    }

    #[test]
    fn decode_then_encode_round_trips_consistent_files() {
        let files: [&[u8]; 5] = [
            b"plain\nlf\n",
            b"crlf\r\nfile\r\n",
            b"\xEF\xBB\xBFbom\r\nand crlf\r\n",
            b"\xEF\xBB\xBFbom lf\n",
            "caf\u{e9} \u{2014} \u{201C}quoted\u{201D}\n".as_bytes(),
        ];
        for bytes in files {
            let d = decode(bytes);
            assert!(!d.lossy);
            assert!(!d.text.contains('\r'));
            assert_eq!(encode(&d.text, detect_format(bytes)), bytes);
        }
    }

    #[test]
    fn stray_carriage_returns_are_content() {
        // CRLF files: decode then encode gives the same bytes, whatever CRs precede the line breaks.
        let files: [&[u8]; 4] = [
            b"one\r\r\ntwo\r\n",
            b"\xEF\xBB\xBFa\r\r\r\nb\r\nc",
            b"lone\rcr\r\nline\r\n",
            b"\r\r\n\r\n",
        ];
        for bytes in files {
            let d = decode(bytes);
            assert!(!d.lossy);
            let format = detect_format(bytes);
            assert!(format.crlf, "{bytes:?}");
            assert_eq!(encode(&d.text, format), bytes, "{bytes:?}");
        }
        assert_eq!(decode(b"one\r\r\ntwo\r\n").text, "one\r\ntwo\n");
        // An LF file keeps its stray CR; only its minority CRLF break becomes LF.
        let lf = b"a\r\r\nb\nc\n";
        let d = decode(lf);
        assert_eq!(d.text, "a\r\nb\nc\n");
        assert_eq!(encode(&d.text, detect_format(lf)), b"a\r\nb\nc\n");
    }

    #[test]
    fn utf16_without_a_bom_is_recognized_and_read_only() {
        let le: Vec<u8> = "h\u{e9}llo\r\nworld\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let d = decode(&le);
        assert!(d.lossy, "a save would turn it into UTF-8");
        assert_eq!(d.text, "h\u{e9}llo\nworld\n");
        assert_eq!(
            detect_format(&le),
            TextFormat {
                bom: false,
                crlf: true
            }
        );
        let be: Vec<u8> = "plain text"
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        let d = decode(&be);
        assert!(d.lossy);
        assert_eq!(d.text, "plain text");
        // The short ASCII case is valid UTF-8 too; it must not open as editable text with NULs in it.
        let d = decode(b"h\0i\0");
        assert!(d.lossy);
        assert_eq!(d.text, "hi");
    }

    #[test]
    fn nul_characters_make_utf8_read_only() {
        // A run of zero bytes (a crash can leave one at the end of a file) is not UTF-16, but it is not text either.
        let d = decode(b"essay text\n\0\0\0\0\0\0\0\0");
        assert!(d.lossy);
        assert_eq!(d.text, "essay text\n\0\0\0\0\0\0\0\0");
        assert!(!decode(b"no nul here").lossy);
        // With a UTF-8 BOM the file is UTF-8 whatever it holds, and a save gives back its bytes.
        assert!(!decode(b"\xEF\xBB\xBFa\0b").lossy);
    }

    #[test]
    fn decode_utf16_exactly() {
        let text = "Seneca \u{2014} \u{201C}We suffer more\u{201D}\r\n\u{1F4D6} \u{e9}t\u{e9}\r\n";
        for bytes in [utf16le(text), utf16be(text)] {
            let d = decode(&bytes);
            assert!(!d.lossy);
            assert_eq!(d.text, text.replace("\r\n", "\n"));
        }
        // An unpaired surrogate or an odd trailing byte is lossy.
        let mut broken = vec![0xFF, 0xFE];
        broken.extend_from_slice(&0xD800_u16.to_le_bytes());
        broken.extend_from_slice(&u16::from(b'a').to_le_bytes());
        let d = decode(&broken);
        assert!(d.lossy);
        assert_eq!(d.text, "\u{FFFD}a");
        let mut odd = utf16le("ab");
        odd.push(0x41);
        let d = decode(&odd);
        assert!(d.lossy);
        assert_eq!(d.text, "ab");
    }

    #[test]
    fn decode_utf32_is_readable_but_lossy() {
        let mut bytes = vec![0xFF, 0xFE, 0x00, 0x00];
        for c in "h\u{e9}\u{1F4D6}".chars() {
            bytes.extend_from_slice(&u32::from(c).to_le_bytes());
        }
        let d = decode(&bytes);
        assert!(d.lossy);
        assert_eq!(d.text, "h\u{e9}\u{1F4D6}");
        let mut be = vec![0x00, 0x00, 0xFE, 0xFF];
        be.extend_from_slice(&u32::from('x').to_be_bytes());
        assert_eq!(decode(&be).text, "x");
    }

    #[test]
    fn windows_1252_is_lossy_and_readable() {
        // "café – “quoted” … €5" in Windows-1252.
        let bytes = b"caf\xE9 \x96 \x93quoted\x94 \x85 \x805\r\nnext";
        let d = decode(bytes);
        assert!(d.lossy);
        assert_eq!(
            d.text,
            "caf\u{e9} \u{2013} \u{201C}quoted\u{201D} \u{2026} \u{20AC}5\nnext"
        );
        // Unassigned bytes map to C1 controls, never fail.
        assert_eq!(
            decode(b"\x81\x8D\x8F\x90\x9D").text,
            "\u{81}\u{8D}\u{8F}\u{90}\u{9D}"
        );
    }

    #[test]
    fn damaged_utf8_stays_utf8() {
        let mut bytes = "\u{201C}Caf\u{e9}\u{201D} na\u{ef}ve r\u{e9}sum\u{e9}"
            .as_bytes()
            .to_vec();
        bytes.push(0xFF);
        let d = decode(&bytes);
        assert!(d.lossy);
        assert_eq!(
            d.text,
            "\u{201C}Caf\u{e9}\u{201D} na\u{ef}ve r\u{e9}sum\u{e9}\u{FFFD}"
        );
        // A BOM says UTF-8 whatever follows.
        let d = decode(b"\xEF\xBB\xBFok\xE9");
        assert!(d.lossy);
        assert_eq!(d.text, "ok\u{FFFD}");
    }
}
