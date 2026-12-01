import { useState } from "react";
import type { Component } from "../../bindings/Component";
import type { Grade } from "../../bindings/Grade";
import { btn, btnPrimary, field } from "./ui";

interface Draft { title: string; score: string; max: string; weight: string; component: Component | ""; date: string; notes: string }

const draftOf = (g: Grade | null): Draft => ({
  title: g?.title ?? "", score: g ? String(g.score) : "", max: String(g?.max ?? 10), weight: g ? String(g.weight) : "",
  component: g?.component ?? "", date: g?.date ?? "", notes: g?.notes ?? "",
});

/** Validated grade built from the form, or the first problem found. */
export function gradeFromDraft(d: Draft, subject: string, id: string): { grade: Grade } | { error: string } {
  const score = Number(d.score);
  const max = Number(d.max);
  const weight = Number(d.weight);
  if (!d.title.trim()) return { error: "Give the grade a title." };
  if (d.score.trim() === "" || !Number.isFinite(score) || score < 0) return { error: "Score must be zero or more." };
  if (!Number.isFinite(max) || max <= 0) return { error: "Maximum must be greater than zero." };
  if (score > max) return { error: "Score cannot exceed the maximum." };
  if (d.weight.trim() === "" || !Number.isFinite(weight) || weight < 0 || weight > 100) return { error: "Weight is a percentage from 0 to 100." };
  return { grade: { id, subject, title: d.title.trim(), component: d.component || null, score, max, weight, date: d.date || null, notes: d.notes.trim() || null } };
}

interface Props { subject: string; grade: Grade | null; onSave: (g: Grade) => Promise<boolean>; onClose: () => void }

export function GradeEditor({ subject, grade, onSave, onClose }: Props) {
  const [d, setD] = useState<Draft>(() => draftOf(grade));
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const set = <K extends keyof Draft>(k: K, v: Draft[K]) => setD((x) => ({ ...x, [k]: v }));
  const submit = async () => {
    const r = gradeFromDraft(d, subject, grade?.id ?? "");
    if ("error" in r) return setError(r.error);
    setError(null);
    setBusy(true);
    const ok = await onSave(r.grade);
    setBusy(false);
    if (ok) onClose();
  };
  const lab = "grid gap-1 text-xs text-dim";
  return (
    <form aria-label={grade ? "Edit grade" : "New grade"} className="grid gap-2.5 rounded-md border border-line-strong bg-raised p-3"
      onSubmit={(e) => { e.preventDefault(); void submit(); }} onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); onClose(); } }}>
      <label className={lab}>Title
        <input autoFocus value={d.title} onChange={(e) => set("title", e.target.value)} placeholder="Midterm, Lab 2, Final" className={field} />
      </label>
      <div className="grid grid-cols-[1fr_1fr_1fr] gap-2">
        <label className={lab}>Score<input inputMode="decimal" value={d.score} onChange={(e) => set("score", e.target.value)} className={`${field} tabular-nums`} /></label>
        <label className={lab}>Out of<input inputMode="decimal" value={d.max} onChange={(e) => set("max", e.target.value)} className={`${field} tabular-nums`} /></label>
        <label className={lab}>Weight (%)<input inputMode="decimal" value={d.weight} onChange={(e) => set("weight", e.target.value)} className={`${field} tabular-nums`} /></label>
      </div>
      <div className="grid grid-cols-2 gap-2">
        <label className={lab}>Component
          <select value={d.component} onChange={(e) => set("component", e.target.value as Draft["component"])} className={field}>
            <option value="">None</option><option value="theory">Theory</option><option value="practice">Practice</option>
          </select>
        </label>
        <label className={lab}>Date<input type="date" value={d.date} onChange={(e) => set("date", e.target.value)} className={`${field} tabular-nums`} /></label>
      </div>
      <label className={lab}>Notes<input value={d.notes} onChange={(e) => set("notes", e.target.value)} className={field} /></label>
      {error && <p className="text-xs text-err" role="alert">{error}</p>}
      <div className="flex justify-end gap-2">
        <button type="button" className={btn} onClick={onClose}>Cancel</button>
        <button type="submit" disabled={busy} className={btnPrimary}>{grade ? "Save grade" : "Add grade"}</button>
      </div>
    </form>
  );
}
