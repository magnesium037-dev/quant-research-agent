//! HTML decoding + visible paragraph extraction.
//!
//! Extraction mirrors BeautifulSoup's `html.parser` pipeline: decode bytes, remove
//! `script/style/noscript/nav/header/footer`, pick `article -> main -> body -> document`,
//! then emit `p, h1, h2, h3, li` in document order with `get_text(" ", strip=True)`
//! semantics. html5ever (via scraper) is tolerant HTML5 tree construction, so malformed
//! markup can produce different nesting than Python's `html.parser` (documented in
//! PORT-NOTES.md).

use super::Collector;
use crate::model::MaterialError;
use encoding_rs::Encoding;
use scraper::{ElementRef, Html, Selector};

fn meta_charset(body: &[u8]) -> Option<&'static Encoding> {
    let head_len = body.len().min(4096);
    let head: String = body[..head_len]
        .iter()
        .map(|&b| b as char)
        .collect::<String>()
        .to_ascii_lowercase();
    // XML declaration: <?xml ... encoding="..."?>
    if let Some(rest) = head.strip_prefix("<?xml") {
        if let Some(end) = rest.find("?>") {
            let decl = &rest[..end];
            if let Some(enc) = charset_in(decl, "encoding") {
                if let Some(encoding) = Encoding::for_label(enc.as_bytes()) {
                    return Some(encoding);
                }
            }
        }
    }
    let mut offset = 0usize;
    while let Some(found) = head[offset..].find("<meta") {
        let start = offset + found;
        let Some(rel_end) = head[start..].find('>') else {
            break;
        };
        let tag = &head[start..start + rel_end];
        if let Some(enc) = charset_in(tag, "charset") {
            if let Some(encoding) = Encoding::for_label(enc.as_bytes()) {
                return Some(encoding);
            }
        }
        offset = start + rel_end + 1;
    }
    None
}

fn charset_in(text: &str, key: &str) -> Option<String> {
    let mut search_from = 0usize;
    while let Some(found) = text[search_from..].find(key) {
        let pos = search_from + found;
        let mut rest = &text[pos + key.len()..];
        rest = rest
            .trim_start_matches(|c: char| c.is_whitespace() || c == '=' || c == '"' || c == '\'');
        let value: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
            .collect();
        if !value.is_empty() {
            return Some(value);
        }
        search_from = pos + key.len();
    }
    None
}

/// Decode HTML bytes roughly like BeautifulSoup's UnicodeDammit: BOM, declared
/// `<meta charset>` / XML encoding, strict UTF-8, then chardetng detection, else
/// windows-1252 fallback with replacement characters.
fn decode_html(body: &[u8]) -> String {
    if let Some((encoding, bom_len)) = Encoding::for_bom(body) {
        let (text, _, _) = encoding.decode(&body[bom_len..]);
        return text.into_owned();
    }
    if let Some(encoding) = meta_charset(body) {
        let (text, _, _) = encoding.decode(body);
        return text.into_owned();
    }
    if let Ok(text) = std::str::from_utf8(body) {
        return text.to_owned();
    }
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(body, true);
    let encoding = detector.guess(None, chardetng::Utf8Detection::Allow);
    let (text, _, _) = encoding.decode(body);
    if text.contains('\u{FFFD}') {
        let (fallback, _, _) = encoding_rs::WINDOWS_1252.decode(body);
        return fallback.into_owned();
    }
    text.into_owned()
}

/// `BeautifulSoup.get_text(" ", strip=True)`: collect descendant text nodes in document
/// order, strip each, drop empties, join with a single ASCII space. Comments and
/// processing instructions are not text nodes in scraper and are excluded.
fn normalized_text(element: &ElementRef<'_>) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for text in element.text() {
        let stripped = text.trim();
        if !stripped.is_empty() {
            parts.push(stripped);
        }
    }
    parts.join(" ")
}

pub(crate) fn parse_html(body: &[u8], collector: &mut Collector<'_>) -> Result<(), MaterialError> {
    let decoded = decode_html(body);
    // html5ever's HTML5 input-stream preprocessing normalizes CR/CRLF to LF, while
    // BeautifulSoup's `html.parser` preserves CR in text nodes. Rewriting literal CR as
    // the `&#13;` character reference keeps CR intact through the HTML5 tokenizer
    // (including in `<title>`), so extracted paragraph text matches Python.
    let decoded = decoded.replace('\r', "&#13;");
    let mut html = Html::parse_document(&decoded);

    // Title is read before decomposing nodes (Python does `soup.title...` first).
    let title_selector = Selector::parse("title").expect("static selector");
    if let Some(title_el) = html.select(&title_selector).next() {
        collector.title = normalized_text(&title_el);
    }

    let remove_selector =
        Selector::parse("script, style, noscript, nav, header, footer").expect("static selector");
    let remove_ids: Vec<_> = html.select(&remove_selector).map(|el| el.id()).collect();
    for id in remove_ids {
        if let Some(mut node) = html.tree.get_mut(id) {
            node.detach();
        }
    }

    let paragraph_selector = Selector::parse("p, h1, h2, h3, li").expect("static selector");
    let mut paragraphs: Vec<ElementRef<'_>> = Vec::new();
    let mut main: Option<ElementRef<'_>> = None;
    for tag in ["article", "main", "body"] {
        let selector = Selector::parse(tag).expect("static selector");
        if let Some(element) = html.select(&selector).next() {
            main = Some(element);
            break;
        }
    }
    match main {
        Some(element) => paragraphs.extend(element.select(&paragraph_selector)),
        None => paragraphs.extend(html.select(&paragraph_selector)),
    }
    for (index, element) in paragraphs.iter().enumerate() {
        let n = (index + 1) as u32;
        let text = normalized_text(element);
        collector.add(&text, None, Some(n));
    }
    Ok(())
}
