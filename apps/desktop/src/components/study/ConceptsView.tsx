import { useCallback, useState } from "react";
import type { ConceptStatus } from "../../bindings/ConceptStatus";
import { studyConcepts } from "../../ipc/study";
import { button as studyButton, useRequest } from "../literature/shared";

const mastery = {
  unseen: ["Unseen", "text-faint"],
  learning: ["Learning", "text-warn"],
  derived: ["Derived", "text-accent"],
  mastered: ["Mastered", "text-ok"],
} as const;
const PAGE_SIZE = 60;

export function ConceptsView({ revision, openNote }: { revision: number; openNote: (id: string) => void }) {
  const load = useCallback(() => studyConcepts(), [revision]);
  const { value, error } = useRequest(load, 100);
  const [courseId, setCourseId] = useState("");
  const [conceptId, setConceptId] = useState("");
  const course = value?.courses.find((c) => c.id === courseId) ?? value?.courses[0];
  const names = new Map(course?.concepts.map((c) => [c.id, c.title]));
  const selected = course?.concepts.find((c) => c.id === conceptId) ?? course?.concepts[0];
  const unlocked = course?.concepts.filter((c) => selected && c.prerequisites.includes(selected.id)) ?? [];
  const selectedIndex = selected && course ? course.concepts.indexOf(selected) : 0;
  const first = Math.floor(selectedIndex / PAGE_SIZE) * PAGE_SIZE;
  return (
    <div className="mx-auto max-w-[64rem] space-y-3 px-4 py-4 text-sm">
      {error && <p role="alert" className="text-err">{error}</p>}
      {!value && !error && <p role="status" className="text-dim">Loading concepts…</p>}
      {value?.issues.map((issue) => <p role="alert" key={issue} className="text-err">{issue}</p>)}
      {value && !course && <p className="text-dim">Add <code>courses/&lt;course&gt;/concepts.yaml</code> to define concepts and their prerequisites.</p>}
      {course && (
        <>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <label className="flex items-center gap-2 text-dim">
              Course
              <select value={course.id} className="rounded border border-line-strong bg-bg px-2 py-1 text-fg" onChange={(event) => {
                setCourseId(event.target.value);
                setConceptId("");
              }}>
                {value?.courses.map((item) => <option value={item.id} key={item.id}>{item.title}</option>)}
              </select>
            </label>
            <span className="font-mono text-xs text-dim">{course.concepts.filter((c) => c.mastery === "mastered").length} / {course.concepts.length} mastered</span>
          </div>
          <div className="grid min-w-0 overflow-hidden rounded border border-line md:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
            <div className="min-w-0 border-b border-line bg-surface md:border-r md:border-b-0">
              <nav aria-label="Concepts in prerequisite order" key={first} className="max-h-80 overflow-auto">
              {course.concepts.slice(first, first + PAGE_SIZE).map((item) => (
                <button key={item.id} type="button" aria-current={item.id === selected?.id ? "true" : undefined} onClick={() => setConceptId(item.id)}
                  className={`flex w-full items-center justify-between gap-2 border-b border-line px-3 py-2 text-left hover:bg-hover ${item.id === selected?.id ? "bg-accent-dim" : ""}`}>
                  <span>{item.title}</span><Mastery value={item.mastery} />
                </button>
              ))}
              </nav>
              {course.concepts.length > PAGE_SIZE && (
                <div className="flex items-center justify-between gap-1 border-t border-line p-2 text-xs text-dim">
                  <button type="button" className={studyButton} disabled={first === 0} onClick={() => setConceptId(course.concepts[first - PAGE_SIZE]!.id)}>Previous</button>
                  <span>{first + 1}–{Math.min(first + PAGE_SIZE, course.concepts.length)} of {course.concepts.length}</span>
                  <button type="button" className={studyButton} disabled={first + PAGE_SIZE >= course.concepts.length} onClick={() => setConceptId(course.concepts[first + PAGE_SIZE]!.id)}>Next</button>
                </div>
              )}
            </div>
            {selected ? (
              <section aria-label="Selected concept" className="space-y-3 bg-raised p-3">
                <div className="flex flex-wrap items-start justify-between gap-2">
                  <h2 className="text-base font-semibold">{selected.title}</h2><Mastery value={selected.mastery} />
                </div>
                <div className="flex flex-wrap items-baseline gap-2">
                  <span className="text-xs text-dim">{selected.cardCount} {selected.cardCount === 1 ? "card" : "cards"}</span>
                  {selected.note && <button type="button" className={studyButton} onClick={() => openNote(selected.note!)}>Open source note</button>}
                </div>
                <ConceptLinks label="Prerequisites" ids={selected.prerequisites} blocked={selected.blockedBy} names={names} select={setConceptId} />
                <ConceptLinks label="Leads to" ids={unlocked.map((item) => item.id)} blocked={[]} names={names} select={setConceptId} />
              </section>
            ) : <p className="p-3 text-dim">This course has no concepts yet.</p>}
          </div>
        </>
      )}
    </div>
  );
}

function Mastery({ value }: { value: ConceptStatus["mastery"] }) {
  return <span className={`shrink-0 text-xs ${mastery[value][1]}`}>{mastery[value][0]}</span>;
}

function ConceptLinks({ label, ids, blocked, names, select }: {
  label: string;
  ids: string[];
  blocked: string[];
  names: Map<string, string>;
  select: (id: string) => void;
}) {
  if (ids.length === 0) return null;
  return (
    <div className="border-t border-line pt-2">
      <h3 className="mb-1.5 text-xs font-medium text-dim">{label}</h3>
      <ul className="flex flex-wrap gap-1">
        {ids.map((id) => <li key={id}><button type="button" className={studyButton} onClick={() => select(id)}>
          {names.get(id) ?? id}{blocked.includes(id) ? <span className="ml-1 text-warn">· Pending</span> : null}
        </button></li>)}
      </ul>
    </div>
  );
}
