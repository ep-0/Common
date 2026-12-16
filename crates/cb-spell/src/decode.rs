//! Text decoding for dictionaries read from disk ([`Speller::load_paths`](crate::Speller::load_paths)): spellbook
//! parses `&str`, while a Hunspell `.aff` declares the encoding of both files with its `SET` line.
//!
//! Supported: UTF-8 (a BOM always means UTF-8), ISO 8859-1 and ISO 8859-15, which covers current LibreOffice and
//! SCOWL dictionaries and older Western European ones. Without a `SET` line the text is UTF-8 if it is valid UTF-8 and
//! ISO 8859-1 (Hunspell's default) otherwise. Any other declared encoding is accepted only for pure-ASCII files;
//! otherwise loading fails with a message asking for a UTF-8 copy.

use crate::error::SpellError;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Encoding {
    Utf8,
    Latin1,
    Latin9,
    Undeclared,
    Other(String),
}

/// Decodes a `.aff` / `.dic` pair with the encoding the `.aff` declares.
pub(crate) fn dictionary_pair(aff: Vec<u8>, dic: Vec<u8>) -> Result<(String, String), SpellError> {
    let encoding = declared_encoding(&aff);
    Ok((
        decode(aff, &encoding, ".aff")?,
        decode(dic, &encoding, ".dic")?,
    ))
}

/// The encoding named by the first `SET` line of a `.aff` file.
fn declared_encoding(aff: &[u8]) -> Encoding {
    let aff = aff.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(aff);
    let Some(name) = aff.split(|b| *b == b'\n').find_map(|line| {
        let rest = line.trim_ascii_start().strip_prefix(b"SET")?;
        rest.first()
            .is_some_and(u8::is_ascii_whitespace)
            .then(|| rest.trim_ascii())
    }) else {
        return Encoding::Undeclared;
    };
    let name = String::from_utf8_lossy(name);
    let canonical: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    match canonical.as_str() {
        "UTF8" => Encoding::Utf8,
        "ISO88591" | "LATIN1" => Encoding::Latin1,
        "ISO885915" | "LATIN9" => Encoding::Latin9,
        _ => Encoding::Other(name.into_owned()),
    }
}

fn decode(bytes: Vec<u8>, encoding: &Encoding, label: &str) -> Result<String, SpellError> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return utf8(rest.to_vec(), label);
    }
    match encoding {
        Encoding::Utf8 => utf8(bytes, label),
        Encoding::Latin1 => Ok(latin1(&bytes)),
        Encoding::Latin9 => Ok(latin9(&bytes)),
        Encoding::Undeclared => match String::from_utf8(bytes) {
            Ok(text) => Ok(text),
            Err(e) => Ok(latin1(e.as_bytes())),
        },
        Encoding::Other(name) => {
            if bytes.is_ascii() {
                utf8(bytes, label)
            } else {
                Err(SpellError::Dictionary(format!(
                    "the {label} file uses the {name} encoding, which is not supported; use a UTF-8 copy of the \
                     dictionary"
                )))
            }
        }
    }
}

fn utf8(bytes: Vec<u8>, label: &str) -> Result<String, SpellError> {
    String::from_utf8(bytes).map_err(|e| {
        SpellError::Dictionary(format!(
            "the {label} file is not valid UTF-8 (at byte {})",
            e.utf8_error().valid_up_to()
        ))
    })
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().copied().map(char::from).collect()
}

/// ISO 8859-15 differs from ISO 8859-1 in eight positions.
fn latin9(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0xA4 => '€',
            0xA6 => 'Š',
            0xA8 => 'š',
            0xB4 => 'Ž',
            0xB8 => 'ž',
            0xBC => 'Œ',
            0xBD => 'œ',
            0xBE => 'Ÿ',
            _ => char::from(b),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_line_is_found() {
        assert_eq!(declared_encoding(b"SET UTF-8\nTRY abc\n"), Encoding::Utf8);
        assert_eq!(
            declared_encoding(b"# comment\r\n  SET ISO8859-1\r\n"),
            Encoding::Latin1
        );
        assert_eq!(
            declared_encoding(b"\xEF\xBB\xBFSET ISO8859-15\n"),
            Encoding::Latin9
        );
        assert_eq!(
            declared_encoding(b"SETTING x\nTRY abc\n"),
            Encoding::Undeclared
        );
        assert_eq!(
            declared_encoding(b"SET KOI8-R\n"),
            Encoding::Other("KOI8-R".to_owned())
        );
    }

    #[test]
    fn latin_encodings_decode() {
        let (aff, dic) =
            dictionary_pair(b"SET ISO8859-1\n".to_vec(), b"1\ncaf\xE9\n".to_vec()).unwrap();
        assert!(aff.starts_with("SET"));
        assert_eq!(dic, "1\ncafé\n");
        let (_, dic) =
            dictionary_pair(b"SET ISO8859-15\n".to_vec(), b"1\n\xBDuvre \xA4\n".to_vec()).unwrap();
        assert_eq!(dic, "1\nœuvre €\n");
    }

    #[test]
    fn undeclared_falls_back_to_latin1() {
        let (_, dic) =
            dictionary_pair(b"TRY e\n".to_vec(), "1\ncafé\n".as_bytes().to_vec()).unwrap();
        assert_eq!(dic, "1\ncafé\n");
        let (_, dic) = dictionary_pair(b"TRY e\n".to_vec(), b"1\ncaf\xE9\n".to_vec()).unwrap();
        assert_eq!(dic, "1\ncafé\n");
    }

    #[test]
    fn bom_means_utf8_and_is_removed() {
        let (aff, dic) = dictionary_pair(
            b"\xEF\xBB\xBFSET ISO8859-1\n".to_vec(),
            "\u{FEFF}1\ncafé\n".as_bytes().to_vec(),
        )
        .unwrap();
        assert_eq!(aff, "SET ISO8859-1\n");
        assert_eq!(dic, "1\ncafé\n");
    }

    #[test]
    fn invalid_or_unsupported_text_is_a_dictionary_error() {
        let err = dictionary_pair(b"SET UTF-8\n".to_vec(), b"1\ncaf\xE9\n".to_vec()).unwrap_err();
        assert!(
            matches!(err, SpellError::Dictionary(ref m) if m.contains(".dic") && m.contains("UTF-8")),
            "{err}"
        );
        let err = dictionary_pair(b"SET KOI8-R\n".to_vec(), b"1\n\xC1\n".to_vec()).unwrap_err();
        assert!(
            matches!(err, SpellError::Dictionary(ref m) if m.contains("KOI8-R")),
            "{err}"
        );
        // Pure ASCII decodes whatever the declared encoding.
        assert!(dictionary_pair(b"SET KOI8-R\n".to_vec(), b"1\nword\n".to_vec()).is_ok());
    }
}
