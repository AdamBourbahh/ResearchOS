/** Uniform grid over world-space points for hover / click hit-testing. Built once per graph load. */
export class SpatialGrid {
  private readonly cells = new Map<number, number[]>();
  private readonly cell: number;
  private readonly minX: number;
  private readonly minY: number;
  private readonly cols: number;
  private readonly rows: number;

  constructor(private readonly xs: ArrayLike<number>, private readonly ys: ArrayLike<number>, cellSize?: number) {
    const n = xs.length;
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
    for (let i = 0; i < n; i++) {
      const x = xs[i]!, y = ys[i]!;
      if (x < minX) minX = x;
      if (x > maxX) maxX = x;
      if (y < minY) minY = y;
      if (y > maxY) maxY = y;
    }
    if (n === 0) {
      minX = minY = 0;
      maxX = maxY = 1;
    }
    const w = Math.max(maxX - minX, 1e-6);
    const h = Math.max(maxY - minY, 1e-6);
    // about 2 points per cell on average
    this.cell = cellSize ?? Math.max(Math.sqrt((w * h * 2) / Math.max(n, 1)), Math.max(w, h) / 512);
    this.minX = minX;
    this.minY = minY;
    this.cols = Math.floor(w / this.cell) + 2;
    this.rows = Math.floor(h / this.cell) + 2;
    for (let i = 0; i < n; i++) {
      const k = this.key(this.cx(xs[i]!), this.cy(ys[i]!));
      const bucket = this.cells.get(k);
      if (bucket) bucket.push(i);
      else this.cells.set(k, [i]);
    }
  }

  private cx(x: number): number {
    return Math.floor((x - this.minX) / this.cell);
  }
  private cy(y: number): number {
    return Math.floor((y - this.minY) / this.cell);
  }
  private key(cx: number, cy: number): number {
    return cy * this.cols + cx;
  }

  /**
   * Closest point to (x, y) whose own hit radius (`radiusOf(i)`, world units) contains it.
   * `maxRadius` bounds the search and must be >= every `radiusOf`.
   */
  nearest(x: number, y: number, maxRadius: number, radiusOf: (i: number) => number): number {
    const x0 = Math.max(0, this.cx(x - maxRadius)), x1 = Math.min(this.cols - 1, this.cx(x + maxRadius));
    const y0 = Math.max(0, this.cy(y - maxRadius)), y1 = Math.min(this.rows - 1, this.cy(y + maxRadius));
    let best = -1;
    let bestD = Infinity;
    for (let gy = y0; gy <= y1; gy++) {
      for (let gx = x0; gx <= x1; gx++) {
        const bucket = this.cells.get(this.key(gx, gy));
        if (!bucket) continue;
        for (const i of bucket) {
          const dx = this.xs[i]! - x, dy = this.ys[i]! - y;
          const d = dx * dx + dy * dy;
          const r = radiusOf(i);
          if (d <= r * r && d < bestD) {
            best = i;
            bestD = d;
          }
        }
      }
    }
    return best;
  }

  /** Indices inside the world rectangle (for culling when the viewport is small). */
  inRect(minX: number, minY: number, maxX: number, maxY: number): number[] {
    const out: number[] = [];
    const x0 = Math.max(0, this.cx(minX)), x1 = Math.min(this.cols - 1, this.cx(maxX));
    const y0 = Math.max(0, this.cy(minY)), y1 = Math.min(this.rows - 1, this.cy(maxY));
    for (let gy = y0; gy <= y1; gy++) {
      for (let gx = x0; gx <= x1; gx++) {
        const bucket = this.cells.get(this.key(gx, gy));
        if (!bucket) continue;
        for (const i of bucket) {
          const x = this.xs[i]!, y = this.ys[i]!;
          if (x >= minX && x <= maxX && y >= minY && y <= maxY) out.push(i);
        }
      }
    }
    return out;
  }
}
