//! Literature commands and the native file-picker boundary. Provider HTTP lives in
//! `core-literature`; storage in `core_storage::literature`.

use core_domain::*;
use core_storage::literature::Literature;
use std::sync::Arc;
use tauri::{AppHandle, ipc::Response};
use tauri_plugin_dialog::DialogExt;

use crate::commands::{AppStateRef, Cmd, blocking};

async fn query<T: Send + 'static>(
    state: &AppStateRef<'_>,
    f: impl FnOnce(&Literature) -> core_storage::Result<T> + Send + 'static,
) -> Cmd<T> {
    let lit = state.literature()?;
    blocking(move || Ok(f(&lit)?)).await
}

#[tauri::command]
pub async fn papers_list(
    state: AppStateRef<'_>,
    text: String,
    offset: u32,
    limit: u32,
) -> Cmd<PaperPage> {
    query(&state, move |lit| lit.list(&text, offset, limit)).await
}

#[tauri::command]
pub async fn paper_detail(state: AppStateRef<'_>, key: CiteKey) -> Cmd<PaperDetail> {
    query(&state, move |lit| lit.paper_detail(&key)).await
}

fn attach_remote(lit: &Literature, key: &CiteKey, arxiv: &str) -> Cmd<()> {
    if lit.paper_detail(key)?.pdf_status != PdfStatus::Missing {
        return Ok(());
    }
    let temp = core_literature::download_arxiv(arxiv)?;
    lit.import_pdf(temp.path(), Some(key))?;
    Ok(())
}

fn import_arxiv(
    lit: &Literature,
    paper: Paper,
    download: impl FnOnce(&Literature, &CiteKey, &str) -> Cmd<()>,
) -> Cmd<PaperImportResult> {
    let arxiv = paper
        .arxiv_id
        .clone()
        .ok_or_else(|| IpcError::new(IpcErrorCode::Network, "Missing arXiv ID"))?;
    let mut result = lit.import_metadata(paper, Vec::new())?;
    if let Some(key) = result.papers.first() {
        result.pdf_warning = download(lit, key, &arxiv).err().map(|error| error.message);
    }
    Ok(result)
}

#[tauri::command]
pub async fn paper_import(
    app: AppHandle,
    state: AppStateRef<'_>,
    source: PaperImport,
) -> Cmd<PaperImportResult> {
    let lit = state.literature()?;
    let original = Arc::clone(&lit);
    let sink = state.sink.clone();
    let result = blocking(move || {
        let out = match source {
            PaperImport::Arxiv { value } => {
                import_arxiv(&lit, core_literature::arxiv(&value)?, attach_remote)?
            }
            PaperImport::Doi { value } => {
                let (paper, refs) = core_literature::doi(&value)?;
                lit.import_metadata(paper, refs)?
            }
            PaperImport::RetryPdf { key } => {
                let arxiv = lit.paper(&key)?.arxiv_id.ok_or_else(|| {
                    IpcError::new(IpcErrorCode::InvalidInput, "This paper has no arXiv ID")
                })?;
                attach_remote(&lit, &key, &arxiv)?;
                PaperImportResult {
                    papers: vec![key],
                    reused: true,
                    pdf_warning: None,
                }
            }
            PaperImport::Bibtex | PaperImport::Pdf { .. } => {
                let (name, ext) = if matches!(source, PaperImport::Bibtex) {
                    ("BibTeX", "bib")
                } else {
                    ("PDF", "pdf")
                };
                let path = app
                    .dialog()
                    .file()
                    .set_title(format!("Import {name}"))
                    .add_filter(name, &[ext])
                    .blocking_pick_file()
                    .ok_or_else(|| IpcError::new(IpcErrorCode::Cancelled, "No file selected"))?
                    .into_path()
                    .map_err(|err| IpcError::new(IpcErrorCode::InvalidInput, err.to_string()))?;
                match source {
                    PaperImport::Pdf { key } => lit.import_pdf(&path, key.as_ref())?,
                    _ => lit.import_bibtex(&path)?,
                }
            }
        };
        Ok(out)
    })
    .await?;
    if !state
        .literature()
        .is_ok_and(|current| Arc::ptr_eq(&current, &original))
    {
        return Err(IpcError::new(IpcErrorCode::Cancelled, "Workspace changed"));
    }
    for key in &result.papers {
        sink.emit(IndexEvent::EntityChanged {
            entity: EntityRef::Paper { key: key.clone() },
        });
    }
    Ok(result)
}

#[tauri::command]
pub async fn paper_pdf_open(state: AppStateRef<'_>, key: CiteKey) -> Cmd<PdfAsset> {
    query(&state, move |lit| lit.pdf_open(&key)).await
}

/// Any workspace PDF by path; ranges and close go through `paper_pdf_range/close`.
#[tauri::command]
pub async fn files_pdf_open(state: AppStateRef<'_>, path: String) -> Cmd<PdfAsset> {
    query(&state, move |lit| lit.pdf_open_file(&path)).await
}

#[tauri::command]
pub async fn paper_pdf_range(
    state: AppStateRef<'_>,
    handle: String,
    offset: u64,
    length: u32,
) -> Cmd<Response> {
    query(&state, move |lit| {
        lit.pdf_range(&handle, offset, length).map(Response::new)
    })
    .await
}

#[tauri::command]
pub async fn paper_pdf_close(state: AppStateRef<'_>, handle: String) -> Cmd<()> {
    query(&state, move |lit| {
        lit.pdf_close(&handle);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn paper_pdf_find(
    state: AppStateRef<'_>,
    key: CiteKey,
    text: String,
) -> Cmd<Vec<PdfMatch>> {
    query(&state, move |lit| lit.pdf_find(&key, &text)).await
}

#[tauri::command]
pub async fn paper_highlights(state: AppStateRef<'_>, key: CiteKey) -> Cmd<HighlightPage> {
    query(&state, move |lit| lit.highlights(&key)).await
}

#[tauri::command]
pub async fn paper_highlight_edit(
    state: AppStateRef<'_>,
    key: CiteKey,
    revision: String,
    edit: HighlightEdit,
) -> Cmd<HighlightPage> {
    let saved = query(&state, {
        let key = key.clone();
        move |lit| lit.edit_highlight(&key, &revision, edit)
    })
    .await?;
    state.sink.emit(IndexEvent::EntityChanged {
        entity: EntityRef::Paper { key },
    });
    Ok(saved)
}

#[tauri::command]
pub async fn paper_relations(state: AppStateRef<'_>, key: CiteKey) -> Cmd<PaperRelations> {
    query(&state, move |lit| lit.relations(&key)).await
}

#[tauri::command]
pub async fn paper_relation_edit(
    state: AppStateRef<'_>,
    key: CiteKey,
    revision: String,
    relation: PaperRelation,
    remove: bool,
) -> Cmd<PaperRelations> {
    query(&state, move |lit| {
        lit.edit_relation(&key, &revision, relation, remove)
    })
    .await
}

#[tauri::command]
pub async fn citation_graph(state: AppStateRef<'_>, scope: CitationQuery) -> Cmd<CitationGraph> {
    query(&state, move |lit| lit.citation_graph(&scope)).await
}

#[tauri::command]
pub async fn sota_list(state: AppStateRef<'_>) -> Cmd<Vec<SotaSummary>> {
    query(&state, Literature::sota_list).await
}

#[tauri::command]
pub async fn sota_create(
    state: AppStateRef<'_>,
    id: String,
    name: String,
    description: Option<String>,
) -> Cmd<SotaSummary> {
    let saved = query(&state, move |lit| lit.sota_create(&id, &name, description)).await?;
    state.sink.emit(IndexEvent::EntityChanged {
        entity: EntityRef::Sota {
            matrix: saved.id.clone(),
        },
    });
    Ok(saved)
}

#[tauri::command]
pub async fn sota_page(
    state: AppStateRef<'_>,
    id: String,
    offset: u32,
    limit: u32,
    sort: Option<String>,
    descending: Option<bool>,
    paper: Option<CiteKey>,
) -> Cmd<SotaPage> {
    query(&state, move |lit| {
        lit.sota_page(
            &id,
            offset,
            limit,
            sort.as_deref(),
            descending,
            paper.as_ref(),
        )
    })
    .await
}

#[tauri::command]
pub async fn sota_edit(
    state: AppStateRef<'_>,
    id: String,
    revision: String,
    edit: SotaEdit,
) -> Cmd<String> {
    let saved = query(&state, {
        let id = id.clone();
        move |lit| lit.sota_edit(&id, &revision, edit)
    })
    .await?;
    state.sink.emit(IndexEvent::EntityChanged {
        entity: EntityRef::Sota { matrix: id },
    });
    Ok(saved)
}

#[tauri::command]
pub async fn sota_export(state: AppStateRef<'_>, id: String) -> Cmd<String> {
    query(&state, move |lit| lit.sota_latex(&id)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arxiv_pdf_failure_keeps_the_imported_metadata() {
        let folder = tempfile::tempdir().expect("workspace");
        let index = Arc::new(core_storage::Index::open(folder.path()).expect("index"));
        let lit = Literature::start(index, |_| {}).expect("literature");
        lit.finish_initial_scan();
        let paper = Paper {
            cite_key: "arxiv-fixture".parse().expect("cite key"),
            title: "Import fixture".into(),
            authors: Vec::new(),
            year: Some(2024),
            venue: None,
            doi: Some("10.1234/example".into()),
            arxiv_id: Some("2401.12345v2".into()),
            pdf_path: None,
            abstract_text: None,
            tags: Vec::new(),
            added: 0,
        };
        let mut doi_paper = paper.clone();
        doi_paper.cite_key = "doi-fixture".parse().expect("existing key");
        doi_paper.arxiv_id = None;
        let prior = lit
            .import_metadata(doi_paper, Vec::new())
            .expect("existing DOI");
        let result = import_arxiv(&lit, paper, |_, _, id| {
            assert_eq!(id, "2401.12345v2");
            Err(IpcError::new(IpcErrorCode::Network, "PDF unavailable"))
        })
        .expect("metadata imported");
        assert_eq!(result.pdf_warning.as_deref(), Some("PDF unavailable"));
        assert_eq!(result.papers, prior.papers);
        assert_eq!(
            lit.paper(&result.papers[0])
                .expect("retry source")
                .arxiv_id
                .as_deref(),
            Some("2401.12345v2")
        );
        assert_eq!(
            lit.paper_detail(&result.papers[0])
                .expect("saved")
                .pdf_status,
            PdfStatus::Missing
        );
        lit.close();
    }
}
