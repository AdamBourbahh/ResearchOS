import { describe, expect, it } from "vitest";
import {
  boundsOf, boundsOfXY, clampZoom, fitBounds, MAX_ZOOM, MIN_ZOOM, nodeRadius, panBy, screenToWorld, worldToScreen, zoomAround,
} from "./graphCamera";

const size = { w: 800, h: 600 };

describe("graph camera", () => {
  it("world <-> screen round-trips and centres the camera point", () => {
    const cam = { x: 10, y: -5, zoom: 2.5 };
    expect(worldToScreen(cam, size, 10, -5)).toEqual({ x: 400, y: 300 });
    const s = worldToScreen(cam, size, 33, 7);
    const w = screenToWorld(cam, size, s.x, s.y);
    expect(w.x).toBeCloseTo(33);
    expect(w.y).toBeCloseTo(7);
  });

  it("zoomAround keeps the world point under the cursor fixed", () => {
    const cam = { x: 0, y: 0, zoom: 1 };
    const before = screenToWorld(cam, size, 650, 120);
    const z = zoomAround(cam, size, 3, 650, 120);
    expect(z.zoom).toBe(3);
    const after = screenToWorld(z, size, 650, 120);
    expect(after.x).toBeCloseTo(before.x);
    expect(after.y).toBeCloseTo(before.y);
  });

  it("zoomAround at the centre does not move the camera, and clamps", () => {
    const z = zoomAround({ x: 4, y: 4, zoom: 1 }, size, 2, 400, 300);
    expect(z).toEqual({ x: 4, y: 4, zoom: 2 });
    const cam = { x: 0, y: 0, zoom: MAX_ZOOM };
    expect(zoomAround(cam, size, 10, 0, 0)).toBe(cam);
    expect(clampZoom(1e-9)).toBe(MIN_ZOOM);
  });

  it("panBy moves content with the pointer", () => {
    const cam = panBy({ x: 0, y: 0, zoom: 2 }, 100, -40);
    expect(cam).toEqual({ x: -50, y: 20, zoom: 2 });
    const p = worldToScreen(cam, size, 0, 0);
    expect(p).toEqual({ x: 500, y: 260 });
  });

  it("fitBounds shows the whole box with padding, centred", () => {
    const cam = fitBounds({ minX: -100, minY: -50, maxX: 300, maxY: 150 }, size, 40);
    expect(cam.x).toBe(100);
    expect(cam.y).toBe(50);
    expect(cam.zoom).toBeCloseTo(Math.min((800 - 80) / 400, (600 - 80) / 200));
    const tl = worldToScreen(cam, size, -100, -50);
    const br = worldToScreen(cam, size, 300, 150);
    for (const v of [tl.x, tl.y]) expect(v).toBeGreaterThanOrEqual(40 - 1e-6);
    expect(br.x).toBeLessThanOrEqual(760 + 1e-6);
    expect(br.y).toBeLessThanOrEqual(560 + 1e-6);
  });

  it("fitBounds handles empty, single-point and degenerate (line) inputs", () => {
    expect(fitBounds(null, size)).toEqual({ x: 0, y: 0, zoom: 1 });
    expect(fitBounds({ minX: 5, minY: 5, maxX: 5, maxY: 5 }, size)).toEqual({ x: 5, y: 5, zoom: 1 });
    const line = fitBounds({ minX: 0, minY: 0, maxX: 100, maxY: 0 }, size, 50);
    expect(line.zoom).toBeCloseTo(7);
    expect(fitBounds({ minX: 0, minY: 0, maxX: 1, maxY: 1 }, { w: 0, h: 0 })).toEqual({ x: 0, y: 0, zoom: 1 });
  });

  it("bounds helpers agree", () => {
    const pts = [{ x: 1, y: 9 }, { x: -3, y: 2 }, { x: 5, y: -4 }];
    const b = boundsOf(pts);
    expect(b).toEqual({ minX: -3, minY: -4, maxX: 5, maxY: 9 });
    expect(boundsOfXY([1, -3, 5], [9, 2, -4])).toEqual(b);
    expect(boundsOf([])).toBeNull();
    expect(boundsOfXY([], [])).toBeNull();
  });

  it("node radius grows with degree but is bounded", () => {
    expect(nodeRadius(0)).toBeLessThan(nodeRadius(4));
    expect(nodeRadius(4)).toBeLessThan(nodeRadius(25));
    expect(nodeRadius(1e6)).toBe(11);
  });
});
