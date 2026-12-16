//! The user dictionary (`<data>\dict\user.dic`, DESIGN §5.2): one word per line, UTF-8, LF line endings when written
//! by [`append`]. Read at load if it exists; [`Speller::learn`](crate::Speller::learn) appends to it.
//!
//! Reading is lenient, so a hand-edited file never stops spell checking: a UTF-8 BOM, CRLF line endings, blank lines,
//! surrounding whitespace and duplicates are accepted, and lines that are not a single word (see [`is_valid_word`]) or
//! that are not valid UTF-8 are ignored.
//!
//! Opening the file is retried briefly while another process holds it (see [`BACKOFF`]). A file that still cannot be
//! read at load does not stop spell checking either: the speller starts without the user's words, and `learn` reads
//! the file again before appending to it.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::thread;
use std::time::Duration;

use crate::words::without_ignorables;

/// The waits before each retry of an open that another process blocks for a moment (a virus scanner, an indexer or
/// a sync client holding the file): about 0.4 s in all.
const BACKOFF: [Duration; 4] = [
    Duration::from_millis(25),
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(200),
];

/// Windows errors a short wait can cure: ERROR_ACCESS_DENIED (a file pending deletion while a sync client replaces
/// it), ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
fn is_transient(e: &io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33))
}

/// Runs `op`, again after each [`BACKOFF`] wait while it fails with a [transient](is_transient) error.
fn with_retry<T>(mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut waits = BACKOFF.iter();
    loop {
        match op() {
            Err(e) if is_transient(&e) => match waits.next() {
                Some(wait) => thread::sleep(*wait),
                None => return Err(e),
            },
            result => return result,
        }
    }
}

/// Reads the words of the user dictionary at `path`, in file order; a missing file is an empty dictionary.
pub(crate) fn read(path: &Path) -> io::Result<Vec<String>> {
    let bytes = match with_retry(|| fs::read(path)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(io::Error::new(
                e.kind(),
                format!("user dictionary {}: {e}", path.display()),
            ));
        }
    };
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|line| !line.contains(char::REPLACEMENT_CHARACTER))
        .map(without_ignorables)
        .filter(|word| is_valid_word(word))
        .map(String::from)
        .collect())
}

/// The form of `word` that [`append`] stores: trimmed and without invisible characters. Fails with
/// [`io::ErrorKind::InvalidInput`] when the result is not a single word.
pub(crate) fn normalize(word: &str) -> io::Result<String> {
    let word = without_ignorables(word.trim());
    if is_valid_word(&word) {
        Ok(word.into_owned())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{word:?} is not a single word that a dictionary can hold"),
        ))
    }
}

/// A word the user dictionary can hold: non-empty, at most `spellbook::MAX_WORD_LEN` bytes (longer words are never
/// accepted by the checker), and free of whitespace, control characters and the Hunspell `.dic` syntax characters
/// `/` and `\`.
pub(crate) fn is_valid_word(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= spellbook::MAX_WORD_LEN
        && !word
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '/' || c == '\\')
}

/// Appends `word` (already [normalized](normalize)) as one line, creating the file and its parent directories if
/// needed. A missing final newline in the existing file is added first, so the word never joins the last line.
pub(crate) fn append(path: &Path, word: &str) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let mut file = with_retry(|| {
        OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(path)
    })?;
    let mut line = String::with_capacity(word.len() + 2);
    if file.metadata()?.len() > 0 {
        file.seek(SeekFrom::End(-1))?;
        let mut last = [0_u8; 1];
        file.read_exact(&mut last)?;
        if last[0] != b'\n' {
            line.push('\n');
        }
    }
    line.push_str(word);
    line.push('\n');
    // One write in append mode: concurrent writers never interleave inside the line.
    file.write_all(line.as_bytes())?;
    file.sync_data()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_empty_and_not_created() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dict").join("user.dic");
        assert!(read(&path).unwrap().is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn read_is_lenient() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("user.dic");
        let mut bytes = "\u{FEFF}Zettelkasten\r\n\r\n  hapax  \nnot two\na/b\nsoft\u{AD}hyphen\n"
            .as_bytes()
            .to_vec();
        bytes.extend_from_slice(b"bad\xFFbyte\nlast");
        fs::write(&path, bytes).unwrap();
        assert_eq!(
            read(&path).unwrap(),
            ["Zettelkasten", "hapax", "softhyphen", "last"]
        );
    }

    #[test]
    fn unreadable_path_is_an_io_error() {
        let dir = tempfile::tempdir().unwrap();
        // A directory where the file should be.
        let err = read(dir.path()).unwrap_err();
        assert!(err.to_string().contains("user dictionary"), "{err}");
    }

    #[test]
    fn transient_errors_are_retried_then_reported() {
        let transient = || io::Error::from_raw_os_error(32);
        let mut calls = 0;
        let result: io::Result<u8> = with_retry(|| {
            calls += 1;
            if calls < 3 { Err(transient()) } else { Ok(7) }
        });
        if cfg!(windows) {
            assert_eq!(result.unwrap(), 7);
            assert_eq!(calls, 3);
        } else {
            // Raw code 32 is EPIPE elsewhere: not retried.
            assert!(result.is_err());
            assert_eq!(calls, 1);
        }
        // Other errors are not retried.
        let mut calls = 0;
        let result: io::Result<u8> = with_retry(|| {
            calls += 1;
            Err(io::Error::from(io::ErrorKind::InvalidData))
        });
        assert!(result.is_err());
        assert_eq!(calls, 1);
    }

    #[test]
    fn append_creates_directories_and_separates_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data").join("dict").join("user.dic");
        append(&path, "hapax").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "hapax\n");

        // A hand-edited file without a final newline.
        fs::write(&path, "hapax\nlegomenon").unwrap();
        append(&path, "Zettelkasten").unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "hapax\nlegomenon\nZettelkasten\n"
        );
    }

    #[test]
    fn normalize_accepts_single_words_only() {
        assert_eq!(normalize("  Zettelkasten\n").unwrap(), "Zettelkasten");
        assert_eq!(normalize("don’t").unwrap(), "don’t");
        assert_eq!(normalize("hy\u{AD}phen").unwrap(), "hyphen");
        for bad in [
            "",
            "   ",
            "two words",
            "a/b",
            "a\\b",
            "tab\there",
            "nul\0",
            &"x".repeat(361),
        ] {
            let err = normalize(bad).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{bad:?}");
        }
    }
}
