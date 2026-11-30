import { describe, expect, it } from "vitest";
import { cacheHitPercent, formatMicroUsd, formatPercent, formatTokens, ledgerSince } from "./agentFormat";

describe("agent formatting", () => {
  it("formats micro-USD with precision that fits the magnitude", () => {
    expect(formatMicroUsd(null)).toBe("—");
    expect(formatMicroUsd(0)).toBe("$0.00");
    expect(formatMicroUsd(40)).toBe("<$0.0001");
    expect(formatMicroUsd(1_234)).toBe("$0.0012");
    expect(formatMicroUsd(52_000)).toBe("$0.05");
    expect(formatMicroUsd(1_234_567)).toBe("$1.23");
    expect(formatMicroUsd(12_345_000_000)).toBe("$12,345.00");
  });

  it("abbreviates token counts", () => {
    expect(formatTokens(842)).toBe("842");
    expect(formatTokens(12_400)).toBe("12.4k");
    expect(formatTokens(1_000)).toBe("1k");
    expect(formatTokens(250_000)).toBe("250k");
    expect(formatTokens(1_240_000)).toBe("1.24M");
  });

  it("computes cache hit share from prompt tokens", () => {
    expect(cacheHitPercent({ input: 100, cacheRead: 300 })).toBe(75);
    expect(cacheHitPercent({ input: 0, cacheRead: 0 })).toBe(0);
    expect(formatPercent(75)).toBe("75%");
    expect(formatPercent(4.25)).toBe("4.3%");
  });

  it("maps ranges to a lower bound", () => {
    const now = new Date(2026, 10, 30, 15, 0, 0).getTime();
    expect(ledgerSince("all", now)).toBeNull();
    expect(ledgerSince("7 days", now)).toBe(now - 7 * 86_400_000);
    expect(new Date(ledgerSince("today", now) ?? 0).getHours()).toBe(0);
  });
});
