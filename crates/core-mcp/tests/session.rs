//! In-process JSON-RPC sessions over in-memory pipes against a temporary workspace.

mod common;

use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Write};
use std::sync::Arc;
use std::thread::JoinHandle;

use core_mcp::{OUTPUT_CAP, Server, permissions};
use serde_json::{Value, json};

struct Session {
    to_server: Option<PipeWriter>,
    from_server: BufReader<PipeReader>,
    thread: Option<JoinHandle<()>>,
    next_id: u64,
}

impl Session {
    fn new(server: Arc<Server>) -> Self {
        let (in_reader, in_writer) = std::io::pipe().expect("pipe");
        let (out_reader, out_writer) = std::io::pipe().expect("pipe");
        let thread = std::thread::spawn(move || {
            server
                .serve(BufReader::new(in_reader), out_writer)
                .expect("serve");
        });
        Self {
            to_server: Some(in_writer),
            from_server: BufReader::new(out_reader),
            thread: Some(thread),
            next_id: 1,
        }
    }

    fn send_raw(&mut self, line: &str) {
        let w = self.to_server.as_mut().expect("open");
        w.write_all(line.as_bytes()).expect("write");
        w.write_all(b"\n").expect("write");
        w.flush().expect("flush");
    }

    fn recv(&mut self) -> Value {
        let mut line = String::new();
        self.from_server.read_line(&mut line).expect("read");
        serde_json::from_str(&line).expect("json response")
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send_raw(
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
        );
        let resp = self.recv();
        assert_eq!(resp["id"], id, "{resp}");
        assert_eq!(resp["jsonrpc"], "2.0");
        resp
    }

    fn notify(&mut self, method: &str) {
        self.send_raw(&json!({"jsonrpc": "2.0", "method": method}).to_string());
    }

    fn tool_names(&mut self) -> Vec<String> {
        let resp = self.request("tools/list", json!({}));
        resp["result"]["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .map(|t| t["name"].as_str().expect("name").to_owned())
            .collect()
    }

    /// `(text, isError)` of a successful tools/call; panics on a JSON-RPC error.
    fn call(&mut self, name: &str, args: Value) -> (String, bool) {
        let resp = self.request("tools/call", json!({"name": name, "arguments": args}));
        let result = &resp["result"];
        assert!(result.is_object(), "{name}: {resp}");
        assert_eq!(result["content"][0]["type"], "text");
        (
            result["content"][0]["text"]
                .as_str()
                .expect("text")
                .to_owned(),
            result["isError"].as_bool().expect("isError"),
        )
    }

    fn ok(&mut self, name: &str, args: Value) -> String {
        let (text, is_error) = self.call(name, args);
        assert!(!is_error, "{name}: {text}");
        text
    }

    fn call_error(&mut self, name: &str, args: Value) -> i64 {
        let resp = self.request("tools/call", json!({"name": name, "arguments": args}));
        resp["error"]["code"].as_i64().expect("error code")
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        drop(self.to_server.take());
        if let Some(t) = self.thread.take() {
            t.join().expect("server thread");
        }
    }
}

fn open(f: &common::Fixture) -> Arc<Server> {
    Arc::new(Server::open(&f.root, &f.permissions).expect("open"))
}

const READ_TOOLS: [&str; 12] = [
    "search_notes",
    "read_note",
    "backlinks",
    "list_papers",
    "read_paper",
    "query_sota",
    "list_runs",
    "run_metrics",
    "diff_runs",
    "list_hypotheses",
    "get_highlight",
    "list_tasks",
];

#[test]
fn initialize_negotiates_and_lists_read_tools() {
    let f = common::workspace();
    let mut s = Session::new(open(&f));
    let init = s.request(
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}),
    );
    let r = &init["result"];
    assert_eq!(r["protocolVersion"], "2025-06-18");
    assert_eq!(r["capabilities"]["tools"]["listChanged"], false);
    assert_eq!(r["serverInfo"]["name"], "all-in-one");
    assert!(r["serverInfo"]["version"].is_string());
    s.notify("notifications/initialized");
    assert_eq!(s.request("ping", json!({}))["result"], json!({}));
    let old = s.request("initialize", json!({"protocolVersion": "2024-01-01"}));
    assert_eq!(old["result"]["protocolVersion"], "2025-11-25");

    let list = s.request("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().expect("tools");
    let names: Vec<_> = tools
        .iter()
        .map(|t| t["name"].as_str().expect("n"))
        .collect();
    assert_eq!(names, READ_TOOLS);
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object");
        assert_eq!(t["inputSchema"]["additionalProperties"], false);
        assert_eq!(t["annotations"]["readOnlyHint"], true);
        assert!(!t["description"].as_str().expect("d").is_empty());
    }
}

#[test]
fn read_tools_return_workspace_content() {
    let f = common::workspace();
    let mut s = Session::new(open(&f));

    let hits = s.ok("search_notes", json!({"query": "attention"}));
    assert!(hits.contains("[notes/alpha]"), "{hits}");
    assert!(!hits.contains("secret"), "denied note leaked: {hits}");

    let note = s.ok("read_note", json!({"id": "notes/alpha"}));
    assert!(note.starts_with("# Alpha"), "{note}");
    assert!(note.contains("Attention is all you need"));
    let by_title = s.ok("read_note", json!({"id": "Beta"}));
    assert!(by_title.contains("Beta links back"), "{by_title}");

    let back = s.ok("backlinks", json!({"id": "notes/alpha"}));
    assert!(back.contains("[notes/beta]"), "{back}");
    assert!(!back.contains("private/secret"), "{back}");

    let papers = s.ok("list_papers", json!({}));
    assert!(
        papers.contains("@vaswani2017: Attention Is All You Need"),
        "{papers}"
    );
    let paper = s.ok("read_paper", json!({"citeKey": "vaswani2017"}));
    assert!(
        paper.contains("Authors: Ashish Vaswani; Noam Shazeer"),
        "{paper}"
    );
    assert!(paper.contains("The dominant sequence transduction models"));
    let (no_pdf, is_error) = s.call(
        "read_paper",
        json!({"citeKey": "vaswani2017", "pages": "1-2"}),
    );
    assert!(is_error && no_pdf.contains("no PDF"), "{no_pdf}");

    let sota = s.ok("query_sota", json!({"matrix": "vit"}));
    assert!(sota.contains("| Paper | Top-1 (%) | Params |"), "{sota}");
    assert!(sota.contains("| @vaswani2017 | **88.5** | 86M |"), "{sota}");
    let narrow = s.ok(
        "query_sota",
        json!({"matrix": "vit", "columns": ["params"]}),
    );
    assert!(
        narrow.contains("| Paper | Params |") && !narrow.contains("Top-1"),
        "{narrow}"
    );
    let (bad, is_error) = s.call("query_sota", json!({"matrix": "vit", "columns": ["nope"]}));
    assert!(is_error && bad.contains("available: top1, params"), "{bad}");

    let runs = s.ok("list_runs", json!({}));
    assert!(runs.contains("r1.csv") && runs.contains("r2.csv"), "{runs}");
    assert!(runs.contains("loss="), "{runs}");
    let metrics = s.ok(
        "run_metrics",
        json!({"runId": "r1.csv", "metric": "loss", "maxPoints": 50}),
    );
    assert!(metrics.contains("50 points (LTTB from 1000)"), "{metrics}");
    assert!(
        metrics
            .lines()
            .nth(2)
            .expect("first point")
            .starts_with("0\t2"),
        "{metrics}"
    );
    let capped = s.ok(
        "run_metrics",
        json!({"runId": "r1.csv", "metric": "acc", "maxPoints": 10000}),
    );
    assert!(capped.contains("512 points"), "{}", &capped[..80]);
    let (bad_metric, is_error) = s.call("run_metrics", json!({"runId": "r1.csv", "metric": "f1"}));
    assert!(is_error && bad_metric.contains("available"), "{bad_metric}");
    let diff = s.ok("diff_runs", json!({"a": "r1.csv", "b": "r2.csv"}));
    assert!(diff.starts_with("r1.csv vs r2.csv"), "{diff}");

    let hyps = s.ok("list_hypotheses", json!({}));
    assert!(
        hyps.contains("H-01 [testing] Attention beats convolution"),
        "{hyps}"
    );
    let none = s.ok("list_hypotheses", json!({"status": "refuted"}));
    assert_eq!(none, "No hypotheses.");

    let h = s.ok(
        "get_highlight",
        json!({"citeKey": "vaswani2017", "highlightId": "h1"}),
    );
    assert!(
        h.contains("page 2") && h.contains("> multi-head attention"),
        "{h}"
    );
    assert!(
        h.contains("Note: key idea") && h.contains("[[notes/alpha]]"),
        "{h}"
    );
    let (missing, is_error) = s.call(
        "get_highlight",
        json!({"citeKey": "vaswani2017", "highlightId": "zz"}),
    );
    assert!(is_error, "{missing}");
}

#[test]
fn deny_paths_are_enforced() {
    let f = common::workspace();
    common::set_rules(
        &f.root,
        "denyPaths = [\"private/**\", \"experiments/r2.csv\", \"library/highlights\", \"sota\"]",
    );
    let mut s = Session::new(open(&f));
    for (tool, args) in [
        ("read_note", json!({"id": "private/secret"})),
        ("read_note", json!({"id": "Secret"})),
        ("backlinks", json!({"id": "private/secret"})),
        ("run_metrics", json!({"runId": "r2.csv", "metric": "loss"})),
        ("diff_runs", json!({"a": "r1.csv", "b": "r2.csv"})),
        (
            "get_highlight",
            json!({"citeKey": "vaswani2017", "highlightId": "h1"}),
        ),
        ("query_sota", json!({"matrix": "vit"})),
    ] {
        let (text, is_error) = s.call(tool, args);
        assert!(is_error, "{tool}: {text}");
        assert!(text.contains("access denied"), "{tool}: {text}");
    }
    let runs = s.ok("list_runs", json!({}));
    assert!(
        runs.contains("r1.csv") && !runs.contains("r2.csv"),
        "{runs}"
    );
    let hits = s.ok("search_notes", json!({"query": "secret plans"}));
    assert_eq!(hits, "No matching notes.");
}

#[test]
fn file_text_hits_respect_deny_paths() {
    let f = common::workspace();
    std::fs::write(
        f.root.join("private/budget.txt"),
        "classified quarterly budget",
    )
    .expect("denied file");
    std::fs::write(
        f.root.join("notes/minutes.txt"),
        "classified meeting minutes",
    )
    .expect("allowed file");
    let mut s = Session::new(open(&f));
    let hits = s.ok("search_notes", json!({"query": "classified"}));
    assert!(hits.contains("file:notes/minutes.txt"), "{hits}");
    assert!(!hits.contains("budget"), "{hits}");
}

#[test]
fn app_data_deny_paths_add_to_workspace_rules() {
    let f = common::workspace();
    let server = open(&f);
    let ws = server.workspace_id().clone();
    let mut s = Session::new(server);
    assert!(
        s.ok("read_note", json!({"id": "notes/beta"}))
            .contains("Beta")
    );
    permissions::set_deny_paths(&f.permissions, &ws, &["notes/**".to_owned()]).expect("deny");
    let (text, is_error) = s.call("read_note", json!({"id": "notes/beta"}));
    assert!(is_error && text.contains("access denied"), "{text}");
    // The workspace's own rule still applies, and clearing the workspace list cannot lift
    // the app-level denial.
    common::set_rules(&f.root, "denyPaths = []");
    let (text, is_error) = s.call("read_note", json!({"id": "notes/beta"}));
    assert!(is_error && text.contains("access denied"), "{text}");
}

#[test]
fn disabled_tools_are_hidden_and_refused() {
    let f = common::workspace();
    let server = open(&f);
    let ws = server.workspace_id().clone();
    let mut s = Session::new(server);
    assert!(s.tool_names().contains(&"read_note".to_owned()));
    // Toggles apply to the running server (policy is re-read per request).
    permissions::set_enabled(&f.permissions, &ws, "read_note", false).expect("toggle");
    let names = s.tool_names();
    assert!(!names.contains(&"read_note".to_owned()));
    assert_eq!(names.len(), READ_TOOLS.len() - 1);
    assert_eq!(
        s.call_error("read_note", json!({"id": "notes/alpha"})),
        -32602
    );
    permissions::set_enabled(&f.permissions, &ws, "read_note", true).expect("toggle");
    assert!(
        s.ok("read_note", json!({"id": "notes/alpha"}))
            .contains("Alpha")
    );
}

#[test]
fn write_tools_need_allow_write_tools() {
    let f = common::workspace();
    let server = open(&f);
    let ws = server.workspace_id().clone();
    let mut s = Session::new(server);
    assert_eq!(
        s.call_error("append_to_note", json!({"id": "notes/beta", "text": "x"})),
        -32602
    );
    assert_eq!(
        s.call_error("append_hypothesis", json!({"statement": "x"})),
        -32602
    );
    let before = std::fs::read_to_string(f.root.join("notes/beta.md")).expect("read");

    common::set_rules(
        &f.root,
        "allowWriteTools = true\ndenyPaths = [\"private/**\"]",
    );
    // The workspace file alone (a clone controls it) does not unlock write tools.
    assert!(!s.tool_names().contains(&"append_to_note".to_owned()));
    assert_eq!(
        s.call_error("append_to_note", json!({"id": "notes/beta", "text": "x"})),
        -32602
    );
    assert_eq!(
        std::fs::read_to_string(f.root.join("notes/beta.md")).expect("read"),
        before
    );
    permissions::set_write_approved(&f.permissions, &ws, true).expect("approve");
    let names = s.tool_names();
    assert!(names.contains(&"append_to_note".to_owned()));
    assert!(names.contains(&"append_hypothesis".to_owned()));

    let msg = s.ok(
        "append_to_note",
        json!({"id": "notes/beta", "text": "- appended by agent"}),
    );
    assert!(msg.contains("notes/beta"), "{msg}");
    let after = std::fs::read_to_string(f.root.join("notes/beta.md")).expect("read");
    assert_eq!(after, format!("{before}- appended by agent\n"));
    let (denied, is_error) = s.call(
        "append_to_note",
        json!({"id": "private/secret", "text": "x"}),
    );
    assert!(is_error && denied.contains("access denied"), "{denied}");

    let created = s.ok(
        "append_hypothesis",
        json!({
            "statement": "Longer warmup reduces loss spikes",
            "theoreticalBasis": "Adam variance is high early in training",
            "successCriteria": ["no spikes > 2x", "final loss within 1%"]
        }),
    );
    assert!(created.starts_with("Created H-02"), "{created}");
    assert!(f.root.join("hypotheses/H-02.md").is_file());
    let hyps = s.ok("list_hypotheses", json!({"status": "proposed"}));
    assert!(hyps.contains("H-02 [proposed] Longer warmup"), "{hyps}");
    assert!(hyps.contains("basis: Adam variance"), "{hyps}");
    assert!(
        hyps.contains("success criteria: no spikes > 2x; final loss within 1%"),
        "{hyps}"
    );

    permissions::set_enabled(&f.permissions, &ws, "append_to_note", false).expect("toggle");
    assert!(!s.tool_names().contains(&"append_to_note".to_owned()));
    assert_eq!(
        s.call_error("append_to_note", json!({"id": "notes/beta", "text": "x"})),
        -32602
    );
}

#[test]
fn planner_tools_list_and_add_tasks() {
    let f = common::workspace();
    let server = open(&f);
    let ws = server.workspace_id().clone();
    let essay = core_storage::planner::quick_add(
        &f.root,
        &ws,
        "Essay draft 2025-03-07 18:00",
        "2025-03-03",
    )
    .expect("essay");
    let secret = core_storage::planner::quick_add(&f.root, &ws, "Secret plan", "2025-03-03")
        .expect("secret");
    core_storage::planner::set_task_status(
        &f.root,
        &ws,
        &secret.id,
        core_domain::planner::TaskStatus::Done,
        None,
    )
    .expect("done");
    let mut s = Session::new(server);

    let open_tasks = s.ok("list_tasks", json!({}));
    assert!(open_tasks.contains("Essay draft"), "{open_tasks}");
    assert!(open_tasks.contains("due 2025-03-07 18:00"), "{open_tasks}");
    assert!(open_tasks.contains(essay.id.as_str()), "{open_tasks}");
    assert!(!open_tasks.contains("Secret plan"), "{open_tasks}");
    let all = s.ok("list_tasks", json!({"status": "all"}));
    assert!(all.contains("Secret plan [done]"), "{all}");
    let found = s.ok("list_tasks", json!({"status": "all", "query": "essay"}));
    assert!(
        found.contains("Essay draft") && !found.contains("Secret"),
        "{found}"
    );
    assert_eq!(
        s.call_error("list_tasks", json!({"status": "bogus"})),
        -32602
    );

    common::set_rules(&f.root, &format!("denyPaths = [\"{}.md\"]", secret.id));
    let all = s.ok("list_tasks", json!({"status": "all"}));
    assert!(!all.contains("Secret plan"), "{all}");

    assert_eq!(
        s.call_error("add_task", json!({"text": "Read paper"})),
        -32602
    );
    common::set_rules(&f.root, "allowWriteTools = true");
    assert_eq!(
        s.call_error("add_task", json!({"text": "Read paper"})),
        -32602
    );
    permissions::set_write_approved(&f.permissions, &ws, true).expect("approve");
    assert!(s.tool_names().contains(&"add_task".to_owned()));
    let added = s.ok(
        "add_task",
        json!({"text": "Practice 2 2025-03-14 09:30", "today": "2025-03-03"}),
    );
    assert!(added.starts_with("Created task"), "{added}");
    let tasks = core_storage::planner::list_tasks(&f.root, &ws).expect("tasks");
    let practice = tasks
        .iter()
        .find(|t| t.title.contains("Practice"))
        .expect("created on disk");
    assert_eq!(practice.due.as_deref(), Some("2025-03-14"));
    assert_eq!(practice.due_time.as_deref(), Some("09:30"));
    assert!(
        s.ok("search_notes", json!({"query": "Practice"}))
            .contains("Practice 2")
    );
    assert_eq!(s.call_error("add_task", json!({"text": "  "})), -32602);
    assert_eq!(
        s.call_error("add_task", json!({"text": "x", "today": "03/03/2025"})),
        -32602
    );

    common::set_rules(
        &f.root,
        "allowWriteTools = true\ndenyPaths = [\"planner/**\"]",
    );
    let (denied, is_error) = s.call("add_task", json!({"text": "Blocked"}));
    assert!(is_error && denied.contains("access denied"), "{denied}");
}

#[test]
fn protocol_errors() {
    let f = common::workspace();
    let mut s = Session::new(open(&f));
    s.send_raw("{not json");
    let e = s.recv();
    assert_eq!(e["error"]["code"], -32700);
    assert_eq!(e["id"], Value::Null);

    let e = s.request("tools/frobnicate", json!({}));
    assert_eq!(e["error"]["code"], -32601);

    s.send_raw(r#"{"id": 7, "method": "ping"}"#);
    assert_eq!(s.recv()["error"]["code"], -32600);
    s.send_raw(r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#);
    assert_eq!(s.recv()["error"]["code"], -32600);
    s.send_raw(r#"{"jsonrpc":"2.0","id":{"x":1},"method":"ping"}"#);
    let e = s.recv();
    assert_eq!(
        (e["error"]["code"].as_i64(), &e["id"]),
        (Some(-32600), &Value::Null)
    );

    // Unknown notifications get no reply; the next request is answered in order.
    s.notify("notifications/whatever");
    s.send_raw(r#"{"jsonrpc":"2.0","result":{},"id":99}"#);
    assert_eq!(s.request("ping", json!({}))["result"], json!({}));

    assert_eq!(s.call_error("no_such_tool", json!({})), -32602);
    assert_eq!(
        s.call_error("read_note", json!({"id": "notes/alpha", "extra": 1})),
        -32602
    );
    assert_eq!(s.call_error("read_note", json!({})), -32602);
    assert_eq!(
        s.call_error("read_paper", json!({"citeKey": "bad key!"})),
        -32602
    );
    assert_eq!(
        s.call_error(
            "read_paper",
            json!({"citeKey": "vaswani2017", "pages": "9-1"})
        ),
        -32602
    );
    let bad = s.request("tools/call", json!({"arguments": {}}));
    assert_eq!(bad["error"]["code"], -32602);
    let bad = s.request("tools/call", json!({"name": "list_runs", "arguments": [1]}));
    assert_eq!(bad["error"]["code"], -32602);
}

#[test]
fn outputs_are_capped() {
    let f = common::workspace();
    let big = format!("# Big\n\n{}", "word ".repeat(OUTPUT_CAP / 2));
    std::fs::write(f.root.join("notes/big.md"), big).expect("write");
    let mut s = Session::new(open(&f));
    let text = s.ok("read_note", json!({"id": "notes/big"}));
    assert!(text.len() <= OUTPUT_CAP, "{}", text.len());
    assert!(text.ends_with(&format!("output exceeded {OUTPUT_CAP} bytes]")));
}

#[test]
fn handle_line_direct() {
    let f = common::workspace();
    let server = open(&f);
    assert_eq!(
        server.handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
        None
    );
    let reply = server
        .handle_line(r#"{"jsonrpc":"2.0","id":"a","method":"ping"}"#)
        .expect("reply");
    assert_eq!(reply, r#"{"id":"a","jsonrpc":"2.0","result":{}}"#);
}
