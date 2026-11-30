import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";
import type { Series } from "../../ipc/binary";

export const PLOT_COLORS = [
  "accent",
  "kind-run",
  "kind-paper",
  "kind-hypothesis",
  "kind-sota",
  "err",
  "dim",
  "fg",
] as const;

// uPlot represents gaps as null. Only gapped, already sampled render columns need
// this bounded adapter; decoding and normal chart columns retain their zero-copy views.
const gaps = (a: Float32Array): Float32Array | (number | null)[] =>
  a.some(Number.isNaN) ? Array.from(a, (v) => (Number.isNaN(v) ? null : v)) : a;

export function mountPlot(
  host: HTMLElement,
  data: Series[],
  onRange: (r: [number, number]) => void,
): () => void {
  const css = getComputedStyle(document.documentElement);
  const color = (name: string) =>
    css.getPropertyValue(`--color-${name}`).trim();
  const colors = PLOT_COLORS.map(color);
  const band = data.length === 1 && data[0]!.lo !== undefined;
  const axes: uPlot.Axis[] = [
    {
      stroke: color("dim"),
      grid: { stroke: color("line") },
      ticks: { stroke: color("line") },
      font: "11px monospace",
    },
    {
      stroke: color("dim"),
      grid: { stroke: color("line") },
      ticks: { stroke: color("line") },
      font: "11px monospace",
      size: 64,
    },
  ];
  const common = {
    width: Math.max(160, host.clientWidth),
    height: Math.max(180, host.clientHeight),
    axes,
    scales: { x: { time: false }, y: { auto: true } },
    legend: { show: false },
    cursor: { drag: { x: true, y: false }, points: { show: false } },
    hooks: {
      setSelect: [
        (u: uPlot) => {
          if (u.select.width > 2)
            onRange([
              u.posToVal(u.select.left, "x"),
              u.posToVal(u.select.left + u.select.width, "x"),
            ]);
        },
      ],
    },
  } satisfies Omit<uPlot.Options, "series">;
  let plot: uPlot;
  if (band) {
    const s = data[0]!;
    plot = new uPlot(
      {
        ...common,
        bands: [
          {
            series: [3, 2],
            fill: `color-mix(in srgb, ${colors[0]} 20%, transparent)`,
          },
        ],
        series: [
          {},
          {
            label: "Mean",
            stroke: colors[0],
            width: 1.5,
            points: { show: false },
          },
          {
            label: "Lower",
            stroke: colors[0],
            width: 0,
            points: { show: false },
          },
          {
            label: "Upper",
            stroke: colors[0],
            width: 0,
            points: { show: false },
          },
        ],
      },
      [s.x, gaps(s.y), gaps(s.lo!), gaps(s.hi!)],
      host,
    );
  } else {
    // uPlot 1.6 supports mode 2 at runtime, but its declarations only describe mode 1.
    // Facets retain separate x grids so no JS joins or resampling are necessary.
    const faceted = [null, ...data.map((s) => [s.x, gaps(s.y)])];
    plot = new uPlot(
      {
        ...common,
        mode: 2,
        series: [
          {},
          ...data.map((s, i) => ({
            label: s.id,
            stroke: colors[i % colors.length],
            width: 1.5,
            points: { show: false },
            facets: [{ scale: "x", sorted: 1 as const }, { scale: "y" }],
          })),
        ],
      },
      faceted as unknown as uPlot.AlignedData,
      host,
    );
  }
  let frame = 0,
    timer: ReturnType<typeof setTimeout> | undefined;
  const publish = () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      const x = plot.scales.x;
      if (x?.min !== undefined && x.max !== undefined) onRange([x.min, x.max]);
    }, 120);
  };
  const wheel = (e: WheelEvent) => {
    e.preventDefault();
    const scale = plot.scales.x;
    if (scale?.min === undefined || scale.max === undefined) return;
    const at = plot.posToVal(
      e.clientX - plot.over.getBoundingClientRect().left,
      "x",
    );
    const factor = Math.exp(Math.max(-1, Math.min(1, e.deltaY / 500)));
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => {
      plot.setScale("x", {
        min: at + (scale.min! - at) * factor,
        max: at + (scale.max! - at) * factor,
      });
      publish();
    });
  };
  let drag: { at: number; min: number; max: number } | null = null;
  const down = (e: PointerEvent) => {
    const x = plot.scales.x;
    if (e.shiftKey && x?.min !== undefined && x.max !== undefined) {
      e.preventDefault();
      e.stopImmediatePropagation();
      drag = { at: e.clientX, min: x.min, max: x.max };
      plot.over.setPointerCapture(e.pointerId);
    }
  };
  const move = (e: PointerEvent) => {
    if (!drag) return;
    const d = drag;
    const delta =
      ((e.clientX - d.at) * (d.max - d.min)) /
      Math.max(1, plot.over.clientWidth);
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() =>
      plot.setScale("x", { min: d.min - delta, max: d.max - delta }),
    );
  };
  const up = () => {
    if (drag) {
      drag = null;
      publish();
    }
  };
  plot.over.addEventListener("wheel", wheel, { passive: false });
  plot.over.addEventListener("pointerdown", down, true);
  plot.over.addEventListener("pointermove", move);
  plot.over.addEventListener("pointerup", up);
  const observer = new ResizeObserver(() =>
    plot.setSize({
      width: Math.max(160, host.clientWidth),
      height: Math.max(180, host.clientHeight),
    }),
  );
  observer.observe(host);
  return () => {
    observer.disconnect();
    cancelAnimationFrame(frame);
    clearTimeout(timer);
    plot.destroy();
  };
}
