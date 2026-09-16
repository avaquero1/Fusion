// One byte-buffered SSE splitter for every HTTP provider. The dialect quirks
// this must tolerate are pinned by the tests (REVIEW §6.3):
//   - both "data: " and "data:" prefixes (MiniMax omits the space sometimes)
//   - CRLF line endings
//   - "[DONE]" sentinels
//   - payloads split across arbitrary chunk boundaries
// The buffer holds raw bytes and each completed line is converted to UTF-8 on
// its own: a network chunk may end in the middle of a multi-byte character,
// so converting per chunk would corrupt (or lossily replace) that character.
// JSON parsing stays lenient at the caller: a malformed data line is skipped.

/// A completed SSE line was not valid UTF-8.
#[derive(Debug, PartialEq)]
pub struct InvalidUtf8;

#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed one network chunk (raw bytes). Returns every complete `data:`
    /// payload (excluding "[DONE]" and blanks) that ended inside it.
    /// Err when a completed line is not valid UTF-8.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<String>, InvalidUtf8> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=pos).collect();
            if let Some(data) = payload(&line[..pos])? {
                out.push(data);
            }
        }
        Ok(out)
    }

    /// Flush a trailing line that had no newline (end of stream).
    pub fn finish(&mut self) -> Result<Vec<String>, InvalidUtf8> {
        let line = std::mem::take(&mut self.buf);
        Ok(payload(&line)?.into_iter().collect())
    }
}

/// The `data:` payload of one line (without its `\n`), or None for anything
/// that is not a payload: other fields, comments, blanks and "[DONE]".
fn payload(line: &[u8]) -> Result<Option<String>, InvalidUtf8> {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let trimmed = std::str::from_utf8(line).map_err(|_| InvalidUtf8)?.trim();
    let Some(data) = trimmed
        .strip_prefix("data: ")
        .or_else(|| trimmed.strip_prefix("data:"))
    else {
        return Ok(None);
    };
    let data = data.trim();
    if data == "[DONE]" || data.is_empty() {
        return Ok(None);
    }
    Ok(Some(data.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_standard_events() {
        let mut p = SseParser::new();
        let out = p
            .push(b"data: {\"a\":1}\n\ndata: {\"b\":2}\n")
            .expect("utf-8");
        assert_eq!(out, vec!["{\"a\":1}", "{\"b\":2}"]);
    }

    #[test]
    fn handles_no_space_prefix_and_crlf() {
        let mut p = SseParser::new();
        let out = p.push(b"data:{\"x\":1}\r\n").expect("utf-8");
        assert_eq!(out, vec!["{\"x\":1}"]);
    }

    #[test]
    fn skips_done_and_comments_and_event_lines() {
        let mut p = SseParser::new();
        let out = p
            .push(b"event: message\ndata: [DONE]\n: keepalive\ndata: {\"k\":1}\n")
            .expect("utf-8");
        assert_eq!(out, vec!["{\"k\":1}"]);
    }

    #[test]
    fn reassembles_across_chunk_boundaries() {
        let mut p = SseParser::new();
        assert!(p.push(b"data: {\"long\":").expect("utf-8").is_empty());
        let out = p.push(b"\"payload\"}\n").expect("utf-8");
        assert_eq!(out, vec!["{\"long\":\"payload\"}"]);
    }

    #[test]
    fn incomplete_tail_is_retained() {
        let mut p = SseParser::new();
        assert!(p
            .push(b"data: {\"pending\":true}")
            .expect("utf-8")
            .is_empty());
        assert_eq!(p.push(b"\n").expect("utf-8"), vec!["{\"pending\":true}"]);
    }

    // The two bytes of "é" arrive in different chunks; a per-chunk conversion
    // would have produced two replacement characters.
    #[test]
    fn multibyte_split_across_chunks_is_reassembled() {
        let bytes = "data: {\"t\":\"é\"}\n".as_bytes();
        let split = bytes.iter().position(|b| *b == 0xC3).expect("lead byte") + 1;
        let mut p = SseParser::new();
        assert!(p.push(&bytes[..split]).expect("utf-8").is_empty());
        assert_eq!(
            p.push(&bytes[split..]).expect("utf-8"),
            vec!["{\"t\":\"é\"}"]
        );
    }

    #[test]
    fn invalid_utf8_line_is_an_error() {
        let mut p = SseParser::new();
        assert_eq!(p.push(b"data: \xFF\xFE\n"), Err(InvalidUtf8));
        // A lone lead byte with no newline is not judged until the line ends.
        let mut p = SseParser::new();
        assert!(p.push(b"data: \xC3").expect("pending").is_empty());
        assert_eq!(p.finish(), Err(InvalidUtf8));
    }

    #[test]
    fn finish_flushes_tail() {
        let mut p = SseParser::new();
        assert!(p.push(b"data: {\"tail\":1}").expect("utf-8").is_empty());
        assert_eq!(p.finish().expect("utf-8"), vec!["{\"tail\":1}"]);
        // Nothing left afterwards, and a bare "[DONE]" tail yields nothing.
        assert!(p.finish().expect("utf-8").is_empty());
        assert!(p.push(b"data: [DONE]").expect("utf-8").is_empty());
        assert!(p.finish().expect("utf-8").is_empty());
    }
}
