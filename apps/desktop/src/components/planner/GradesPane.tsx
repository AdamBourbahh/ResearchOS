import { useEffect, useMemo, useState } from "react";
import type { Grade } from "../../bindings/Grade";
import type { GradeSummary } from "../../bindings/GradeSummary";
import { DEFAULT_TARGETS, STATUS_LABEL, STATUS_TONE, fmtGrade, fmtPct, fmtTarget, neededText, parseTarget } from "../../lib/planner/gradeFormat";
import { subjectColor } from "../../lib/planner/subjects";
import { useGrades } from "../../stores/grades";
import { useSubjects } from "../../stores/subjects";
import { EditIcon, PlusIcon, TrashIcon } from "../Icons";
import { GradeEditor } from "./GradeEditor";
import { SubjectManager } from "./SubjectManager";
import { Empty, Loading, btn, field, iconBtn, mono } from "./ui";

export default function GradesPane() {
  const grades = useGrades((s) => s.grades);
  const summaries = useGrades((s) => s.summaries);
  const selected = useGrades((s) => s.selected);
  const loading = useGrades((s) => s.loading);
  const subjects = useSubjects((s) => s.subjects);
  const loaded = useSubjects((s) => s.loaded);
  const [managing, setManaging] = useState(false);

  useEffect(() => {
    void useGrades.getState().load();
    void useSubjects.getState().load();
  }, []);

  const names = useMemo(() => [...new Set([...subjects.map((s) => s.name), ...summaries.map((s) => s.subject), ...grades.map((g) => g.subject)])], [subjects, summaries, grades]);
  const current = selected && names.includes(selected) ? selected : names[0] ?? null;

  if (!loaded && loading) return <Loading />;
  return (
    <div className="flex h-full min-h-0">
      <nav aria-label="Subjects" className="flex w-52 shrink-0 flex-col border-r border-line bg-surface">
        <ul className="min-h-0 flex-1 overflow-auto py-1">
          {names.map((n) => {
            const sum = summaries.find((s) => s.subject === n);
            return (
              <li key={n}>
                <button type="button" aria-current={current === n ? "true" : undefined} onClick={() => useGrades.getState().select(n)}
                  className="flex w-full items-center gap-2 px-3 py-1.5 text-left hover:bg-hover aria-[current=true]:bg-accent-dim">
                  <span className="size-2 shrink-0 rounded-sm" style={{ backgroundColor: subjectColor(n, subjects) ?? undefined }} aria-hidden="true" />
                  <span className="min-w-0 flex-1 truncate text-base">{n}</span>
                  <span className={`${mono} text-sm text-dim`}>{fmtGrade(sum?.average)}</span>
                </button>
              </li>
            );
          })}
        </ul>
        <button type="button" className={`${btn} m-2`} onClick={() => setManaging(true)}>Manage subjects</button>
      </nav>
      <div className="min-w-0 flex-1 overflow-auto">
        {current ? (
          <SubjectDetail key={current} subject={current} grades={grades.filter((g) => g.subject === current)} summary={summaries.find((s) => s.subject === current) ?? null} />
        ) : (
          <Empty title="No subjects yet" hint="Add the subjects you are graded in, then record each grade with its weight.">
            <button type="button" className={`${btn} mt-1`} onClick={() => setManaging(true)}>Add subjects</button>
          </Empty>
        )}
      </div>
      {managing && <SubjectManager onClose={() => setManaging(false)} />}
    </div>
  );
}

function SubjectDetail({ subject, grades, summary }: { subject: string; grades: Grade[]; summary: GradeSummary | null }) {
  const custom = useGrades((s) => s.custom);
  const [editing, setEditing] = useState<Grade | "new" | null>(null);
  const [customText, setCustomText] = useState(custom === null ? "" : String(custom));
  const customValue = parseTarget(customText);
  const invalidCustom = customText.trim() !== "" && customValue === null;

  return (
    <div className="grid gap-5 px-5 py-4">
      <h2 className="text-xl font-semibold tracking-tight">{subject}</h2>
      {summary ? <Summary s={summary} /> : <p className="text-sm text-faint">No summary yet.</p>}

      <section aria-label="Needed grade">
        <div className="mb-1.5 flex flex-wrap items-end gap-3">
          <h3 className="text-base font-semibold">Needed on the rest</h3>
          <label className="flex items-center gap-1.5 text-xs text-dim">Custom target
            <input aria-label="Custom target grade" inputMode="decimal" value={customText} placeholder="e.g. 8.5" aria-invalid={invalidCustom}
              onChange={(e) => { setCustomText(e.target.value); const v = parseTarget(e.target.value); if (v !== null || e.target.value.trim() === "") useGrades.getState().setCustom(v); }}
              className={`${field} w-20 tabular-nums`} />
          </label>
          {invalidCustom && <span className="text-xs text-err" role="alert">Enter a number from 0 to 10.</span>}
        </div>
        <ul className="grid gap-1">
          {(summary?.needed ?? []).map((n) => (
            <li key={n.target} className="flex items-center gap-3 text-sm" data-target={n.target}>
              <span className={`${mono} w-8 shrink-0 text-base ${DEFAULT_TARGETS.some((t) => t === n.target) ? "" : "text-accent"}`}>{fmtTarget(n.target)}</span>
              <span className={`shrink-0 rounded-sm border px-1.5 py-px text-2xs ${STATUS_TONE[n.status]}`}>{STATUS_LABEL[n.status]}</span>
              <span className={`${mono} text-dim`}>{neededText(n)}</span>
            </li>
          ))}
        </ul>
      </section>

      <section aria-label="Grades">
        <div className="mb-1.5 flex items-center gap-2">
          <h3 className="text-base font-semibold">Grades</h3>
          <button type="button" className={`${btn} ml-auto flex items-center gap-1`} onClick={() => setEditing("new")}><PlusIcon /> Add grade</button>
        </div>
        {editing && (
          <div className="mb-3 max-w-lg">
            <GradeEditor subject={subject} grade={editing === "new" ? null : editing} onSave={(g) => useGrades.getState().save(g)} onClose={() => setEditing(null)} />
          </div>
        )}
        {grades.length === 0 ? (
          <p className="text-sm text-faint">No grades for {subject} yet.</p>
        ) : (
          <table className="w-full max-w-2xl border-collapse text-sm">
            <thead>
              <tr className="border-b border-line text-left text-xs text-dim">
                <th className="py-1 font-normal">Title</th><th className="font-normal">Part</th>
                <th className="text-right font-normal">Score</th><th className="text-right font-normal">Weight</th><th className="pl-3 font-normal">Date</th><th />
              </tr>
            </thead>
            <tbody>
              {grades.map((g) => (
                <tr key={g.id} className="border-b border-line/60 hover:bg-hover">
                  <td className="py-1 pr-2">{g.title}</td>
                  <td className="text-dim">{g.component ?? ""}</td>
                  <td className={`${mono} text-right`}>{fmtGrade(g.score)}<span className="text-faint">/{g.max}</span></td>
                  <td className={`${mono} text-right`}>{fmtPct(g.weight)}</td>
                  <td className={`${mono} pl-3 text-dim`}>{g.date ?? ""}</td>
                  <td className="w-14 text-right">
                    <button type="button" aria-label={`Edit ${g.title}`} className={iconBtn} onClick={() => setEditing(g)}><EditIcon /></button>
                    <button type="button" aria-label={`Delete ${g.title}`} className={iconBtn} onClick={() => void useGrades.getState().remove(g.id)}><TrashIcon /></button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
    </div>
  );
}

function Summary({ s }: { s: GradeSummary }) {
  const cell = (label: string, value: string, hint?: string) => (
    <div title={hint}>
      <dt className="text-xs text-dim">{label}</dt>
      <dd className={`${mono} text-xl`}>{value}</dd>
    </div>
  );
  return (
    <dl aria-label="Summary" className="grid grid-cols-2 gap-x-6 gap-y-3 sm:grid-cols-5">
      {cell("Average", fmtGrade(s.average), "Weighted average of graded items")}
      {cell("Theory", fmtGrade(s.theory))}
      {cell("Practice", fmtGrade(s.practice))}
      {cell("Secured", fmtGrade(s.secured), "Contribution to the final grade so far")}
      {cell("Graded weight", fmtPct(s.gradedWeight))}
    </dl>
  );
}
