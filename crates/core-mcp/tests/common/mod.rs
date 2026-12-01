//! Temporary workspace with notes, a bibliography, a SOTA matrix, a highlight, two runs
//! and a hypothesis.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use core_domain::WorkspaceKind;

pub struct Fixture {
    _dir: tempfile::TempDir,
    pub root: PathBuf,
    pub permissions: PathBuf,
}

fn put(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
    std::fs::write(p, text).expect("write");
}

pub fn set_rules(root: &Path, rules: &str) {
    put(
        root,
        ".researchos/workspace.toml",
        &format!("name = \"Thesis\"\nkind = \"research\"\n\n[agentRules]\n{rules}\n"),
    );
}

pub fn workspace() -> Fixture {
    let dir = tempfile::tempdir().expect("tmp");
    let root = dir.path().join("thesis");
    std::fs::create_dir_all(&root).expect("mkdir");
    core_storage::create_workspace(&root, "Thesis", WorkspaceKind::Research).expect("create");
    set_rules(&root, "denyPaths = [\"private/**\"]");
    put(
        &root,
        "notes/alpha.md",
        "# Alpha\n\nAttention is all you need, says @vaswani2017. See [[beta]].\n",
    );
    put(
        &root,
        "notes/beta.md",
        "# Beta\n\nBeta links back to [[alpha]].\n",
    );
    put(
        &root,
        "private/secret.md",
        "# Secret\n\nAttention: secret plans about [[alpha]].\n",
    );
    for (name, scale) in [("r1", 1.0_f32), ("r2", 2.0)] {
        let mut csv = String::from("step,loss,acc\n");
        for i in 0..1000 {
            let _ = writeln!(
                csv,
                "{i},{},{}",
                scale * 2.0 / (1.0 + i as f32),
                i as f32 / 1000.0
            );
        }
        put(&root, &format!("experiments/{name}.csv"), &csv);
    }
    put(
        &root,
        "hypotheses/H-01.md",
        "---\nstatement: Attention beats convolution on ImageNet\nstatus: testing\n---\n\nNotes.\n",
    );
    put(
        &root,
        "library/refs.bib",
        "@inproceedings{vaswani2017,\n  title = {Attention Is All You Need},\n  author = {Vaswani, Ashish and Shazeer, Noam},\n  year = {2017},\n  booktitle = {NeurIPS},\n  abstract = {The dominant sequence transduction models are recurrent.}\n}\n",
    );
    put(
        &root,
        "sota/vit.json",
        r#"{"name":"ViT on ImageNet","columns":[{"key":"top1","label":"Top-1","type":"metric","unit":"%","higherIsBetter":true},{"key":"params","label":"Params","type":"text"}],"rows":[{"paper":"vaswani2017","cells":{"top1":{"type":"number","value":88.5},"params":{"type":"text","value":"86M"}}}]}"#,
    );
    put(
        &root,
        "library/highlights/vaswani2017.json",
        r#"[{"id":"h1","paper":"vaswani2017","page":2,"rects":[{"x":0.1,"y":0.2,"w":0.3,"h":0.05}],"text":"multi-head attention","note":"key idea","links":[{"type":"note","id":"notes/alpha"}],"created":0}]"#,
    );
    let permissions = dir.path().join("app-data").join("mcp-permissions.json");
    Fixture {
        _dir: dir,
        root,
        permissions,
    }
}
