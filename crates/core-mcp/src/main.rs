//! `researchos-mcp --workspace <dir> --permissions <file>`: stdio MCP server.
//! stdout carries only JSON-RPC messages; diagnostics go to stderr.

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: researchos-mcp --workspace <dir> --permissions <file>";

fn parse_args(args: impl Iterator<Item = String>) -> Result<(PathBuf, PathBuf), String> {
    let mut workspace = None;
    let mut permissions = None;
    let mut args = args;
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "--workspace" => &mut workspace,
            "--permissions" => &mut permissions,
            other => return Err(format!("unexpected argument {other:?}\n{USAGE}")),
        };
        let value = args
            .next()
            .ok_or_else(|| format!("{arg} needs a value\n{USAGE}"))?;
        *slot = Some(PathBuf::from(value));
    }
    match (workspace, permissions) {
        (Some(w), Some(p)) => Ok((w, p)),
        _ => Err(USAGE.to_owned()),
    }
}

fn main() -> ExitCode {
    let (workspace, permissions) = match parse_args(std::env::args().skip(1)) {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };
    let server = match core_mcp::Server::open(&workspace, &permissions) {
        Ok(s) => s,
        Err(e) => {
            eprintln!(
                "researchos-mcp: cannot open workspace {}: {e}",
                workspace.display()
            );
            return ExitCode::FAILURE;
        }
    };
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    match server.serve(stdin.lock(), stdout.lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("researchos-mcp: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> impl Iterator<Item = String> {
        a.iter()
            .map(|s| (*s).to_owned())
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn argument_parsing() {
        let (w, p) =
            parse_args(args(&["--workspace", "/ws", "--permissions", "/p.json"])).expect("ok");
        assert_eq!(w, PathBuf::from("/ws"));
        assert_eq!(p, PathBuf::from("/p.json"));
        assert!(parse_args(args(&["--workspace", "/ws"])).is_err());
        assert!(parse_args(args(&["--workspace"])).is_err());
        assert!(parse_args(args(&["--verbose"])).is_err());
    }
}
