//! `all-in-one-mcp --workspace <dir> --permissions <file> [--cache-base <dir>]`: stdio MCP
//! server. `--cache-base` is where the desktop app keeps workspace caches.
//! stdout carries only JSON-RPC messages; diagnostics go to stderr.

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: all-in-one-mcp --workspace <dir> --permissions <file> [--cache-base <dir>] [--shared-planner <dir>]";

struct Args {
    workspace: PathBuf,
    permissions: PathBuf,
    cache_base: Option<PathBuf>,
    shared_planner: Option<PathBuf>,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut workspace = None;
    let mut permissions = None;
    let mut cache_base = None;
    let mut shared_planner = None;
    let mut args = args;
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "--workspace" => &mut workspace,
            "--permissions" => &mut permissions,
            "--cache-base" => &mut cache_base,
            "--shared-planner" => &mut shared_planner,
            other => return Err(format!("unexpected argument {other:?}\n{USAGE}")),
        };
        let value = args
            .next()
            .ok_or_else(|| format!("{arg} needs a value\n{USAGE}"))?;
        *slot = Some(PathBuf::from(value));
    }
    match (workspace, permissions) {
        (Some(workspace), Some(permissions)) => Ok(Args {
            workspace,
            permissions,
            cache_base,
            shared_planner,
        }),
        _ => Err(USAGE.to_owned()),
    }
}

fn main() -> ExitCode {
    let Args {
        workspace,
        permissions,
        cache_base,
        shared_planner,
    } = match parse_args(std::env::args().skip(1)) {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };
    if let Some(base) = cache_base {
        core_storage::cache::set_cache_base(base);
    }
    if shared_planner.is_some() {
        core_storage::planner::set_shared_root(shared_planner);
    }
    let server = match core_mcp::Server::open(&workspace, &permissions) {
        Ok(s) => s,
        Err(e) => {
            eprintln!(
                "all-in-one-mcp: cannot open workspace {}: {e}",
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
            eprintln!("all-in-one-mcp: {e}");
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
        let a = parse_args(args(&["--workspace", "/ws", "--permissions", "/p.json"])).expect("ok");
        assert_eq!(a.workspace, PathBuf::from("/ws"));
        assert_eq!(a.permissions, PathBuf::from("/p.json"));
        assert_eq!(a.cache_base, None);
        let a = parse_args(args(&[
            "--cache-base",
            "/cache",
            "--workspace",
            "/ws",
            "--permissions",
            "/p.json",
        ]))
        .expect("ok");
        assert_eq!(a.cache_base, Some(PathBuf::from("/cache")));
        assert!(parse_args(args(&["--workspace", "/ws"])).is_err());
        assert!(parse_args(args(&["--workspace"])).is_err());
        assert!(parse_args(args(&["--verbose"])).is_err());
    }
}
