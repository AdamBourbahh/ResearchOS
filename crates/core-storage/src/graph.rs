//! Knowledge graph: nodes and edges from the link index, with a deterministic
//! force-directed layout computed in Rust (Barnes-Hut repulsion, spring attraction, gravity).

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use core_domain::{
    GraphData, GraphEdge, GraphNode, GraphNodeKind, GraphScope, LinkKind, WorkspaceId,
};
use rayon::prelude::*;
use rusqlite::Connection;

use crate::index::Index;
use crate::{Result, StorageError};

/// Natural distance between linked nodes, in world units.
const SPACING: f32 = 30.0;
/// Barnes-Hut opening angle (squared is compared against `(cell size / distance)^2`).
const THETA_SQ: f32 = 0.9 * 0.9;
const MAX_TREE_DEPTH: u32 = 24;
const NONE: u32 = u32::MAX;

struct RawNode {
    id: String,
    title: String,
    kind: GraphNodeKind,
    /// Lowercased link target of a `Missing` node.
    key: Option<String>,
    workspace: Option<WorkspaceId>,
}

struct RawGraph {
    nodes: Vec<RawNode>,
    edges: Vec<(u32, u32, LinkKind)>,
    note_index: HashMap<String, u32>,
    /// Best note per resolution key.
    by_key: HashMap<String, u32>,
    /// Unresolved `label:target` links (they look like typed embeds): (source, key, kind).
    /// Left out of a workspace graph; the library graph resolves them across workspaces.
    qualified: Vec<(u32, String, LinkKind)>,
}

/// One workspace of the library graph.
pub struct GraphPart<'a> {
    /// `None` for the open workspace.
    pub workspace: Option<WorkspaceId>,
    /// Lowercased names a link can use to point into this workspace (`[[label:note]]`).
    pub labels: Vec<String>,
    pub index: &'a Index,
}

/// `chart:exp`, `sota:name`, `hypothesis:H-01`: live embeds, not notes to be written.
pub(crate) fn is_typed_target(s: &str) -> bool {
    let Some((prefix, rest)) = s.split_once(':') else {
        return false;
    };
    prefix.len() <= 16
        && prefix.starts_with(|c: char| c.is_ascii_alphabetic())
        && prefix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !rest.is_empty()
        && !rest.starts_with(char::is_whitespace)
}

fn load_raw(index: &Index, conn: &Connection) -> Result<RawGraph> {
    let mut nodes: Vec<RawNode> = Vec::new();
    let mut note_index: HashMap<String, u32> = HashMap::new();
    {
        let mut stmt = conn.prepare_cached("SELECT id, title FROM notes ORDER BY id")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (id, title) = row?;
            note_index.insert(id.clone(), u32::try_from(nodes.len()).unwrap_or(NONE));
            nodes.push(RawNode {
                id,
                title,
                kind: GraphNodeKind::Note,
                key: None,
                workspace: None,
            });
        }
    }
    // Best resolution per key: lowest rank, then shortest id, then id.
    let mut by_key: HashMap<String, (u8, u32)> = HashMap::new();
    {
        let mut stmt = conn.prepare_cached("SELECT key, note_id, rank FROM note_keys")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, u8>(2)?,
            ))
        })?;
        for row in rows {
            let (key, id, rank) = row?;
            let Some(&idx) = note_index.get(&id) else {
                continue;
            };
            match by_key.entry(key) {
                Entry::Vacant(v) => {
                    v.insert((rank, idx));
                }
                Entry::Occupied(mut o) => {
                    let (cur_rank, cur_idx) = *o.get();
                    let (a, b) = (&nodes[idx as usize].id, &nodes[cur_idx as usize].id);
                    if (rank, a.chars().count(), a) < (cur_rank, b.chars().count(), b) {
                        o.insert((rank, idx));
                    }
                }
            }
        }
    }
    let papers = index.papers.read();
    let paper_label: HashMap<&str, &str> = papers
        .iter()
        .map(|p| (p.cite_key.as_str(), p.label.as_str()))
        .collect();

    let mut edges: Vec<(u32, u32, LinkKind)> = Vec::new();
    let mut qualified: Vec<(u32, String, LinkKind)> = Vec::new();
    let mut seen: HashSet<(u32, u32, LinkKind)> = HashSet::new();
    let mut paper_nodes: HashMap<String, u32> = HashMap::new();
    let mut missing_nodes: HashMap<String, u32> = HashMap::new();
    let mut link_rows: Vec<(String, String, String, String)> = {
        let mut stmt = conn.prepare_cached(
            "SELECT n.id, l.dst, l.dst_key, l.kind FROM links l JOIN notes n ON n.path = l.src",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    // Deterministic node creation order regardless of SQLite row order.
    link_rows.sort_unstable();
    for (src_id, dst, dst_key, kind) in link_rows {
        let (Some(&src), Ok(kind)) = (note_index.get(&src_id), kind.parse::<LinkKind>()) else {
            continue;
        };
        let target = match kind {
            LinkKind::Cite => {
                let key = dst.trim_start_matches('@');
                let Some(label) = paper_label.get(key) else {
                    continue;
                };
                *paper_nodes.entry(key.to_owned()).or_insert_with(|| {
                    nodes.push(RawNode {
                        id: format!("@{key}"),
                        title: (*label).to_owned(),
                        kind: GraphNodeKind::Paper,
                        key: None,
                        workspace: None,
                    });
                    u32::try_from(nodes.len() - 1).unwrap_or(NONE)
                })
            }
            LinkKind::Wikilink | LinkKind::Transclude => {
                match by_key.get(&dst_key).map(|&(_, i)| i) {
                    Some(t) => t,
                    None if dst_key.is_empty() => continue,
                    None if is_typed_target(&dst) => {
                        qualified.push((src, dst_key, kind));
                        continue;
                    }
                    None => *missing_nodes.entry(dst_key.clone()).or_insert_with(|| {
                        nodes.push(RawNode {
                            id: dst.clone(),
                            title: dst.clone(),
                            kind: GraphNodeKind::Missing,
                            key: Some(dst_key),
                            workspace: None,
                        });
                        u32::try_from(nodes.len() - 1).unwrap_or(NONE)
                    }),
                }
            }
        };
        if target != src && seen.insert((src, target, kind)) {
            edges.push((src, target, kind));
        }
    }
    Ok(RawGraph {
        nodes,
        edges,
        note_index,
        by_key: by_key.into_iter().map(|(k, (_, i))| (k, i)).collect(),
        qualified,
    })
}

/// Indices within `depth` hops of `start`, following edges in both directions.
fn neighbourhood(n: usize, edges: &[(u32, u32, LinkKind)], start: u32, depth: u32) -> Vec<bool> {
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); n];
    for &(a, b, _) in edges {
        adj[a as usize].push(b);
        adj[b as usize].push(a);
    }
    let mut keep = vec![false; n];
    keep[start as usize] = true;
    let mut frontier = vec![start];
    for _ in 0..depth {
        let mut next = Vec::new();
        for &u in &frontier {
            for &v in &adj[u as usize] {
                if !keep[v as usize] {
                    keep[v as usize] = true;
                    next.push(v);
                }
            }
        }
        frontier = next;
    }
    keep
}

impl Index {
    /// Notes (plus cited papers and unresolved link targets) and their links, with a
    /// force-directed layout. `Local` is the BFS neighbourhood (both directions) of a note.
    /// `Library` needs the other workspaces and is answered by [`library_graph`]; here it
    /// is the same as `Global`.
    pub fn graph(&self, scope: &GraphScope) -> Result<GraphData> {
        let raw = {
            let reader = self.reader.lock();
            load_raw(self, &reader)?
        };
        let n = raw.nodes.len();
        let keep = match scope {
            GraphScope::Global | GraphScope::Library => vec![true; n],
            GraphScope::Local { note, depth } => {
                let start = *raw
                    .note_index
                    .get(note.as_str())
                    .ok_or_else(|| StorageError::NotFound(format!("note {note}")))?;
                neighbourhood(n, &raw.edges, start, (*depth).clamp(1, 3))
            }
        };
        let centre = match scope {
            GraphScope::Local { note, .. } => raw.note_index.get(note.as_str()).copied(),
            GraphScope::Global | GraphScope::Library => None,
        };
        Ok(lay_out(&raw.nodes, &raw.edges, keep, centre))
    }
}

/// Where an unresolved link target `key` of part `from` points in the library: a
/// `label:note` target names a workspace, a plain target must belong to exactly one other
/// workspace.
fn resolve_across(
    parts: &[GraphPart<'_>],
    raws: &[RawGraph],
    from: usize,
    key: &str,
) -> Option<(usize, u32)> {
    for (j, part) in parts.iter().enumerate() {
        for label in &part.labels {
            if let Some(rest) = key
                .strip_prefix(label.as_str())
                .and_then(|r| r.strip_prefix(':'))
                && let Some(&t) = raws[j].by_key.get(rest.trim())
            {
                return Some((j, t));
            }
        }
    }
    let mut owners = raws
        .iter()
        .enumerate()
        .filter(|(j, _)| *j != from)
        .filter_map(|(j, r)| r.by_key.get(key).map(|&t| (j, t)));
    let first = owners.next()?;
    owners.next().is_none().then_some(first)
}

/// Every note of every workspace in `parts` with the links between them (cross-workspace
/// links resolved by [`resolve_across`]), laid out together.
pub fn library_graph(parts: &[GraphPart<'_>]) -> Result<GraphData> {
    let raws: Vec<RawGraph> = parts
        .par_iter()
        .map(|p| {
            let reader = p.index.reader.lock();
            let mut raw = load_raw(p.index, &reader)?;
            for node in &mut raw.nodes {
                node.workspace.clone_from(&p.workspace);
            }
            Ok(raw)
        })
        .collect::<Result<_>>()?;

    let mut nodes: Vec<RawNode> = Vec::new();
    let mut map: Vec<Vec<u32>> = Vec::with_capacity(raws.len());
    let mut deferred: Vec<(usize, usize, (usize, u32))> = Vec::new();
    for (i, raw) in raws.iter().enumerate() {
        let mut local = vec![NONE; raw.nodes.len()];
        for (idx, node) in raw.nodes.iter().enumerate() {
            let target = node
                .key
                .as_deref()
                .filter(|_| node.kind == GraphNodeKind::Missing)
                .and_then(|key| resolve_across(parts, &raws, i, key));
            if let Some(target) = target {
                deferred.push((i, idx, target));
                continue;
            }
            local[idx] = u32::try_from(nodes.len()).unwrap_or(NONE);
            nodes.push(RawNode {
                id: node.id.clone(),
                title: node.title.clone(),
                kind: node.kind,
                key: None,
                workspace: node.workspace.clone(),
            });
        }
        map.push(local);
    }
    for (i, idx, (j, t)) in deferred {
        map[i][idx] = map[j][t as usize];
    }

    let mut edges: Vec<(u32, u32, LinkKind)> = Vec::new();
    let mut seen: HashSet<(u32, u32, LinkKind)> = HashSet::new();
    let mut push = |a: u32, b: u32, kind: LinkKind| {
        if a != NONE && b != NONE && a != b && seen.insert((a, b, kind)) {
            edges.push((a, b, kind));
        }
    };
    for (i, raw) in raws.iter().enumerate() {
        for &(a, b, kind) in &raw.edges {
            push(map[i][a as usize], map[i][b as usize], kind);
        }
        for (src, key, kind) in &raw.qualified {
            if let Some((j, t)) = resolve_across(parts, &raws, i, key) {
                push(map[i][*src as usize], map[j][t as usize], *kind);
            }
        }
    }
    let keep = vec![true; nodes.len()];
    Ok(lay_out(&nodes, &edges, keep, None))
}

/// Cap `keep` at `GraphData::MAX_NODES` (highest degree first, `centre` pinned), renumber the
/// kept nodes and lay them out.
fn lay_out(
    raw_nodes: &[RawNode],
    raw_edges: &[(u32, u32, LinkKind)],
    mut keep: Vec<bool>,
    centre: Option<u32>,
) -> GraphData {
    let n = raw_nodes.len();
    let mut truncated = false;
    let kept_count = keep.iter().filter(|k| **k).count();
    if kept_count > GraphData::MAX_NODES {
        truncated = true;
        let mut degree = vec![0_u32; n];
        for &(a, b, _) in raw_edges {
            if keep[a as usize] && keep[b as usize] {
                degree[a as usize] += 1;
                degree[b as usize] += 1;
            }
        }
        let mut order: Vec<usize> = (0..n).filter(|&i| keep[i]).collect();
        order.sort_by(|&a, &b| {
            let pin = |i: usize| centre.is_some_and(|c| c as usize == i);
            pin(b)
                .cmp(&pin(a))
                .then(degree[b].cmp(&degree[a]))
                .then_with(|| raw_nodes[a].id.cmp(&raw_nodes[b].id))
        });
        keep = vec![false; n];
        for &i in order.iter().take(GraphData::MAX_NODES) {
            keep[i] = true;
        }
    }

    // Renumber the kept nodes in their original (deterministic) order.
    let mut new_index = vec![NONE; n];
    let mut order: Vec<usize> = Vec::with_capacity(GraphData::MAX_NODES.min(n));
    for (i, k) in keep.iter().enumerate() {
        if *k {
            new_index[i] = u32::try_from(order.len()).unwrap_or(NONE);
            order.push(i);
        }
    }
    let edges: Vec<GraphEdge> = raw_edges
        .iter()
        .filter(|(a, b, _)| keep[*a as usize] && keep[*b as usize])
        .map(|&(a, b, kind)| GraphEdge {
            source: new_index[a as usize],
            target: new_index[b as usize],
            kind,
        })
        .collect();
    let mut degree = vec![0_u32; order.len()];
    for e in &edges {
        degree[e.source as usize] += 1;
        degree[e.target as usize] += 1;
    }
    let ids: Vec<&str> = order.iter().map(|&i| raw_nodes[i].id.as_str()).collect();
    let pairs: Vec<(u32, u32)> = edges.iter().map(|e| (e.source, e.target)).collect();
    let positions = layout(&ids, &pairs);
    let nodes = order
        .iter()
        .zip(&positions)
        .zip(&degree)
        .map(|((&i, p), &degree)| GraphNode {
            id: raw_nodes[i].id.clone(),
            title: raw_nodes[i].title.clone(),
            kind: raw_nodes[i].kind,
            x: p[0],
            y: p[1],
            degree,
            workspace: raw_nodes[i].workspace.clone(),
        })
        .collect();
    GraphData {
        nodes,
        edges,
        truncated,
    }
}

// ---------------------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------------------

fn fnv1a64(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Uniform in `[0, 1)` from 32 bits.
fn unit(bits: u64) -> f32 {
    (bits & 0xFFFF_FFFF) as f32 / 4_294_967_296.0
}

#[derive(Clone, Copy)]
struct Cell {
    cx: f32,
    cy: f32,
    half: f32,
    mass: f32,
    sx: f32,
    sy: f32,
    child: [u32; 4],
    body: u32,
}

impl Cell {
    fn new(cx: f32, cy: f32, half: f32) -> Self {
        Self {
            cx,
            cy,
            half,
            mass: 0.0,
            sx: 0.0,
            sy: 0.0,
            child: [NONE; 4],
            body: NONE,
        }
    }

    fn is_leaf(&self) -> bool {
        self.child == [NONE; 4]
    }
}

struct Tree {
    cells: Vec<Cell>,
}

impl Tree {
    fn build(pos: &[[f32; 2]]) -> Self {
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in pos {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let half = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / 2.0).max(1.0) + 1.0;
        let mut tree = Self {
            cells: Vec::with_capacity(pos.len() * 2 + 1),
        };
        tree.cells.push(Cell::new(
            (lo[0] + hi[0]) / 2.0,
            (lo[1] + hi[1]) / 2.0,
            half,
        ));
        for (i, p) in pos.iter().enumerate() {
            tree.insert(pos, u32::try_from(i).unwrap_or(NONE), *p);
        }
        tree
    }

    fn quadrant(&self, c: usize, p: [f32; 2]) -> usize {
        let cell = &self.cells[c];
        usize::from(p[0] >= cell.cx) | (usize::from(p[1] >= cell.cy) << 1)
    }

    fn child_of(&mut self, c: usize, q: usize) -> usize {
        if self.cells[c].child[q] == NONE {
            let cell = self.cells[c];
            let h = cell.half / 2.0;
            let cx = cell.cx + if q & 1 == 1 { h } else { -h };
            let cy = cell.cy + if q & 2 == 2 { h } else { -h };
            self.cells.push(Cell::new(cx, cy, h));
            self.cells[c].child[q] = u32::try_from(self.cells.len() - 1).unwrap_or(NONE);
        }
        self.cells[c].child[q] as usize
    }

    fn insert(&mut self, pos: &[[f32; 2]], body: u32, p: [f32; 2]) {
        let mut c = 0_usize;
        let mut depth = 0;
        loop {
            {
                let cell = &mut self.cells[c];
                cell.mass += 1.0;
                cell.sx += p[0];
                cell.sy += p[1];
            }
            if self.cells[c].is_leaf() {
                if self.cells[c].body == NONE {
                    self.cells[c].body = body;
                    return;
                }
                if depth >= MAX_TREE_DEPTH {
                    return; // coincident points: they share this leaf's centre of mass
                }
                let other = self.cells[c].body;
                self.cells[c].body = NONE;
                let q = self.quadrant(c, pos[other as usize]);
                let child = self.child_of(c, q);
                let cell = &mut self.cells[child];
                cell.mass = 1.0;
                cell.sx = pos[other as usize][0];
                cell.sy = pos[other as usize][1];
                cell.body = other;
            }
            let q = self.quadrant(c, p);
            c = self.child_of(c, q);
            depth += 1;
        }
    }

    /// Repulsive force on body `i` at `p` (FR: `k^2 / d` per unit mass).
    fn repulsion(&self, i: u32, p: [f32; 2]) -> [f32; 2] {
        let k2 = SPACING * SPACING;
        let mut stack = [0_u32; 160];
        let mut sp = 1;
        let (mut fx, mut fy) = (0.0_f32, 0.0_f32);
        while sp > 0 {
            sp -= 1;
            let cell = &self.cells[stack[sp] as usize];
            if cell.mass == 0.0 {
                continue;
            }
            let (mx, my) = (cell.sx / cell.mass, cell.sy / cell.mass);
            let (mut dx, mut dy) = (p[0] - mx, p[1] - my);
            let mut d2 = dx * dx + dy * dy;
            if cell.is_leaf() {
                if cell.body == i && cell.mass == 1.0 {
                    continue;
                }
                if d2 < 1e-4 {
                    // Coincident bodies: separate along a deterministic direction.
                    let a = (i % 16) as f32 * std::f32::consts::FRAC_PI_8;
                    dx = 0.01 * (1.0 + a.fract());
                    dy = 0.01 * (1.0 - a.fract());
                    d2 = dx * dx + dy * dy;
                }
                let f = k2 * cell.mass / d2;
                fx += dx * f;
                fy += dy * f;
            } else {
                let size = cell.half * 2.0;
                if size * size < THETA_SQ * d2 {
                    let f = k2 * cell.mass / d2;
                    fx += dx * f;
                    fy += dy * f;
                } else {
                    for &c in &cell.child {
                        if c != NONE {
                            stack[sp] = c;
                            sp += 1;
                        }
                    }
                }
            }
        }
        [fx, fy]
    }
}

fn find(parent: &mut [u32], mut x: u32) -> u32 {
    while parent[x as usize] != x {
        parent[x as usize] = parent[parent[x as usize] as usize];
        x = parent[x as usize];
    }
    x
}

/// Lay out every connected component separately, then pack them compactly: the largest at
/// the origin, the others on a spiral just outside the already placed ones.
pub(crate) fn layout(ids: &[&str], edges: &[(u32, u32)]) -> Vec<[f32; 2]> {
    let n = ids.len();
    let mut parent: Vec<u32> = (0..n as u32).collect();
    for &(a, b) in edges {
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if ra != rb {
            parent[ra.max(rb) as usize] = ra.min(rb);
        }
    }
    let mut comps: Vec<Vec<u32>> = Vec::new();
    let mut slot = vec![u32::MAX; n];
    for i in 0..n as u32 {
        let r = find(&mut parent, i) as usize;
        if slot[r] == u32::MAX {
            slot[r] = comps.len() as u32;
            comps.push(Vec::new());
        }
        comps[slot[r] as usize].push(i);
    }
    if comps.len() <= 1 {
        return layout_component(ids, edges);
    }
    let mut local = vec![0_u32; n];
    for c in &comps {
        for (k, &i) in c.iter().enumerate() {
            local[i as usize] = k as u32;
        }
    }
    let mut comp_edges: Vec<Vec<(u32, u32)>> = vec![Vec::new(); comps.len()];
    for &(a, b) in edges {
        comp_edges[slot[find(&mut parent, a) as usize] as usize]
            .push((local[a as usize], local[b as usize]));
    }
    let mut order: Vec<usize> = (0..comps.len()).collect();
    order.sort_by(|&a, &b| {
        comps[b]
            .len()
            .cmp(&comps[a].len())
            .then_with(|| ids[comps[a][0] as usize].cmp(ids[comps[b][0] as usize]))
    });
    let mut out = vec![[0.0_f32; 2]; n];
    let mut placed: Vec<([f32; 2], f32)> = Vec::new();
    let mut start_r = 0.0_f32;
    for &c in &order {
        let sub: Vec<&str> = comps[c].iter().map(|&i| ids[i as usize]).collect();
        let pos = layout_component(&sub, &comp_edges[c]);
        let radius = pos
            .iter()
            .map(|p| (p[0] * p[0] + p[1] * p[1]).sqrt())
            .fold(0.0, f32::max)
            + SPACING / 2.0;
        let centre = if placed.is_empty() {
            [0.0, 0.0]
        } else {
            let mut r = start_r;
            let mut angle = 0.0_f32;
            loop {
                let cand = [r * angle.cos(), r * angle.sin()];
                let free = placed.iter().all(|(p, pr)| {
                    let (dx, dy) = (p[0] - cand[0], p[1] - cand[1]);
                    (dx * dx + dy * dy).sqrt() >= pr + radius
                });
                if free {
                    start_r = (r - SPACING).max(0.0);
                    break cand;
                }
                angle += 2.4;
                r += SPACING * 0.06;
            }
        };
        placed.push((centre, radius));
        for (k, &i) in comps[c].iter().enumerate() {
            out[i as usize] = [pos[k][0] + centre[0], pos[k][1] + centre[1]];
        }
    }
    let inv = 1.0 / n as f32;
    let (mx, my) = out
        .iter()
        .fold((0.0, 0.0), |(x, y), p| (x + p[0] * inv, y + p[1] * inv));
    for p in &mut out {
        p[0] -= mx;
        p[1] -= my;
    }
    out
}

/// Positions for `ids` (hash-seeded start, so the same graph always lays out the same way),
/// centred on the origin and scaled so the median linked pair is `SPACING` apart.
fn layout_component(ids: &[&str], edges: &[(u32, u32)]) -> Vec<[f32; 2]> {
    let n = ids.len();
    match n {
        0 => return Vec::new(),
        1 => return vec![[0.0, 0.0]],
        _ => {}
    }
    // Undirected unique pairs in CSR form.
    let mut pairs: Vec<(u32, u32)> = edges
        .iter()
        .filter(|(a, b)| a != b)
        .map(|&(a, b)| (a.min(b), a.max(b)))
        .collect();
    pairs.sort_unstable();
    pairs.dedup();
    let mut offsets = vec![0_u32; n + 1];
    for &(a, b) in &pairs {
        offsets[a as usize + 1] += 1;
        offsets[b as usize + 1] += 1;
    }
    for i in 0..n {
        offsets[i + 1] += offsets[i];
    }
    let mut fill = offsets.clone();
    let mut neighbours = vec![0_u32; pairs.len() * 2];
    for &(a, b) in &pairs {
        neighbours[fill[a as usize] as usize] = b;
        fill[a as usize] += 1;
        neighbours[fill[b as usize] as usize] = a;
        fill[b as usize] += 1;
    }

    let r0 = SPACING * (n as f32).sqrt() * 0.6;
    let mut pos: Vec<[f32; 2]> = ids
        .iter()
        .map(|id| {
            let h = fnv1a64(id);
            [(unit(h) * 2.0 - 1.0) * r0, (unit(h >> 32) * 2.0 - 1.0) * r0]
        })
        .collect();

    let iterations = (400_000 / n).clamp(60, 300);
    let t0 = r0 * 0.2 + SPACING;
    let gravity = 0.04_f32;
    for it in 0..iterations {
        let t = t0 * (1.0 - it as f32 / iterations as f32) + 0.05;
        let tree = Tree::build(&pos);
        let current = &pos;
        let next: Vec<[f32; 2]> = (0..n)
            .into_par_iter()
            .with_min_len(128)
            .map(|i| {
                let p = current[i];
                let [mut fx, mut fy] = tree.repulsion(i as u32, p);
                for &j in &neighbours[offsets[i] as usize..offsets[i + 1] as usize] {
                    let q = current[j as usize];
                    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
                    let d = (dx * dx + dy * dy).sqrt();
                    // FR attraction d^2 / k along the unit vector = (dx, dy) * d / k.
                    fx += dx * d / SPACING;
                    fy += dy * d / SPACING;
                }
                fx -= p[0] * gravity;
                fy -= p[1] * gravity;
                let len = (fx * fx + fy * fy).sqrt();
                if len > 0.0 && len.is_finite() {
                    let step = len.min(t) / len;
                    [p[0] + fx * step, p[1] + fy * step]
                } else {
                    p
                }
            })
            .collect();
        pos = next;
    }

    // Centre on the origin, scale so linked nodes sit ~SPACING apart.
    let inv = 1.0 / n as f32;
    let (cx, cy) = pos
        .iter()
        .fold((0.0, 0.0), |(x, y), p| (x + p[0], y + p[1]));
    let (cx, cy) = (cx * inv, cy * inv);
    let mut lengths: Vec<f32> = pairs
        .iter()
        .map(|&(a, b)| {
            let (p, q) = (pos[a as usize], pos[b as usize]);
            ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()
        })
        .collect();
    let scale = if lengths.is_empty() {
        1.0
    } else {
        let mid = lengths.len() / 2;
        let (_, median, _) = lengths.select_nth_unstable_by(mid, f32::total_cmp);
        if *median > 1e-3 {
            (SPACING / *median).clamp(0.05, 20.0)
        } else {
            1.0
        }
    };
    pos.iter()
        .map(|p| {
            let (x, y) = ((p[0] - cx) * scale, (p[1] - cy) * scale);
            if x.is_finite() && y.is_finite() {
                [x, y]
            } else {
                [0.0, 0.0]
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(n: usize) -> (Vec<String>, Vec<(u32, u32)>) {
        let ids: Vec<String> = (0..n).map(|i| format!("n{i}")).collect();
        let edges = (0..n as u32).map(|i| (i, (i + 1) % n as u32)).collect();
        (ids, edges)
    }

    fn run(ids: &[String], edges: &[(u32, u32)]) -> Vec<[f32; 2]> {
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        layout(&refs, edges)
    }

    #[test]
    fn trivial_layouts() {
        assert!(run(&[], &[]).is_empty());
        assert_eq!(run(&["a".into()], &[]), [[0.0, 0.0]]);
        let two = run(&["a".into(), "b".into()], &[(0, 1)]);
        let d = ((two[0][0] - two[1][0]).powi(2) + (two[0][1] - two[1][1]).powi(2)).sqrt();
        assert!((d - SPACING).abs() < 0.5, "{d}");
    }

    #[test]
    fn layout_is_deterministic_finite_and_centred() {
        let (ids, edges) = ring(200);
        let a = run(&ids, &edges);
        let b = run(&ids, &edges);
        assert_eq!(a, b);
        assert!(a.iter().all(|p| p[0].is_finite() && p[1].is_finite()));
        let (sx, sy) = a.iter().fold((0.0, 0.0), |(x, y), p| (x + p[0], y + p[1]));
        assert!(sx.abs() / 200.0 < 0.5 && sy.abs() / 200.0 < 0.5);
    }

    #[test]
    fn linked_nodes_are_closer_than_unlinked_and_spacing_is_about_thirty() {
        // Two cliques-by-chain far apart in id space.
        let ids: Vec<String> = (0..40).map(|i| format!("node-{i}")).collect();
        let mut edges: Vec<(u32, u32)> = (0..19).map(|i| (i, i + 1)).collect();
        edges.extend((20..39).map(|i| (i, i + 1)));
        let pos = run(&ids, &edges);
        let dist = |a: usize, b: usize| {
            ((pos[a][0] - pos[b][0]).powi(2) + (pos[a][1] - pos[b][1]).powi(2)).sqrt()
        };
        let mut linked: Vec<f32> = edges
            .iter()
            .map(|&(a, b)| dist(a as usize, b as usize))
            .collect();
        linked.sort_by(f32::total_cmp);
        let median = linked[linked.len() / 2];
        assert!((median - SPACING).abs() < 1.0, "{median}");
        // The two chains do not collapse onto each other.
        let min_cross = (0..20)
            .flat_map(|a| (20..40).map(move |b| (a, b)))
            .map(|(a, b)| dist(a, b))
            .fold(f32::MAX, f32::min);
        assert!(min_cross > 3.0, "{min_cross}");
    }

    fn bbox(pos: &[[f32; 2]]) -> f32 {
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in pos {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        (hi[0] - lo[0]).max(hi[1] - lo[1])
    }

    #[test]
    fn isolated_nodes_stay_compact_around_the_cluster() {
        for k in [1_usize, 3, 10, 40] {
            let ids: Vec<String> = (0..5 + k).map(|i| format!("node-{i}")).collect();
            let edges: Vec<(u32, u32)> = vec![(0, 1), (1, 2), (2, 3), (3, 4), (0, 4)];
            let all = run(&ids, &edges);
            let cluster = bbox(&all[..5]);
            let total = bbox(&all);
            let margin = 60.0 * (k as f32).sqrt();
            assert!(
                total <= cluster * 2.0 + margin,
                "k={k}: {total} vs {cluster}"
            );
            assert_eq!(all, run(&ids, &edges), "deterministic");
            let mut lens: Vec<f32> = edges
                .iter()
                .map(|&(a, b)| {
                    let (p, q) = (all[a as usize], all[b as usize]);
                    ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()
                })
                .collect();
            lens.sort_by(f32::total_cmp);
            assert!((lens[2] - SPACING).abs() < 1.5, "{}", lens[2]);
            // Isolated nodes do not overlap each other.
            for a in 5..all.len() {
                for b in a + 1..all.len() {
                    let d =
                        ((all[a][0] - all[b][0]).powi(2) + (all[a][1] - all[b][1]).powi(2)).sqrt();
                    assert!(d > 10.0, "k={k}: {a},{b} at {d}");
                }
            }
        }
    }
    #[test]
    fn coincident_ids_do_not_produce_nan() {
        let ids: Vec<String> = vec!["same".into(); 50];
        let pos = run(&ids, &[]);
        assert!(pos.iter().all(|p| p[0].is_finite() && p[1].is_finite()));
    }

    #[test]
    fn typed_targets() {
        assert!(is_typed_target("chart:exp"));
        assert!(is_typed_target("hypothesis:H-01"));
        assert!(!is_typed_target("Note: subtitle"));
        assert!(!is_typed_target("plain"));
    }

    #[test]
    fn neighbourhood_respects_depth() {
        let edges = [
            (0, 1, LinkKind::Wikilink),
            (1, 2, LinkKind::Wikilink),
            (2, 3, LinkKind::Wikilink),
        ];
        let k = neighbourhood(5, &edges, 0, 2);
        assert_eq!(k, [true, true, true, false, false]);
        let k = neighbourhood(5, &edges, 3, 1);
        assert_eq!(k, [false, false, true, true, false]);
    }
}
