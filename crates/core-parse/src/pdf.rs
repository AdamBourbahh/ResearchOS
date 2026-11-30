//! Bounded page text extraction, independent of the PDF.js display layer.
use std::path::Path;

pub const MAX_PDF_BYTES: u64 = 100 * 1024 * 1024;
const MAX_PAGES: usize = 1_000;
const MAX_PAGE_CONTENT: usize = 8 * 1024 * 1024;
const MAX_PAGE_TEXT: usize = 64 * 1024;
const MAX_TEXT: usize = 4 * 1024 * 1024;

#[derive(Debug)]
pub struct ExtractedPdf {
    pub pages: Vec<(u32, String)>,
    pub message: Option<String>,
}

pub fn open(path: &Path) -> Result<lopdf::Document, String> {
    let file = std::fs::File::open(path).map_err(|err| err.to_string())?;
    if file.metadata().map_err(|err| err.to_string())?.len() > MAX_PDF_BYTES {
        return Err("PDF exceeds the 100 MiB limit".into());
    }
    lopdf::Document::load_from(file).map_err(|err| err.to_string())
}

pub fn title(document: &lopdf::Document) -> Option<String> {
    let info = document.trailer.get(b"Info").ok()?.as_reference().ok()?;
    let title = document.get_dictionary(info).ok()?.get(b"Title").ok()?;
    let decoded = lopdf::decode_text_string(title).ok()?;
    let title = decoded.trim();
    (!title.is_empty()).then(|| title.chars().take(500).collect())
}

pub fn extract(path: &Path, cancelled: impl Fn() -> bool) -> Result<ExtractedPdf, String> {
    let document = open(path)?;
    if document.is_encrypted() && document.encryption_state.is_none() {
        return Err("Password-protected PDF".into());
    }
    let mut pages = Vec::new();
    let mut remaining = MAX_TEXT;
    let mut omissions = false;
    for (index, page) in document.get_pages().into_keys().enumerate() {
        if cancelled() {
            return Err("PDF indexing cancelled".into());
        }
        if index == MAX_PAGES || remaining == 0 {
            omissions = true;
            break;
        }
        let Ok(text) = document.extract_text_with_limit(&[page], MAX_PAGE_CONTENT) else {
            omissions = true;
            continue;
        };
        let text = text.trim();
        let mut limit = text.len().min(MAX_PAGE_TEXT).min(remaining);
        omissions |= limit < text.len();
        while !text.is_char_boundary(limit) {
            limit -= 1;
        }
        if limit > 0 {
            pages.push((page, text[..limit].to_owned()));
            remaining -= limit;
        }
    }
    Ok(ExtractedPdf {
        pages,
        message: omissions.then(|| "Some PDF text could not be indexed".into()),
    })
}
