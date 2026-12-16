//! [`NdjsonDecoder`]: newline-delimited JSON from arbitrary chunk boundaries (byte-by-byte, split UTF-8, several lines
//! per chunk).

use crate::OllamaError;

/// The longest line the decoder buffers (16 MiB). Ollama's lines are a few hundred bytes; a longer one is reported as
/// a decode error and skipped up to its newline instead of growing the buffer without bound.
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Buffers bytes until a `\n` and decodes each complete line as JSON. Blank lines are skipped.
///
/// Every byte is scanned once, so feeding a stream byte by byte costs the same as feeding it whole. Lines are split on
/// the `\n` byte, which never occurs inside a multi-byte UTF-8 sequence, so a character split across chunks is
/// reassembled before it is decoded. A trailing `\r` (CRLF) is JSON whitespace and needs no special case.
#[derive(Debug, Default)]
pub struct NdjsonDecoder {
    /// The incomplete line after the last `\n` seen.
    buf: Vec<u8>,
    /// An over-long line was reported; its remaining bytes are dropped up to the next `\n`.
    skipping: bool,
}

impl NdjsonDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one chunk and returns every line it completed, in order: `Ok(value)` per JSON line, `Err(Decode)` for a
    /// line that is not JSON. Bytes after the last `\n` stay buffered.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Result<serde_json::Value, OllamaError>> {
        let mut out = Vec::new();
        let mut rest = chunk;
        while let Some(i) = rest.iter().position(|&b| b == b'\n') {
            let (head, tail) = rest.split_at(i);
            rest = tail.get(1..).unwrap_or_default();
            if self.skipping {
                self.skipping = false;
                self.buf.clear();
                continue;
            }
            if self.buf.is_empty() {
                decode_line(head, &mut out);
            } else {
                self.buf.extend_from_slice(head);
                decode_line(&self.buf, &mut out);
                self.buf.clear();
            }
        }
        if !self.skipping {
            self.buf.extend_from_slice(rest);
            if self.buf.len() > MAX_LINE_BYTES {
                out.push(Err(OllamaError::Decode(format!(
                    "an NDJSON line is longer than {MAX_LINE_BYTES} bytes"
                ))));
                self.buf = Vec::new();
                self.skipping = true;
            }
        }
        out
    }

    /// End of input: `Ok(())` when nothing but whitespace is left buffered, else an error for the partial line.
    ///
    /// The error is [`OllamaError::Incomplete`]: the input ended inside a line, even if those bytes happen to be valid
    /// JSON (NDJSON terminates every line). A caller that accepts an unterminated last line (a server answering one
    /// plain JSON object, for example) pushes `b"\n"` before finishing.
    pub fn finish(self) -> Result<(), OllamaError> {
        if self.skipping || !is_blank(&self.buf) {
            Err(OllamaError::Incomplete)
        } else {
            Ok(())
        }
    }
}

fn is_blank(bytes: &[u8]) -> bool {
    bytes.iter().all(u8::is_ascii_whitespace)
}

fn decode_line(line: &[u8], out: &mut Vec<Result<serde_json::Value, OllamaError>>) {
    if is_blank(line) {
        return;
    }
    // The message names the position only: a line may carry note text, which is never logged (§11).
    out.push(
        serde_json::from_slice(line)
            .map_err(|e| OllamaError::Decode(format!("NDJSON line of {} bytes: {e}", line.len()))),
    );
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn values(out: Vec<Result<serde_json::Value, OllamaError>>) -> Vec<serde_json::Value> {
        out.into_iter().map(|r| r.unwrap()).collect()
    }

    #[test]
    fn several_lines_in_one_chunk_and_a_buffered_tail() {
        let mut d = NdjsonDecoder::new();
        let out = d.push(b"{\"a\":1}\n{\"b\":2}\n{\"c\":");
        assert_eq!(values(out), vec![json!({"a": 1}), json!({"b": 2})]);
        let out = d.push(b"3}\n");
        assert_eq!(values(out), vec![json!({"c": 3})]);
        d.finish().unwrap();
    }

    #[test]
    fn blank_lines_and_crlf_are_skipped() {
        let mut d = NdjsonDecoder::new();
        let out = d.push(b"\n\r\n  \n{\"a\":1}\r\n\t\n");
        assert_eq!(values(out), vec![json!({"a": 1})]);
        assert!(d.push(b"  \r\n").is_empty());
        d.finish().unwrap();
    }

    #[test]
    fn a_bad_line_is_an_error_and_decoding_continues() {
        let mut d = NdjsonDecoder::new();
        let out = d.push(b"{\"a\":1}\nnot json\n{\"b\":2}\n");
        assert_eq!(out.len(), 3);
        assert!(matches!(&out[1], Err(OllamaError::Decode(m)) if m.contains("8 bytes")));
        assert_eq!(out[2].as_ref().unwrap(), &json!({"b": 2}));
    }

    #[test]
    fn utf8_split_across_chunks() {
        let line = "{\"t\":\"caf\u{e9} \u{1f600}\"}\n".as_bytes();
        let mut d = NdjsonDecoder::new();
        let mut out = Vec::new();
        for b in line {
            out.extend(d.push(std::slice::from_ref(b)));
        }
        assert_eq!(values(out), vec![json!({"t": "caf\u{e9} \u{1f600}"})]);
    }

    #[test]
    fn finish_reports_a_partial_line() {
        let mut d = NdjsonDecoder::new();
        assert!(d.push(b"{\"done\":tr").is_empty());
        assert_eq!(d.finish(), Err(OllamaError::Incomplete));

        // Even complete JSON without its newline is a partial line; pushing "\n" first accepts it.
        let mut d = NdjsonDecoder::new();
        assert!(d.push(b"{\"done\":true}").is_empty());
        assert_eq!(values(d.push(b"\n")), vec![json!({"done": true})]);
        d.finish().unwrap();

        NdjsonDecoder::new().finish().unwrap();
    }

    #[test]
    fn an_over_long_line_is_reported_once_and_skipped() {
        let mut d = NdjsonDecoder::new();
        let big = vec![b'x'; MAX_LINE_BYTES + 1];
        let out = d.push(&big);
        assert!(matches!(out.as_slice(), [Err(OllamaError::Decode(_))]));
        assert!(d.buf.is_empty());
        // The rest of that line is dropped; the next line decodes.
        assert!(d.push(b"yyyy").is_empty());
        let out = d.push(b"zz\n{\"ok\":true}\n");
        assert_eq!(values(out), vec![json!({"ok": true})]);
        d.finish().unwrap();
    }
}
