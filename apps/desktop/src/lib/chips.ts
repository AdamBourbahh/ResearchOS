import type { ContextChip } from "../bindings/ContextChip";
import type { EntityRef } from "../bindings/EntityRef";
import type { SearchHit } from "../bindings/SearchHit";

/** Stable identity of a chip's target; used for dedupe and estimate merging. */
export function chipKey(t: EntityRef): string {
  switch (t.type) {
    case "note":
    case "hypothesis":
    case "run":
      return `${t.type}:${t.id}`;
    case "paper":
      return `paper:${t.key}`;
    case "sota":
      return `sota:${t.matrix}`;
    case "sotaCell":
      return `sotaCell:${t.matrix}:${t.row}:${t.column}`;
    case "highlight":
      return `highlight:${t.key}:${t.page}:${t.highlight}`;
  }
}

/** Append `chip` unless its target is already pinned (order is preserved, first pin wins). */
export function addChip(chips: ContextChip[], chip: ContextChip): ContextChip[] {
  const k = chipKey(chip.target);
  return chips.some((c) => chipKey(c.target) === k) ? chips : [...chips, chip];
}

export function removeChip(chips: ContextChip[], index: number): ContextChip[] {
  return chips.filter((_, i) => i !== index);
}

/** Copy Rust-computed `estTokens` onto the chips we still hold, matching by target (never reorders). */
export function mergeEstimates(chips: ContextChip[], estimated: ContextChip[]): ContextChip[] {
  const byKey = new Map(estimated.map((c) => [chipKey(c.target), c.estTokens]));
  return chips.map((c) => {
    const est = byKey.get(chipKey(c.target));
    return est === undefined || est === c.estTokens ? c : { ...c, estTokens: est };
  });
}

/** Palette hit -> pinnable chip; commands are not context. */
export function chipFromHit(hit: SearchHit): ContextChip | null {
  const label = hit.title;
  switch (hit.kind) {
    case "note":
      return { target: { type: "note", id: hit.refId }, label, estTokens: 0 };
    case "paper":
      return { target: { type: "paper", key: hit.refId }, label, estTokens: 0 };
    case "hypothesis":
      return { target: { type: "hypothesis", id: hit.refId }, label, estTokens: 0 };
    case "run":
      return { target: { type: "run", id: hit.refId }, label, estTokens: 0 };
    case "sota":
      return { target: { type: "sota", matrix: hit.refId }, label, estTokens: 0 };
    case "command":
      return null;
  }
}
