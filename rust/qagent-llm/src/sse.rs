//! Byte-level SSE decoder matching the OpenAI Python SDK's `SSEDecoder` (copied from
//! `httpx-sse`): CR/LF/CRLF line endings, comment lines, multi-line `data:` joined with
//! `\n`, events dispatched only on an empty line, `last_event_id` retained across events.
//!
//! Socket chunks may split lines or UTF-8 sequences anywhere; bytes are buffered until a
//! full line (or the terminating event boundary) is available. Lines are decoded as UTF-8
//! when complete. A trailing event without a blank line is never dispatched (the Python
//! decoder drops it as well); trailing lines are still UTF-8 decoded at EOF.

use crate::error::ModelError;

/// One dispatched server-sent event (`ServerSentEvent`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
    pub retry: Option<i64>,
}

/// Incremental SSE decoder; feed arbitrary byte chunks, then call [`SseDecoder::finish`].
#[derive(Debug, Default)]
pub struct SseDecoder {
    raw: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
    last_event_id: Option<String>,
    retry: Option<i64>,
}

impl SseDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed bytes from the socket; returns every event completed by this chunk.
    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, ModelError> {
        self.raw.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some((line, consumed)) = self.next_line() {
            self.raw.drain(..consumed);
            let line = decode_utf8_line(&line)?;
            if let Some(event) = self.decode_line(&line)? {
                events.push(event);
            }
        }
        Ok(events)
    }

    /// End of byte stream: decode any unterminated trailing line (no event is dispatched
    /// without a blank line, matching the Python decoder).
    pub fn finish(&mut self) -> Result<Vec<SseEvent>, ModelError> {
        let mut events = Vec::new();
        if !self.raw.is_empty() {
            let raw = std::mem::take(&mut self.raw);
            // A lone trailing CR (held back in case the next byte was LF) is a line ending
            // at EOF: CR + CR at the very end therefore yields an empty line that dispatches
            // the accumulated event, exactly like bytes.splitlines() on the EOF chunk.
            if raw.ends_with(b"\r") {
                let line = decode_utf8_line(&raw[..raw.len() - 1])?;
                if let Some(event) = self.decode_line(&line)? {
                    events.push(event);
                }
            } else {
                let line = decode_utf8_line(&raw)?;
                if let Some(event) = self.decode_line(&line)? {
                    events.push(event);
                }
            }
        }
        Ok(events)
    }

    /// Find the next complete line (without terminator) and how many bytes it consumes.
    fn next_line(&self) -> Option<(Vec<u8>, usize)> {
        let bytes = &self.raw;
        let mut index = 0usize;
        while index < bytes.len() {
            match bytes[index] {
                b'\n' => return Some((bytes[..index].to_vec(), index + 1)),
                b'\r' => {
                    if index + 1 < bytes.len() {
                        let consumed = if bytes[index + 1] == b'\n' {
                            index + 2
                        } else {
                            index + 1
                        };
                        return Some((bytes[..index].to_vec(), consumed));
                    }
                    // A trailing CR may be the first half of CRLF; wait for more bytes
                    // (finish() treats it as a line ending at EOF).
                    return None;
                }
                _ => index += 1,
            }
        }
        None
    }

    fn decode_line(&mut self, line: &str) -> Result<Option<SseEvent>, ModelError> {
        if line.is_empty() {
            if self.event.is_none()
                && self.data.is_empty()
                && self.last_event_id.is_none()
                && self.retry.is_none()
            {
                return Ok(None);
            }
            let event = SseEvent {
                event: self.event.take().filter(|value| !value.is_empty()),
                data: self.data.join("\n"),
                id: self.last_event_id.clone(),
                retry: self.retry.take(),
            };
            self.data.clear();
            return Ok(Some(event));
        }
        if line.starts_with(':') {
            return Ok(None);
        }
        let (field, value) = match line.find(':') {
            Some(index) => (&line[..index], &line[index + 1..]),
            None => (line, ""),
        };
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.event = Some(value.to_string()),
            "data" => self.data.push(value.to_string()),
            "id" => {
                if !value.contains('\0') {
                    self.last_event_id = Some(value.to_string());
                }
            }
            "retry" => {
                if let Ok(parsed) = value.trim().parse::<i64>() {
                    self.retry = Some(parsed);
                }
            }
            _ => {}
        }
        Ok(None)
    }
}

/// Decode a raw line as UTF-8 or raise CPython's `UnicodeDecodeError` text.
fn decode_utf8_line(raw: &[u8]) -> Result<String, ModelError> {
    match std::str::from_utf8(raw) {
        Ok(text) => Ok(text.to_string()),
        Err(error) => Err(unicode_decode_error(raw, &error)),
    }
}

/// CPython's UTF-8 decoder error text for common invalid sequences.
fn unicode_decode_error(raw: &[u8], error: &std::str::Utf8Error) -> ModelError {
    let valid_up_to = error.valid_up_to();
    let byte = raw.get(valid_up_to).copied().unwrap_or(0);
    match error.error_len() {
        None => {
            let end = raw.len();
            let range = if end - valid_up_to <= 1 {
                format!("byte 0x{byte:02x} in position {valid_up_to}")
            } else {
                format!("bytes in position {valid_up_to}-{}", end - 1)
            };
            ModelError::unicode_decode_error(format!(
                "'utf-8' codec can't decode {range}: unexpected end of data"
            ))
        }
        Some(_) => {
            let lead = byte;
            let reason = if lead < 0x80
                || (0x80..=0xBF).contains(&lead)
                || lead >= 0xF5
                || (0xC0..=0xC1).contains(&lead)
            {
                "invalid start byte"
            } else {
                "invalid continuation byte"
            };
            ModelError::unicode_decode_error(format!(
                "'utf-8' codec can't decode byte 0x{byte:02x} in position {valid_up_to}: {reason}"
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_all(chunks: &[&[u8]]) -> Vec<SseEvent> {
        let mut decoder = SseDecoder::new();
        let mut events = Vec::new();
        for chunk in chunks {
            events.extend(decoder.feed(chunk).unwrap());
        }
        events.extend(decoder.finish().unwrap());
        events
    }

    #[test]
    fn multiline_data_crlf_comments_and_done_prefix() {
        let events = decode_all(&[
            b": keepalive\r\ndata: {\"a\":\r\n",
            b"data: 1}\r\n\r\ndata: [DONE] trailing\n\n",
            b"data: second\n\n",
        ]);
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].data, "{\"a\":\n1}");
        assert_eq!(events[1].data, "[DONE] trailing");
        assert_eq!(events[2].data, "second");
    }

    #[test]
    fn any_byte_split_produces_the_same_events() {
        let payload = "data: {\"text\":\"中文😀\"}\r\n\r\n: c\ndata: line1\ndata: line2\n\nevent: x\ndata: tail\n\n".as_bytes();
        let expected = decode_all(&[payload]);
        for step in 1..=3 {
            let chunks: Vec<&[u8]> = payload.chunks(step).collect();
            assert_eq!(decode_all(&chunks), expected, "chunk size {step}");
        }
    }

    #[test]
    fn event_without_blank_line_is_not_dispatched() {
        assert!(decode_all(&[b"data: {\"x\": 1}\n"]).is_empty());
        assert!(decode_all(&[b"data: {\"x\": 1}"]).is_empty());
    }

    #[test]
    fn invalid_utf8_reports_unicode_decode_error() {
        let mut decoder = SseDecoder::new();
        let error = decoder.feed(b"data: \xff\n\n").unwrap_err();
        assert_eq!(error.class(), "UnicodeDecodeError");
        assert!(error.is_value_error());
        assert_eq!(
            error.visible_text(),
            "'utf-8' codec can't decode byte 0xff in position 6: invalid start byte"
        );
    }
}
