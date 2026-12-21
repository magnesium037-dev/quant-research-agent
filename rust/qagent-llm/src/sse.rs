//! Byte-level SSE decoder matching the OpenAI Python SDK's `SSEDecoder` (copied from
//! `httpx-sse`): CR/LF/CRLF line endings, comment lines, multi-line `data:` joined with
//! `\n`, events dispatched only on an empty line, `last_event_id` retained across events.
//!
//! Socket chunks may split lines or UTF-8 sequences anywhere; bytes are buffered until a
//! full line is available. Lines are decoded as UTF-8 lazily and one event at a time:
//! [`SseDecoder::feed_until`] hands each completed event to a callback and stops as soon as
//! the callback says so. This reproduces the SDK's ordering exactly — an event before a
//! `[DONE]` is delivered before later invalid bytes are decoded (so bad bytes after `[DONE]`
//! are never touched), and an event before an invalid line in the same socket chunk is
//! processed before the decode error surfaces.
//!
//! Python truthiness details: `event:`/`id:` with empty values do not by themselves
//! dispatch an event, but an empty `id:` is retained (`id=""`) for later events; `retry:`
//! uses Python `int()` semantics (whitespace, signs, underscores, arbitrary precision).
//! A trailing event without a blank line is never dispatched (trailing lines are still
//! UTF-8 decoded at EOF, matching the Python decoder).

use serde_json::Value;

use crate::error::ModelError;
use crate::pyjson;

/// One dispatched server-sent event (`ServerSentEvent`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
    /// Python arbitrary-precision `int`; `None` when no valid `retry:` was seen.
    pub retry: Option<Value>,
}

/// Incremental SSE decoder; feed arbitrary byte chunks, then call [`SseDecoder::finish`].
#[derive(Debug, Default)]
pub struct SseDecoder {
    raw: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
    last_event_id: Option<String>,
    retry: Option<Value>,
}

impl SseDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed bytes from the socket; the callback receives each completed event in order.
    /// Returning `Ok(true)` stops processing immediately (used for `[DONE]`): remaining bytes
    /// in this chunk are left unprocessed and later invalid UTF-8/JSON is never touched.
    pub fn feed_until<F>(&mut self, chunk: &[u8], mut handler: F) -> Result<bool, ModelError>
    where
        F: FnMut(SseEvent) -> Result<bool, ModelError>,
    {
        self.raw.extend_from_slice(chunk);
        while let Some((line, consumed)) = self.next_line() {
            self.raw.drain(..consumed);
            let line = pyjson::decode_utf8_strict(&line)?;
            if let Some(event) = self.decode_line(&line)? {
                if handler(event)? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Collect every event completed by this chunk. On error, events already produced in the
    /// same chunk are dropped; streaming callers should use [`SseDecoder::feed_until`].
    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, ModelError> {
        let mut events = Vec::new();
        self.feed_until(chunk, |event| {
            events.push(event);
            Ok(false)
        })?;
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
            let (line, _) = if raw.ends_with(b"\r") {
                (pyjson::decode_utf8_strict(&raw[..raw.len() - 1])?, true)
            } else {
                (pyjson::decode_utf8_strict(&raw)?, false)
            };
            if let Some(event) = self.decode_line(&line)? {
                events.push(event);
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
            // Python: if not event and not data and not last_event_id and retry is None.
            let has_event = self.event.as_deref().is_some_and(|value| !value.is_empty());
            let has_id = self
                .last_event_id
                .as_deref()
                .is_some_and(|value| !value.is_empty());
            if !has_event && self.data.is_empty() && !has_id && self.retry.is_none() {
                return Ok(None);
            }
            let event = SseEvent {
                event: self.event.take().filter(|value| !value.is_empty()),
                data: self.data.join("\n"),
                // ServerSentEvent keeps the raw id, including "" set by an empty `id:` line.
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
                if let Some(canonical) = pyjson::parse_python_int(value) {
                    self.retry = Some(pyjson::integer_value(&canonical));
                }
            }
            _ => {}
        }
        Ok(None)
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
    fn empty_event_and_id_truthiness_matches_python() {
        assert!(decode_all(&[b"id:\n\n"]).is_empty());
        assert!(decode_all(&[b"event:\n\n"]).is_empty());
        let events = decode_all(&[b"id:\n\ndata: x\n\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].id.as_deref(), Some(""));
        assert_eq!(events[0].event, None);
        let events = decode_all(&[b"event:\ndata: x\n\n"]);
        assert_eq!(events[0].event, None);
        let events = decode_all(&[b"id:\n\nid: 1\n\ndata: x\n\n"]);
        assert_eq!(events[0].id.as_deref(), Some("1"));
    }

    #[test]
    fn retry_uses_python_int_semantics() {
        let events = decode_all(&[b"retry: 1_000\n\n"]);
        assert_eq!(events[0].retry.as_ref().unwrap().to_string(), "1000");
        let events = decode_all(&[b"retry: 99999999999999999999\n\n"]);
        assert_eq!(
            events[0].retry.as_ref().unwrap().to_string(),
            "99999999999999999999"
        );
        let events = decode_all(&[b"retry: +5\n\n"]);
        assert_eq!(events[0].retry.as_ref().unwrap().to_string(), "5");
        let events = decode_all(&[b"retry: -3\n\n"]);
        assert_eq!(events[0].retry.as_ref().unwrap().to_string(), "-3");
        let events = decode_all(&[b"retry: 7\nretry: bad\n\n"]);
        assert_eq!(events[0].retry.as_ref().unwrap().to_string(), "7");
        assert!(decode_all(&[b"retry: 1__0\n\n"]).is_empty());
    }

    #[test]
    fn lazy_feed_stops_at_done_and_preserves_earlier_events() {
        let payload = b"data: ok\n\ndata: [DONE]\n\ndata: {\xff}\n\n";
        // With a DONE-aware handler the invalid bytes after [DONE] are never decoded.
        let mut decoder = SseDecoder::new();
        let mut stops = Vec::new();
        let stopped = decoder
            .feed_until(payload, |event| {
                let done = event.data.starts_with("[DONE]");
                stops.push(event.data);
                Ok(done)
            })
            .unwrap();
        assert!(stopped);
        assert_eq!(stops, ["ok", "[DONE]"]);

        // Bad line after a good event in the same chunk: the good event is delivered first.
        let mut decoder = SseDecoder::new();
        let mut seen = Vec::new();
        let error = decoder
            .feed_until(b"data: ok\n\ndata: \xff\n\n", |event| {
                seen.push(event.data);
                Ok(false)
            })
            .unwrap_err();
        assert_eq!(seen, ["ok"]);
        assert_eq!(error.class(), "UnicodeDecodeError");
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
