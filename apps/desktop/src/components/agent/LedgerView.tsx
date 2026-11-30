import { useEffect } from "react";
import { formatMicroUsd, formatPercent, formatTokens, cacheHitPercent, type LedgerRange } from "../../lib/agentFormat";
import { nf } from "../../lib/format";
import { useAgent } from "../../stores/agent";
import { Segmented } from "../Segmented";

const RANGES: readonly LedgerRange[] = ["today", "7 days", "all"];
const num = "px-3 py-1 text-right font-mono tabular-nums";

export function LedgerView() {
  const ledger = useAgent((s) => s.ledger);
  const range = useAgent((s) => s.ledgerRange);
  useEffect(() => {
    void useAgent.getState().loadLedger();
  }, []);

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex shrink-0 items-center gap-3 border-b border-line px-3 py-2">
        <Segmented label="Ledger range" value={range} options={RANGES} onChange={(r) => void useAgent.getState().loadLedger(r)} />
        <span className="text-xs text-faint">Spend and cache use by provider and model</span>
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        {ledger === null ? (
          <p className="px-4 py-4 text-sm text-faint">Loading{"…"}</p>
        ) : ledger.rows.length === 0 ? (
          <p className="px-4 py-4 text-sm text-faint">No requests in this range. Costs appear here after the first chat turn.</p>
        ) : (
          <table className="w-full border-collapse text-sm">
            <thead className="sticky top-0 bg-raised text-xs text-faint">
              <tr>
                <th className="px-3 py-1 text-left font-normal">Provider</th>
                <th className="px-3 py-1 text-left font-normal">Model</th>
                <th className={`${num} font-normal`}>Requests</th>
                <th className={`${num} font-normal`}>Input</th>
                <th className={`${num} font-normal`}>Output</th>
                <th className={`${num} font-normal`}>Cache read</th>
                <th className={`${num} font-normal`}>Cache write</th>
                <th className={`${num} font-normal`}>Cache hit</th>
                <th className={`${num} font-normal`}>Cost</th>
              </tr>
            </thead>
            <tbody>
              {ledger.rows.map((r) => (
                <tr key={`${r.provider}/${r.model}`} className="border-t border-line hover:bg-hover">
                  <td className="px-3 py-1">{r.provider}</td>
                  <td className="px-3 py-1 font-mono text-xs">{r.model}</td>
                  <td className={num}>{nf.format(r.requests)}</td>
                  <td className={num}>{formatTokens(r.usage.input)}</td>
                  <td className={num}>{formatTokens(r.usage.output)}</td>
                  <td className={num}>{formatTokens(r.usage.cacheRead)}</td>
                  <td className={num}>{formatTokens(r.usage.cacheWrite)}</td>
                  <td className={num}>{formatPercent(r.cacheHitRatio * 100)}</td>
                  <td className={num}>{formatMicroUsd(r.usage.costMicroUsd)}</td>
                </tr>
              ))}
            </tbody>
            <tfoot>
              <tr className="border-t border-line-strong font-medium">
                <td className="px-3 py-1.5" colSpan={2}>Total</td>
                <td className={num}>{nf.format(ledger.rows.reduce((n, r) => n + r.requests, 0))}</td>
                <td className={num}>{formatTokens(ledger.total.input)}</td>
                <td className={num}>{formatTokens(ledger.total.output)}</td>
                <td className={num}>{formatTokens(ledger.total.cacheRead)}</td>
                <td className={num}>{formatTokens(ledger.total.cacheWrite)}</td>
                <td className={num}>{formatPercent(cacheHitPercent(ledger.total))}</td>
                <td className={num}>{formatMicroUsd(ledger.total.costMicroUsd)}</td>
              </tr>
            </tfoot>
          </table>
        )}
      </div>
    </div>
  );
}
