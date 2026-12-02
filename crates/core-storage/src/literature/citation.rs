use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use core_domain::{
    CitationEdge, CitationGraph, CitationKind, CitationQuery, CiteKey, EntityRef, GraphNode,
    GraphNodeKind, IndexEvent, PaperRelation, PaperRelations,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{Literature, canonical_doi, disk_key, event, invalid, read_json, save_json};
use crate::{Result, StorageError};

const NODE_CAP: usize = 5_000;
const EDGE_CAP: usize = 15_000;
type Edge = (CiteKey, CiteKey, CitationKind);

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
struct RelationFile {
    provider_dois: BTreeSet<String>,
    manual: BTreeSet<PaperRelation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    arxiv_id: Option<String>,
}

impl Literature {
    fn relation_path(&self, key: &CiteKey) -> PathBuf {
        self.root
            .join("library/relations")
            .join(format!("{}.json", disk_key(key)))
    }

    fn relation_file(&self, key: &CiteKey) -> Result<(String, RelationFile)> {
        let path = self.relation_path(key);
        if path.exists() {
            self.existing_file(&path)?;
        }
        read_json(&path)
    }

    pub(super) fn supplemental_arxiv(&self, key: &CiteKey) -> Option<String> {
        self.relation_file(key).ok()?.1.arxiv_id
    }

    pub(super) fn merge_provider(
        &self,
        key: &CiteKey,
        refs: Vec<String>,
        arxiv: Option<&str>,
    ) -> Result<()> {
        let (revision, mut old) = self.relation_file(key)?;
        let count = old.provider_dois.len();
        let new_arxiv = arxiv.filter(|id| old.arxiv_id.as_deref() != Some(*id));
        old.provider_dois.extend(
            refs.into_iter()
                .map(|r| canonical_doi(&r))
                .filter(|r| r.starts_with("10.") && r.len() <= 512)
                .take(5_000),
        );
        if old.provider_dois.len() != count || new_arxiv.is_some() {
            if let Some(id) = new_arxiv {
                old.arxiv_id = Some(id.into());
            }
            self.folder("library/relations")?;
            save_json(&self.relation_path(key), &old, &revision)?;
        }
        Ok(())
    }

    pub fn relations(&self, key: &CiteKey) -> Result<PaperRelations> {
        self.paper(key)?;
        let (revision, file) = self.relation_file(key)?;
        Ok(PaperRelations {
            revision,
            items: file.manual.into_iter().collect(),
        })
    }

    pub fn edit_relation(
        &self,
        key: &CiteKey,
        expected: &str,
        edge: PaperRelation,
        remove: bool,
    ) -> Result<PaperRelations> {
        let _guard = self.mutations.lock();
        self.check_ready()?;
        self.paper(key)?;
        if &edge.target == key {
            return Err(invalid("Pick a different target paper"));
        }
        if !remove {
            self.paper(&edge.target)?;
        }
        let (revision, mut file) = self.relation_file(key)?;
        if revision != expected {
            return Err(StorageError::Conflict(
                "Relationships changed. Reload and try again.".into(),
            ));
        }
        if remove {
            file.manual.remove(&edge);
        } else {
            file.manual.insert(edge);
        }
        if file.manual.len() > 5_000 {
            return Err(invalid("Too many paper relationships"));
        }
        self.folder("library/relations")?;
        self.check_active()?;
        let revision = save_json(&self.relation_path(key), &file, expected)?;
        self.request_scan();
        Ok(PaperRelations {
            revision,
            items: file.manual.into_iter().collect(),
        })
    }

    pub(super) fn reconcile_citations(&self, emit: &dyn Fn(IndexEvent)) -> Result<()> {
        let papers = self.papers()?;
        let mut by_doi = HashMap::new();
        let keys: HashSet<_> = papers.iter().map(|p| &p.cite_key).collect();
        for paper in &papers {
            if let Some(doi) = paper.doi.as_deref() {
                by_doi.entry(canonical_doi(doi)).or_insert(&paper.cite_key);
            }
        }
        let mut expected = BTreeSet::new();
        let mut invalid_sources = HashSet::new();
        for paper in &papers {
            self.check_active()?;
            let file = match self.relation_file(&paper.cite_key) {
                Ok((_, file)) => file,
                Err(error) => {
                    invalid_sources.insert(paper.cite_key.clone());
                    emit(IndexEvent::Error {
                        message: format!("Relationships for @{}: {error}", paper.cite_key),
                    });
                    continue;
                }
            };
            for related in file.manual {
                if related.target != paper.cite_key && keys.contains(&related.target) {
                    expected.insert((paper.cite_key.clone(), related.target, related.kind));
                }
            }
            for doi in file.provider_dois {
                if let Some(&target) = by_doi
                    .get(&canonical_doi(&doi))
                    .filter(|&&target| target != &paper.cite_key)
                {
                    expected.insert((paper.cite_key.clone(), target.clone(), CitationKind::Cites));
                }
            }
        }
        let mut writer = self.index.writer.lock();
        let tx = writer.transaction()?;
        let old = edges_from(&tx)?;
        let mut changed = BTreeSet::new();
        {
            let mut delete =
                tx.prepare_cached("DELETE FROM paper_edges WHERE src=?1 AND dst=?2 AND kind=?3")?;
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO paper_edges(src,dst,kind)
                SELECT ?1,?2,?3 WHERE EXISTS(SELECT 1 FROM papers WHERE cite_key=?1)
                AND EXISTS(SELECT 1 FROM papers WHERE cite_key=?2)",
            )?;
            for (from, to, kind) in old.difference(&expected) {
                if invalid_sources.contains(from) && keys.contains(to) {
                    continue;
                }
                delete.execute(params![from.as_str(), to.as_str(), kind.as_str()])?;
                changed.insert(from.clone());
            }
            for (from, to, kind) in expected.difference(&old) {
                insert.execute(params![from.as_str(), to.as_str(), kind.as_str()])?;
                changed.insert(from.clone());
            }
        }
        tx.commit()?;
        drop(writer);
        for key in changed {
            event(emit, EntityRef::Paper { key });
        }
        Ok(())
    }

    pub fn citation_graph(&self, query: &CitationQuery) -> Result<CitationGraph> {
        if query.paper.is_some() && !(1..=3).contains(&query.depth) {
            return Err(invalid("Choose a depth from one to three"));
        }
        let papers = self.papers()?;
        let mut degree = BTreeMap::<CiteKey, u32>::new();
        for paper in &papers {
            degree.insert(paper.cite_key.clone(), 0);
        }
        let edges = edges_from(&self.index.reader.lock())?;
        let edges: Vec<_> = edges
            .into_iter()
            .filter(|(from, to, kind)| {
                (query.kinds.is_empty() || query.kinds.contains(kind))
                    && degree.contains_key(from)
                    && degree.contains_key(to)
            })
            .collect();
        let local = if let Some(center) = &query.paper {
            if !degree.contains_key(center) {
                return Err(StorageError::NotFound(format!("Paper @{center}")));
            }
            let mut nearby = HashSet::from([center.clone()]);
            for _ in 0..query.depth {
                let mut frontier = Vec::new();
                for (from, to, _) in &edges {
                    if nearby.contains(from) {
                        frontier.push(to.clone());
                    }
                    if nearby.contains(to) {
                        frontier.push(from.clone());
                    }
                }
                nearby.extend(frontier);
            }
            Some(nearby)
        } else {
            None
        };
        for (from, to, _) in &edges {
            if local
                .as_ref()
                .is_none_or(|keys| keys.contains(from) && keys.contains(to))
            {
                *degree.entry(from.clone()).or_default() += 1;
                *degree.entry(to.clone()).or_default() += 1;
            }
        }
        let mut papers: Vec<_> = papers
            .into_iter()
            .filter(|p| local.as_ref().is_none_or(|keys| keys.contains(&p.cite_key)))
            .collect();
        papers.sort_by(|a, b| {
            (Some(&b.cite_key) == query.paper.as_ref())
                .cmp(&(Some(&a.cite_key) == query.paper.as_ref()))
                .then_with(|| degree[&b.cite_key].cmp(&degree[&a.cite_key]))
                .then_with(|| a.cite_key.cmp(&b.cite_key))
        });
        let mut truncated = papers.len() > NODE_CAP;
        papers.truncate(NODE_CAP);
        let ids: HashMap<_, _> = papers
            .iter()
            .enumerate()
            .map(|(index, p)| (&p.cite_key, index as u32))
            .collect();
        let mut graph_edges = Vec::new();
        for (from, to, kind) in edges {
            if let Some((&source, &target)) = ids.get(&from).zip(ids.get(&to)) {
                if graph_edges.len() == EDGE_CAP {
                    truncated = true;
                    break;
                }
                graph_edges.push(CitationEdge {
                    source,
                    target,
                    kind,
                });
            }
        }
        let coordinates = crate::graph::layout(
            &papers
                .iter()
                .map(|p| p.cite_key.as_str())
                .collect::<Vec<_>>(),
            &graph_edges
                .iter()
                .map(|e| (e.source, e.target))
                .collect::<Vec<_>>(),
        );
        let nodes = papers
            .into_iter()
            .zip(coordinates)
            .map(|(p, [x, y])| GraphNode {
                id: p.cite_key.to_string(),
                title: p.title,
                kind: GraphNodeKind::Paper,
                x,
                y,
                degree: degree[&p.cite_key],
                workspace: None,
            })
            .collect();
        Ok(CitationGraph {
            nodes,
            edges: graph_edges,
            truncated,
        })
    }
}

fn edges_from(conn: &rusqlite::Connection) -> Result<BTreeSet<Edge>> {
    let mut statement =
        conn.prepare_cached("SELECT src,dst,kind FROM paper_edges ORDER BY src,dst,kind")?;
    statement
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .map(|row| {
            let (from, to, kind) = row?;
            let kind = match kind.as_str() {
                "cites" => CitationKind::Cites,
                "extends" => CitationKind::Extends,
                "benchmarks" => CitationKind::Benchmarks,
                "contradicts" => CitationKind::Contradicts,
                _ => return Err(invalid("Unknown citation relationship")),
            };
            Ok((from.parse()?, to.parse()?, kind))
        })
        .collect()
}
