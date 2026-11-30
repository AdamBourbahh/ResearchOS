# Binary IPC protocol v1 (numeric series)

Implemented in Phase 3 by `core-lab` and `apps/desktop/src/ipc/binary.ts`.
Run ids and chart semantics are documented in [lab.md](lab.md).
Requests accept 3..8192 points per series. A band response contains one series
with id `band`: mean in `y`, population mean ± standard deviation or min/max in
`lo`/`hi`. Bands use full smoothed curves before down-sampling.

All numeric series (metric curves, EMA-smoothed curves, confidence bands, histograms) cross
the Rust -> WebView boundary as raw bytes via `tauri::ipc::Response::new(Vec<u8>)`. The UI
receives an `ArrayBuffer` and creates `Float32Array` views **without copying**. JSON is never
used for series.

## Request (JSON, small)
```ts
// command: lab_series
type SeriesRequest = {
  runIds: RunId[];          // 1..=64
  metric: string;           // column name, e.g. "val_loss"
  x?: "step" | "time" | string; // x column, default "step"
  maxPoints: number;        // LTTB target per series (UI passes 2 * plot width px, cap 8192)
  smooth?: number;          // EMA alpha-equivalent 0..<1 (0 = raw)
  band?: "none" | "std" | "minmax"; // across runs, requires >= 2 runs
  range?: [number, number]; // x window for zoomed re-sampling
};
```

## Response layout
Little-endian. Every field and every array starts on a 4-byte boundary, so
`new Float32Array(buf, offset, n)` is always valid (Float32Array requires 4-byte alignment).

| Offset | Type      | Field                                                      |
|--------|-----------|------------------------------------------------------------|
| 0      | `[u8;4]`  | magic `"ROS1"`                                             |
| 4      | `u16`     | version = 1                                                |
| 6      | `u16`     | kind: 1 = series, 2 = band                                 |
| 8      | `u32`     | `n_series`                                                 |
| 12     | `u32`     | flags: bit0 = x is shared (all series use the first x[])   |
| 16     | ...       | `n_series` series blocks                                   |

Series block:

| Type             | Field                                                         |
|------------------|---------------------------------------------------------------|
| `u32`            | `id_len` (bytes of UTF-8 run id)                              |
| `[u8; id_len]`   | run id, then zero padding to the next multiple of 4           |
| `u32`            | `n_points`                                                    |
| `u32`            | `n_source` (points before down-sampling, for the UI legend)   |
| `f32 x[n]`       | omitted when flags.bit0 and this is not the first series      |
| `f32 y[n]`       |                                                               |
| `f32 lo[n]`      | kind = 2 only                                                 |
| `f32 hi[n]`      | kind = 2 only                                                 |

- NaN in `y` marks a gap (missing log line); uPlot renders it as a break.
- x values are f32: steps are exact up to 2^24 (16.7M). For `time`, x is seconds since the
  run's `startedAt`, not epoch ms, to keep precision.
- Unknown `version` or `magic` -> the decoder throws; the Rust side bumps
  `IPC_BINARY_VERSION` (in core-lab) on any layout change.

## Rust encoder (core-lab, Phase 3)
```rust
pub const IPC_BINARY_VERSION: u16 = 1;
fn pad4(buf: &mut Vec<u8>) { while buf.len() % 4 != 0 { buf.push(0); } }
// buf.extend_from_slice(b"ROS1"); version, kind, n_series, flags (to_le_bytes) ...
// per series: id_len, id bytes, pad4, n_points, n_source, then
// buf.extend_from_slice(bytemuck::cast_slice(&xs)) etc. (f32 -> LE on all targets we ship)
```
Encoding is done inside `spawn_blocking` together with LTTB; the command returns
`tauri::ipc::Response::new(buf)`.

## TS decoder (apps/desktop/src/ipc/binary.ts, Phase 3)
```ts
export type Series = { id: string; x: Float32Array; y: Float32Array; lo?: Float32Array; hi?: Float32Array; nSource: number };
export function decodeSeries(buf: ArrayBuffer): Series[] {
  const dv = new DataView(buf);
  if (dv.getUint32(0, false) !== 0x524f5331) throw new Error("bad magic");   // "ROS1"
  if (dv.getUint16(4, true) !== 1) throw new Error("unsupported version");
  const kind = dv.getUint16(6, true), n = dv.getUint32(8, true), shared = (dv.getUint32(12, true) & 1) === 1;
  const td = new TextDecoder(); let o = 16; let sharedX: Float32Array | undefined; const out: Series[] = [];
  for (let i = 0; i < n; i++) {
    const idLen = dv.getUint32(o, true); o += 4;
    const id = td.decode(new Uint8Array(buf, o, idLen)); o += (idLen + 3) & ~3;
    const np = dv.getUint32(o, true), nSource = dv.getUint32(o + 4, true); o += 8;
    const take = () => { const a = new Float32Array(buf, o, np); o += np * 4; return a; };
    const x = shared && sharedX ? sharedX : take(); if (shared) sharedX ??= x;
    const y = take(); const s: Series = { id, x, y, nSource };
    if (kind === 2) { s.lo = take(); s.hi = take(); }
    out.push(s);
  }
  return out;
}
```

## Size budget
1M-point run, `maxPoints` 4096: 16 + (4 + 12 id + 8) + 2 x 4096 x 4 = ~32.8 KB per series.
8 overlaid runs with shared x: ~164 KB, decoded in < 1 ms, no JSON parse, no copy.
