import { useState } from "react";
import type { ImportReport } from "../../bindings/ImportReport";
import { toIpcError } from "../../ipc/core";
import { pickLockedInJson, plannerImportLockedin } from "../../ipc/planner";
import { emitPlannerChange } from "../../lib/planner/sync";
import { notify, reportError } from "../../stores/toast";
import { useSubjects } from "../../stores/subjects";
import { btn, btnPrimary, mono } from "./ui";

const ROWS: readonly [keyof Omit<ImportReport, "dryRun" | "skipped">, string][] = [
  ["subjects", "Subjects"], ["tasks", "Tasks"], ["checklistItems", "Checklist items"], ["blocks", "Schedule blocks"], ["grades", "Grades"], ["sessions", "Focus sessions"],
];

type Phase = { name: "idle" } | { name: "reading" } | { name: "preview"; path: string; report: ImportReport } | { name: "importing"; path: string; report: ImportReport } | { name: "done"; report: ImportReport };

/** Locked-In JSON import: pick a file, read-only preview from a dry run, then confirm. */
export function ImportLockedIn() {
  const [phase, setPhase] = useState<Phase>({ name: "idle" });

  const choose = async () => {
    try {
      const path = await pickLockedInJson();
      if (!path) return;
      setPhase({ name: "reading" });
      setPhase({ name: "preview", path, report: await plannerImportLockedin(null, path, true) });
    } catch (e) {
      reportError(toIpcError(e));
      setPhase({ name: "idle" });
    }
  };
  const confirm = async (path: string, preview: ImportReport) => {
    setPhase({ name: "importing", path, report: preview });
    try {
      const report = await plannerImportLockedin(null, path, false);
      setPhase({ name: "done", report });
      emitPlannerChange();
      void useSubjects.getState().load();
      notify(`Imported ${report.tasks} tasks, ${report.blocks} blocks and ${report.grades} grades`);
    } catch (e) {
      reportError(toIpcError(e));
      setPhase({ name: "preview", path, report: preview });
    }
  };

  const report = phase.name === "preview" || phase.name === "importing" || phase.name === "done" ? phase.report : null;
  const total = report ? ROWS.reduce((n, [k]) => n + report[k], 0) : 0;

  return (
    <div className="grid gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <button type="button" className={btn} disabled={phase.name === "reading" || phase.name === "importing"} onClick={() => void choose()}>
          {phase.name === "idle" || phase.name === "done" ? "Choose Locked-In export…" : "Choose another file…"}
        </button>
        {phase.name === "reading" && <span className="text-sm text-dim">Checking the file{"…"}</span>}
      </div>
      {report && (
        <div aria-label={phase.name === "done" ? "Import result" : "Import preview"} className="max-w-md rounded border border-line bg-bg p-3">
          <p className="mb-2 text-sm">{phase.name === "done" ? "Imported:" : "Nothing is written yet. This import would add:"}</p>
          <dl className="grid grid-cols-[1fr_auto] gap-x-6 gap-y-0.5 text-sm">
            {ROWS.map(([k, label]) => (
              <div key={k} className="contents"><dt className="text-dim">{label}</dt><dd className={`${mono} text-right`}>{report[k]}</dd></div>
            ))}
          </dl>
          {report.skipped.length > 0 && (
            <details className="mt-2 text-xs text-dim">
              <summary className="cursor-default hover:text-fg">{report.skipped.length} skipped (already present or invalid)</summary>
              <ul className="selectable mt-1 max-h-32 overflow-auto font-mono">{report.skipped.map((s, i) => <li key={i}>{s}</li>)}</ul>
            </details>
          )}
          {(phase.name === "preview" || phase.name === "importing") && (
            <div className="mt-3 flex items-center gap-2">
              <button type="button" className={btnPrimary} disabled={total === 0 || phase.name === "importing"} onClick={() => void confirm(phase.path, phase.report)}>
                {phase.name === "importing" ? "Importing…" : "Import now"}
              </button>
              <button type="button" className={btn} disabled={phase.name === "importing"} onClick={() => setPhase({ name: "idle" })}>Cancel</button>
              {total === 0 && <span className="text-xs text-faint">Nothing new to import.</span>}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
