const usd2 = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD", minimumFractionDigits: 2, maximumFractionDigits: 2 });
const usd4 = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD", minimumFractionDigits: 4, maximumFractionDigits: 4 });

/** Micro-USD -> "$1.23"; sub-cent amounts keep 4 decimals so small turns do not read as free. */
export function formatMicroUsd(micro: number | null | undefined): string {
  if (micro === null || micro === undefined || !Number.isFinite(micro)) return "—";
  if (micro <= 0) return "$0.00";
  const usd = micro / 1_000_000;
  if (usd < 0.0001) return "<$0.0001";
  return usd < 0.01 ? usd4.format(usd) : usd2.format(usd);
}

/** 842 -> "842", 12_400 -> "12.4k", 1_240_000 -> "1.24M". */
export function formatTokens(n: number | null | undefined): string {
  if (n === null || n === undefined || !Number.isFinite(n)) return "—";
  const v = Math.round(n);
  if (v < 1000) return String(v);
  if (v < 1_000_000) return `${(v / 1000).toFixed(v < 100_000 ? 1 : 0).replace(/\.0$/, "")}k`;
  return `${(v / 1_000_000).toFixed(2).replace(/\.?0+$/, "")}M`;
}

/** Share of prompt tokens served from cache, as a percentage 0..100. */
export function cacheHitPercent(u: { input: number; cacheRead: number }): number {
  const total = u.input + u.cacheRead;
  return total > 0 ? (u.cacheRead / total) * 100 : 0;
}

export function formatPercent(p: number): string {
  return `${p.toFixed(p > 0 && p < 10 ? 1 : 0)}%`;
}

export const DAY_MS = 86_400_000;
export type LedgerRange = "today" | "7 days" | "all";

/** Lower bound (unix ms) for a ledger range; null = everything. */
export function ledgerSince(range: LedgerRange, now = Date.now()): number | null {
  if (range === "all") return null;
  if (range === "7 days") return now - 7 * DAY_MS;
  const d = new Date(now);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}
