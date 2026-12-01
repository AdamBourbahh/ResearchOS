//! Placeholder substitution and launch plans.
//!
//! Substitution is per argv element: `{prompt}`, `{cwd}` and `{mcp_config}` are replaced
//! inside one element and never split or joined into a shell command line. Programs are
//! started directly (`CreateProcess` / `execve`) with an absolute, pre-resolved path.
//!
//! Windows script shims (`.cmd`/`.bat`, e.g. npm-installed CLIs) can only run through
//! `cmd.exe`, which re-parses its command line, so for them:
//! * the prompt is **never** put on the command line: an element that is exactly
//!   `{prompt}` is dropped and the prompt is written to the child's stdin (Claude Code
//!   `-p` and `codex exec` read the prompt from stdin when it is not an argument); a
//!   `{prompt}` embedded in a larger element is refused;
//! * the remaining arguments go into a temporary `.cmd` launcher, each one double-quoted
//!   (`&|<>^()` are literal inside quotes), `%` doubled (the batch-file escape), and
//!   arguments containing `"`, CR, LF or NUL are refused ([`batch_quote`]);
//! * `cmd.exe` runs with `/d` (no AutoRun) and `/v:off` (no `!var!` expansion).
//!
//! `.ps1` shims run through `powershell -File`, which binds arguments as literal strings;
//! the prompt still goes through stdin. Shells themselves (`cmd.exe`, PowerShell, `sh`,
//! `bash`, ...) are refused as the program of a template that receives `{prompt}`: they
//! would evaluate it.

use std::path::{Path, PathBuf};

use super::CliError;

/// Values substituted into a template's argv.
#[derive(Debug, Clone, Copy)]
pub struct SpawnVars<'a> {
    /// Structured mode only.
    pub prompt: Option<&'a str>,
    /// Workspace root.
    pub cwd: &'a Path,
    pub mcp_config: Option<&'a Path>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramKind {
    /// A native executable started directly.
    Direct,
    /// `.cmd` / `.bat`, started through a generated launcher and `cmd.exe`.
    Batch,
    /// `.ps1`, started with `powershell -File`.
    PowerShell,
}

impl ProgramKind {
    pub fn of(path: &Path) -> Self {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        match ext.as_deref() {
            Some("cmd" | "bat") => Self::Batch,
            Some("ps1") => Self::PowerShell,
            _ => Self::Direct,
        }
    }
}

/// Interpreters used for script shims.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interpreters {
    pub cmd: PathBuf,
    pub powershell: PathBuf,
}

impl Interpreters {
    /// `%ComSpec%` and `powershell.exe` from the system directory (falling back to PATH).
    pub fn detect() -> Self {
        let system = std::env::var_os("SystemRoot")
            .map(|r| PathBuf::from(r).join("System32"))
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32"));
        let cmd = std::env::var_os("ComSpec")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| system.join("cmd.exe"));
        let ps = system
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        let powershell = if ps.is_file() {
            ps
        } else {
            which::which("powershell").unwrap_or(ps)
        };
        Self { cmd, powershell }
    }
}

/// How to start one CLI process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandPlan {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Written to the child's stdin, which is then closed.
    pub stdin: Option<String>,
    /// Contents of a temporary `.cmd` launcher; its path is appended to `args` at spawn.
    pub script: Option<String>,
}

/// Quote one argument for a line of a `.cmd` launcher (see the module docs).
pub fn batch_quote(arg: &str) -> Result<String, CliError> {
    if arg.contains(['"', '\r', '\n', '\0']) {
        return Err(CliError::UnsafeArgument(format!(
            "{arg:?} contains a quote or line break and cannot be passed to a .cmd/.bat shim"
        )));
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    out.push_str(&arg.replace('%', "%%"));
    // MSVC argv rules: backslashes before the closing quote must be doubled.
    let trailing = arg.len() - arg.trim_end_matches('\\').len();
    out.extend(std::iter::repeat_n('\\', trailing));
    out.push('"');
    Ok(out)
}

fn is_shell(program: &Path) -> bool {
    let stem = program
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase());
    matches!(
        stem.as_deref(),
        Some(
            "cmd"
                | "powershell"
                | "pwsh"
                | "sh"
                | "bash"
                | "dash"
                | "zsh"
                | "ksh"
                | "mksh"
                | "fish"
                | "csh"
                | "tcsh"
                | "busybox"
        )
    )
}

fn path_str(p: &Path) -> Result<&str, CliError> {
    p.to_str()
        .ok_or_else(|| CliError::UnsafeArgument(format!("{p:?} is not valid UTF-8")))
}

/// Build the launch plan for `argv` (template elements; `argv[0]` is replaced by the
/// already-resolved absolute `program`).
pub fn plan_command(
    program: &Path,
    argv: &[String],
    vars: &SpawnVars,
    interpreters: &Interpreters,
) -> Result<CommandPlan, CliError> {
    let kind = ProgramKind::of(program);
    let cwd = path_str(vars.cwd)?;
    let mcp = vars.mcp_config.map(path_str).transpose()?;
    let mut args = Vec::with_capacity(argv.len());
    let mut stdin = None;
    for raw in argv.iter().skip(1) {
        let has_prompt = raw.contains("{prompt}");
        if has_prompt {
            let prompt = vars.prompt.ok_or_else(|| {
                CliError::Unsupported("this command needs a prompt (structured mode)".into())
            })?;
            if kind == ProgramKind::Direct && is_shell(program) {
                return Err(CliError::UnsafeArgument(
                    "a shell would evaluate {prompt}; call the CLI directly".into(),
                ));
            }
            if kind != ProgramKind::Direct {
                if raw != "{prompt}" || stdin.is_some() {
                    return Err(CliError::UnsafeArgument(
                        "script shims only accept {prompt} as a whole, single argument \
                         (it is passed on stdin)"
                            .into(),
                    ));
                }
                stdin = Some(prompt.to_owned());
                continue;
            }
        }
        let mut value = raw.replace("{cwd}", cwd);
        if value.contains("{mcp_config}") {
            let mcp = mcp.ok_or_else(|| {
                CliError::Unsupported("this command needs an MCP config file".into())
            })?;
            value = value.replace("{mcp_config}", mcp);
        }
        if has_prompt && let Some(prompt) = vars.prompt {
            // Substituted last so a prompt containing "{cwd}" stays literal.
            value = value.replace("{prompt}", prompt);
        }
        args.push(value);
    }
    match kind {
        ProgramKind::Direct => Ok(CommandPlan {
            program: program.to_owned(),
            args,
            stdin: None,
            script: None,
        }),
        ProgramKind::Batch => {
            let mut line = String::from("@");
            line.push_str(&batch_quote(path_str(program)?)?);
            for a in &args {
                line.push(' ');
                line.push_str(&batch_quote(a)?);
            }
            line.push_str("\r\n");
            Ok(CommandPlan {
                program: interpreters.cmd.clone(),
                args: ["/d", "/v:off", "/c"].map(String::from).to_vec(),
                stdin,
                script: Some(line),
            })
        }
        ProgramKind::PowerShell => {
            let mut ps_args: Vec<String> = [
                "-NoLogo",
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ]
            .map(String::from)
            .to_vec();
            ps_args.push(path_str(program)?.to_owned());
            ps_args.extend(args);
            Ok(CommandPlan {
                program: interpreters.powershell.clone(),
                args: ps_args,
                stdin,
                script: None,
            })
        }
    }
}

/// Reject launcher paths `cmd.exe /c` would not run verbatim.
pub(crate) fn check_launcher_path(p: &Path) -> Result<(), CliError> {
    let s = path_str(p)?;
    if s.contains(['&', '<', '>', '(', ')', '@', '^', '|', '%', '!', '"']) {
        return Err(CliError::Unsupported(format!(
            "temporary directory {s:?} contains characters cmd.exe would interpret"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interp() -> Interpreters {
        Interpreters {
            cmd: PathBuf::from(r"C:\Windows\System32\cmd.exe"),
            powershell: PathBuf::from(r"C:\ps\powershell.exe"),
        }
    }

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    const INJECTION: &str = "\"& calc &\"";

    #[test]
    fn program_kinds() {
        assert_eq!(
            ProgramKind::of(Path::new("a/claude.CMD")),
            ProgramKind::Batch
        );
        assert_eq!(ProgramKind::of(Path::new("x.bat")), ProgramKind::Batch);
        assert_eq!(ProgramKind::of(Path::new("x.ps1")), ProgramKind::PowerShell);
        assert_eq!(
            ProgramKind::of(Path::new("/usr/bin/claude")),
            ProgramKind::Direct
        );
        assert_eq!(ProgramKind::of(Path::new("codex.exe")), ProgramKind::Direct);
    }

    #[test]
    fn batch_quoting() {
        assert_eq!(batch_quote("& calc &").expect("q"), "\"& calc &\"");
        assert_eq!(batch_quote("a|b>c<d^e").expect("q"), "\"a|b>c<d^e\"");
        assert_eq!(batch_quote("100%PATH%").expect("q"), "\"100%%PATH%%\"");
        assert_eq!(batch_quote(r"C:\dir\").expect("q"), r#""C:\dir\\""#);
        assert_eq!(batch_quote("").expect("q"), "\"\"");
        for bad in [INJECTION, "a\nb", "a\rb", "a\0b"] {
            assert!(matches!(batch_quote(bad), Err(CliError::UnsafeArgument(_))));
        }
    }

    #[test]
    fn direct_prompt_is_one_argument() {
        let root = Path::new("/ws");
        let vars = SpawnVars {
            prompt: Some(INJECTION),
            cwd: root,
            mcp_config: Some(Path::new("/app/mcp.json")),
        };
        let plan = plan_command(
            Path::new("/usr/bin/claude"),
            &argv(&[
                "claude",
                "-p",
                "{prompt}",
                "--mcp-config",
                "{mcp_config}",
                "--dir={cwd}",
            ]),
            &vars,
            &interp(),
        )
        .expect("plan");
        assert_eq!(plan.program, Path::new("/usr/bin/claude"));
        assert_eq!(
            plan.args,
            [
                "-p",
                INJECTION,
                "--mcp-config",
                "/app/mcp.json",
                "--dir=/ws"
            ]
        );
        assert_eq!(plan.stdin, None);
        assert_eq!(plan.script, None);
    }

    #[test]
    fn prompt_placeholders_inside_the_prompt_stay_literal() {
        let vars = SpawnVars {
            prompt: Some("use {cwd} and {mcp_config}"),
            cwd: Path::new("/ws"),
            mcp_config: None,
        };
        let plan = plan_command(
            Path::new("/bin/codex"),
            &argv(&["codex", "exec", "{prompt}"]),
            &vars,
            &interp(),
        )
        .expect("plan");
        assert_eq!(plan.args, ["exec", "use {cwd} and {mcp_config}"]);
    }

    #[test]
    fn batch_shim_gets_prompt_on_stdin_never_on_the_command_line() {
        let vars = SpawnVars {
            prompt: Some(INJECTION),
            cwd: Path::new(r"C:\R&D ws"),
            mcp_config: Some(Path::new(r"C:\app data\mcp 100%.json")),
        };
        let plan = plan_command(
            Path::new(r"C:\npm\claude.cmd"),
            &argv(&[
                "claude",
                "-p",
                "{prompt}",
                "--output-format",
                "stream-json",
                "--mcp-config",
                "{mcp_config}",
                "--add-dir",
                "{cwd}",
            ]),
            &vars,
            &interp(),
        )
        .expect("plan");
        assert_eq!(plan.program, interp().cmd);
        assert_eq!(plan.args, ["/d", "/v:off", "/c"]);
        assert_eq!(plan.stdin.as_deref(), Some(INJECTION));
        let script = plan.script.expect("script");
        assert!(!script.contains("calc"), "{script}");
        assert_eq!(
            script,
            "@\"C:\\npm\\claude.cmd\" \"-p\" \"--output-format\" \"stream-json\" \
             \"--mcp-config\" \"C:\\app data\\mcp 100%%.json\" \"--add-dir\" \"C:\\R&D ws\"\r\n"
        );
    }

    #[test]
    fn shims_refuse_embedded_or_repeated_prompts() {
        let vars = SpawnVars {
            prompt: Some("hi"),
            cwd: Path::new("C:/ws"),
            mcp_config: None,
        };
        for args in [
            argv(&["x", "--message={prompt}"]),
            argv(&["x", "{prompt}", "{prompt}"]),
        ] {
            assert!(matches!(
                plan_command(Path::new("C:/x.cmd"), &args, &vars, &interp()),
                Err(CliError::UnsafeArgument(_))
            ));
        }
    }

    #[test]
    fn shells_never_receive_prompts() {
        let vars = SpawnVars {
            prompt: Some("& calc"),
            cwd: Path::new("C:/ws"),
            mcp_config: None,
        };
        #[cfg(windows)]
        let shells = [r"C:\Windows\System32\cmd.exe", r"C:\x\pwsh.exe"];
        #[cfg(not(windows))]
        let shells = ["/bin/sh", "/usr/bin/bash", "/usr/bin/zsh", "/opt/pwsh/pwsh"];
        for shell in shells {
            assert!(matches!(
                plan_command(
                    Path::new(shell),
                    &argv(&["sh", "-c", "echo {prompt}"]),
                    &vars,
                    &interp()
                ),
                Err(CliError::UnsafeArgument(_))
            ));
        }
    }

    #[test]
    fn powershell_shim_plan() {
        let vars = SpawnVars {
            prompt: Some(INJECTION),
            cwd: Path::new("C:/ws"),
            mcp_config: None,
        };
        let plan = plan_command(
            Path::new(r"C:\npm\codex.ps1"),
            &argv(&["codex", "exec", "--json", "{prompt}"]),
            &vars,
            &interp(),
        )
        .expect("plan");
        assert_eq!(plan.program, interp().powershell);
        assert_eq!(
            plan.args,
            [
                "-NoLogo",
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                r"C:\npm\codex.ps1",
                "exec",
                "--json"
            ]
        );
        assert_eq!(plan.stdin.as_deref(), Some(INJECTION));
    }

    #[test]
    fn missing_values_are_errors() {
        let vars = SpawnVars {
            prompt: None,
            cwd: Path::new("/ws"),
            mcp_config: None,
        };
        for a in [
            argv(&["c", "{prompt}"]),
            argv(&["c", "--mcp-config", "{mcp_config}"]),
        ] {
            assert!(matches!(
                plan_command(Path::new("/bin/c"), &a, &vars, &interp()),
                Err(CliError::Unsupported(_))
            ));
        }
        let q = batch_quote("x").expect("q");
        assert_eq!(q, "\"x\"");
    }

    #[test]
    fn launcher_paths_and_interpreters() {
        assert!(check_launcher_path(Path::new(r"C:\Users\A B\Temp\l.cmd")).is_ok());
        assert!(check_launcher_path(Path::new(r"C:\Users\A&B\Temp\l.cmd")).is_err());
        assert!(check_launcher_path(Path::new(r"C:\x (y)\l.cmd")).is_err());
        // Script shims only exist on Windows; elsewhere the detected paths are never used.
        #[cfg(windows)]
        {
            let i = Interpreters::detect();
            assert!(i.cmd.is_absolute());
            assert!(i.powershell.to_string_lossy().contains("powershell"));
        }
    }
}
