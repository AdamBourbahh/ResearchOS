import { describe, expect, it } from "vitest";
import { buildGraphModel, hitNode } from "./graphModel";
import { SpatialGrid } from "./spatialGrid";

describe("SpatialGrid", () => {
  const xs = [0, 10, 10.5, -20, 100];
  const ys = [0, 10, 10.2, 5, -100];
  const grid = new SpatialGrid(xs, ys);

  it("returns the closest point whose radius contains the query", () => {
    expect(grid.nearest(0.5, 0.5, 5, () => 2)).toBe(0);
    expect(grid.nearest(10.4, 10.1, 5, () => 2)).toBe(2);
    expect(grid.nearest(10.1, 10.0, 5, () => 2)).toBe(1);
  });

  it("misses when outside every radius", () => {
    expect(grid.nearest(50, 50, 5, () => 2)).toBe(-1);
    expect(grid.nearest(2, 0, 5, () => 1)).toBe(-1);
  });

  it("honours per-node radii", () => {
    expect(grid.nearest(-17, 5, 5, (i) => (i === 3 ? 4 : 1))).toBe(3);
    expect(grid.nearest(-17, 5, 5, () => 1)).toBe(-1);
  });

  it("matches brute force on random points", () => {
    let seed = 7;
    const rnd = () => (seed = (seed * 1664525 + 1013904223) % 4294967296) / 4294967296;
    const n = 3000;
    const px = Float64Array.from({ length: n }, () => rnd() * 1000 - 500);
    const py = Float64Array.from({ length: n }, () => rnd() * 1000 - 500);
    const g = new SpatialGrid(px, py);
    for (let q = 0; q < 200; q++) {
      const x = rnd() * 1000 - 500, y = rnd() * 1000 - 500, r = 12;
      let best = -1, bd = Infinity;
      for (let i = 0; i < n; i++) {
        const d = (px[i]! - x) ** 2 + (py[i]! - y) ** 2;
        if (d <= r * r && d < bd) { best = i; bd = d; }
      }
      expect(g.nearest(x, y, r, () => r)).toBe(best);
    }
  });

  it("inRect returns the points inside", () => {
    expect(grid.inRect(-1, -1, 11, 11).sort()).toEqual([0, 1, 2]);
    expect(grid.inRect(1000, 1000, 2000, 2000)).toEqual([]);
  });

  it("handles empty and single-point sets", () => {
    expect(new SpatialGrid([], []).nearest(0, 0, 10, () => 5)).toBe(-1);
    expect(new SpatialGrid([3], [4]).nearest(3, 4, 1, () => 1)).toBe(0);
  });
});

describe("graph model hit-testing", () => {
  const data = {
    nodes: [
      { id: "a", title: "A", kind: "note" as const, x: 0, y: 0, degree: 2, workspace: null },
      { id: "b", title: "B", kind: "paper" as const, x: 100, y: 0, degree: 1, workspace: null },
      { id: "c", title: "C", kind: "missing" as const, x: 0, y: 100, degree: 1, workspace: null },
    ],
    edges: [
      { source: 0, target: 1, kind: "wikilink" as const },
      { source: 0, target: 2, kind: "cite" as const },
      { source: 0, target: 9, kind: "wikilink" as const },
    ],
    truncated: false,
  };
  const m = buildGraphModel(data);
  const size = { w: 400, h: 400 };

  it("builds CSR adjacency and drops edges with bad indices", () => {
    expect(m.esrc).toHaveLength(2);
    const nb = (i: number) => [...m.adj.slice(m.adjStart[i]!, m.adjStart[i + 1]!)].sort();
    expect(nb(0)).toEqual([1, 2]);
    expect(nb(1)).toEqual([0]);
    expect(m.kind[1]).toBe(1);
  });

  it("hit-tests in screen space at different zooms", () => {
    const cam = { x: 0, y: 0, zoom: 1 };
    expect(hitNode(m, cam, size, 200, 200)).toBe(0);
    expect(hitNode(m, cam, size, 300, 200)).toBe(1);
    expect(hitNode(m, cam, size, 250, 250)).toBe(-1);
    const zoomed = { x: 100, y: 0, zoom: 4 };
    expect(hitNode(m, zoomed, size, 200, 200)).toBe(1);
    expect(hitNode(m, zoomed, size, 200 + 40, 200)).toBe(-1);
  });
});
