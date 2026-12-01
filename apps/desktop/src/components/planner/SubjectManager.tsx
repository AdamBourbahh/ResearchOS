import { useState } from "react";
import type { Subject } from "../../bindings/Subject";
import { SUBJECT_COLORS, nextColor } from "../../lib/planner/subjects";
import { useSubjects } from "../../stores/subjects";
import { CloseIcon } from "../Icons";
import { btn, btnPrimary, field, iconBtn } from "./ui";

/** Name + colour list for the active workspace. Existing names are fixed: tasks and grades refer to them. */
export function SubjectManager({ onClose }: { onClose: () => void }) {
  const [list, setList] = useState<Subject[]>(() => useSubjects.getState().subjects.map((s) => ({ ...s })));
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const trimmed = name.trim();
  const duplicate = list.some((s) => s.name.toLowerCase() === trimmed.toLowerCase());
  const add = () => {
    if (!trimmed || duplicate) return;
    setList([...list, { name: trimmed, color: nextColor(list) }]);
    setName("");
  };
  const save = async () => {
    setBusy(true);
    const ok = await useSubjects.getState().save(list);
    setBusy(false);
    if (ok) onClose();
  };
  return (
    <div className="fixed inset-0 z-40 flex items-start justify-center bg-black/45 pt-[10vh]" onMouseDown={onClose}>
      <div role="dialog" aria-modal="true" aria-label="Subjects" onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); onClose(); } }}
        className="grid max-h-[76vh] w-[460px] max-w-[92vw] animate-rise gap-3 overflow-auto rounded-lg border border-line-strong bg-raised p-4 shadow-2xl">
        <h3 className="text-lg font-semibold">Subjects</h3>
        <ul className="grid gap-2" aria-label="Subject list">
          {list.map((s, i) => (
            <li key={s.name} className="flex items-center gap-2">
              <span className="min-w-0 flex-1 truncate text-base">{s.name}</span>
              <div role="radiogroup" aria-label={`Colour of ${s.name}`} className="flex gap-1">
                {SUBJECT_COLORS.map((c) => (
                  <button key={c} type="button" role="radio" aria-checked={s.color === c} aria-label={`Colour ${c}`} onClick={() => setList(list.map((x, j) => (j === i ? { ...x, color: c } : x)))}
                    className={`size-4 rounded-sm ring-offset-1 ring-offset-raised ${s.color === c ? "ring-2 ring-fg" : "hover:ring-1 hover:ring-dim"}`} style={{ backgroundColor: c }} />
                ))}
              </div>
              <button type="button" aria-label={`Remove ${s.name}`} onClick={() => setList(list.filter((_, j) => j !== i))} className={iconBtn}><CloseIcon /></button>
            </li>
          ))}
          {list.length === 0 && <li className="text-sm text-faint">No subjects yet.</li>}
        </ul>
        <div className="flex items-center gap-2">
          <input aria-label="New subject name" value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); add(); } }}
            placeholder="New subject" className={`${field} flex-1`} />
          <button type="button" className={btn} disabled={!trimmed || duplicate} onClick={add}>Add</button>
        </div>
        {duplicate && trimmed && <p className="text-xs text-err" role="alert">A subject with this name exists.</p>}
        <p className="text-xs text-faint">Subject names cannot be renamed because tasks, blocks and grades refer to them. Removing one keeps its items.</p>
        <div className="flex justify-end gap-2">
          <button type="button" className={btn} onClick={onClose}>Cancel</button>
          <button type="button" className={btnPrimary} disabled={busy} onClick={() => void save()}>Save subjects</button>
        </div>
      </div>
    </div>
  );
}
