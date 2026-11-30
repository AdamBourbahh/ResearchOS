/** `x`,`y` is the world point shown at the centre of the viewport; `zoom` is screen px per world unit. */
export interface Camera { x: number; y: number; zoom: number }
export interface Size { w: number; h: number }
export interface Bounds { minX: number; minY: number; maxX: number; maxY: number }

export const MIN_ZOOM = 0.02;
export const MAX_ZOOM = 40;

export const clampZoom = (z: number): number => Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, z));

export function worldToScreen(cam: Camera, size: Size, wx: number, wy: number): { x: number; y: number } {
  return { x: (wx - cam.x) * cam.zoom + size.w / 2, y: (wy - cam.y) * cam.zoom + size.h / 2 };
}

export function screenToWorld(cam: Camera, size: Size, sx: number, sy: number): { x: number; y: number } {
  return { x: (sx - size.w / 2) / cam.zoom + cam.x, y: (sy - size.h / 2) / cam.zoom + cam.y };
}

/** Zoom by `factor` keeping the world point under screen (sx, sy) fixed. */
export function zoomAround(cam: Camera, size: Size, factor: number, sx: number, sy: number): Camera {
  const zoom = clampZoom(cam.zoom * factor);
  if (zoom === cam.zoom) return cam;
  const before = screenToWorld(cam, size, sx, sy);
  const next = { ...cam, zoom };
  const after = screenToWorld(next, size, sx, sy);
  return { x: cam.x + before.x - after.x, y: cam.y + before.y - after.y, zoom };
}

/** Drag the content by (dx, dy) screen pixels. */
export function panBy(cam: Camera, dx: number, dy: number): Camera {
  return { ...cam, x: cam.x - dx / cam.zoom, y: cam.y - dy / cam.zoom };
}

export function boundsOf(points: ArrayLike<{ x: number; y: number }>): Bounds | null {
  if (points.length === 0) return null;
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (let i = 0; i < points.length; i++) {
    const p = points[i]!;
    if (p.x < minX) minX = p.x;
    if (p.x > maxX) maxX = p.x;
    if (p.y < minY) minY = p.y;
    if (p.y > maxY) maxY = p.y;
  }
  return { minX, minY, maxX, maxY };
}

/** Camera that shows `b` entirely with `padding` screen px around; a single point gets zoom 1. */
export function fitBounds(b: Bounds | null, size: Size, padding = 40): Camera {
  if (!b || size.w <= 0 || size.h <= 0) return { x: 0, y: 0, zoom: 1 };
  const bw = b.maxX - b.minX;
  const bh = b.maxY - b.minY;
  const cx = (b.minX + b.maxX) / 2;
  const cy = (b.minY + b.maxY) / 2;
  if (bw === 0 && bh === 0) return { x: cx, y: cy, zoom: 1 };
  const zx = bw > 0 ? (size.w - 2 * padding) / bw : Infinity;
  const zy = bh > 0 ? (size.h - 2 * padding) / bh : Infinity;
  return { x: cx, y: cy, zoom: clampZoom(Math.max(MIN_ZOOM, Math.min(zx, zy))) };
}

/** Node radius in screen px from its degree: sqrt scale, bounded. */
export function nodeRadius(degree: number): number {
  return Math.min(11, 3 + Math.sqrt(Math.max(0, degree)) * 1.25);
}

/** Bounds of parallel x/y arrays without allocating point objects. */
export function boundsOfXY(xs: ArrayLike<number>, ys: ArrayLike<number>): Bounds | null {
  const n = Math.min(xs.length, ys.length);
  if (n === 0) return null;
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (let i = 0; i < n; i++) {
    const x = xs[i]!, y = ys[i]!;
    if (x < minX) minX = x;
    if (x > maxX) maxX = x;
    if (y < minY) minY = y;
    if (y > maxY) maxY = y;
  }
  return { minX, minY, maxX, maxY };
}
