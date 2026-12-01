//! `wsfile://` - serves files of the active workspace to the WebView so images of any size
//! render natively in `<img>` without base64 over IPC. (WebKitGTK refuses custom schemes as
//! media sources, so audio/video are not routed here.) The URL
//! path is the percent-encoded workspace-relative path (`convertFileSrc(path, "wsfile")`).
//! Resolution is `Index::raw_file` (no `..`, links or `.researchos`); ranges are capped at
//! `raw::MAX_RANGE_BYTES` per response.

use std::sync::Arc;

use core_storage::StorageError;
use core_storage::raw::{self, RangeRequest};
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{AppHandle, Manager, Runtime, UriSchemeContext, UriSchemeResponder};

use crate::state::AppState;

pub const SCHEME: &str = "wsfile";

/// Anything navigated to directly (e.g. an SVG) gets no script, network or form access.
const SANDBOX_CSP: &str = "default-src 'none'; img-src data:; style-src 'unsafe-inline'; sandbox";

pub fn handle<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let app = ctx.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || responder.respond(serve(&app, &request)));
}

fn serve<R: Runtime>(app: &AppHandle<R>, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some(rel) = decode_path(request.uri().path()) else {
        return status(StatusCode::BAD_REQUEST, "malformed path");
    };
    let Some(index) = app
        .try_state::<Arc<AppState>>()
        .and_then(|state| state.index().ok())
    else {
        return status(StatusCode::NOT_FOUND, "no workspace is open");
    };
    let file = match index.raw_file(&rel) {
        Ok(file) => file,
        Err(error) => return storage_error(&error),
    };
    let head = request.method() == tauri::http::Method::HEAD;
    if file.transcode_tiff {
        return match raw::tiff_to_png(&file.abs) {
            Ok(png) => base(file.mime, png.len() as u64)
                .status(StatusCode::OK)
                .body(if head { Vec::new() } else { png })
                .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR, "response")),
            Err(error) => storage_error(&error),
        };
    }
    let range = request
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok());
    let (code, start, len, content_range) = match raw::parse_range(range, file.size) {
        RangeRequest::Whole => {
            if file.size > raw::MAX_WHOLE_BYTES {
                return status(StatusCode::PAYLOAD_TOO_LARGE, "request a byte range");
            }
            (StatusCode::OK, 0, file.size, None)
        }
        RangeRequest::Partial { start, end } => (
            StatusCode::PARTIAL_CONTENT,
            start,
            end - start + 1,
            Some(format!("bytes {start}-{end}/{}", file.size)),
        ),
        RangeRequest::Unsatisfiable => {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{}", file.size))
                .body(Vec::new())
                .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR, "response"));
        }
    };
    let body = if head {
        Vec::new()
    } else {
        match raw::read_bytes(&file.abs, start, len) {
            Ok(bytes) => bytes,
            Err(error) => return storage_error(&error.into()),
        }
    };
    let mut builder = base(file.mime, len).status(code);
    if let Some(content_range) = content_range {
        builder = builder.header(header::CONTENT_RANGE, content_range);
    }
    builder
        .body(body)
        .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR, "response"))
}

fn base(mime: &str, len: u64) -> tauri::http::response::Builder {
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, len)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CONTENT_SECURITY_POLICY, SANDBOX_CSP)
}

fn status(code: StatusCode, message: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(code)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(message.as_bytes().to_vec())
        .unwrap_or_default()
}

fn storage_error(error: &StorageError) -> Response<Vec<u8>> {
    let code = match error {
        StorageError::NotFound(_) => StatusCode::NOT_FOUND,
        StorageError::Invalid(_) => StatusCode::FORBIDDEN,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    status(code, &error.to_string())
}

/// `/a%2Fb%20c.png` -> `a/b c.png`. `None` for bad escapes or non-UTF-8.
fn decode_path(path: &str) -> Option<String> {
    let encoded = path.strip_prefix('/').unwrap_or(path).as_bytes();
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut i = 0;
    while i < encoded.len() {
        if encoded[i] == b'%' {
            let hex = std::str::from_utf8(encoded.get(i + 1..i + 3)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            bytes.push(encoded[i]);
            i += 1;
        }
    }
    let decoded = String::from_utf8(bytes).ok()?;
    (!decoded.is_empty()).then_some(decoded)
}

#[cfg(test)]
mod tests {
    use super::decode_path;

    #[test]
    fn paths_are_percent_decoded() {
        assert_eq!(
            decode_path("/courses%2Fweek%201%2Fsl%C3%AFdes.pdf").as_deref(),
            Some("courses/week 1/slïdes.pdf")
        );
        assert_eq!(decode_path("/img/a.png").as_deref(), Some("img/a.png"));
        for bad in ["/", "", "/%zz", "/%4", "/%ff%fe"] {
            assert_eq!(decode_path(bad), None, "{bad:?}");
        }
    }
}
