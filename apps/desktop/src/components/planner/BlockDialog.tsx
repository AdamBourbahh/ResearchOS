import { useState } from "react";
import type { Component } from "../../bindings/Component";
import type { ScheduleBlock } from "../../bindings/ScheduleBlock";
import { WEEKDAYS, toMinutes } from "../../lib/planner/dates";
import { useSubjects } from "../../stores/subjects";
import { Segmented } from "../Segmented";
import { ManageSubjectsLink, SubjectOptions, btn, btnPrimary, field } from "./ui";

interface Props {
  block: ScheduleBlock;
  /** Existing block (can be deleted) vs a new one. */
  existing: boolean;
  onSave: (block: ScheduleBlock) => Promise<boolean>;
  onDelete: () => Promise<boolean>;
  onClose: () => void;
}

const KINDS = ["class", "activity"] as const;

/** Create or edit one weekly block. Overlaps are rejected by Rust and reported as a toast. */
export function BlockDialog({ block, existing, onSave, onDelete, onClose }: Props) {
  const subjects = useSubjects((s) => s.subjects);
  const [b, setB] = useState<ScheduleBlock>(block);
  const [busy, setBusy] = useState(false);
  const set = <K extends keyof ScheduleBlock>(k: K, v: ScheduleBlock[K]) => setB((x) => ({ ...x, [k]: v }));
  const names = [...new Set([...subjects.map((s) => s.name), ...(b.subject ? [b.subject] : [])])];
  const valid = b.start !== "" && b.end !== "" && toMinutes(b.end) > toMinutes(b.start);
  const run = async (f: () => Promise<boolean>) => {
    setBusy(true);
    const ok = await f();
    setBusy(false);
    if (ok) onClose();
  };
  const lab = "grid gap-1 text-xs text-dim";
  return (
    <div className="fixed inset-0 z-40 flex items-start justify-center bg-black/45 pt-[10vh]" onMouseDown={onClose}>
      <form role="dialog" aria-modal="true" aria-label={existing ? "Edit block" : "New block"} onMouseDown={(e) => e.stopPropagation()}
        onSubmit={(e) => { e.preventDefault(); if (valid && !busy) void run(() => onSave(b)); }}
        onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); onClose(); } }}
        className="grid w-[420px] max-w-[92vw] animate-rise gap-3 rounded-lg border border-line-strong bg-raised p-4 shadow-2xl">
        <h3 className="text-lg font-semibold">{existing ? "Edit block" : "New block"}</h3>
        <Segmented label="Block kind" options={KINDS} value={b.kind} onChange={(v) => set("kind", v)} />
        <label className={lab}>Title
          <input autoFocus value={b.title ?? ""} onChange={(e) => set("title", e.target.value || null)} placeholder="Optional, defaults to the subject" className={field} />
        </label>
        <div className="grid grid-cols-2 gap-2">
          <label className={lab}>Subject
            <select value={b.subject ?? ""} onChange={(e) => set("subject", e.target.value || null)} className={field}>
              <option value="">None</option>
              <SubjectOptions names={names} />
            </select>
            <ManageSubjectsLink />
          </label>
          <label className={lab}>Component
            <select value={b.component ?? ""} onChange={(e) => set("component", (e.target.value || null) as Component | null)} className={field}>
              <option value="">None</option>
              <option value="theory">Theory</option>
              <option value="practice">Practice</option>
            </select>
          </label>
        </div>
        <div className="grid grid-cols-[1fr_1fr_1fr] gap-2">
          <label className={lab}>Day
            <select value={b.day} onChange={(e) => set("day", Number(e.target.value))} className={field}>
              {WEEKDAYS.map((d, i) => <option key={d} value={i + 1}>{d}</option>)}
            </select>
          </label>
          <label className={lab}>Start
            <input type="time" step={300} value={b.start} onChange={(e) => set("start", e.target.value)} className={`${field} tabular-nums`} />
          </label>
          <label className={lab}>End
            <input type="time" step={300} value={b.end} onChange={(e) => set("end", e.target.value)} className={`${field} tabular-nums`} />
          </label>
        </div>
        <label className={lab}>Room
          <input value={b.room ?? ""} onChange={(e) => set("room", e.target.value || null)} className={field} />
        </label>
        <div className="grid grid-cols-2 gap-2">
          <label className={lab}>Term starts
            <input type="date" value={b.from ?? ""} onChange={(e) => set("from", e.target.value || null)} className={`${field} tabular-nums`} />
          </label>
          <label className={lab}>Term ends
            <input type="date" value={b.until ?? ""} onChange={(e) => set("until", e.target.value || null)} className={`${field} tabular-nums`} />
          </label>
        </div>
        {!valid && <p className="text-xs text-err" role="alert">The end time must be after the start time.</p>}
        <div className="flex items-center gap-2">
          {existing && <button type="button" disabled={busy} className={`${btn} text-err`} onClick={() => void run(onDelete)}>Delete</button>}
          <button type="button" className={`${btn} ml-auto`} onClick={onClose}>Cancel</button>
          <button type="submit" disabled={!valid || busy} className={btnPrimary}>{existing ? "Save block" : "Create block"}</button>
        </div>
      </form>
    </div>
  );
}
