import type { GraphData } from "../bindings/GraphData";
import { nodeRadius } from "./graphCamera";
import { SpatialGrid } from "./spatialGrid";

/** Typed-array view of a GraphData for allocation-free drawing and hit-testing. */
export interface GraphModel {
  data: GraphData;
  n: number;
  xs: Float64Array;
  ys: Float64Array;
  /** Screen-space radius in px per node. */
  radius: Float32Array;
  /** 0 note, 1 paper, 2 missing */
  kind: Uint8Array;
  esrc: Int32Array;
  edst: Int32Array;
  /** 0 wikilink, 1 cite, 2 transclude */
  ekind: Uint8Array;
  /** CSR adjacency: neighbours of i are adj[adjStart[i] .. adjStart[i+1]). */
  adjStart: Int32Array;
  adj: Int32Array;
  grid: SpatialGrid;
  maxRadius: number;
}

const NODE_KIND = { note: 0, paper: 1, missing: 2 } as const;
const EDGE_KIND = { wikilink: 0, cite: 1, transclude: 2 } as const;

export function buildGraphModel(data: GraphData): GraphModel {
  const n = data.nodes.length;
  const xs = new Float64Array(n);
  const ys = new Float64Array(n);
  const radius = new Float32Array(n);
  const kind = new Uint8Array(n);
  let maxRadius = 0;
  for (let i = 0; i < n; i++) {
    const nd = data.nodes[i]!;
    xs[i] = nd.x;
    ys[i] = nd.y;
    kind[i] = NODE_KIND[nd.kind];
    radius[i] = nodeRadius(nd.degree);
    if (radius[i]! > maxRadius) maxRadius = radius[i]!;
  }
  const edges = data.edges.filter((e) => e.source >= 0 && e.source < n && e.target >= 0 && e.target < n);
  const m = edges.length;
  const esrc = new Int32Array(m);
  const edst = new Int32Array(m);
  const ekind = new Uint8Array(m);
  const deg = new Int32Array(n + 1);
  for (let k = 0; k < m; k++) {
    const e = edges[k]!;
    esrc[k] = e.source;
    edst[k] = e.target;
    ekind[k] = EDGE_KIND[e.kind];
    deg[e.source]!++;
    deg[e.target]!++;
  }
  const adjStart = new Int32Array(n + 1);
  for (let i = 0; i < n; i++) adjStart[i + 1] = adjStart[i]! + deg[i]!;
  const fill = adjStart.slice(0, n);
  const adj = new Int32Array(adjStart[n]!);
  for (let k = 0; k < m; k++) {
    adj[fill[esrc[k]!]!++] = edst[k]!;
    adj[fill[edst[k]!]!++] = esrc[k]!;
  }
  return { data, n, xs, ys, radius, kind, esrc, edst, ekind, adjStart, adj, grid: new SpatialGrid(xs, ys), maxRadius };
}

/** Hit-test in screen space: node under (sx, sy), or -1. */
export function hitNode(
  m: GraphModel,
  cam: { x: number; y: number; zoom: number },
  size: { w: number; h: number },
  sx: number,
  sy: number,
): number {
  const wx = (sx - size.w / 2) / cam.zoom + cam.x;
  const wy = (sy - size.h / 2) / cam.zoom + cam.y;
  const slop = 3;
  return m.grid.nearest(wx, wy, (m.maxRadius + slop) / cam.zoom, (i) => (m.radius[i]! + slop) / cam.zoom);
}
