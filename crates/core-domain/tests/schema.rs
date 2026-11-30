//! Validates `schema/schema.sql` against a real SQLite (bundled, FTS5 enabled):
//! version pragma matches the domain constant, WAL works, FTS5 sync triggers and ranking work,
//! and domain CHECK constraints mirror the Rust enums.

use core_domain::{HypothesisStatus, SCHEMA_VERSION};
use rusqlite::{Connection, params};

const SCHEMA: &str = include_str!("../../../schema/schema.sql");

fn open_memory() -> Connection {
    let c = Connection::open_in_memory().expect("open");
    c.execute_batch(SCHEMA).expect("schema loads");
    c
}

fn search(c: &Connection, q: &str) -> Vec<String> {
    let mut st = c
        .prepare_cached(
            "SELECT d.ref_id FROM search_fts JOIN search_docs d ON d.id = search_fts.rowid
             WHERE search_fts MATCH ?1 ORDER BY bm25(search_fts, 10.0, 1.0) LIMIT 20",
        )
        .expect("prepare");
    st.query_map([q], |r| r.get::<_, String>(0))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows")
}

fn upsert(c: &Connection, kind: &str, id: &str, title: &str, body: &str) {
    c.execute(
        "INSERT INTO search_docs(kind, ref_id, title, body) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(kind, ref_id) DO UPDATE SET title = excluded.title, body = excluded.body",
        params![kind, id, title, body],
    )
    .expect("upsert");
}

#[test]
fn user_version_matches_domain_constant() {
    let c = open_memory();
    let v: u32 = c
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .expect("pragma");
    assert_eq!(v, SCHEMA_VERSION);
}

#[test]
fn file_database_uses_wal() {
    let dir = std::env::temp_dir().join(format!("ros-schema-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("index.db");
    let _ = std::fs::remove_file(&path);
    {
        let c = Connection::open(&path).expect("open");
        c.execute_batch(SCHEMA).expect("schema");
        let mode: String = c
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .expect("pragma");
        assert_eq!(mode, "wal");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fts_ranking_prefix_diacritics_update_delete() {
    let c = open_memory();
    upsert(
        &c,
        "paper",
        "vaswani2017",
        "Attention Is All You Need",
        "transformer self-attention",
    );
    upsert(
        &c,
        "note",
        "notes/rnn",
        "Recurrent networks",
        "attention was added to seq2seq",
    );
    upsert(
        &c,
        "note",
        "notes/cv",
        "Résumé of vision work",
        "convolution",
    );

    // Title hit ranks above body hit (title weight 10).
    assert_eq!(search(&c, "attention"), ["vaswani2017", "notes/rnn"]);
    // Prefix index.
    assert_eq!(search(&c, "transf*"), ["vaswani2017"]);
    // remove_diacritics: "resume" finds "Résumé".
    assert_eq!(search(&c, "resume"), ["notes/cv"]);

    // Update through upsert re-indexes (old terms gone, new terms present).
    upsert(&c, "note", "notes/rnn", "Recurrent networks", "gating only");
    assert_eq!(search(&c, "attention"), ["vaswani2017"]);
    assert_eq!(search(&c, "gating"), ["notes/rnn"]);

    c.execute("DELETE FROM search_docs WHERE kind = 'paper'", [])
        .expect("delete");
    assert!(search(&c, "attention").is_empty());

    // FTS index is consistent with its content table.
    c.execute(
        "INSERT INTO search_fts(search_fts, rank) VALUES ('integrity-check', 1)",
        [],
    )
    .expect("fts integrity");
}

#[test]
fn foreign_keys_cascade_from_files() {
    let c = open_memory();
    c.execute_batch(
        "INSERT INTO files VALUES ('notes/a.md','note',1,10,NULL);
         INSERT INTO notes VALUES ('notes/a','notes/a.md','A',1);
         INSERT INTO links(src, dst, dst_key, kind, line, col, context)
           VALUES ('notes/a.md','Notes/B','notes/b','wikilink',3,1,'ctx');
         INSERT INTO note_keys VALUES ('notes/a','notes/a',0);
         INSERT INTO tags VALUES ('notes/a','ml');
         INSERT INTO files VALUES ('refs.bib','bib',1,10,NULL);
         INSERT INTO papers VALUES ('k1','T',2020,NULL,NULL,NULL,NULL,'refs.bib','{}');",
    )
    .expect("insert");
    c.execute("DELETE FROM files WHERE path = 'notes/a.md'", [])
        .expect("delete");
    let n: i64 = c
        .query_row(
            "SELECT (SELECT count(*) FROM notes) + (SELECT count(*) FROM links)
                    + (SELECT count(*) FROM note_keys) + (SELECT count(*) FROM tags)",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(n, 0);
    // Papers cascade from their .bib file as well.
    let papers = |c: &Connection| -> i64 {
        c.query_row("SELECT count(*) FROM papers", [], |r| r.get(0))
            .expect("count")
    };
    assert_eq!(papers(&c), 1);
    c.execute("DELETE FROM files WHERE path = 'refs.bib'", [])
        .expect("delete bib");
    assert_eq!(papers(&c), 0);
}

#[test]
fn note_keys_rank_is_bounded() {
    let c = open_memory();
    c.execute_batch(
        "INSERT INTO files VALUES ('a.md','note',1,1,NULL);
         INSERT INTO notes VALUES ('a','a.md','A',1);",
    )
    .expect("insert");
    assert!(
        c.execute("INSERT INTO note_keys VALUES ('a','a',3)", [])
            .is_ok()
    );
    assert!(
        c.execute("INSERT INTO note_keys VALUES ('b','a',4)", [])
            .is_err()
    );
}

#[test]
fn check_constraints_mirror_domain_enums() {
    let c = open_memory();
    c.execute(
        "INSERT INTO files VALUES ('hypotheses/h.md','hypothesis',1,1,NULL)",
        [],
    )
    .expect("file");
    for (i, s) in HypothesisStatus::ALL.iter().enumerate() {
        c.execute(
            "INSERT INTO hypotheses(id,path,status,statement,updated_ms) VALUES (?1, 'hypotheses/h.md', ?2, 's', 0)",
            params![format!("H-{:02}", i + 1), s.as_str()],
        )
        .expect("every domain status is accepted");
    }
    assert!(
        c.execute(
            "INSERT INTO hypotheses(id,path,status,statement,updated_ms) VALUES ('H-90','hypotheses/h.md','maybe','s',0)",
            []
        )
        .is_err()
    );
    assert!(
        c.execute(
            "INSERT INTO hypotheses(id,path,status,statement,updated_ms) VALUES ('X-1','hypotheses/h.md','testing','s',0)",
            []
        )
        .is_err()
    );
}
