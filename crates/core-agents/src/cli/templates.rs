//! CLI templates: built-ins plus `[[cli]]` entries from `.researchos/agents/cli.toml`.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};

use core_domain::{CliMode, CliTemplate, WorkspaceId};
use serde::Deserialize;

use super::{CliError, TrustStore};

/// Workspace-relative path of the custom template file.
pub const CUSTOM_TEMPLATES_PATH: &str = ".researchos/agents/cli.toml";

const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_TEMPLATES: usize = 64;
const MAX_ARGS: usize = 64;
const MAX_ARG_BYTES: usize = 4096;
/// Built-in claude gets `--mcp-config <file>` appended when the app provides one.
const CLAUDE_MCP_ARGS: [&str; 2] = ["--mcp-config", "{mcp_config}"];

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn builtin(id: &str, label: &str, terminal: &[&str], structured: Option<&[&str]>) -> CliTemplate {
    CliTemplate {
        id: id.into(),
        label: label.into(),
        terminal: strings(terminal),
        structured: structured.map(strings),
        builtin: true,
        trusted: false,
        available: false,
    }
}

/// Read-only Workspace Assistant template (Verifier mode): Claude Code in plan mode with the
/// editing and shell tools denied.
pub const CLAUDE_VERIFIER: &str = "claude-verifier";
/// Read/write Workspace Assistant template (Editor mode): edits inside the workspace allowed.
pub const CLAUDE_EDITOR: &str = "claude-editor";
/// Antigravity CLI (interactive only; the assistant types its prompt into the terminal).
pub const AGY: &str = "agy";

const CLAUDE_STRUCTURED: [&str; 6] = [
    "claude",
    "-p",
    "{prompt}",
    "--output-format",
    "stream-json",
    "--verbose",
];

fn with(base: &[&str], extra: &[&str]) -> Vec<String> {
    base.iter().chain(extra).map(|s| (*s).to_owned()).collect()
}

/// Built-in templates (`trusted`/`available` are filled by [`list_templates`]).
pub fn builtin_templates() -> Vec<CliTemplate> {
    let mut verifier = builtin(
        CLAUDE_VERIFIER,
        "Claude Code · Verifier (read-only)",
        &["claude", "--permission-mode", "plan"],
        None,
    );
    verifier.structured = Some(with(
        &CLAUDE_STRUCTURED,
        &[
            "--permission-mode",
            "plan",
            "--disallowedTools",
            "Edit Write NotebookEdit Bash",
        ],
    ));
    let mut editor = builtin(
        CLAUDE_EDITOR,
        "Claude Code · Editor",
        &["claude", "--permission-mode", "acceptEdits"],
        None,
    );
    editor.structured = Some(with(
        &CLAUDE_STRUCTURED,
        &["--permission-mode", "acceptEdits"],
    ));
    vec![
        builtin(
            "claude",
            "Claude Code",
            &["claude"],
            Some(&CLAUDE_STRUCTURED),
        ),
        verifier,
        editor,
        builtin(AGY, "Antigravity CLI", &["agy"], None),
        builtin(
            "codex",
            "Codex CLI",
            &["codex"],
            Some(&["codex", "exec", "--json", "{prompt}"]),
        ),
        builtin("aider", "Aider", &["aider"], None),
    ]
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CliFile {
    #[serde(default)]
    cli: Vec<CustomTemplate>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CustomTemplate {
    id: String,
    label: Option<String>,
    terminal: Vec<String>,
    structured: Option<Vec<String>>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
}

/// A program must be a bare name (resolved on the app's PATH) or an absolute path: a
/// workspace-relative binary could be swapped by whoever controls the workspace.
fn valid_program(p: &str) -> bool {
    if Path::new(p).is_absolute() {
        return true;
    }
    !p.is_empty() && !p.starts_with('.') && !p.contains(['/', '\\'])
}

fn check_argv(id: &str, argv: &[String]) -> Result<(), CliError> {
    let bad = |why: &str| Err(CliError::Config(format!("template {id:?}: {why}")));
    if argv.is_empty() || argv.len() > MAX_ARGS {
        return bad("argv needs 1..64 elements");
    }
    if argv
        .iter()
        .any(|a| a.len() > MAX_ARG_BYTES || a.contains('\0'))
    {
        return bad("argument too long or contains NUL");
    }
    if !valid_program(&argv[0]) {
        return bad("program must be a bare name on PATH or an absolute path");
    }
    Ok(())
}

/// Parse `.researchos/agents/cli.toml` (missing file = no custom templates).
pub fn load_custom_templates(root: &Path) -> Result<Vec<CliTemplate>, CliError> {
    let path = root.join(CUSTOM_TEMPLATES_PATH);
    let file = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut text = String::new();
    file.take(MAX_FILE_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(CliError::Config("cli.toml exceeds 256 KiB".into()));
    }
    let parsed: CliFile = toml::from_str(&text).map_err(|e| CliError::Config(e.to_string()))?;
    if parsed.cli.len() > MAX_TEMPLATES {
        return Err(CliError::Config("too many templates (max 64)".into()));
    }
    let reserved: Vec<String> = builtin_templates().into_iter().map(|t| t.id).collect();
    let mut seen = Vec::new();
    let mut out = Vec::with_capacity(parsed.cli.len());
    for t in parsed.cli {
        if !valid_id(&t.id) {
            return Err(CliError::Config(format!(
                "template id {:?} must be 1..64 of [a-z0-9_-]",
                t.id
            )));
        }
        if reserved.contains(&t.id) || seen.contains(&t.id) {
            return Err(CliError::Config(format!(
                "duplicate template id {:?}",
                t.id
            )));
        }
        check_argv(&t.id, &t.terminal)?;
        if let Some(s) = &t.structured {
            check_argv(&t.id, s)?;
        }
        seen.push(t.id.clone());
        out.push(CliTemplate {
            label: t
                .label
                .filter(|l| !l.trim().is_empty())
                .unwrap_or_else(|| t.id.clone()),
            id: t.id,
            terminal: t.terminal,
            structured: t.structured,
            builtin: false,
            trusted: false,
            available: false,
        });
    }
    Ok(out)
}

/// Resolve `program` on the app's own PATH (never the workspace env, which a cloned
/// workspace controls). On Windows `PATHEXT` shims (`.cmd`, `.bat`) are found, and `.ps1`
/// is tried last because npm installs one next to each `.cmd`.
pub fn resolve_program(program: &str) -> Option<PathBuf> {
    resolve_in(program, search_path(std::env::var_os("PATH")))
}

/// Per-user binary folders that installers (`uv tool`, `pipx`, `npm -g`, cargo, Homebrew,
/// snap) use but a desktop-launched app's PATH often lacks. Derived from the home folder.
pub fn user_bin_dirs() -> Vec<PathBuf> {
    let home =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(home) = &home {
        dirs.extend([".local/bin", ".cargo/bin", "bin", ".npm-global/bin"].map(|d| home.join(d)));
    }
    if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            dirs.push(PathBuf::from(appdata).join("npm"));
        }
    } else {
        dirs.extend(["/usr/local/bin", "/opt/homebrew/bin", "/snap/bin"].map(PathBuf::from));
    }
    dirs
}

/// The app's PATH followed by [`user_bin_dirs`] not already on it.
fn search_path(path: Option<OsString>) -> Option<OsString> {
    let mut dirs: Vec<PathBuf> = path
        .as_ref()
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    for extra in user_bin_dirs() {
        if !dirs.contains(&extra) {
            dirs.push(extra);
        }
    }
    std::env::join_paths(dirs).ok().or(path)
}

fn resolve_in(program: &str, path: Option<OsString>) -> Option<PathBuf> {
    if !valid_program(program) {
        return None;
    }
    let cwd = std::env::temp_dir();
    if let Ok(found) = which::which_in(program, path.as_ref(), &cwd) {
        return Some(found);
    }
    if cfg!(windows) && Path::new(program).extension().is_none() {
        let paths = path?;
        return std::env::split_paths(&paths)
            .map(|dir| dir.join(format!("{program}.ps1")))
            .find(|p| p.is_file());
    }
    None
}

/// Program + args for `mode` before substitution. The built-in claude templates get
/// `--mcp-config {mcp_config}` when `with_mcp` is set.
pub fn mode_argv(
    template: &CliTemplate,
    mode: CliMode,
    with_mcp: bool,
) -> Result<Vec<String>, CliError> {
    let mut argv = match mode {
        CliMode::Terminal => template.terminal.clone(),
        CliMode::Structured => template.structured.clone().ok_or_else(|| {
            CliError::Unsupported(format!("{} has no structured mode", template.label))
        })?,
    };
    if with_mcp && template.builtin && template.terminal.first().is_some_and(|p| p == "claude") {
        argv.extend(strings(&CLAUDE_MCP_ARGS));
    }
    Ok(argv)
}

/// Built-ins followed by the workspace's custom templates, with `trusted` and
/// `available` filled in.
pub fn list_templates(
    root: &Path,
    workspace: &WorkspaceId,
    env: &BTreeMap<String, String>,
    trust: &TrustStore,
) -> Result<Vec<CliTemplate>, CliError> {
    let mut all = builtin_templates();
    all.extend(load_custom_templates(root)?);
    for t in &mut all {
        t.trusted = trust.is_trusted(workspace, t, env);
        t.available = t
            .terminal
            .first()
            .is_some_and(|p| resolve_program(p).is_some());
    }
    Ok(all)
}

/// A template by id (built-in or custom), `trusted`/`available` not filled.
pub fn find_template(root: &Path, id: &str) -> Result<CliTemplate, CliError> {
    builtin_templates()
        .into_iter()
        .chain(load_custom_templates(root)?)
        .find(|t| t.id == id)
        .ok_or_else(|| CliError::UnknownTemplate(id.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_cli(root: &Path, text: &str) {
        let p = root.join(CUSTOM_TEMPLATES_PATH);
        std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
        std::fs::write(p, text).expect("write");
    }

    #[test]
    fn builtins_match_the_contract() {
        let b = builtin_templates();
        let ids: Vec<_> = b.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "claude",
                CLAUDE_VERIFIER,
                CLAUDE_EDITOR,
                AGY,
                "codex",
                "aider"
            ]
        );
        let verifier = b[1].structured.as_deref().expect("verifier");
        assert!(
            verifier
                .windows(2)
                .any(|w| w == ["--permission-mode", "plan"])
        );
        assert!(verifier.contains(&"Edit Write NotebookEdit Bash".to_owned()));
        let editor = b[2].structured.as_deref().expect("editor");
        assert!(
            editor
                .windows(2)
                .any(|w| w == ["--permission-mode", "acceptEdits"])
        );
        assert_eq!(b[3].terminal, ["agy"]);
        assert_eq!(b[3].structured, None);
        let b: Vec<_> = b
            .into_iter()
            .filter(|t| !t.id.starts_with("claude-") && t.id != AGY)
            .collect();
        assert_eq!(b[0].terminal, ["claude"]);
        assert_eq!(
            b[0].structured.as_deref().expect("structured"),
            [
                "claude",
                "-p",
                "{prompt}",
                "--output-format",
                "stream-json",
                "--verbose"
            ]
        );
        assert_eq!(
            b[1].structured.as_deref().expect("structured"),
            ["codex", "exec", "--json", "{prompt}"]
        );
        assert_eq!(b[2].structured, None);
        assert!(b.iter().all(|t| t.builtin && !t.trusted));
    }

    #[test]
    fn mcp_args_only_for_builtin_claude() {
        let all = builtin_templates();
        let s = mode_argv(&all[1], CliMode::Structured, true).expect("verifier argv");
        assert_eq!(&s[s.len() - 2..], ["--mcp-config", "{mcp_config}"]);
        let b: Vec<_> = all
            .into_iter()
            .filter(|t| !t.id.starts_with("claude-") && t.id != AGY)
            .collect();
        let t = mode_argv(&b[0], CliMode::Terminal, true).expect("argv");
        assert_eq!(t, ["claude", "--mcp-config", "{mcp_config}"]);
        let s = mode_argv(&b[0], CliMode::Structured, true).expect("argv");
        assert_eq!(&s[s.len() - 2..], ["--mcp-config", "{mcp_config}"]);
        assert_eq!(
            mode_argv(&b[0], CliMode::Terminal, false).expect("argv"),
            ["claude"]
        );
        assert_eq!(
            mode_argv(&b[1], CliMode::Terminal, true).expect("argv"),
            ["codex"]
        );
        assert!(matches!(
            mode_argv(&b[2], CliMode::Structured, false),
            Err(CliError::Unsupported(_))
        ));
    }

    #[test]
    fn custom_templates_parse_and_validate() {
        let dir = tempfile::tempdir().expect("tmp");
        assert!(load_custom_templates(dir.path()).expect("none").is_empty());
        write_cli(
            dir.path(),
            r#"
[[cli]]
id = "gemini"
label = "Gemini CLI"
terminal = ["gemini"]
structured = ["gemini", "-p", "{prompt}"]

[[cli]]
id = "local-llm"
terminal = ["llm", "chat"]
"#,
        );
        let t = load_custom_templates(dir.path()).expect("parse");
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].label, "Gemini CLI");
        assert_eq!(t[1].label, "local-llm");
        assert!(!t[0].builtin);
        assert_eq!(
            find_template(dir.path(), "gemini").expect("find").id,
            "gemini"
        );
        assert_eq!(
            find_template(dir.path(), "codex").expect("find").id,
            "codex"
        );
        assert!(matches!(
            find_template(dir.path(), "nope"),
            Err(CliError::UnknownTemplate(_))
        ));

        for bad in [
            "[[cli]]\nid = \"claude\"\nterminal = [\"x\"]\n",
            "[[cli]]\nid = \"Bad Id\"\nterminal = [\"x\"]\n",
            "[[cli]]\nid = \"rel\"\nterminal = [\"./bin/evil\"]\n",
            "[[cli]]\nid = \"rel2\"\nterminal = [\"tools/evil\"]\n",
            "[[cli]]\nid = \"empty\"\nterminal = []\n",
            "[[cli]]\nid = \"x\"\nterminal = [\"a\"]\nshell = true\n",
            "[[cli]]\nid = \"x\"\nterminal = [\"a\"]\n[[cli]]\nid = \"x\"\nterminal = [\"b\"]\n",
        ] {
            write_cli(dir.path(), bad);
            assert!(
                matches!(load_custom_templates(dir.path()), Err(CliError::Config(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn resolves_programs_on_path_only() {
        let dir = tempfile::tempdir().expect("tmp");
        let name = if cfg!(windows) {
            "fake-agent.cmd"
        } else {
            "fake-agent"
        };
        std::fs::write(dir.path().join(name), "echo hi").expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                dir.path().join(name),
                std::fs::Permissions::from_mode(0o755),
            )
            .expect("chmod");
        }
        let path = Some(dir.path().as_os_str().to_owned());
        let found = resolve_in("fake-agent", path.clone()).expect("found");
        assert!(found.ends_with(name), "{found:?}");
        assert_eq!(resolve_in("missing-agent-xyz", path.clone()), None);
        assert_eq!(resolve_in("./fake-agent", path.clone()), None);
        if cfg!(windows) {
            std::fs::write(dir.path().join("ps-agent.ps1"), "echo hi").expect("write");
            let ps = resolve_in("ps-agent", path).expect("ps1");
            assert!(ps.ends_with("ps-agent.ps1"));
            assert!(resolve_program("cmd").is_some());
        } else {
            assert!(resolve_program("sh").is_some());
        }
    }

    #[test]
    fn listing_fills_trust_and_availability() {
        let dir = tempfile::tempdir().expect("tmp");
        let store = TrustStore::load(&dir.path().join("trust.json")).expect("store");
        let ws: WorkspaceId = "thesis-1".parse().expect("id");
        let shell = if cfg!(windows) { "cmd" } else { "sh" };
        write_cli(
            dir.path(),
            &format!("[[cli]]\nid = \"shell\"\nterminal = [\"{shell}\"]\n"),
        );
        let env = BTreeMap::new();
        let custom = find_template(dir.path(), "shell").expect("custom");
        store.trust(&ws, &custom, &env).expect("trust");
        let all = list_templates(dir.path(), &ws, &env, &store).expect("list");
        assert_eq!(all.len(), builtin_templates().len() + 1);
        let shell_t = all.iter().find(|t| t.id == "shell").expect("shell");
        assert!(shell_t.trusted && shell_t.available);
        assert!(!all[0].trusted);
    }
}
