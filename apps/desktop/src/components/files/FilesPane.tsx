import { useEffect, useMemo, useRef, useState } from "react";
import { NoteViews } from "../data/NoteViews";
import { usePanes } from "../../stores/panes";
import { canSync } from "../../lib/notebooklm";
import { useNotebookLm } from "../../stores/notebooklm";
import type { FileEntry } from "../../bindings/FileEntry";
import { subscribeApp } from "../../lib/bus";
import { openEntry, openExternal, revealInExplorer } from "../../lib/files/open";
import { canDrop } from "../../lib/files/ops";
import { enabledFor, menuFor, selectedEntries, type FileAction } from "../../lib/files/menu";
import { breadcrumbs, parentOf, within } from "../../lib/files/path";
import { formatBytes } from "../../lib/files/preview";
import { useFiles } from "../../stores/files";
import { useWorkspace } from "../../stores/workspace";
import { ChevronLeftIcon, GridIcon, ListIcon } from "../Icons";
import { NoteFileMenu, type FileMenuAction } from "../NoteFileControls";
import { btn, Empty, Loading, mono, PaneBar } from "../planner/ui";
import { DuplicatesView } from "./DuplicatesView";
import { FileList } from "./FileList";
import { FolderPicker, NameDialog, TagsDialog } from "./FileDialogs";
import { FolderTree } from "./FolderTree";
import { FILE_KINDS, kindLabel } from "./KindIcon";
import { PreviewPanel } from "./PreviewPanel";

type Dialog =
  | { type: "newFolder" }
  | { type: "rename"; entry: FileEntry }
  | { type: "move" | "copy"; entries: FileEntry[] }
  | { type: "tags"; entries: FileEntry[] };

interface MenuState { x: number; y: number; targets: FileEntry[] }

const REFRESH_DEBOUNCE_MS = 250;
const toggleBtn = "aria-pressed:bg-accent-dim aria-pressed:text-fg";

/** Files: breadcrumb, folder tree, virtualized list or grid, preview, and every file operation on the active workspace. */
export default function FilesPane() {
  const mode = useFiles((s) => s.mode);
  const folder = useFiles((s) => s.folder);
  const entries = useFiles((s) => s.entries);
  const sel = useFiles((s) => s.sel);
  const loading = useFiles((s) => s.loading);
  const busy = useFiles((s) => s.busy);
  const view = useFiles((s) => s.view);
  const kinds = useFiles((s) => s.kinds);
  const tags = useFiles((s) => s.tags);
  const showHidden = useFiles((s) => s.showHidden);
  const rootLabel = useWorkspace((s) => s.current?.config.name ?? "Workspace");
  const leafId = usePanes((s) => s.focusedId);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [treeOpen, setTreeOpen] = useState(true);
  const [previewOpen, setPreviewOpen] = useState(true);
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const s = useFiles.getState();
    void s.loadTags();
    // Keep a pending reveal (search hit, "Show" toast) and the current selection when the pane re-opens.
    if (s.entries.length > 0 || s.loading || s.pendingSelect) void s.refresh();
    else void s.navigate(s.folder);
  }, []);

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const off = subscribeApp((e) => {
      if (e.type !== "index") return;
      clearTimeout(timer);
      timer = setTimeout(() => void useFiles.getState().refresh(), REFRESH_DEBOUNCE_MS);
    });
    return () => {
      off();
      clearTimeout(timer);
    };
  }, []);

  const targets = useMemo(() => selectedEntries(entries, sel), [entries, sel]);
  const single = targets.length === 1 ? targets[0] ?? null : null;
  const totalSize = useMemo(() => targets.reduce((n, e) => n + (e.kind === "folder" ? 0 : e.size), 0), [targets]);
  const filtered = kinds.length > 0 || tags.length > 0;
  const activeFilters = kinds.length + tags.length + (showHidden ? 1 : 0);

  const closeDialog = () => {
    setDialog(null);
    requestAnimationFrame(() => host.current?.querySelector<HTMLElement>('[data-testid="files-list"]')?.focus());
  };

  const act = (action: FileAction) => {
    const st = useFiles.getState();
    const list = selectedEntries(st.entries, st.sel);
    if (!enabledFor(action, list)) return;
    const [first] = list;
    switch (action) {
      case "newFolder": setDialog({ type: "newFolder" }); break;
      case "rename": if (first) setDialog({ type: "rename", entry: first }); break;
      case "move":
      case "copy": setDialog({ type: action, entries: list }); break;
      case "tags": setDialog({ type: "tags", entries: list }); break;
      case "trash": void st.runOp({ type: "trash", paths: list.map((e) => e.path) }); break;
      case "open": if (first) openEntry(first); break;
      case "openExternal": if (first) openExternal(first.path); break;
      case "reveal": if (first) revealInExplorer(first.path); break;
      case "up": void st.navigate(parentOf(st.folder ?? "")); break;
      case "syncNotebook": void useNotebookLm.getState().sync(list.filter((e) => e.kind !== "folder" && canSync(e.path)).map((e) => e.path)); break;
    }
  };

  const openMenu = (entry: FileEntry | null, at: { x: number; y: number }) => {
    const st = useFiles.getState();
    if (entry && !st.sel.selected.has(entry.path)) st.contextClick(st.entries.indexOf(entry));
    const list = entry ? selectedEntries(useFiles.getState().entries, useFiles.getState().sel) : [];
    setMenu({ ...at, targets: list });
  };

  const menuActions: FileMenuAction[] = (menu ? menuFor(menu.targets) : []).map((m) => ({
    id: m.id, label: m.label, shortcut: m.shortcut, danger: m.danger, run: () => act(m.id),
  }));

  const submitTarget = (kind: "move" | "copy", list: FileEntry[], target: string) => {
    closeDialog();
    const paths = list.map((e) => e.path);
    if (kind === "move" && !canDrop(paths, target)) return;
    if (paths.some((p) => within(target, p))) return;
    void useFiles.getState().runOp({ type: kind, paths, target });
  };

  const duplicates = mode === "duplicates";

  return (
    <div ref={host} data-testid="files-pane" className="flex h-full min-h-0 min-w-0 flex-col">
      <PaneBar label="Files location">
        <button type="button" data-testid="files-up" className={`${btn} grid size-6 place-items-center p-0`} aria-label="Up one folder" title="Up one folder (Backspace)"
          disabled={duplicates || folder === null} onClick={() => act("up")}><ChevronLeftIcon /></button>
        {duplicates ? (
          <>
            <h3 className="text-sm font-medium">Duplicate files</h3>
            <button type="button" data-testid="files-duplicates-back" className={btn} onClick={() => useFiles.getState().leaveDuplicates()}>Back to files</button>
          </>
        ) : (
          <nav aria-label="Current folder" data-testid="files-breadcrumb" className="flex min-w-0 flex-1 flex-wrap items-center gap-0.5 font-mono text-xs text-dim">
            {breadcrumbs(folder, rootLabel).map((c, i) => (
              <span key={c.path ?? ""} className="flex min-w-0 items-center gap-0.5">
                {i > 0 && <span className="text-faint">/</span>}
                <button type="button" data-drop-folder={c.path ?? ""} data-testid="files-crumb" onClick={() => void useFiles.getState().navigate(c.path)}
                  className="max-w-[14rem] truncate rounded px-1 py-0.5 hover:bg-hover hover:text-fg data-[drop-over=true]:bg-accent-dim data-[drop-over=true]:text-fg">{c.label}</button>
              </span>
            ))}
          </nav>
        )}
        <div className="ml-auto flex items-center gap-1">
          {!duplicates && (
            <>
              <div role="group" aria-label="View" className="flex gap-px">
                <button type="button" data-testid="files-view-list" aria-label="List view" title="List view" aria-pressed={view === "list"} className={`${btn} grid size-6 place-items-center p-0 ${toggleBtn}`} onClick={() => useFiles.getState().setView("list")}><ListIcon /></button>
                <button type="button" data-testid="files-view-grid" aria-label="Grid view" title="Grid view" aria-pressed={view === "grid"} className={`${btn} grid size-6 place-items-center p-0 ${toggleBtn}`} onClick={() => useFiles.getState().setView("grid")}><GridIcon /></button>
                <button type="button" data-testid="files-view-table" title="This folder's notes as a filterable table (front matter fields)" aria-pressed={view === "table"} className={`${btn} ${toggleBtn}`} onClick={() => useFiles.getState().setView("table")}>Table</button>
                <button type="button" data-testid="files-view-board" title="This folder's notes as a Kanban board (grouped by a front matter field)" aria-pressed={view === "board"} className={`${btn} ${toggleBtn}`} onClick={() => useFiles.getState().setView("board")}>Kanban</button>
              </div>
              <button type="button" data-testid="files-filter-toggle" aria-pressed={filtersOpen} className={`${btn} ${toggleBtn}`} onClick={() => setFiltersOpen((o) => !o)}>
                Filter{activeFilters > 0 && <span className={`${mono} ml-1 text-accent`}>{activeFilters}</span>}
              </button>
              <button type="button" data-testid="files-tree-toggle" aria-pressed={treeOpen} className={`${btn} ${toggleBtn}`} onClick={() => setTreeOpen((o) => !o)}>Folders</button>
              <button type="button" data-testid="files-preview-toggle" aria-pressed={previewOpen} className={`${btn} ${toggleBtn}`} onClick={() => setPreviewOpen((o) => !o)}>Preview</button>
              <button type="button" data-testid="files-duplicates" className={btn} onClick={() => void useFiles.getState().showDuplicates()}>Duplicates</button>
            </>
          )}
        </div>
      </PaneBar>

      {!duplicates && (
        <PaneBar label="File actions">
          <button type="button" data-testid="files-new-folder" className={btn} title="New folder (F7)" disabled={busy} onClick={() => act("newFolder")}>New folder</button>
          <button type="button" data-testid="files-rename" className={btn} title="Rename (F2)" disabled={busy || !enabledFor("rename", targets)} onClick={() => act("rename")}>Rename</button>
          <button type="button" data-testid="files-move" className={btn} title="Move to… (F6)" disabled={busy || !enabledFor("move", targets)} onClick={() => act("move")}>Move to…</button>
          <button type="button" data-testid="files-copy" className={btn} title="Copy to… (F5)" disabled={busy || !enabledFor("copy", targets)} onClick={() => act("copy")}>Copy to…</button>
          <button type="button" data-testid="files-tags" className={btn} title="Tags (T)" disabled={busy || !enabledFor("tags", targets)} onClick={() => act("tags")}>Tags…</button>
          <button type="button" data-testid="files-reveal" className={btn} disabled={!enabledFor("reveal", targets)} onClick={() => act("reveal")}>Show in folder</button>
          <button type="button" data-testid="files-open-external" className={btn} disabled={!enabledFor("openExternal", targets)} onClick={() => act("openExternal")}>Open with default app</button>
          <button type="button" data-testid="files-trash" className={`${btn} ml-auto hover:text-err`} title="Move to Recycle Bin (Delete)" disabled={busy || !enabledFor("trash", targets)} onClick={() => act("trash")}>Move to Recycle Bin</button>
        </PaneBar>
      )}

      {!duplicates && filtersOpen && <FilterRow />}

      <div className="flex min-h-0 flex-1">
        {duplicates ? (
          <div className="flex min-h-0 min-w-0 flex-1 flex-col"><DuplicatesView /></div>
        ) : (
          <>
            {treeOpen && (
              <div data-testid="files-tree" className="hidden w-52 shrink-0 border-r border-line bg-surface sm:block"><FolderTree rootLabel={rootLabel} /></div>
            )}
            {view === "table" || view === "board" ? (
              <div data-testid="files-note-view" className="flex min-h-0 min-w-0 flex-1 flex-col">
                <NoteViews key={view} leafId={leafId ?? ""} folder={folder ?? ""} initialView={view === "board" ? "Board" : "Table"} />
              </div>
            ) : (
            <div className="relative flex min-h-0 min-w-0 flex-1 flex-col">
              <FileList onContextMenu={openMenu} onAction={act} />
              {entries.length === 0 && (
                <div className="pointer-events-none absolute inset-x-0 top-10">
                  {loading ? <Loading /> : (
                    <Empty title={filtered ? "No files match" : "This folder is empty"} hint={filtered ? "Clear the filters to see everything in this folder." : "Press F7 to create a folder, or drop files on the window to send them to the Inbox."} />
                  )}
                </div>
              )}
              <div aria-live="polite" data-testid="files-status" className={`${mono} flex shrink-0 gap-3 border-t border-line px-3 py-1 text-xs text-faint`}>
                <span>{entries.length} {entries.length === 1 ? "item" : "items"}</span>
                {targets.length > 0 && <span>{targets.length} selected{totalSize > 0 && ` · ${formatBytes(totalSize)}`}</span>}
                {loading && entries.length > 0 && <span>Loading…</span>}
              </div>
            </div>
            )}
            {previewOpen && (
              <div data-testid="files-preview" className="hidden w-[22rem] shrink-0 md:block"><PreviewPanel entry={single} count={targets.length} totalSize={totalSize} /></div>
            )}
          </>
        )}
      </div>

      {menu && <NoteFileMenu x={menu.x} y={menu.y} actions={menuActions} close={() => setMenu(null)} />}
      {dialog?.type === "newFolder" && (
        <NameDialog title="New folder" initial="" confirm="Create folder" onClose={closeDialog}
          onSubmit={(name) => { closeDialog(); void useFiles.getState().runOp({ type: "newFolder", parent: folder, name }); }} />
      )}
      {dialog?.type === "rename" && (
        <NameDialog title={`Rename ${dialog.entry.name}`} initial={dialog.entry.name} confirm="Rename" onClose={closeDialog}
          onSubmit={(name) => { closeDialog(); void useFiles.getState().runOp({ type: "rename", path: dialog.entry.path, name }); }} />
      )}
      {(dialog?.type === "move" || dialog?.type === "copy") && (
        <FolderPicker title={`${dialog.type === "move" ? "Move" : "Copy"} ${dialog.entries.length === 1 ? (dialog.entries[0]?.name ?? "item") : `${dialog.entries.length} items`} to…`}
          confirm={dialog.type === "move" ? "Move here" : "Copy here"} exclude={dialog.entries.map((e) => e.path)} start={folder} onClose={closeDialog}
          onPick={(target) => submitTarget(dialog.type as "move" | "copy", dialog.entries, target)} />
      )}
      {dialog?.type === "tags" && <TagsDialog entries={dialog.entries} onClose={closeDialog} />}
    </div>
  );
}

const chip = "rounded-sm border px-1.5 py-px text-2xs leading-4 aria-pressed:border-accent aria-pressed:bg-accent-dim aria-pressed:text-fg border-line text-dim hover:bg-hover";

/** Kind and tag filters; the listing itself is filtered in Rust. */
function FilterRow() {
  const kinds = useFiles((s) => s.kinds);
  const tags = useFiles((s) => s.tags);
  const showHidden = useFiles((s) => s.showHidden);
  const tagCounts = useFiles((s) => s.tagCounts);
  const flip = <T,>(list: readonly T[], item: T): T[] => (list.includes(item) ? list.filter((x) => x !== item) : [...list, item]);
  return (
    <div role="group" aria-label="Filters" data-testid="files-filters" className="flex flex-wrap items-center gap-x-4 gap-y-1.5 border-b border-line px-3 py-1.5">
      <div role="group" aria-label="Kind" className="flex flex-wrap items-center gap-1">
        <span className="mr-1 text-2xs text-faint">Kind</span>
        {FILE_KINDS.map((k) => (
          <button key={k} type="button" aria-pressed={kinds.includes(k)} data-testid={`files-kind-${k}`} className={chip}
            onClick={() => useFiles.getState().setFilters({ kinds: flip(kinds, k) })}>{kindLabel(k)}</button>
        ))}
      </div>
      <div role="group" aria-label="Tag" className="flex flex-wrap items-center gap-1">
        <span className="mr-1 text-2xs text-faint">Tag</span>
        {tagCounts.length === 0 && <span className="text-2xs text-faint">No tags yet</span>}
        {tagCounts.slice(0, 20).map((t) => (
          <button key={t.tag} type="button" aria-pressed={tags.includes(t.tag)} data-testid={`files-tag-${t.tag}`} className={chip}
            onClick={() => useFiles.getState().setFilters({ tags: flip(tags, t.tag) })}>#{t.tag} <span className={`${mono} text-faint`}>{t.count}</span></button>
        ))}
      </div>
      <label className="flex items-center gap-1.5 text-xs text-dim">
        <input type="checkbox" data-testid="files-show-hidden" checked={showHidden} onChange={(e) => useFiles.getState().setFilters({ showHidden: e.target.checked })} className="accent-[var(--color-accent)]" />
        Hidden folders
      </label>
      {(kinds.length > 0 || tags.length > 0) && (
        <button type="button" data-testid="files-clear-filters" className="text-xs text-accent hover:underline" onClick={() => useFiles.getState().setFilters({ kinds: [], tags: [] })}>Clear filters</button>
      )}
    </div>
  );
}
