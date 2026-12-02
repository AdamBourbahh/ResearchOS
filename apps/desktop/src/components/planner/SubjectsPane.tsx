import { useEffect, useMemo, useState, type FormEvent } from "react";
import type { Subject } from "../../bindings/Subject";
import type { SubjectCatalog } from "../../bindings/SubjectCatalog";
import type { SubjectGroup } from "../../bindings/SubjectGroup";
import { SUBJECT_COLORS, groupLabel, groupOf, nextColor } from "../../lib/planner/subjects";
import { useSubjects } from "../../stores/subjects";
import { useWorkspace } from "../../stores/workspace";
import { EditIcon, PlusIcon, TrashIcon } from "../Icons";
import { Empty, Loading, btn as baseBtn, btnPrimary as basePrimary, field, iconBtn, mono } from "./ui";

const btn = `${baseBtn} inline-flex shrink-0 items-center gap-1 whitespace-nowrap`;
const btnPrimary = `${basePrimary} inline-flex shrink-0 items-center gap-1 whitespace-nowrap`;

/** `""` = every subject, `null` = subjects in no group, else a group path. */
type Selection = string | null;
const ALL = "";

const lower = (s: string) => s.toLowerCase();
const isUnder = (path: string, parent: string) => lower(path) === lower(parent) || lower(path).startsWith(`${lower(parent)}/`);
const parentPath = (path: string) => (path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : null);

/** Remove `name` from every group, then add it to `group` (null = no group). */
function placeSubject(groups: SubjectGroup[], name: string, group: string | null): SubjectGroup[] {
  const out = groups.map((g) => ({ ...g, subjects: g.subjects.filter((s) => lower(s) !== lower(name)) }));
  if (group === null) return out;
  const target = out.find((g) => lower(g.path) === lower(group));
  if (target) target.subjects = [...target.subjects, name];
  else out.push({ path: group, subjects: [name] });
  return out;
}

/** Subjects and groups shared by every workspace: add, colour, group and remove them. */
export default function SubjectsPane() {
  const subjects = useSubjects((s) => s.subjects);
  const groups = useSubjects((s) => s.groups);
  const loaded = useSubjects((s) => s.loaded);
  const [selected, setSelected] = useState<Selection>(ALL);
  const [newGroup, setNewGroup] = useState<{ parent: string | null } | null>(null);

  useEffect(() => { void useSubjects.getState().load(); }, []);

  const save = (next: Partial<SubjectCatalog>) => useSubjects.getState().saveCatalog({ subjects: next.subjects ?? subjects, groups: next.groups ?? groups });
  const ungrouped = subjects.filter((s) => groupOf(s.name, groups) === null);
  const countIn = (path: string) => groups.filter((g) => isUnder(g.path, path)).reduce((n, g) => n + g.subjects.length, 0);
  const current = selected === ALL || selected === null || groups.some((g) => lower(g.path) === lower(selected)) ? selected : ALL;

  if (!loaded) return <Loading />;
  return (
    <div className="flex h-full min-h-0">
      <nav aria-label="Subject groups" className="flex w-60 shrink-0 flex-col border-r border-line bg-surface">
        <div className="flex items-center gap-1 border-b border-line px-3 py-2">
          <h2 className="flex-1 text-sm font-semibold">Groups</h2>
          <button type="button" className={btn} onClick={() => setNewGroup({ parent: current && current !== ALL ? current : null })}><PlusIcon /> Group</button>
        </div>
        {newGroup && (
          <GroupForm
            label={newGroup.parent ? `New group inside ${groupLabel(newGroup.parent)}` : "New group"}
            placeholder={newGroup.parent ? "e.g. 2nd year" : "e.g. University, Languages"}
            onCancel={() => setNewGroup(null)}
            onSubmit={async (name) => {
              const path = newGroup.parent ? `${newGroup.parent}/${name}` : name;
              if (await save({ groups: [...groups, { path, subjects: [] }] })) {
                setSelected(path);
                setNewGroup(null);
              }
            }} />
        )}
        <ul className="min-h-0 flex-1 overflow-auto py-1 text-sm">
          <GroupRow label="All subjects" count={subjects.length} depth={0} active={current === ALL} onClick={() => setSelected(ALL)} />
          {groups.map((g) => (
            <GroupRow key={g.path} label={g.path.slice(g.path.lastIndexOf("/") + 1)} title={groupLabel(g.path)} count={countIn(g.path)}
              depth={g.path.split("/").length} active={current !== null && current !== ALL && lower(current) === lower(g.path)} onClick={() => setSelected(g.path)} />
          ))}
          <GroupRow label="Not in a group" count={ungrouped.length} depth={0} active={current === null} muted onClick={() => setSelected(null)} />
        </ul>
        <p className="border-t border-line px-3 py-2 text-2xs text-faint">Subjects are shared by every workspace and sync with your library. Each subject gets its own workspace.</p>
      </nav>
      <div className="min-w-0 flex-1 overflow-auto">
        {subjects.length === 0 && groups.length === 0 ? (
          <Empty title="No subjects yet" hint="Create groups such as University › 2nd year or Languages, then add the subjects you take. Tasks, the schedule and grades in any workspace can use them.">
            <div className="mt-2 w-full max-w-sm"><AddSubject group={null} subjects={subjects} onAdd={(s) => save({ subjects: [...subjects, s] })} /></div>
          </Empty>
        ) : current === ALL ? (
          <div className="grid gap-5 px-5 py-4">
            <AddSubject group={null} subjects={subjects} onAdd={(s) => save({ subjects: [...subjects, s] })} />
            {groups.filter((g) => g.subjects.length).map((g) => (
              <SubjectList key={g.path} title={groupLabel(g.path)} names={g.subjects} subjects={subjects} groups={groups} save={save} />
            ))}
            {ungrouped.length > 0 && <SubjectList title="Not in a group" names={ungrouped.map((s) => s.name)} subjects={subjects} groups={groups} save={save} />}
          </div>
        ) : (
          <GroupDetail key={current ?? "none"} path={current} subjects={subjects} groups={groups} save={save}
            onNewSubgroup={() => setNewGroup({ parent: current })} onSelect={setSelected} ungrouped={ungrouped} />
        )}
      </div>
    </div>
  );
}

function GroupRow({ label, title, count, depth, active, muted, onClick }: { label: string; title?: string; count: number; depth: number; active: boolean; muted?: boolean; onClick: () => void }) {
  return (
    <li>
      <button type="button" aria-current={active ? "true" : undefined} title={title ?? label} onClick={onClick}
        style={{ paddingInlineStart: 12 + Math.max(0, depth - 1) * 14 }}
        className={`flex w-full items-center gap-2 py-1.5 pr-3 text-left hover:bg-hover aria-[current=true]:bg-accent-dim ${muted ? "text-dim" : ""}`}>
        <span className="min-w-0 flex-1 truncate">{label}</span>
        <span className={`${mono} text-2xs text-faint`}>{count}</span>
      </button>
    </li>
  );
}

function GroupForm({ label, placeholder, initial = "", onCancel, onSubmit }: { label: string; placeholder: string; initial?: string; onCancel: () => void; onSubmit: (name: string) => Promise<void> }) {
  const [name, setName] = useState(initial);
  const clean = name.trim();
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (clean && !clean.includes("/")) void onSubmit(clean);
  };
  return (
    <form onSubmit={submit} onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); onCancel(); } }} className="grid gap-1.5 border-b border-line bg-raised p-2.5">
      <label htmlFor="group-name" className="text-xs text-dim">{label}</label>
      <input id="group-name" autoFocus value={name} placeholder={placeholder} onChange={(e) => setName(e.target.value)} className={field} />
      {clean.includes("/") && <p className="text-2xs text-err">Use the “Group” button inside a group to nest instead of “/”.</p>}
      <div className="flex justify-end gap-1.5">
        <button type="button" className={btn} onClick={onCancel}>Cancel</button>
        <button type="submit" className={btnPrimary} disabled={!clean || clean.includes("/")}>Save</button>
      </div>
    </form>
  );
}

function AddSubject({ group, subjects, onAdd }: { group: string | null; subjects: Subject[]; onAdd: (s: Subject) => Promise<boolean> }) {
  const [name, setName] = useState("");
  const clean = name.trim().replace(/\s+/g, " ");
  const duplicate = subjects.some((s) => lower(s.name) === lower(clean));
  return (
    <form className="grid gap-1" onSubmit={(e) => {
      e.preventDefault();
      if (!clean || duplicate) return;
      void onAdd({ name: clean, color: nextColor(subjects) }).then((ok) => ok && setName(""));
    }}>
      <div className="flex gap-2">
        <input aria-label="New subject name" value={name} onChange={(e) => setName(e.target.value)} placeholder={group ? `Add a subject to ${groupLabel(group)}` : "Add a subject, e.g. Algebra II"} className={`${field} flex-1`} />
        <button type="submit" className={btnPrimary} disabled={!clean || duplicate}><PlusIcon /> Add subject</button>
      </div>
      {duplicate && clean && <p role="alert" className="text-xs text-err">There is already a subject called {clean}.</p>}
    </form>
  );
}

function SubjectList({ title, names, subjects, groups, save }: {
  title: string | null; names: string[]; subjects: Subject[]; groups: SubjectGroup[]; save: (next: Partial<SubjectCatalog>) => Promise<boolean>;
}) {
  const rows = names.map((n) => subjects.find((s) => lower(s.name) === lower(n))).filter((s): s is Subject => !!s);
  if (!rows.length) return null;
  return (
    <section aria-label={title ?? "Subjects"} className="grid gap-1.5">
      {title && <h3 className="text-sm font-semibold text-dim">{title}</h3>}
      <ul className="grid gap-1">
        {rows.map((s) => <SubjectRow key={s.name} subject={s} subjects={subjects} groups={groups} save={save} />)}
      </ul>
    </section>
  );
}

function SubjectRow({ subject, subjects, groups, save }: { subject: Subject; subjects: Subject[]; groups: SubjectGroup[]; save: (next: Partial<SubjectCatalog>) => Promise<boolean> }) {
  const [confirming, setConfirming] = useState(false);
  const group = groupOf(subject.name, groups);
  const workspace = useWorkspace((s) => s.recents.find((w) => w.available && w.subject?.toLowerCase() === subject.name.toLowerCase()) ?? null);
  const isCurrent = useWorkspace((s) => !!workspace && s.current?.id === workspace.id);
  return (
    <li className="flex flex-wrap items-center gap-2 rounded-md border border-line bg-surface px-3 py-2">
      <span className="size-3 shrink-0 rounded-sm" style={{ backgroundColor: subject.color }} aria-hidden="true" />
      <span className="min-w-0 flex-1 truncate text-base font-medium">{subject.name}</span>
      {workspace && (
        <button type="button" className={btn} disabled={isCurrent} aria-label={`Open the ${subject.name} workspace`}
          title={isCurrent ? "This workspace is open" : `Work in ${subject.name} (${workspace.root})`}
          onClick={() => void useWorkspace.getState().open(workspace.root)}>
          {isCurrent ? "Current" : "Open"}
        </button>
      )}
      <div role="radiogroup" aria-label={`Colour of ${subject.name}`} className="flex gap-1">
        {SUBJECT_COLORS.map((c) => (
          <button key={c} type="button" role="radio" aria-checked={subject.color === c} aria-label={`Colour ${c}`}
            onClick={() => void save({ subjects: subjects.map((x) => (x.name === subject.name ? { ...x, color: c } : x)) })}
            className={`size-4 rounded-sm ring-offset-1 ring-offset-surface ${subject.color === c ? "ring-2 ring-fg" : "hover:ring-1 hover:ring-dim"}`} style={{ backgroundColor: c }} />
        ))}
      </div>
      <select aria-label={`Group of ${subject.name}`} value={group ?? ""} className={`${field} max-w-[14rem]`}
        onChange={(e) => void save({ groups: placeSubject(groups, subject.name, e.target.value || null) })}>
        <option value="">No group</option>
        {groups.map((g) => <option key={g.path} value={g.path}>{groupLabel(g.path)}</option>)}
      </select>
      {confirming ? (
        <span className="flex items-center gap-1 text-xs">
          <button type="button" className={`${btn} text-err`} onClick={() => void save({ subjects: subjects.filter((x) => x.name !== subject.name) })}>Remove</button>
          <button type="button" className={btn} onClick={() => setConfirming(false)}>Keep</button>
        </span>
      ) : (
        <button type="button" aria-label={`Remove ${subject.name}`} title="Remove subject (its tasks, classes and grades are kept)" className={iconBtn} onClick={() => setConfirming(true)}><TrashIcon /></button>
      )}
    </li>
  );
}

function GroupDetail({ path, subjects, groups, ungrouped, save, onNewSubgroup, onSelect }: {
  path: string | null; subjects: Subject[]; groups: SubjectGroup[]; ungrouped: Subject[];
  save: (next: Partial<SubjectCatalog>) => Promise<boolean>; onNewSubgroup: () => void; onSelect: (s: Selection) => void;
}) {
  const [renaming, setRenaming] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const group = path === null ? null : groups.find((g) => lower(g.path) === lower(path)) ?? null;
  const children = useMemo(() => (path === null ? [] : groups.filter((g) => parentPath(g.path)?.toLowerCase() === lower(path))), [groups, path]);
  const names = path === null ? ungrouped.map((s) => s.name) : group?.subjects ?? [];

  const addToGroup = async (s: Subject) => save({ subjects: [...subjects, s], groups: path === null ? groups : placeSubject(groups, s.name, path) });
  const rename = async (name: string) => {
    if (path === null) return;
    const parent = parentPath(path);
    const next = parent ? `${parent}/${name}` : name;
    const renamed = groups.map((g) => (isUnder(g.path, path) ? { ...g, path: next + g.path.slice(path.length) } : g));
    if (await save({ groups: renamed })) {
      setRenaming(false);
      onSelect(next);
    }
  };
  const remove = async () => {
    if (path === null) return;
    const parent = parentPath(path);
    const moving = groups.filter((g) => isUnder(g.path, path)).flatMap((g) => g.subjects);
    let next = groups.filter((g) => !isUnder(g.path, path));
    for (const name of moving) next = placeSubject(next, name, parent);
    if (await save({ groups: next })) onSelect(parent ?? ALL);
  };

  return (
    <div className="grid gap-4 px-5 py-4">
      {renaming && path !== null ? (
        <div className="max-w-sm overflow-hidden rounded-md border border-line">
          <GroupForm label={`Rename ${groupLabel(path)}`} placeholder="Group name" initial={path.slice(path.lastIndexOf("/") + 1)} onCancel={() => setRenaming(false)} onSubmit={rename} />
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          <h2 className="min-w-0 flex-1 truncate text-xl font-semibold tracking-tight">{path === null ? "Not in a group" : groupLabel(path)}</h2>
          {path !== null && (
            <>
              <button type="button" className={btn} onClick={onNewSubgroup}><PlusIcon /> Group inside</button>
              <button type="button" className={btn} onClick={() => setRenaming(true)}><EditIcon /> Rename</button>
              {confirmDelete ? (
                <>
                  <button type="button" className={`${btn} text-err`} onClick={() => void remove()}>Delete group</button>
                  <button type="button" className={btn} onClick={() => setConfirmDelete(false)}>Cancel</button>
                </>
              ) : (
                <button type="button" className={btn} title="Its subjects move to the group above" onClick={() => setConfirmDelete(true)}><TrashIcon /> Delete</button>
              )}
            </>
          )}
        </div>
      )}
      {confirmDelete && path !== null && <p className="text-xs text-dim">The group{children.length ? " and its subgroups" : ""} will be deleted; {countLabel(groups, path)} move to {parentPath(path) ? groupLabel(parentPath(path)!) : "no group"}. Nothing else changes.</p>}
      <AddSubject group={path} subjects={subjects} onAdd={addToGroup} />
      {children.length > 0 && (
        <div className="flex flex-wrap gap-1.5" aria-label="Subgroups">
          {children.map((c) => (
            <button key={c.path} type="button" className={btn} onClick={() => onSelect(c.path)}>{c.path.slice(c.path.lastIndexOf("/") + 1)}</button>
          ))}
        </div>
      )}
      {names.length ? (
        <SubjectList title={null} names={names} subjects={subjects} groups={groups} save={save} />
      ) : (
        <p className="text-sm text-faint">{path === null ? "Every subject is in a group." : "No subjects in this group yet. Add one above, or move existing subjects here with their Group menu."}</p>
      )}
    </div>
  );
}

function countLabel(groups: SubjectGroup[], path: string): string {
  const n = groups.filter((g) => isUnder(g.path, path)).reduce((k, g) => k + g.subjects.length, 0);
  return n === 1 ? "its subject will" : `its ${n} subjects will`;
}
