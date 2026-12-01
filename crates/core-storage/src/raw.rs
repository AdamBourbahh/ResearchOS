//! Raw workspace file access for the webview's `wsfile` protocol and the richer previews:
//! MIME types, HTTP byte ranges, hex dumps, archive listings and TIFF -> PNG transcoding
//! (webviews cannot decode TIFF).

use std::fs::File;
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use core_domain::{ARCHIVE_PREVIEW_ENTRIES, ArchiveEntry};

use crate::extract::extension;
use crate::{Result, StorageError};

/// Longest body of one ranged response; players ask again for the rest.
pub const MAX_RANGE_BYTES: u64 = 8 * 1024 * 1024;
/// Longest body of a response without a `Range` header (images, small media).
pub const MAX_WHOLE_BYTES: u64 = 512 * 1024 * 1024;
/// TIFF files above this are not transcoded.
pub const MAX_TIFF_BYTES: u64 = 256 * 1024 * 1024;
/// Transcoded TIFFs are scaled down to fit this many pixels per side.
const MAX_TIFF_SIDE: u32 = 4096;
/// Bytes shown in a hex preview.
pub(crate) const HEX_PREVIEW_BYTES: usize = 4096;

/// A regular workspace file the protocol may serve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFile {
    pub abs: PathBuf,
    pub size: u64,
    /// MIME type of the response body (`image/png` for transcoded TIFF).
    pub mime: &'static str,
    pub transcode_tiff: bool,
}

/// MIME type by file name; `application/octet-stream` when unknown.
pub fn mime_for(name: &str) -> &'static str {
    let Some(ext) = extension(name) else {
        return "application/octet-stream";
    };
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "tif" | "tiff" => "image/tiff",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

pub(crate) fn is_tiff(name: &str) -> bool {
    extension(name).is_some_and(|ext| ext == "tif" || ext == "tiff")
}

/// What a request's `Range` header asks for, clamped to the file and [`MAX_RANGE_BYTES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeRequest {
    /// No (usable) `Range` header: the whole file with status 200.
    Whole,
    /// Inclusive byte range, answered with status 206.
    Partial { start: u64, end: u64 },
    /// Status 416.
    Unsatisfiable,
}

/// Parse a single-range `bytes=` header. Malformed or multi-range headers are ignored (the
/// whole file is sent), as RFC 9110 allows.
pub fn parse_range(header: Option<&str>, size: u64) -> RangeRequest {
    let Some(spec) = header
        .and_then(|h| h.trim().strip_prefix("bytes="))
        .filter(|s| !s.contains(','))
    else {
        return RangeRequest::Whole;
    };
    let Some((first, last)) = spec.trim().split_once('-') else {
        return RangeRequest::Whole;
    };
    let (first, last) = (first.trim(), last.trim());
    let (start, end) = if first.is_empty() {
        let Ok(suffix) = last.parse::<u64>() else {
            return RangeRequest::Whole;
        };
        if suffix == 0 || size == 0 {
            return RangeRequest::Unsatisfiable;
        }
        (size.saturating_sub(suffix), size - 1)
    } else {
        let Ok(start) = first.parse::<u64>() else {
            return RangeRequest::Whole;
        };
        let end = if last.is_empty() {
            u64::MAX
        } else {
            match last.parse::<u64>() {
                Ok(end) if end >= start => end,
                _ => return RangeRequest::Whole,
            }
        };
        if start >= size {
            return RangeRequest::Unsatisfiable;
        }
        (start, end.min(size - 1))
    };
    let end = end.min(start.saturating_add(MAX_RANGE_BYTES - 1));
    RangeRequest::Partial { start, end }
}

/// `len` bytes of `path` from `start`.
pub fn read_bytes(path: &Path, start: u64, len: u64) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
    file.take(len).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Decode a TIFF and re-encode it as PNG, scaled down to [`MAX_TIFF_SIDE`].
pub fn tiff_to_png(path: &Path) -> Result<Vec<u8>> {
    let size = path.metadata()?.len();
    if size > MAX_TIFF_BYTES {
        return Err(StorageError::Invalid(format!(
            "TIFF of {} MiB is too large to display",
            size / (1024 * 1024)
        )));
    }
    let mut reader = image::ImageReader::new(BufReader::new(File::open(path)?));
    reader.set_format(image::ImageFormat::Tiff);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(1024 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().map_err(image_error)?;
    let decoded = if decoded.width() > MAX_TIFF_SIDE || decoded.height() > MAX_TIFF_SIDE {
        decoded.thumbnail(MAX_TIFF_SIDE, MAX_TIFF_SIDE)
    } else {
        decoded
    };
    let mut png = Vec::new();
    decoded
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(image_error)?;
    Ok(png)
}

/// Pixel size of a TIFF from its header.
pub(crate) fn tiff_dimensions(path: &Path) -> Option<(u32, u32)> {
    let mut reader = image::ImageReader::new(BufReader::new(File::open(path).ok()?));
    reader.set_format(image::ImageFormat::Tiff);
    reader.into_dimensions().ok()
}

fn image_error(error: image::ImageError) -> StorageError {
    StorageError::Invalid(format!("cannot decode image: {error}"))
}

/// Classic 16-bytes-per-line hex dump of the first [`HEX_PREVIEW_BYTES`] of `path`.
pub(crate) fn hex_dump(path: &Path) -> io::Result<(String, bool)> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(HEX_PREVIEW_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    let truncated = bytes.len() > HEX_PREVIEW_BYTES;
    bytes.truncate(HEX_PREVIEW_BYTES);
    let mut out = String::with_capacity(bytes.len() * 4 + bytes.len() / 16 * 12);
    for (line, chunk) in bytes.chunks(16).enumerate() {
        out.push_str(&format!("{:08x}  ", line * 16));
        for i in 0..16 {
            match chunk.get(i) {
                Some(b) => out.push_str(&format!("{b:02x} ")),
                None => out.push_str("   "),
            }
            if i == 7 {
                out.push(' ');
            }
        }
        out.push_str(" |");
        out.extend(chunk.iter().map(|&b| {
            if b.is_ascii_graphic() || b == b' ' {
                char::from(b)
            } else {
                '.'
            }
        }));
        out.push_str("|\n");
    }
    Ok((out, truncated))
}

/// True when the start of `path` looks like UTF-8 text (no NUL, valid UTF-8 up to a cut).
pub(crate) fn looks_like_text(path: &Path) -> io::Result<bool> {
    let mut head = Vec::new();
    File::open(path)?.take(8192).read_to_end(&mut head)?;
    if head.contains(&0) {
        return Ok(false);
    }
    Ok(match std::str::from_utf8(&head) {
        Ok(_) => true,
        Err(error) => error.error_len().is_none() && head.len() == 8192,
    })
}

/// Entries of a zip, tar or gzip-compressed tar archive; `None` for other formats.
pub(crate) fn archive_entries(path: &Path, name: &str) -> Result<Option<(Vec<ArchiveEntry>, u32)>> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".zip") {
        let mut zip = zip::ZipArchive::new(BufReader::new(File::open(path)?))
            .map_err(|e| StorageError::Invalid(format!("unreadable zip: {e}")))?;
        let total = zip.len();
        let mut entries = Vec::with_capacity(total.min(ARCHIVE_PREVIEW_ENTRIES));
        for i in 0..total.min(ARCHIVE_PREVIEW_ENTRIES) {
            let file = zip
                .by_index_raw(i)
                .map_err(|e| StorageError::Invalid(format!("unreadable zip: {e}")))?;
            entries.push(ArchiveEntry {
                name: file.name().to_owned(),
                size: file.size(),
                directory: file.is_dir(),
            });
        }
        return Ok(Some((entries, u32::try_from(total).unwrap_or(u32::MAX))));
    }
    let reader: Box<dyn Read> = if lower.ends_with(".tar") {
        Box::new(BufReader::new(File::open(path)?))
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Box::new(flate2::read::GzDecoder::new(BufReader::new(File::open(
            path,
        )?)))
    } else {
        return Ok(None);
    };
    let mut archive = tar::Archive::new(reader);
    let mut entries = Vec::new();
    let mut total = 0_u32;
    let unreadable = |e: io::Error| StorageError::Invalid(format!("unreadable tar: {e}"));
    for entry in archive.entries().map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        total = total.saturating_add(1);
        if entries.len() < ARCHIVE_PREVIEW_ENTRIES {
            let header = entry.header();
            entries.push(ArchiveEntry {
                name: String::from_utf8_lossy(&entry.path_bytes()).into_owned(),
                size: header.size().unwrap_or(0),
                directory: header.entry_type().is_dir(),
            });
        }
    }
    Ok(Some((entries, total)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_follow_rfc_9110_and_are_capped() {
        use RangeRequest::*;
        assert_eq!(parse_range(None, 100), Whole);
        assert_eq!(
            parse_range(Some("bytes=0-9"), 100),
            Partial { start: 0, end: 9 }
        );
        assert_eq!(
            parse_range(Some("bytes=90-"), 100),
            Partial { start: 90, end: 99 }
        );
        assert_eq!(
            parse_range(Some("bytes=-10"), 100),
            Partial { start: 90, end: 99 }
        );
        assert_eq!(
            parse_range(Some("bytes=-500"), 100),
            Partial { start: 0, end: 99 }
        );
        assert_eq!(
            parse_range(Some("bytes=50-5000"), 100),
            Partial { start: 50, end: 99 }
        );
        assert_eq!(parse_range(Some("bytes=100-"), 100), Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=-0"), 100), Unsatisfiable);
        for ignored in [
            "items=0-1",
            "bytes=0-1,5-6",
            "bytes=x-1",
            "bytes=9-1",
            "bytes=5",
        ] {
            assert_eq!(parse_range(Some(ignored), 100), Whole, "{ignored}");
        }
        let big = 10 * MAX_RANGE_BYTES;
        assert_eq!(
            parse_range(Some("bytes=0-"), big),
            Partial {
                start: 0,
                end: MAX_RANGE_BYTES - 1
            }
        );
    }

    #[test]
    fn mime_types_by_extension() {
        assert_eq!(mime_for("a/b/Photo.JPG"), "image/jpeg");
        assert_eq!(mime_for("talk.mp4"), "video/mp4");
        assert_eq!(mime_for("song.opus"), "audio/ogg");
        assert_eq!(mime_for("Makefile"), "application/octet-stream");
        assert!(is_tiff("scan.TIF"));
    }

    #[test]
    fn hex_dump_and_text_sniffing() {
        let dir = tempfile::tempdir().expect("tmp");
        let bin = dir.path().join("blob.dat");
        std::fs::write(&bin, [0x00, 0x41, 0xff, 0x0a]).expect("write");
        let (hex, truncated) = hex_dump(&bin).expect("hex");
        assert_eq!(
            hex,
            "00000000  00 41 ff 0a                                       |.A..|\n"
        );
        assert!(!truncated);
        assert!(!looks_like_text(&bin).expect("sniff"));
        let text = dir.path().join("Makefile");
        std::fs::write(&text, "all:\n\tcargo build — ok\n").expect("write");
        assert!(looks_like_text(&text).expect("sniff"));
        let latin1 = dir.path().join("old.cfg");
        std::fs::write(&latin1, b"caf\xe9\n").expect("write");
        assert!(!looks_like_text(&latin1).expect("sniff"));
    }

    #[test]
    fn tiff_round_trips_to_png() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("scan.tiff");
        let img = image::RgbImage::from_pixel(3, 2, image::Rgb([200, 10, 10]));
        img.save_with_format(&path, image::ImageFormat::Tiff)
            .expect("tiff");
        assert_eq!(tiff_dimensions(&path), Some((3, 2)));
        let png = tiff_to_png(&path).expect("png");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let back = image::load_from_memory(&png).expect("decode").to_rgb8();
        assert_eq!(back.dimensions(), (3, 2));
        assert_eq!(back.get_pixel(0, 0), &image::Rgb([200, 10, 10]));
        std::fs::write(&path, b"II*\0").expect("broken");
        assert!(tiff_to_png(&path).is_err());
    }
}
