import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import type { WorkspaceKind } from "../bindings/WorkspaceKind";
import type { WorkspaceSummary } from "../bindings/WorkspaceSummary";
import { openWorkspaceDialog } from "../actions";
import { pickFolder } from "../ipc/workspace";
import { baseName, relTime } from "../lib/format";
import { reportError } from "../stores/toast";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { CloseIcon, FolderIcon } from "./Icons";
import { WorkspaceKindBadge } from "./KindDot";
import { Segmented } from "./Segmented";

const KINDS: readonly WorkspaceKind[] = ["research", "project", "course", "general"];
const field = "w-full rounded-md border border-line bg-bg px-2.5 py-1.5 text-base placeholder:text-faint";

export function Welcome() {
  const recents = useWorkspace((s) => s.recents);
  const hasWorkspace = useWorkspace((s) => s.current !== null);
  const [root, setRoot] = useState("");
  const [name, setName] = useState("");
  const [nameTouched, setNameTouched] = useState(false);
  const [kind, setKind] = useState<WorkspaceKind>("research");
  const [busy, setBusy] = useState(false);
  const nameRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key === "Escape" && useWorkspace.getState().current) useUi.getState().setWelcomeOpen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const browse = async () => {
    try {
      const picked = await pickFolder();
      if (!picked) return;
      setRoot(picked);
      if (!nameTouched) setName(baseName(picked));
      nameRef.current?.focus();
    } catch (e) {
      reportError(e);
    }
  };

  const canCreate = root.trim() !== "" && name.trim() !== "" && !busy;
  const submit = async () => {
    if (!canCreate) return;
    setBusy(true);
    await useWorkspace.getState().create({ root: root.trim(), name: name.trim(), kind });
    setBusy(false);
  };

  return (
    <main className="flex h-full items-center justify-center overflow-auto bg-bg p-6">
      <div className="grid w-full max-w-[860px] grid-cols-[1fr_1fr] gap-px overflow-hidden rounded-lg border border-line bg-line">
        <section className="flex flex-col gap-4 bg-surface p-6" aria-labelledby="new-ws">
          <header>
            <h1 className="text-xl font-semibold tracking-tight">ResearchOS</h1>
            <p className="mt-1 text-sm text-dim">A workspace is a folder of plain files. Notes stay yours; the index is a cache.</p>
          </header>
          <form
            className="flex flex-col gap-3"
            onSubmit={(e) => {
              e.preventDefault();
              void submit();
            }}
          >
            <h2 id="new-ws" className="text-sm font-medium">New workspace</h2>
            <label className="flex flex-col gap-1 text-xs text-dim">
              Folder
              <span className="flex gap-1.5">
                <input className={`${field} font-mono text-sm`} value={root} onChange={(e) => setRoot(e.target.value)} placeholder="Choose or paste a folder path" aria-label="Folder" />
                <button type="button" onClick={() => void browse()} className="flex shrink-0 items-center gap-1.5 rounded-md border border-line-strong px-2.5 text-sm hover:bg-hover">
                  <FolderIcon /> Browse
                </button>
              </span>
            </label>
            <label className="flex flex-col gap-1 text-xs text-dim">
              Name
              <input
                ref={nameRef}
                className={field}
                value={name}
                onChange={(e) => {
                  setName(e.target.value);
                  setNameTouched(true);
                }}
                placeholder="e.g. Diffusion priors"
                aria-label="Name"
              />
            </label>
            <div className="flex flex-col gap-1 text-xs text-dim">
              Kind
              <Segmented label="Workspace kind" value={kind} options={KINDS} onChange={setKind} />
            </div>
            <button
              type="submit"
              disabled={!canCreate}
              className="mt-1 rounded-md bg-accent px-3 py-1.5 text-base font-medium text-accent-fg hover:brightness-110 disabled:opacity-40"
            >
              Create workspace
            </button>
          </form>
          <button type="button" onClick={() => void openWorkspaceDialog()} className="flex items-center justify-center gap-1.5 rounded-md border border-line-strong px-3 py-1.5 text-sm hover:bg-hover">
            <FolderIcon /> Open existing folder
          </button>
          {hasWorkspace && <p className="text-xs text-faint">Esc returns to the current workspace.</p>}
        </section>
        <section className="flex min-h-[320px] flex-col bg-surface p-6" aria-labelledby="recent-ws">
          <h2 id="recent-ws" className="mb-2 text-sm font-medium">Recent</h2>
          <RecentList recents={recents} />
        </section>
      </div>
    </main>
  );
}

function RecentList({ recents }: { recents: WorkspaceSummary[] }) {
  const [active, setActive] = useState(0);
  const idx = Math.min(active, Math.max(0, recents.length - 1));
  const open = (w: WorkspaceSummary) => {
    if (w.available) void useWorkspace.getState().open(w.root);
  };
  const onKey = (e: KeyboardEvent) => {
    const w = recents[idx];
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setActive(Math.min(recents.length - 1, idx + 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActive(Math.max(0, idx - 1));
    } else if (e.key === "Enter" && w) {
      e.preventDefault();
      open(w);
    } else if ((e.key === "Delete" || e.key === "Backspace") && w) {
      e.preventDefault();
      void useWorkspace.getState().forget(w.id);
    }
  };
  if (recents.length === 0) {
    return <p className="text-sm text-faint">No workspaces yet. Create one on the left, or open a folder that already has a workspace.</p>;
  }
  return (
    <ul role="listbox" aria-label="Recent workspaces" tabIndex={0} onKeyDown={onKey} aria-activedescendant={recents[idx] ? `ws-${recents[idx].id}` : undefined} className="-mx-1 flex flex-col gap-px overflow-auto rounded-md">
      {recents.map((w, i) => (
        <li
          key={w.id}
          id={`ws-${w.id}`}
          role="option"
          aria-selected={i === idx}
          aria-disabled={!w.available}
          onClick={() => {
            setActive(i);
            open(w);
          }}
          className={`group flex items-center gap-2 rounded-md px-2 py-1.5 ${i === idx ? "bg-hover" : ""} ${w.available ? "" : "opacity-50"}`}
        >
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2">
              <span className="truncate text-base">{w.name}</span>
              <WorkspaceKindBadge kind={w.kind} />
              {!w.available && <span className="text-2xs text-warn">missing</span>}
            </div>
            <div className="truncate font-mono text-2xs text-faint" title={w.root}>{w.root}</div>
          </div>
          <span className="shrink-0 font-mono text-2xs tabular-nums text-faint">{relTime(w.lastOpened)}</span>
          <button
            type="button"
            tabIndex={-1}
            aria-label={`Forget ${w.name}`}
            title="Forget (Del)"
            onClick={(e) => {
              e.stopPropagation();
              void useWorkspace.getState().forget(w.id);
            }}
            className="rounded p-1 text-faint opacity-0 hover:bg-line hover:text-fg group-hover:opacity-100 group-aria-selected:opacity-100"
          >
            <CloseIcon />
          </button>
        </li>
      ))}
    </ul>
  );
}