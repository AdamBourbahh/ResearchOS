//! Bounded page text extraction, independent of the PDF.js display layer.
use std::path::Path;

pub const MAX_PDF_BYTES: u64 = 100 * 1024 * 1024;
const MAX_PAGES: usize = 1_000;
const MAX_PAGE_CONTENT: usize = 8 * 1024 * 1024;
const MAX_PAGE_TEXT: usize = 64 * 1024;
const MAX_TEXT: usize = 4 * 1024 * 1024;

#[derive(Debug)]
pub struct ExtractedPdf {
    /// `(1-based page number, text)` for pages with text.
    pub pages: Vec<(u32, String)>,
    /// Total pages in the document (including pages without text or beyond the limits).
    pub page_count: u32,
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
    let numbers = document.get_pages();
    let page_count = u32::try_from(numbers.len()).unwrap_or(u32::MAX);
    for (index, page) in numbers.into_keys().enumerate() {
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
        page_count,
        message: omissions.then(|| "Some PDF text could not be indexed".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{
        Document, Object, Stream,
        content::{Content, Operation},
        dictionary,
    };

    /// Write a PDF with one page per entry of `texts` (empty text = blank page).
    fn fixture(texts: &[&str]) -> std::path::PathBuf {
        let mut doc = Document::with_version("1.4");
        let pages = doc.new_object_id();
        let font = doc.add_object(
            dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
        );
        let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
        let kids: Vec<Object> = texts
            .iter()
            .map(|text| {
                let mut operations = Vec::new();
                if !text.is_empty() {
                    operations = vec![
                        Operation::new("BT", vec![]),
                        Operation::new("Tf", vec!["F1".into(), 16.into()]),
                        Operation::new("Td", vec![50.into(), 650.into()]),
                        Operation::new("Tj", vec![Object::string_literal(*text)]),
                        Operation::new("ET", vec![]),
                    ];
                }
                let content = Content { operations }.encode().expect("content");
                let contents = doc.add_object(Stream::new(dictionary! {}, content));
                Object::Reference(doc.add_object(
                    dictionary! { "Type" => "Page", "Parent" => pages, "Contents" => contents },
                ))
            })
            .collect();
        let count = i64::try_from(kids.len()).expect("page count");
        doc.objects.insert(
            pages,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => kids, "Count" => count, "Resources" => resources,
                "MediaBox" => vec![0.into(), 0.into(), 600.into(), 700.into()],
            }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "ros-parse-{}-{nanos}-{}.pdf",
            std::process::id(),
            texts.len()
        ));
        doc.save(&path).expect("save PDF");
        path
    }

    #[test]
    fn extract_reports_text_pages_and_total_page_count() {
        let path = fixture(&["First page words", "", "Third page"]);
        let extracted = extract(&path, || false).expect("extract");
        let opened = open(&path).expect("open");
        let _ = std::fs::remove_file(&path);
        assert_eq!(extracted.page_count, 3);
        let numbers: Vec<u32> = extracted.pages.iter().map(|(n, _)| *n).collect();
        assert_eq!(numbers, [1, 3]);
        assert!(extracted.pages[0].1.contains("First page words"));
        assert!(extracted.message.is_none());
        assert_eq!(title(&opened), None);
    }

    #[test]
    fn extract_honours_cancellation_and_rejects_garbage() {
        let path = fixture(&["Some text"]);
        let cancelled = extract(&path, || true);
        let _ = std::fs::remove_file(&path);
        assert_eq!(cancelled.expect_err("cancelled"), "PDF indexing cancelled");
        let garbage = std::env::temp_dir().join(format!("ros-garbage-{}.pdf", std::process::id()));
        std::fs::write(&garbage, b"not a pdf").expect("write");
        let result = extract(&garbage, || false);
        let _ = std::fs::remove_file(&garbage);
        assert!(result.is_err());
    }
}
