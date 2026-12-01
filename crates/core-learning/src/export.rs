use crate::{Learning, Result, checked_existing, invalid, io_error};
use core_domain::{ExportProgress, ExportReceipt, IpcError, IpcErrorCode, StudyExport};
use serde::Serialize;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct GitState {
    sha: Option<String>,
    dirty: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Source {
    path: String,
    bytes: u64,
    blake3: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    version: u32,
    created_ms: i64,
    git: GitState,
    generated: [&'static str; 2],
    sources: Vec<Source>,
    /// Workspace files left out because `denyPaths` forbids sharing them.
    excluded: Vec<String>,
}

/// Predicate over workspace-relative `/` paths: true when `agentRules.denyPaths` (workspace
/// and app-level) forbids the path.
pub type DenyFn<'a> = &'a dyn Fn(&str) -> bool;

const NO_GIT: GitState = GitState {
    sha: None,
    dirty: None,
};

/// Git state of the repository whose work tree IS the workspace root. A repository that only
/// contains the workspace (a parent folder) is ignored, and any Git error yields "no Git
/// state": a capsule export never fails because of Git.
fn git_state(root: &Path) -> GitState {
    git_state_inner(root).unwrap_or(NO_GIT)
}

fn git_state_inner(root: &Path) -> std::result::Result<GitState, git2::Error> {
    let repo = git2::Repository::open_ext(
        root,
        git2::RepositoryOpenFlags::NO_SEARCH,
        std::iter::empty::<&std::ffi::OsStr>(),
    )?;
    let is_root = repo
        .workdir()
        .and_then(|workdir| workdir.canonicalize().ok())
        .zip(root.canonicalize().ok())
        .is_some_and(|(workdir, root)| workdir == root);
    if !is_root {
        return Ok(NO_GIT);
    }
    let sha = match repo.head() {
        Ok(head) => Some(head.peel_to_commit()?.id().to_string()),
        Err(e)
            if matches!(
                e.code(),
                git2::ErrorCode::UnbornBranch | git2::ErrorCode::NotFound
            ) =>
        {
            None
        }
        Err(e) => return Err(e),
    };
    let mut options = git2::StatusOptions::new();
    options.include_untracked(true).include_ignored(false);
    let dirty = !repo.statuses(Some(&mut options))?.is_empty();
    Ok(GitState {
        sha,
        dirty: Some(dirty),
    })
}

fn source_file(section: &str, path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    match section {
        "hypotheses" => ext == "md",
        "experiments" => {
            matches!(
                ext.as_str(),
                "csv" | "tsv" | "jsonl" | "ndjson" | "parquet" | "pq"
            ) || name == "meta.json"
                || name.ends_with(".meta.json")
        }
        "library" => ext == "bib",
        "sota" => ext == "json",
        "courses" => name == "concepts.yaml",
        _ => false,
    }
}

fn archive_name(root: &Path, file: &Path) -> Result<String> {
    let path = file
        .strip_prefix(root)
        .map_err(|_| invalid("Source leaves the workspace"))?;
    let mut parts = Vec::new();
    for component in path.components() {
        let part = component
            .as_os_str()
            .to_str()
            .ok_or_else(|| invalid("Source path must be UTF-8"))?;
        if part.starts_with('.') || part.contains(['\\', ':']) || part.chars().any(char::is_control)
        {
            return Err(invalid(format!(
                "Unsupported source path {}",
                path.display()
            )));
        }
        parts.push(part);
    }
    Ok(format!("workspace/{}", parts.join("/")))
}

fn latex_text(output: &mut impl Write, text: &str) -> std::io::Result<()> {
    for c in text.chars() {
        let escaped = match c {
            '\\' => "\\textbackslash{}",
            '{' => "\\{",
            '}' => "\\}",
            '&' => "\\&",
            '%' => "\\%",
            '#' => "\\#",
            '_' => "\\_",
            '$' => "\\$",
            '^' => "\\textasciicircum{}",
            '~' => "\\textasciitilde{}",
            '\n' => "\n\\par ",
            '\r' => "",
            c if c.is_control() => " ",
            _ => {
                let mut bytes = [0; 4];
                output.write_all(c.encode_utf8(&mut bytes).as_bytes())?;
                continue;
            }
        };
        output.write_all(escaped.as_bytes())?;
    }
    Ok(())
}

impl Learning {
    fn write_latex(&self, out: &mut impl Write, deny: DenyFn<'_>) -> Result<()> {
        out.write_all(b"\\documentclass{article}\n\\usepackage{fontspec}\n\\begin{document}\n\\section*{Study cards}\n").map_err(io_error)?;
        let mut after = String::new();
        loop {
            self.check_open()?;
            let batch = self.index.study_card_batch(&after)?;
            let Some(last) = batch.last() else { break };
            for card in &batch {
                if deny(&format!("{}.md", card.note_id)) {
                    continue;
                }
                out.write_all(b"\\subsection*{").map_err(io_error)?;
                latex_text(out, &card.front).map_err(io_error)?;
                out.write_all(b"}\n").map_err(io_error)?;
                latex_text(out, &card.back).map_err(io_error)?;
                out.write_all(b"\n\\par\\smallskip\n\\textit{Source: ")
                    .map_err(io_error)?;
                latex_text(out, &format!("{} (line {})", card.note_title, card.line))
                    .map_err(io_error)?;
                out.write_all(b"}\n").map_err(io_error)?;
            }
            after.clone_from(&last.id);
        }
        out.write_all(b"\\end{document}\n").map_err(io_error)
    }

    fn write_bibtex(&self, out: &mut impl Write) -> Result<()> {
        let mut after = String::new();
        loop {
            self.check_open()?;
            let batch = self.index.bibliography_batch(&after)?;
            let Some(last) = batch.last() else { break };
            for paper in &batch {
                out.write_all(core_parse::format_bibtex(paper).as_bytes())
                    .map_err(io_error)?;
                out.write_all(b"\n").map_err(io_error)?;
            }
            after = last.cite_key.to_string();
        }
        Ok(())
    }

    /// Files to archive, plus the workspace-relative paths dropped by `deny`.
    fn sources(&self, root: &Path, deny: DenyFn<'_>) -> Result<(Vec<PathBuf>, Vec<String>)> {
        let mut paths = Vec::new();
        for note in self.index.list_notes()? {
            let path = root.join(&note.path);
            if note.path.split('/').any(|part| part.starts_with('.')) {
                continue;
            }
            if let Some(actual) = checked_existing(root, &path)?
                && actual == path
                && actual.is_file()
            {
                paths.push(path);
            }
        }
        for section in ["hypotheses", "experiments", "library", "sota", "courses"] {
            self.check_open()?;
            let folder = root.join(section);
            if !folder.is_dir() || folder.symlink_metadata().map_err(io_error)?.is_symlink() {
                continue;
            }
            for entry in WalkDir::new(&folder).into_iter().filter_entry(|entry| {
                !entry.file_name().to_string_lossy().starts_with('.')
                    && !(section == "library"
                        && entry.file_type().is_dir()
                        && entry.file_name() == "pdf")
            }) {
                let entry = entry.map_err(io_error)?;
                if entry.file_type().is_file() && source_file(section, entry.path()) {
                    paths.push(entry.into_path());
                }
            }
        }
        paths.sort();
        paths.dedup();
        let mut excluded = Vec::new();
        paths.retain(|path| {
            let relative = path
                .strip_prefix(root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let denied = deny(&relative);
            if denied {
                excluded.push(relative);
            }
            !denied
        });
        Ok((paths, excluded))
    }

    fn capsule(
        &self,
        destination: &Path,
        deny: DenyFn<'_>,
        progress: &impl Fn(ExportProgress),
    ) -> Result<(tempfile::NamedTempFile, u32, Option<String>)> {
        let root = self.root.canonicalize().map_err(io_error)?;
        let git = git_state(&root);
        let (sources, excluded) = self.sources(&root, deny)?;
        // Creating a temporary file inside the worktree would change Git's status.
        let mut output = tempfile::NamedTempFile::new_in(destination).map_err(io_error)?;
        let mut manifest = Manifest {
            version: 1,
            created_ms: core_storage::now_ms(),
            git,
            generated: ["study.tex", "references.bib"],
            sources: Vec::new(),
            excluded,
        };
        let mut zip = ZipWriter::new(output.as_file_mut());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut buffer = vec![0_u8; 128 * 1024];
        for path in sources {
            self.check_open()?;
            // Check again before opening in case a parent changed during enumeration.
            if checked_existing(&root, &path)?.as_ref() != Some(&path) {
                return Err(invalid(format!(
                    "Source changed while exporting: {}",
                    path.display()
                )));
            }
            let name = archive_name(&root, &path)?;
            progress(ExportProgress {
                files: manifest.sources.len() as u32,
                current: name.clone(),
            });
            let mut file = File::open(path).map_err(io_error)?;
            let meta = file.metadata().map_err(io_error)?;
            let size = meta.len();
            if !meta.is_file() {
                return Err(invalid(format!("Source is not a regular file: {name}")));
            }
            zip.start_file(&name, options.large_file(size >= u64::from(u32::MAX)))
                .map_err(io_error)?;
            let mut hash = blake3::Hasher::new();
            let mut bytes = 0;
            loop {
                self.check_open()?;
                let n = file.read(&mut buffer).map_err(io_error)?;
                if n == 0 {
                    break;
                }
                bytes += n as u64;
                hash.update(&buffer[..n]);
                zip.write_all(&buffer[..n]).map_err(io_error)?;
            }
            let final_meta = file.metadata().map_err(io_error)?;
            if bytes != size || meta.modified().ok() != final_meta.modified().ok() {
                return Err(IpcError::new(
                    IpcErrorCode::Conflict,
                    format!("Source changed while exporting: {name}"),
                ));
            }
            manifest.sources.push(Source {
                path: name,
                bytes,
                blake3: hash.finalize().to_hex().to_string(),
            });
        }
        zip.start_file("study.tex", options).map_err(io_error)?;
        self.write_latex(&mut zip, deny)?;
        zip.start_file("references.bib", options)
            .map_err(io_error)?;
        self.write_bibtex(&mut zip)?;
        if manifest.git.sha != git_state(&root).sha {
            return Err(IpcError::new(
                IpcErrorCode::Conflict,
                "Git HEAD changed while exporting",
            ));
        }
        zip.start_file("manifest.json", options).map_err(io_error)?;
        serde_json::to_writer_pretty(&mut zip, &manifest).map_err(io_error)?;
        zip.finish().map_err(io_error)?;
        Ok((output, manifest.sources.len() as u32 + 3, manifest.git.sha))
    }

    /// Writes an export to `path`. `deny` carries `agentRules.denyPaths`: denied notes'
    /// cards, and denied capsule sources (listed under `excluded` in the manifest), are left
    /// out.
    pub fn export(
        &self,
        kind: StudyExport,
        path: &Path,
        deny: DenyFn<'_>,
        progress: impl Fn(ExportProgress),
    ) -> Result<ExportReceipt> {
        self.check_open()?;
        let parent = path
            .parent()
            .filter(|parent| path.is_absolute() && parent.is_dir())
            .ok_or_else(|| invalid("Choose an existing destination folder"))?;
        let (temporary, files, git_sha) = match kind {
            StudyExport::Capsule => self.capsule(parent, deny, &progress)?,
            StudyExport::Latex | StudyExport::Bibtex => {
                let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(io_error)?;
                let mut out = BufWriter::new(temporary.as_file_mut());
                match kind {
                    StudyExport::Latex => self.write_latex(&mut out, deny)?,
                    StudyExport::Bibtex => self.write_bibtex(&mut out)?,
                    StudyExport::Capsule => unreachable!(),
                }
                out.flush().map_err(io_error)?;
                drop(out);
                (temporary, 1, None)
            }
        };
        temporary.as_file().sync_all().map_err(io_error)?;
        self.check_open()?;
        temporary.persist_noclobber(path).map_err(|error| {
            if error.error.kind() == std::io::ErrorKind::AlreadyExists {
                IpcError::new(
                    IpcErrorCode::Conflict,
                    "The destination already exists. Choose a new filename.",
                )
            } else {
                io_error(error)
            }
        })?;
        Ok(ExportReceipt {
            path: path.to_string_lossy().into_owned(),
            files,
            git_sha,
        })
    }
}
