const WINDOWS = typeof navigator !== "undefined" && /Windows/.test(navigator.userAgent);

/**
 * URL of a workspace file on the `wsfile` protocol (Rust `file_protocol.rs`), for `<img>`,
 * `<audio>` and `<video>`. Same shape as Tauri's `convertFileSrc`: WebView2 only routes custom
 * schemes as `http://<scheme>.localhost/`.
 */
export function fileUrl(path: string): string {
  const encoded = encodeURIComponent(path);
  return WINDOWS ? `http://wsfile.localhost/${encoded}` : `wsfile://localhost/${encoded}`;
}
