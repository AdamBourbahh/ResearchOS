import type { SeriesRequest } from "../bindings/SeriesRequest";

/** ![[chart:run.csv,other.csv|metric=loss|x=step|smooth=0.8|band=std]] */
export function chartRequest(target: string): SeriesRequest {
  const [source, ...options] = target.slice("chart:".length).split("|");
  const opts = new Map(
    options.map((o) => {
      const i = o.indexOf("=");
      if (i < 1) throw new Error("Chart options use key=value");
      return [o.slice(0, i).trim(), o.slice(i + 1).trim()];
    }),
  );
  const runIds = (source ?? "")
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
  const smooth = Number(opts.get("smooth") ?? 0),
    band = opts.get("band") ?? "none";
  if (
    runIds.length === 0 ||
    runIds.length > 64 ||
    !Number.isFinite(smooth) ||
    smooth < 0 ||
    smooth >= 1 ||
    !["none", "std", "minmax"].includes(band)
  )
    throw new Error("Invalid chart runs, smoothing or band");
  return {
    runIds,
    metric: opts.get("metric") ?? "loss",
    x: opts.get("x") ?? "step",
    maxPoints: 2048,
    smooth,
    band: band as SeriesRequest["band"],
    range: null,
  };
}
