//! Plain text / Markdown: strict `utf-8-sig`, newline normalization, `"\n\n"` paragraphs.

use super::Collector;
use crate::model::MaterialError;

/// Decode `body` with Python `body.decode("utf-8-sig")` semantics (strict UTF-8 after an
/// optional UTF-8 BOM; errors are `ValueError` with CPython's codec message).
fn decode_utf8_sig(body: &[u8]) -> Result<String, MaterialError> {
    let bytes = body.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(body);
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_owned()),
        Err(err) => Err(MaterialError::value(utf8_error_message(bytes, &err))),
    }
}

fn utf8_error_message(bytes: &[u8], err: &std::str::Utf8Error) -> String {
    let pos = err.valid_up_to();
    match err.error_len() {
        Some(_) => {
            let byte = bytes.get(pos).copied().unwrap_or(0);
            let continuation = (0xC2..=0xF4).contains(&byte);
            let reason = if continuation {
                "invalid continuation byte"
            } else {
                "invalid start byte"
            };
            format!("'utf-8' codec can't decode byte 0x{byte:02x} in position {pos}: {reason}")
        }
        None => {
            let last = bytes.len().saturating_sub(1);
            if pos == last {
                format!(
                    "'utf-8' codec can't decode byte 0x{:02x} in position {pos}: unexpected end of data",
                    bytes[pos]
                )
            } else {
                format!(
                    "'utf-8' codec can't decode bytes in position {pos}-{last}: unexpected end of data"
                )
            }
        }
    }
}

pub(crate) fn parse_text(body: &[u8], collector: &mut Collector<'_>) -> Result<(), MaterialError> {
    let text = decode_utf8_sig(body)?;
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    for (n, paragraph) in text.split("\n\n").enumerate() {
        collector.add(paragraph, None, Some((n + 1) as u32));
    }
    Ok(())
}
