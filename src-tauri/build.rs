// App commands get generated `allow-<command>` permissions; only the ones listed in
// capabilities/default.json are callable from the WebView (least privilege).
fn main() {
    let attrs =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            "app_ready",
            "commands_register",
            "index_status",
            "note_read",
            "notes_list",
            "search_query",
            "workspace_create",
            "workspace_current",
            "workspace_events",
            "workspace_forget",
            "workspace_list",
            "workspace_open",
            "complete_links",
            "graph_query",
            "links_backlinks",
            "links_unlinked",
            "note_create",
            "note_resolve",
            "note_write",
            "hypotheses_list",
            "hypothesis_create",
            "hypothesis_read",
            "lab_diff",
            "lab_export_table",
            "lab_run",
            "lab_runs",
            "lab_series",
            "papers_list",
            "paper_detail",
            "paper_import",
            "paper_pdf_open",
            "paper_pdf_range",
            "paper_pdf_close",
            "paper_pdf_find",
            "paper_highlights",
            "paper_highlight_edit",
            "paper_relations",
            "paper_relation_edit",
            "citation_graph",
            "sota_list",
            "sota_create",
            "sota_page",
            "sota_edit",
            "sota_export",
        ]));
    if let Err(e) = tauri_build::try_build(attrs) {
        panic!("tauri build failed: {e:#}");
    }
}
