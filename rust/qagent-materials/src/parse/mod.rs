//! `_parse`: content-type dispatch, title/source_type/warnings metadata, and envelope assembly.

mod html;
mod pdf;
mod text;

use crate::model::{
    Limits, MaterialDocument, MaterialError, MaterialItem, SourceType, COMMUNITY_WARNING,
    ERR_HTML_NO_PARAGRAPHS, ERR_NO_TEXT, ERR_PDF_NONE, ERR_SIZE, ERR_TEXT_LIMIT, ERR_UNSUPPORTED,
    HTML_WARNING, UNTRUSTED_WARNING,
};
use crate::policy::{path_name_and_suffix, split_url};
use chrono::{Timelike, Utc};

pub(crate) struct Collector<'a> {
    pub title: String,
    pub source_type: SourceType,
    pub url: Option<String>,
    pub items: Vec<MaterialItem>,
    pub warnings: Vec<String>,
    pub limits: &'a Limits,
}

impl Collector<'_> {
    pub fn add(&mut self, text: &str, page: Option<u32>, paragraph: Option<u32>) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.items.push(MaterialItem {
            title: self.title.clone(),
            source_type: self.source_type,
            url: self.url.clone(),
            published_at: None,
            content: text.to_owned(),
            content_status: "full".to_owned(),
            page,
            paragraph,
        });
    }
}

/// Python `datetime.now(timezone.utc).isoformat()`: `+00:00` suffix, six-digit
/// microseconds only when non-zero.
pub(crate) fn python_isoformat_utc(now: chrono::DateTime<Utc>) -> String {
    let micros = now.nanosecond() / 1_000;
    let base = now.format("%Y-%m-%dT%H:%M:%S");
    if micros == 0 {
        format!("{base}+00:00")
    } else {
        format!("{base}.{micros:06}+00:00")
    }
}

fn is_community_host(host: &str) -> bool {
    host == "xueqiu.com" || host.ends_with(".xueqiu.com") || host == "guba.eastmoney.com"
}

pub(crate) fn parse_document(
    body: &[u8],
    content_type: &str,
    location: &str,
    limits: &Limits,
) -> Result<MaterialDocument, MaterialError> {
    if body.len() > limits.max_bytes {
        return Err(MaterialError::value(ERR_SIZE));
    }
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let split = split_url(location);
    let (path_name, suffix) = path_name_and_suffix(&split.path);
    let remote = location.starts_with("https://") || location.starts_with("http://");
    let title = if path_name.is_empty() {
        location.to_owned()
    } else {
        path_name
    };
    let mut warnings = vec![UNTRUSTED_WARNING.to_owned()];
    let mut source_type = if remote {
        SourceType::ExternalMaterial
    } else {
        SourceType::UserMaterial
    };
    if is_community_host(&split.host) {
        source_type = SourceType::CommunityLead;
        warnings.push(COMMUNITY_WARNING.to_owned());
    }
    let mut collector = Collector {
        title,
        source_type,
        url: if remote {
            Some(location.to_owned())
        } else {
            None
        },
        items: Vec::new(),
        warnings,
        limits,
    };

    let is_pdf = body.starts_with(b"%PDF-") || mime == "application/pdf" || suffix == ".pdf";
    let is_html = mime == "text/html"
        || mime == "application/xhtml+xml"
        || suffix == ".html"
        || suffix == ".htm";
    let is_text = mime == "text/plain"
        || mime == "text/markdown"
        || (!remote && (suffix == ".txt" || suffix == ".md"));

    if is_pdf {
        pdf::parse_pdf(body, &mut collector)?;
        if collector.items.is_empty() {
            return Err(MaterialError::value(ERR_PDF_NONE));
        }
    } else if is_html {
        html::parse_html(body, &mut collector)?;
        if collector.items.is_empty() {
            return Err(MaterialError::value(ERR_HTML_NO_PARAGRAPHS));
        }
        collector.warnings.push(HTML_WARNING.to_owned());
    } else if is_text {
        text::parse_text(body, &mut collector)?;
    } else {
        return Err(MaterialError::value(ERR_UNSUPPORTED));
    }

    if collector.items.is_empty() {
        return Err(MaterialError::value(ERR_NO_TEXT));
    }
    let total_chars: usize = collector
        .items
        .iter()
        .map(|i| i.content.chars().count())
        .sum();
    if total_chars > limits.max_text {
        return Err(MaterialError::value(ERR_TEXT_LIMIT));
    }
    Ok(MaterialDocument {
        items: collector.items,
        source: location.to_owned(),
        fetched_at: python_isoformat_utc(Utc::now()),
        warnings: collector.warnings,
    })
}
