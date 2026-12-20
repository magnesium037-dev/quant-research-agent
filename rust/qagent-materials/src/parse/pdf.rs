//! Text PDF extraction: `pypdf`-compatible encryption/blank-page/limit/error semantics.

use super::Collector;
use crate::model::{MaterialError, ERR_PDF_ENCRYPTED, ERR_PDF_TEXT_LIMIT};
use pdf_extract::{extract_text_from_mem_by_pages, Document};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// pypdf raises `PdfStreamError` for missing header / missing EOF marker, otherwise
/// `PdfReadError` (both are non-ValueError; the old worker surfaced only the type name).
fn pdf_parse_error(body: &[u8]) -> MaterialError {
    let has_header = body.starts_with(b"%PDF-");
    let has_eof = body.windows(5).any(|w| w == b"%%EOF");
    if has_header && has_eof {
        MaterialError::other("PdfReadError")
    } else {
        MaterialError::other("PdfStreamError")
    }
}

pub(crate) fn parse_pdf(body: &[u8], collector: &mut Collector<'_>) -> Result<(), MaterialError> {
    let result = catch_unwind(AssertUnwindSafe(
        || -> Result<Vec<String>, MaterialError> {
            let doc = Document::load_mem(body).map_err(|_| pdf_parse_error(body))?;
            // pypdf rejects every encrypted PDF (even an empty user password). lopdf removes
            // `/Encrypt` from the trailer while loading and records `was_encrypted()`; check
            // both the active and original encryption flags.
            if doc.is_encrypted() || doc.was_encrypted() {
                return Err(MaterialError::value(ERR_PDF_ENCRYPTED));
            }
            let pages = extract_text_from_mem_by_pages(body).map_err(|_| pdf_parse_error(body))?;
            // pypdf's `extract_text()` does not append a trailing newline to a single-line page;
            // pdf-extract's plain-text layout often does. Normalize trailing newlines only, so
            // unstripped per-page text accounting (MAX_TEXT) aligns with pypdf on text PDFs.
            let pages = pages
                .into_iter()
                .map(|page| page.trim_matches(['\r', '\n']).to_owned())
                .collect();
            Ok(pages)
        },
    ));
    let pages = match result {
        Ok(Ok(pages)) => pages,
        Ok(Err(err)) => return Err(err),
        Err(_) => return Err(pdf_parse_error(body)),
    };

    // PDF text-limit check counts unstripped page text (Unicode code points), like
    // `total += len(text)` in the Python loop.
    let mut total = 0usize;
    for (index, page_text) in pages.iter().enumerate() {
        let n = (index + 1) as u32;
        total = total.saturating_add(page_text.chars().count());
        if total > collector.limits.max_text {
            return Err(MaterialError::value(ERR_PDF_TEXT_LIMIT));
        }
        if page_text.trim().is_empty() {
            collector.warnings.push(format!(
                "PDF page {n} has no extractable text; no OCR was performed."
            ));
        }
        collector.add(page_text, Some(n), None);
    }
    Ok(())
}
