import type { TokenUsage } from "../../bindings/TokenUsage";
import { cacheHitPercent, formatMicroUsd, formatPercent, formatTokens } from "../../lib/agentFormat";
import { useAgentContext } from "../../stores/agentContext";

const ZERO: TokenUsage = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, costMicroUsd: 0 };

function Stat({ label, value, title }: { label: string; value: string; title?: string }) {
  return (
    <span className="flex items-baseline gap-1" title={title}>
      <span className="text-faint">{label}</span>
      <span className="text-fg">{value}</span>
    </span>
  );
}

/** Pre-send estimate (left) and cumulative session usage (right); numbers are tabular mono. */
export function Telemetry({ usage }: { usage: TokenUsage | null }) {
  const est = useAgentContext((s) => s.estimate);
  const estimating = useAgentContext((s) => s.estimating);
  const u = usage ?? ZERO;
  return (
    <footer className="flex shrink-0 flex-wrap items-baseline gap-x-4 gap-y-0.5 border-t border-line bg-surface px-3 py-1 font-mono text-2xs tabular-nums text-dim" aria-label="Token telemetry">
      <span aria-live="polite" data-testid="estimate" className={estimating ? "opacity-60" : undefined}>
        {est ? (
          <>
            <span className="text-faint">next </span>
            <span className="text-fg">{"≈"} {formatTokens(est.inputTokens)} tokens</span>
            <span className="text-faint"> {"·"} </span>
            <span className="text-fg">{"≈"} {formatMicroUsd(est.costMicroUsd)}</span>
            <span className="text-faint"> {"·"} {est.method}</span>
          </>
        ) : (
          <span className="text-faint">no estimate yet</span>
        )}
      </span>
      <span className="ml-auto flex flex-wrap items-baseline gap-x-3" data-testid="session-usage">
        <Stat label="in" value={formatTokens(u.input)} />
        <Stat label="out" value={formatTokens(u.output)} />
        <Stat label="cache r" value={formatTokens(u.cacheRead)} />
        <Stat label="cache w" value={formatTokens(u.cacheWrite)} />
        <Stat label="hit" value={formatPercent(cacheHitPercent(u))} title="Share of prompt tokens read from cache" />
        <Stat label="cost" value={formatMicroUsd(u.costMicroUsd)} />
      </span>
    </footer>
  );
}
