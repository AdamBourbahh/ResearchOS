import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { openWorkspaceDialog } from "../actions";
import type { WorkspaceKind } from "../bindings/WorkspaceKind";
import type { WorkspaceSummary } from "../bindings/WorkspaceSummary";
import { libraryInfo } from "../ipc/library";
import { pickFolder } from "../ipc/workspace";
import { baseName, relTime } from "../lib/format";
import { reportError } from "../stores/toast";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { FolderIcon, PlusIcon, CloseIcon } from "./Icons";
import { WorkspaceKindBadge } from "./KindDot";
import { LibraryPanel } from "./LibraryPanel";
import { Segmented } from "./Segmented";

const RECENT_LIMIT = 5;
const KINDS: readonly WorkspaceKind[] = ["research", "project", "course", "general"];
const field = "min-w-0 w-full rounded-md border border-line-strong bg-bg px-3 py-2 text-sm text-fg placeholder:text-dim";
const primary = "inline-flex min-h-10 items-center justify-center gap-2 rounded-md bg-accent px-4 py-2 text-sm font-semibold text-accent-fg hover:brightness-110 disabled:opacity-50";
const secondary = "inline-flex min-h-10 items-center justify-center gap-2 rounded-md border border-line-strong bg-surface px-4 py-2 text-sm font-medium hover:bg-hover disabled:opacity-50";

export function Welcome() {
  const createRequested = useUi((s) => s.welcomeOpen);
  const hasWorkspace = useWorkspace((s) => s.current !== null);
  const [creating, setCreating] = useState(false);
  const [opening, setOpening] = useState(false);
  const showingForm = createRequested || creating;
  const newButton = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef(false);

  useEffect(() => {
    if (!showingForm && returnFocus.current) {
      newButton.current?.focus();
      returnFocus.current = false;
    }
  }, [showingForm]);

  function closeForm() {
    returnFocus.current = true;
    setCreating(false);
    useUi.getState().setWelcomeOpen(false);
  }

  async function open(path?: string) {
    if (opening) return;
    setOpening(true);
    try {
      if (path === undefined) await openWorkspaceDialog();
      else await useWorkspace.getState().open(path);
    } finally {
      setOpening(false);
    }
  }

  return (
    <main className="h-full overflow-y-auto bg-bg">
      <div className="flex min-h-full items-start justify-center px-5 pt-[min(9vh,6rem)] pb-8 sm:px-8">
        <div className="w-full max-w-[42rem]">
          {showingForm ? (
            <CreateWorkspace onCancel={closeForm} hasWorkspace={hasWorkspace} />
          ) : (
            <>
              <header>
                <h1 className="text-[2rem] leading-tight font-semibold tracking-tight">ALL-IN-ONE</h1>
              </header>
              <div className="mt-5 grid gap-2 sm:flex">
                <button type="button" className={primary} onClick={() => void open()} disabled={opening}>
                  <FolderIcon /> Open workspace…
                </button>
                <button ref={newButton} type="button" className={secondary} onClick={() => setCreating(true)} disabled={opening}>
                  <PlusIcon /> New workspace
                </button>
              </div>
              <RecentWorkspaces open={(path) => void open(path)} opening={opening} />
              <div className="mt-6"><LibraryPanel compact /></div>
            </>
          )}
        </div>
      </div>
    </main>
  );
}

/** Name and kind form (folder optional: the library by default); shared by the Welcome screen and first-run onboarding. */
export function CreateWorkspace({ onCancel, hasWorkspace, backLabel }: { onCancel: () => void; hasWorkspace: boolean; backLabel?: string }) {
  const [root, setRoot] = useState<string | null>(null);
  const [customName, setCustomName] = useState<string | null>(null);
  const [kind, setKind] = useState<WorkspaceKind>("research");
  const [busy, setBusy] = useState(false);
  const [library, setLibrary] = useState<string | null>(null);
  const name = customName ?? (root ? baseName(root.trim()) : "");
  const canCreate = name.trim() !== "" && (root === null || root.trim() !== "") && !busy;
  const nameRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    let live = true;
    libraryInfo().then((info) => live && setLibrary(info.root), () => undefined);
    return () => { live = false; };
  }, []);

  async function browse() {
    try {
      const picked = await pickFolder();
      if (!picked) return;
      setRoot(picked);
      nameRef.current?.focus();
    } catch (e) {
      reportError(e);
    }
  }

  async function submit() {
    if (!canCreate) return;
    setBusy(true);
    try {
      await useWorkspace.getState().create({ root: root === null ? null : root.trim(), name: name.trim(), kind });
    } finally {
      setBusy(false);
    }
  }

  const separator = library?.includes("\\") ? "\\" : "/";
  return (
    <section onKeyDown={(e) => {
      if (e.key === "Escape" && !busy) {
        e.stopPropagation();
        onCancel();
      }
    }}>
      <button type="button" className="mb-4 rounded px-1 py-1 text-sm text-dim hover:text-fg" onClick={onCancel} disabled={busy}>
        ← {backLabel ?? (hasWorkspace ? "Back to current workspace" : "Back to workspaces")}
      </button>
      <h1 className="text-[2rem] leading-tight font-semibold tracking-tight">New workspace</h1>
      <form className="mt-5 flex flex-col gap-4 rounded-lg border border-line bg-surface p-4 sm:p-5" onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}>
        <div className="space-y-1.5">
          <label htmlFor="workspace-name" className="block text-sm font-medium">Name</label>
          <input id="workspace-name" data-testid="workspace-name" ref={nameRef} className={field} value={name} onChange={(e) => setCustomName(e.target.value)} placeholder="e.g. Thesis, Algebra II, Side project" autoFocus disabled={busy} />
        </div>
        <div className="space-y-1.5">
          <p className="text-sm font-medium">Kind</p>
          <Segmented label="Workspace kind" value={kind} options={KINDS} onChange={setKind} disabled={busy} />
        </div>
        <div className="space-y-1.5">
          <label htmlFor="workspace-folder" className="block text-sm font-medium">Folder</label>
          {root === null ? (
            <div className="flex flex-wrap items-center gap-2 text-sm">
              <span className="min-w-0 flex-1 truncate font-mono text-xs text-dim" data-testid="workspace-location">
                {library ? `${library}${separator}${name.trim() || "…"}` : "In your library folder"}
              </span>
              <button type="button" data-testid="workspace-browse" className={secondary} onClick={() => void browse()} disabled={busy}><FolderIcon /> Choose another folder…</button>
            </div>
          ) : (
            <>
              <div className="flex gap-2">
                <input id="workspace-folder" data-testid="workspace-folder" className={field} value={root} onChange={(e) => setRoot(e.target.value)} placeholder="Choose or paste a folder path" disabled={busy} />
                <button type="button" data-testid="workspace-browse" className={secondary} onClick={() => void browse()} disabled={busy}><FolderIcon /> Browse</button>
              </div>
              <p className="text-xs text-warn">Outside the library this workspace will not sync. <button type="button" className="text-accent underline" onClick={() => setRoot(null)} disabled={busy}>Use the library instead</button></p>
            </>
          )}
        </div>
        <div className="mt-1 flex justify-end">
          <button type="submit" data-testid="workspace-create" className={primary} disabled={!canCreate}>{busy ? "Creating…" : "Create workspace"}</button>
        </div>
      </form>
    </section>
  );
}

function RecentWorkspaces({ open, opening }: { open: (path: string) => void; opening: boolean }) {
  const recents = useWorkspace((s) => s.recents);
  const forget = useWorkspace((s) => s.forget);
  const [expanded, setExpanded] = useState(false);
  const [query, setQuery] = useState("");
  const search = useRef<HTMLInputElement>(null);
  const openButtons = useRef<(HTMLButtonElement | null)[]>([]);
  const available = recents.filter((item) => item.available);
  const term = query.trim().toLowerCase();
  const visible = expanded
    ? recents.filter((item) => [item.name, item.root, item.kind].some((value) => value.toLowerCase().includes(term)))
    : available.slice(0, RECENT_LIMIT);
  // Keep the search and close control mounted if the last hidden item is removed.
  const canExpand = expanded || recents.length > Math.min(available.length, RECENT_LIMIT);

  useEffect(() => {
    if (expanded) search.current?.focus();
  }, [expanded]);

  function moveFocus(e: KeyboardEvent, index: number, item: WorkspaceSummary) {
    if (e.key === "Delete") {
      e.preventDefault();
      void forget(item.id);
      return;
    }
    const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    for (let next = index + step; next >= 0 && next < visible.length; next += step) {
      const button = openButtons.current[next];
      if (button && !button.disabled) {
        button.focus();
        break;
      }
    }
  }

  return (
    <section aria-labelledby="recent-workspaces-title" className="mt-8">
      <div className="mb-2 flex min-h-8 flex-wrap items-baseline justify-between gap-x-3">
        <h2 id="recent-workspaces-title" className="text-base font-semibold">Recent workspaces</h2>
        {canExpand && (
          <button type="button" className="rounded px-1 py-1 text-sm text-accent hover:underline" aria-expanded={expanded} aria-controls="recent-workspaces" onClick={() => {
            setExpanded(!expanded);
            setQuery("");
          }}>
            {expanded ? "Show fewer" : `View all (${recents.length})`}
          </button>
        )}
      </div>
      <div id="recent-workspaces" className="overflow-hidden rounded-lg border border-line bg-surface">
        {expanded && (
          <div className="border-b border-line p-2.5">
            <input ref={search} type="search" aria-label="Search workspaces" placeholder="Search workspaces" className={field} value={query} onChange={(e) => setQuery(e.target.value)} />
          </div>
        )}
        {visible.length === 0 ? (
          <p className="px-4 py-5 text-sm text-dim">
            {term ? "No workspaces match your search." : expanded ? "No saved workspaces." : "Workspaces you open will appear here."}
          </p>
        ) : (
          <ul aria-label="Recent workspaces" className="max-h-[22rem] divide-y divide-line overflow-y-auto">
            {visible.map((item, index) => (
              <li key={item.id} className="group flex items-center gap-1 px-2 focus-within:bg-hover hover:bg-hover">
                <button
                  type="button"
                  ref={(button) => { openButtons.current[index] = button; }}
                  aria-label={`Open ${item.name}`}
                  disabled={!item.available || opening}
                  onKeyDown={(e) => moveFocus(e, index, item)}
                  onClick={() => open(item.root)}
                  title={item.root}
                  className="flex min-w-0 flex-1 items-center gap-3 rounded px-2 py-2.5 text-left disabled:opacity-60"
                >
                  <span className="grid size-8 shrink-0 place-items-center rounded-md bg-raised text-dim"><FolderIcon /></span>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-sm font-medium">{item.name}</span>
                    <span className="block truncate text-xs text-dim">{workspaceLocation(item.root)}</span>
                  </span>
                  <span className="hidden shrink-0 sm:block"><WorkspaceKindBadge kind={item.kind} /></span>
                  {item.available
                    ? <span className="hidden w-16 shrink-0 text-right text-xs text-dim min-[480px]:inline">{item.lastOpened === 0 ? "New here" : relTime(item.lastOpened)}</span>
                    : <span className="shrink-0 text-xs text-warn">Unavailable</span>}
                </button>
                <button type="button" aria-label={`Forget ${item.name}`} title="Remove from recent workspaces" onClick={() => void forget(item.id)}
                  className={`rounded p-2 text-dim hover:bg-line hover:text-fg focus:opacity-100 pointer-coarse:opacity-100 ${item.available && !expanded ? "opacity-0 group-focus-within:opacity-100 group-hover:opacity-100" : ""}`}
                ><CloseIcon /></button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </section>
  );
}

function workspaceLocation(path: string): string {
  const parts = path.split(/[\\/]+/).filter(Boolean);
  if (parts.length <= 3) return path;
  const separator = path.includes("\\") ? "\\" : "/";
  const root = path.startsWith("\\\\") ? "\\\\" + parts.slice(0, 2).join(separator) + separator
    : parts[0]?.endsWith(":") ? parts[0] + separator
    : path.startsWith("/") ? "/" : "";
  return root + "…" + separator + parts.slice(-2).join(separator);
}
