//! Kind detection, text extraction (plain text, code, office documents) and light image
//! header parsing for the file manager's previews and full-text indexing.

use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;

use core_domain::FileKind;
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::{Result, StorageError};

/// Text shown in a preview (bytes).
pub(crate) const PREVIEW_TEXT_CAP: usize = 256 * 1024;
/// Text stored per file in the search index (bytes).
pub(crate) const INDEX_TEXT_CAP: usize = 1024 * 1024;
/// Plain-text / code files larger than this are not indexed (logs, dumps).
pub(crate) const MAX_INDEXED_PLAIN_BYTES: u64 = 4 * 1024 * 1024;
/// Office files larger than this are neither previewed nor indexed.
pub(crate) const MAX_OFFICE_BYTES: u64 = 50 * 1024 * 1024;
/// Images above this become `TooLarge`.
pub(crate) const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
/// Uncompressed size cap of one XML part of an office file (zip-bomb guard).
const MAX_PART_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 10_000;

const CODE: [(&str, &str); 39] = [
    ("bib", "bibtex"),
    ("rs", "rust"),
    ("py", "python"),
    ("js", "javascript"),
    ("mjs", "javascript"),
    ("ts", "typescript"),
    ("tsx", "tsx"),
    ("jsx", "jsx"),
    ("json", "json"),
    ("toml", "toml"),
    ("yaml", "yaml"),
    ("yml", "yaml"),
    ("c", "c"),
    ("h", "c"),
    ("cpp", "cpp"),
    ("cc", "cpp"),
    ("hpp", "cpp"),
    ("cs", "csharp"),
    ("java", "java"),
    ("go", "go"),
    ("rb", "ruby"),
    ("php", "php"),
    ("sh", "bash"),
    ("bash", "bash"),
    ("ps1", "powershell"),
    ("bat", "batch"),
    ("sql", "sql"),
    ("html", "html"),
    ("css", "css"),
    ("scss", "scss"),
    ("lua", "lua"),
    ("swift", "swift"),
    ("kt", "kotlin"),
    ("r", "r"),
    ("jl", "julia"),
    ("tex", "latex"),
    ("xml", "xml"),
    ("ipynb", "json"),
    ("md", "markdown"),
];

const OFFICE: [&str; 9] = [
    "docx", "pptx", "xlsx", "odt", "odp", "ods", "doc", "ppt", "xls",
];

/// Lowercased extension of a file name (`None` without one; dot-files have none).
pub(crate) fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then(|| ext.to_ascii_lowercase())
}

/// Kind of a workspace entry judged by its name only.
pub(crate) fn kind_for(name: &str, directory: bool) -> FileKind {
    if directory {
        return FileKind::Folder;
    }
    let Some(ext) = extension(name) else {
        return FileKind::Other;
    };
    match ext.as_str() {
        "md" => FileKind::Note,
        "pdf" => FileKind::Pdf,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "avif" | "tif"
        | "tiff" => FileKind::Image,
        "csv" | "tsv" => FileKind::Csv,
        "bib" => FileKind::Bib,
        "zip" | "7z" | "tar" | "gz" | "tgz" | "rar" | "bz2" | "xz" => FileKind::Archive,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" => FileKind::Audio,
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" => FileKind::Video,
        "txt" | "text" | "log" | "rtf" | "markdown" | "rst" | "org" | "ini" | "cfg" => {
            FileKind::Text
        }
        e if OFFICE.contains(&e) => FileKind::Office,
        e if CODE.iter().any(|(code, _)| *code == e) => FileKind::Code,
        _ => FileKind::Other,
    }
}

/// Syntax-highlighting language of a file name.
pub(crate) fn language_for(name: &str) -> Option<String> {
    let ext = extension(name)?;
    CODE.iter()
        .find(|(code, _)| *code == ext)
        .map(|(_, language)| (*language).to_owned())
}

/// True for files whose text goes into the full-text index (not notes: those have their own
/// indexer): `.txt`-like text, code and extractable office formats. Legacy binary office
/// formats and CSV (run logs can be huge) are excluded.
pub(crate) fn is_indexable_text(name: &str) -> bool {
    let Some(ext) = extension(name) else {
        return false;
    };
    if matches!(ext.as_str(), "md" | "csv" | "tsv" | "doc" | "ppt" | "xls") {
        return false;
    }
    matches!(
        kind_for(name, false),
        FileKind::Text | FileKind::Code | FileKind::Office
    )
}

/// True for the zip/ODF office formats [`office_text`] can read.
pub(crate) fn is_extractable_office(name: &str) -> bool {
    extension(name).is_some_and(|ext| {
        matches!(
            ext.as_str(),
            "docx" | "pptx" | "xlsx" | "odt" | "odp" | "ods"
        )
    })
}

fn invalid(message: impl Into<String>) -> StorageError {
    StorageError::Invalid(message.into())
}

/// Read up to `cap` bytes of a text file. `None` when the content looks binary (NUL byte in the
/// first 8 KiB). Returns the text and whether the file was longer than `cap`.
pub(crate) fn read_text_capped(path: &Path, cap: usize) -> io::Result<Option<(String, bool)>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(cap as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.iter().take(8192).any(|&b| b == 0) {
        return Ok(None);
    }
    let truncated = bytes.len() > cap;
    bytes.truncate(cap);
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        // A cut in the middle of a character is not an error.
        Err(error) if truncated && error.error_len().is_none() => {
            String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned()
        }
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    };
    Ok(Some((text, truncated)))
}

/// Which XML elements of an office part carry text.
struct PartRule {
    /// Local names whose text content counts; empty = all text counts.
    text: &'static [&'static str],
    /// Closing these ends a paragraph (newline).
    block_end: &'static [&'static str],
    /// Self-closing elements that mean a line break / tab.
    line_break: &'static [&'static str],
    tab: &'static [&'static str],
}

const DOCX: PartRule = PartRule {
    text: &["t"],
    block_end: &["p"],
    line_break: &["br", "cr"],
    tab: &["tab"],
};
const PPTX: PartRule = PartRule {
    text: &["t"],
    block_end: &["p"],
    line_break: &["br"],
    tab: &[],
};
const XLSX: PartRule = PartRule {
    text: &["t"],
    block_end: &["si"],
    line_break: &[],
    tab: &[],
};
const ODF: PartRule = PartRule {
    text: &[],
    block_end: &["p", "h"],
    line_break: &["line-break"],
    tab: &["tab"],
};

fn push_capped(out: &mut String, piece: &str, cap: usize) -> bool {
    let room = cap.saturating_sub(out.len());
    if piece.len() <= room {
        out.push_str(piece);
        return false;
    }
    let mut end = room;
    while !piece.is_char_boundary(end) {
        end -= 1;
    }
    out.push_str(&piece[..end]);
    true
}

/// Stream one XML part into `out`; `true` when `cap` was reached.
fn xml_part_text(source: impl io::BufRead, rule: &PartRule, out: &mut String, cap: usize) -> bool {
    let mut reader = Reader::from_reader(source);
    let mut buf = Vec::new();
    let mut inside = 0_u32;
    loop {
        buf.clear();
        let Ok(event) = reader.read_event_into(&mut buf) else {
            return false;
        };
        let counting = rule.text.is_empty() || inside > 0;
        match event {
            Event::Eof => return false,
            Event::Start(e) if rule.text.contains(&e.local_name().into_inner()) => inside += 1,
            Event::End(e) => {
                let name = e.local_name();
                if rule.text.contains(&name.into_inner()) {
                    inside = inside.saturating_sub(1);
                }
                if rule.block_end.contains(&name.into_inner())
                    && !out.is_empty()
                    && !out.ends_with('\n')
                {
                    out.push('\n');
                }
            }
            Event::Empty(e) => {
                let name = e.local_name();
                if rule.line_break.contains(&name.into_inner()) {
                    out.push('\n');
                } else if rule.tab.contains(&name.into_inner()) {
                    out.push('\t');
                }
            }
            Event::Text(t) if counting => {
                if push_capped(out, &t.xml10_content(), cap) {
                    return true;
                }
            }
            Event::GeneralRef(r) if counting => {
                let piece = match r.resolve_char_ref() {
                    Ok(Some(c)) => c.to_string(),
                    _ => match r.xml10_content().as_ref() {
                        "amp" => "&".to_owned(),
                        "lt" => "<".to_owned(),
                        "gt" => ">".to_owned(),
                        "quot" => "\"".to_owned(),
                        "apos" => "'".to_owned(),
                        _ => String::new(),
                    },
                };
                if push_capped(out, &piece, cap) {
                    return true;
                }
            }
            _ => {}
        }
    }
}

/// Text of a docx/pptx/xlsx/odt/odp/ods file, at most `cap` bytes. The flag tells whether the
/// document had more text.
pub(crate) fn office_text(path: &Path, cap: usize) -> Result<(String, bool)> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = extension(&name).unwrap_or_default();
    if path.metadata()?.len() > MAX_OFFICE_BYTES {
        return Err(invalid("The document is too large to read"));
    }
    let mut archive = zip::ZipArchive::new(BufReader::new(File::open(path)?))
        .map_err(|error| invalid(format!("Not a readable office file: {error}")))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(invalid("The document has too many parts"));
    }
    let parts: Vec<(String, &PartRule)> = match ext.as_str() {
        "docx" => vec![("word/document.xml".to_owned(), &DOCX)],
        "xlsx" => vec![("xl/sharedStrings.xml".to_owned(), &XLSX)],
        "odt" | "odp" | "ods" => vec![("content.xml".to_owned(), &ODF)],
        "pptx" => {
            let mut slides: Vec<(u32, String)> = (0..archive.len())
                .filter_map(|i| {
                    let name = archive.name_for_index(i)?;
                    let number = name
                        .strip_prefix("ppt/slides/slide")?
                        .strip_suffix(".xml")?
                        .parse()
                        .ok()?;
                    Some((number, name.to_owned()))
                })
                .collect();
            slides.sort_unstable();
            slides.into_iter().map(|(_, name)| (name, &PPTX)).collect()
        }
        _ => return Err(invalid("Unsupported office format")),
    };
    let mut out = String::new();
    for (part, rule) in parts {
        let entry = match archive.by_name(&part) {
            Ok(entry) => entry,
            Err(zip::result::ZipError::FileNotFound) => continue,
            Err(error) => return Err(invalid(format!("Unreadable office part: {error}"))),
        };
        let reader = BufReader::new(entry.take(MAX_PART_BYTES));
        if xml_part_text(reader, rule, &mut out, cap) {
            return Ok((out, true));
        }
    }
    Ok((out, false))
}

/// Full-text index row of a non-note file.
pub(crate) struct DocRow {
    pub rel: String,
    /// File name.
    pub title: String,
    pub body: String,
    pub mtime_ms: i64,
    pub size: u64,
}

/// Extract the searchable text of `abs` (workspace path `rel`); `None` when the file is not a
/// readable text, code or office file or is over the size limits.
pub(crate) fn load_doc(abs: &Path, rel: &str, mtime_ms: i64, size: u64) -> Option<DocRow> {
    let title = rel.rsplit('/').next().unwrap_or(rel).to_owned();
    let body = if is_extractable_office(&title) {
        office_text(abs, INDEX_TEXT_CAP).ok()?.0
    } else if size <= MAX_INDEXED_PLAIN_BYTES {
        read_text_capped(abs, INDEX_TEXT_CAP).ok()??.0
    } else {
        return None;
    };
    Some(DocRow {
        rel: rel.to_owned(),
        title,
        body,
        mtime_ms,
        size,
    })
}

/// Pixel size from the header of PNG, GIF, BMP, JPEG and WebP data.
pub(crate) fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let be32 = |at: usize| {
        let b = bytes.get(at..at + 4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let le16 = |at: usize| {
        let b = bytes.get(at..at + 2)?;
        Some(u32::from(u16::from_le_bytes([b[0], b[1]])))
    };
    let le32 = |at: usize| {
        let b = bytes.get(at..at + 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let le24 = |at: usize| {
        let b = bytes.get(at..at + 3)?;
        Some(u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16)
    };
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((be32(16)?, be32(20)?));
    }
    if bytes.starts_with(b"GIF8") {
        return Some((le16(6)?, le16(8)?));
    }
    if bytes.starts_with(b"BM") {
        let height = le32(22)? as i32;
        return Some((le32(18)?, height.unsigned_abs()));
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return jpeg_dimensions(bytes);
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return match bytes.get(12..16)? {
            b"VP8 " => Some((le16(26)? & 0x3fff, le16(28)? & 0x3fff)),
            b"VP8L" => {
                let bits = le32(21)?;
                Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
            }
            b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
            _ => None,
        };
    }
    None
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    while at + 4 <= bytes.len() {
        if bytes[at] != 0xFF {
            return None;
        }
        let marker = bytes[at + 1];
        if marker == 0xFF {
            at += 1;
            continue;
        }
        if (0xD0..=0xD9).contains(&marker) || marker == 0x01 {
            at += 2;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
        if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            let height = u16::from_be_bytes([*bytes.get(at + 5)?, *bytes.get(at + 6)?]);
            let width = u16::from_be_bytes([*bytes.get(at + 7)?, *bytes.get(at + 8)?]);
            return Some((u32::from(width), u32::from(height)));
        }
        at += 2 + length;
    }
    None
}

/// MIME type of an image a webview can render, by file name.
pub(crate) fn image_mime(name: &str) -> Option<&'static str> {
    Some(match extension(name)?.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        _ => return None,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    /// Build a zip file at `path` holding `(name, xml)` parts.
    pub(crate) fn make_zip(path: &Path, parts: &[(&str, &str)]) {
        let mut writer = zip::ZipWriter::new(File::create(path).expect("create"));
        for (name, xml) in parts {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .expect("start");
            writer.write_all(xml.as_bytes()).expect("write");
        }
        writer.finish().expect("finish");
    }

    #[test]
    fn kinds_by_extension() {
        let cases = [
            ("a.md", FileKind::Note),
            ("A.PDF", FileKind::Pdf),
            ("x.png", FileKind::Image),
            ("t.docx", FileKind::Office),
            ("t.xls", FileKind::Office),
            ("r.txt", FileKind::Text),
            ("m.rs", FileKind::Code),
            ("d.csv", FileKind::Csv),
            ("r.bib", FileKind::Bib),
            ("a.zip", FileKind::Archive),
            ("a.mp3", FileKind::Audio),
            ("a.mkv", FileKind::Video),
            ("noext", FileKind::Other),
            (".gitignore", FileKind::Other),
            ("weird.xyz", FileKind::Other),
        ];
        for (name, kind) in cases {
            assert_eq!(kind_for(name, false), kind, "{name}");
        }
        assert_eq!(kind_for("anything.pdf", true), FileKind::Folder);
        assert_eq!(language_for("a.rs").as_deref(), Some("rust"));
        assert_eq!(language_for("a.txt"), None);
    }

    #[test]
    fn indexable_text_excludes_notes_csv_and_binaries() {
        for name in ["a.txt", "m.rs", "x.docx", "s.pptx", "t.xlsx", "o.odt"] {
            assert!(is_indexable_text(name), "{name}");
        }
        for name in ["a.md", "d.csv", "x.png", "y.pdf", "old.doc", "noext"] {
            assert!(!is_indexable_text(name), "{name}");
        }
        assert!(is_extractable_office("a.ODS"));
        assert!(!is_extractable_office("a.doc"));
    }

    #[test]
    fn reads_capped_text_without_splitting_characters_and_rejects_binary() {
        let dir = tempfile::tempdir().expect("tmp");
        let p = dir.path().join("t.txt");
        std::fs::write(&p, "\u{feff}héllo wörld").expect("write");
        assert_eq!(
            read_text_capped(&p, 100).expect("read"),
            Some(("héllo wörld".to_owned(), false))
        );
        // The cap lands inside the two-byte 'é' (BOM is stripped after truncation).
        let (text, truncated) = read_text_capped(&p, 5).expect("read").expect("text");
        assert!(truncated);
        assert_eq!(text, "h");
        std::fs::write(&p, b"abc\0def").expect("binary");
        assert_eq!(read_text_capped(&p, 100).expect("read"), None);
    }

    #[test]
    fn extracts_docx_pptx_xlsx_and_odf_text() {
        let dir = tempfile::tempdir().expect("tmp");
        let docx = dir.path().join("a.docx");
        make_zip(
            &docx,
            &[(
                "word/document.xml",
                r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>Hello</w:t></w:r><w:r><w:t xml:space="preserve"> Tom &amp; Jerry</w:t></w:r></w:p><w:p><w:r><w:t>Second</w:t><w:tab/><w:t>col</w:t></w:r></w:p></w:body></w:document>"#,
            )],
        );
        assert_eq!(
            office_text(&docx, 1000).expect("docx"),
            ("Hello Tom & Jerry\nSecond\tcol\n".to_owned(), false)
        );

        let pptx = dir.path().join("a.pptx");
        make_zip(
            &pptx,
            &[
                (
                    "ppt/slides/slide10.xml",
                    r#"<p:sld xmlns:a="a"><a:p><a:r><a:t>Ten</a:t></a:r></a:p></p:sld>"#,
                ),
                (
                    "ppt/slides/slide2.xml",
                    r#"<p:sld xmlns:a="a"><a:p><a:r><a:t>Two</a:t></a:r></a:p></p:sld>"#,
                ),
                ("ppt/slides/_rels/slide2.xml.rels", "<x/>"),
            ],
        );
        assert_eq!(office_text(&pptx, 1000).expect("pptx").0, "Two\nTen\n");

        let xlsx = dir.path().join("a.xlsx");
        make_zip(
            &xlsx,
            &[(
                "xl/sharedStrings.xml",
                r#"<sst><si><t>alpha</t></si><si><r><t>be</t></r><r><t>ta</t></r></si></sst>"#,
            )],
        );
        assert_eq!(office_text(&xlsx, 1000).expect("xlsx").0, "alpha\nbeta\n");

        let odt = dir.path().join("a.odt");
        make_zip(
            &odt,
            &[(
                "content.xml",
                r#"<office:document-content><office:body><office:text><text:h>Title</text:h><text:p>One<text:s/>two</text:p></office:text></office:body></office:document-content>"#,
            )],
        );
        assert_eq!(office_text(&odt, 1000).expect("odt").0, "Title\nOnetwo\n");
    }

    #[test]
    fn office_text_is_capped_and_rejects_garbage() {
        let dir = tempfile::tempdir().expect("tmp");
        let docx = dir.path().join("big.docx");
        let body = "<w:p><w:r><w:t>0123456789</w:t></w:r></w:p>".repeat(50);
        make_zip(
            &docx,
            &[(
                "word/document.xml",
                &format!(r#"<w:document xmlns:w="x"><w:body>{body}</w:body></w:document>"#),
            )],
        );
        let (text, truncated) = office_text(&docx, 25).expect("capped");
        assert!(truncated);
        assert_eq!(text.len(), 25);
        let bad = dir.path().join("bad.docx");
        std::fs::write(&bad, "not a zip").expect("bad");
        assert!(office_text(&bad, 100).is_err());
        let missing = dir.path().join("empty.docx");
        make_zip(&missing, &[("other.xml", "<x/>")]);
        assert_eq!(
            office_text(&missing, 100).expect("no body"),
            (String::new(), false)
        );
    }

    #[test]
    fn parses_image_headers() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&640_u32.to_be_bytes());
        png.extend_from_slice(&480_u32.to_be_bytes());
        assert_eq!(image_dimensions(&png), Some((640, 480)));

        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&[0x10, 0x00, 0x20, 0x00]);
        assert_eq!(image_dimensions(&gif), Some((16, 32)));

        let mut bmp = vec![0_u8; 26];
        bmp[..2].copy_from_slice(b"BM");
        bmp[18..22].copy_from_slice(&100_u32.to_le_bytes());
        bmp[22..26].copy_from_slice(&(-50_i32).to_le_bytes());
        assert_eq!(image_dimensions(&bmp), Some((100, 50)));

        // SOI, APP0 (length 4), SOF0: height 300, width 200.
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x01,
            0x2C, 0x00, 0xC8, 0x03,
        ];
        assert_eq!(image_dimensions(&jpeg), Some((200, 300)));

        let mut vp8x = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
        vp8x.extend_from_slice(&[0x63, 0, 0, 0x31, 0, 0]);
        assert_eq!(image_dimensions(&vp8x), Some((100, 50)));

        let mut vp8l = b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f".to_vec();
        let bits: u32 = 99 | (49 << 14);
        vp8l.extend_from_slice(&bits.to_le_bytes());
        assert_eq!(image_dimensions(&vp8l), Some((100, 50)));

        let mut vp8 = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\0\0\0\x9d\x01\x2a".to_vec();
        vp8.extend_from_slice(&[0x64, 0, 0x32, 0]);
        assert_eq!(image_dimensions(&vp8), Some((100, 50)));

        assert_eq!(image_dimensions(b"<svg/>"), None);
        assert_eq!(image_dimensions(b"\x89PNG"), None);
        assert_eq!(image_mime("a.JPG"), Some("image/jpeg"));
        assert_eq!(image_mime("a.tiff"), None);
    }
}
