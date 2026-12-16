//! The offline Project Gutenberg catalog (`pg_catalog.csv.gz`) importer (DESIGN §4.10; owned by scholar-sources).
//!
//! Downloading the file is a cb-core job: opt-in, refused in Offline mode, written with fsx, then imported through
//! `Store::catalog().replace_all`.
//!
//! The catalog is an RFC 4180 CSV (UTF-8, optional BOM, `,` separated, `"` quoted with `""` escapes, quoted fields
//! may span lines) whose header is `Text#,Type,Issued,Title,Language,Authors,Subjects,LoCC,Bookshelves`. Columns are
//! found by header name, so a reordered or extended file still imports.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;

use cb_types::GutenbergRow;
use flate2::read::MultiGzDecoder;

/// A record longer than this is refused (an unclosed quote would otherwise swallow the rest of the file).
const MAX_RECORD_BYTES: usize = 1 << 20;

/// Parses `pg_catalog.csv.gz` (gzip, decoded with flate2) into [`GutenbergRow`]s, calling `sink` once per book, and
/// returns the number of rows produced.
///
/// Only `Text` items become rows (audio books, images and datasets are not readable primary texts); rows with an id
/// that is not a number or with an empty title are skipped. Titles are whitespace-collapsed (multi-line titles become
/// one line); authors, subjects and languages are kept as the catalog writes them (`"Seneca, Lucius Annaeus, 4?
/// BCE-65; Stewart, Aubrey [Translator]"`, `"en; la"`) and cleaned by the reader.
///
/// # Errors
/// I/O and gzip errors, a header without the `Text#` and `Title` columns, a quoted field that never closes, or a
/// record over 1 MiB ([`io::ErrorKind::InvalidData`]).
pub fn import_catalog(csv_gz: &Path, sink: &mut dyn FnMut(GutenbergRow)) -> io::Result<u32> {
    let file = File::open(csv_gz)?;
    let reader = BufReader::with_capacity(64 * 1024, MultiGzDecoder::new(BufReader::new(file)));
    import_csv(reader, sink)
}

/// The importer over decompressed CSV.
pub(crate) fn import_csv(
    reader: impl BufRead,
    sink: &mut dyn FnMut(GutenbergRow),
) -> io::Result<u32> {
    let mut csv = CsvReader::new(reader);
    let mut record: Vec<String> = Vec::new();
    if !csv.next_record(&mut record)? {
        return Err(invalid("the catalog is empty"));
    }
    let columns = Columns::from_header(&record)?;
    let mut produced: u32 = 0;
    let mut skipped: u64 = 0;
    while csv.next_record(&mut record)? {
        if record.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        match columns.row(&record) {
            Some(row) => {
                sink(row);
                produced = produced.saturating_add(1);
            }
            None => skipped += 1,
        }
    }
    tracing::debug!(produced, skipped, "Gutenberg catalog imported");
    Ok(produced)
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("pg_catalog.csv: {msg}"))
}

/// Column positions, found by header name.
struct Columns {
    id: usize,
    kind: Option<usize>,
    issued: Option<usize>,
    title: usize,
    language: Option<usize>,
    authors: Option<usize>,
    subjects: Option<usize>,
}

impl Columns {
    fn from_header(header: &[String]) -> io::Result<Self> {
        let find = |name: &str| {
            header.iter().position(|h| {
                h.trim()
                    .trim_start_matches('\u{FEFF}')
                    .eq_ignore_ascii_case(name)
            })
        };
        Ok(Self {
            id: find("Text#").ok_or_else(|| invalid("no `Text#` column in the header"))?,
            kind: find("Type"),
            issued: find("Issued"),
            title: find("Title").ok_or_else(|| invalid("no `Title` column in the header"))?,
            language: find("Language"),
            authors: find("Authors"),
            subjects: find("Subjects"),
        })
    }

    fn row(&self, record: &[String]) -> Option<GutenbergRow> {
        let field = |i: Option<usize>| {
            i.and_then(|i| record.get(i))
                .map(|s| s.trim().to_owned())
                .unwrap_or_default()
        };
        if let Some(kind) = self.kind.and_then(|i| record.get(i))
            && !kind.trim().eq_ignore_ascii_case("text")
        {
            return None;
        }
        let id = record.get(self.id)?.trim().parse::<u32>().ok()?;
        let title = record
            .get(self.title)?
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if title.is_empty() {
            return None;
        }
        Some(GutenbergRow {
            id,
            title,
            authors: field(self.authors),
            subjects: field(self.subjects),
            language: field(self.language),
            issued: field(self.issued),
        })
    }
}

/// A streaming RFC 4180 reader: one record at a time, quoted fields may hold separators, `""` and line breaks.
struct CsvReader<R> {
    inner: R,
    line: Vec<u8>,
    first: bool,
}

impl<R: BufRead> CsvReader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            line: Vec::new(),
            first: true,
        }
    }

    /// Reads the next record into `out`; `false` at the end of the input.
    fn next_record(&mut self, out: &mut Vec<String>) -> io::Result<bool> {
        out.clear();
        let mut field: Vec<u8> = Vec::new();
        let mut in_quotes = false;
        let mut record_bytes = 0usize;
        let mut read_any = false;
        loop {
            self.line.clear();
            let n = (&mut self.inner)
                .take(MAX_RECORD_BYTES as u64 + 1)
                .read_until(b'\n', &mut self.line)?;
            if n == 0 {
                if in_quotes {
                    return Err(invalid(
                        "a quoted field is not closed at the end of the file",
                    ));
                }
                if !read_any {
                    return Ok(false);
                }
                out.push(String::from_utf8_lossy(&field).into_owned());
                return Ok(true);
            }
            read_any = true;
            record_bytes += n;
            if record_bytes > MAX_RECORD_BYTES {
                return Err(invalid("a record is longer than 1 MiB"));
            }
            let mut bytes: &[u8] = &self.line;
            if self.first {
                self.first = false;
                bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
            }
            let mut i = 0;
            while i < bytes.len() {
                let b = bytes[i];
                if in_quotes {
                    if b == b'"' {
                        if bytes.get(i + 1) == Some(&b'"') {
                            field.push(b'"');
                            i += 1;
                        } else {
                            in_quotes = false;
                        }
                    } else {
                        field.push(b);
                    }
                } else {
                    match b {
                        b'"' if field.is_empty() => in_quotes = true,
                        b',' => out.push(
                            String::from_utf8_lossy(&std::mem::take(&mut field)).into_owned(),
                        ),
                        b'\n' => {
                            out.push(String::from_utf8_lossy(&field).into_owned());
                            return Ok(true);
                        }
                        b'\r' if bytes.get(i + 1) == Some(&b'\n') || i + 1 == bytes.len() => {}
                        _ => field.push(b),
                    }
                }
                i += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write as _};

    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;

    fn rows_of(csv: &str) -> io::Result<Vec<GutenbergRow>> {
        let mut rows = Vec::new();
        let n = import_csv(Cursor::new(csv.as_bytes().to_vec()), &mut |r| rows.push(r))?;
        assert_eq!(n as usize, rows.len());
        Ok(rows)
    }

    fn records(csv: &str) -> Vec<Vec<String>> {
        let mut r = CsvReader::new(Cursor::new(csv.as_bytes().to_vec()));
        let mut out = Vec::new();
        let mut rec = Vec::new();
        while r.next_record(&mut rec).unwrap() {
            out.push(rec.clone());
        }
        out
    }

    #[test]
    fn rfc4180_records() {
        assert_eq!(
            records("a,b,c\n1,\"x, y\",\"say \"\"hi\"\"\"\r\n2,\"two\nlines\",\n3,,"),
            vec![
                vec!["a", "b", "c"],
                vec!["1", "x, y", "say \"hi\""],
                vec!["2", "two\nlines", ""],
                vec!["3", "", ""],
            ]
        );
        // A BOM at the start is dropped; a quote inside an unquoted field is kept.
        assert_eq!(
            records("\u{FEFF}id,t\n1,5\" disk\n"),
            vec![vec!["id", "t"], vec!["1", "5\" disk"]]
        );
        assert!(records("").is_empty());
        // CRLF inside a quoted field is kept as written.
        assert_eq!(records("\"a\r\nb\"\r\n"), vec![vec!["a\r\nb"]]);
    }

    #[test]
    fn unclosed_quotes_and_huge_records_are_errors() {
        let e = rows_of("Text#,Title\n1,\"never closed\n2,x\n").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
        let huge = format!("Text#,Title\n1,\"{}\"\n", "x".repeat(MAX_RECORD_BYTES + 10));
        assert_eq!(
            rows_of(&huge).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn header_columns_are_found_by_name() {
        let rows = rows_of("Title,Language,Text#\nMeditations,en,2680\n").unwrap();
        assert_eq!(
            rows,
            [GutenbergRow {
                id: 2680,
                title: "Meditations".into(),
                authors: String::new(),
                subjects: String::new(),
                language: "en".into(),
                issued: String::new(),
            }]
        );
        assert_eq!(
            rows_of("Id,Name\n1,x\n").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(rows_of("").unwrap_err().kind(), io::ErrorKind::InvalidData);
        // Short records read missing columns as empty.
        let rows =
            rows_of("Text#,Type,Issued,Title,Language,Authors,Subjects\n5,Text,,Short\n").unwrap();
        assert_eq!(rows[0].title, "Short");
        assert_eq!(rows[0].authors, "");
    }

    #[test]
    fn gzip_file_round_trip() {
        let sample = cb_testkit::fixture("scholar/optin/gutenberg/pg_catalog_sample.csv");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pg_catalog.csv.gz");
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&sample).unwrap();
        std::fs::write(&path, gz.finish().unwrap()).unwrap();
        let mut rows = Vec::new();
        let n = import_catalog(&path, &mut |r| rows.push(r)).unwrap();
        assert_eq!(n, 5);
        let ids: Vec<u32> = rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, [2680, 3794, 45109, 64576, 10661]);
        assert_eq!(
            rows[2].title,
            "The Enchiridion Translated by \"T. W. Rolleston\""
        );
        assert_eq!(
            rows[2].subjects,
            "Stoics -- Early works to 1800; Ethics, Ancient"
        );
        assert_eq!(
            rows[1].authors,
            "Seneca, Lucius Annaeus, 4? BCE-65; Stewart, Aubrey, 1844-1918 [Translator]"
        );
        assert_eq!(rows[4].language, "en; la");
        assert_eq!(rows[0].issued, "2001-07-01");
        assert!(rows[0].authors.contains("Méric"), "UTF-8 is kept");

        // A file that is not gzip is an error, not an empty catalog.
        let plain = dir.path().join("plain.csv.gz");
        std::fs::write(&plain, &sample).unwrap();
        assert!(import_catalog(&plain, &mut |_| {}).is_err());
        assert!(import_catalog(&dir.path().join("missing.csv.gz"), &mut |_| {}).is_err());
    }
}
