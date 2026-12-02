import { useCallback, useEffect, useState } from "react";
import type { LibraryInfo } from "../bindings/LibraryInfo";
import type { SyncConflict } from "../bindings/SyncConflict";
import type { WorkspaceSummary } from "../bindings/WorkspaceSummary";
import { libraryConflicts, libraryInfo, libraryReveal, librarySetRoot, workspaceMoveToLibrary } from "../ipc/library";
import { pickFolder } from "../ipc/workspace";
import { withoutInbox } from "../lib/inbox/workspace";
import { notify, reportError } from "../stores/toast";
import { useWorkspace } from "../stores/workspace";

const btn = "inline-flex items-center gap-1.5 rounded-md border border-line-strong bg-surface px-2.5 py-1 text-xs font-medium hover:bg-hover disabled:opacity-50";
const btnPrimary = "inline-flex items-center gap-1.5 rounded-md bg-accent px-2.5 py-1 text-xs font-semibold text-accent-fg hover:brightness-110 disabled:opacity-50";
const TOOL_LABEL: Record<SyncConflict["tool"], string> = { syncthing: "Syncthing", dropboxOrNextcloud: "Dropbox / Nextcloud" };

/**
 * The library folder (every workspace + the Inbox) and what keeps it syncable: workspaces
 * still outside it, and conflict copies left by the sync tool. `compact` (Welcome screen)
 * shows the path and the move offers only.
 */
export function LibraryPanel({ compact = false }: { compact?: boolean }) {
  const [info, setInfo] = useState<LibraryInfo | null>(null);
  const refresh = useCallback(async () => {
    try {
      setInfo(await libraryInfo());
    } catch (e) {
      reportError(e);
    }
  }, []);
  useEffect(() => { void refresh(); }, [refresh]);

  if (!info) return null;
  const outside = withoutInbox(info.outside);
  const change = async () => {
    try {
      const picked = await pickFolder();
      if (!picked) return;
      setInfo(await librarySetRoot(picked));
      notify("Library folder changed. New workspaces will be created there.");
    } catch (e) {
      reportError(e);
    }
  };
  return (
    <div className="grid gap-3" data-testid="library-panel">
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <span className="text-dim">{compact ? "Library" : "Folder"}</span>
        <code className="min-w-0 truncate rounded bg-bg px-1.5 py-0.5 font-mono text-xs" title={info.root}>{info.root}</code>
        <button type="button" className={btn} onClick={() => void libraryReveal("").catch(reportError)}>Open folder</button>
        {!compact && <button type="button" className={btn} onClick={() => void change()}>Change…</button>}
      </div>
      {!compact && (
        <details className="text-sm text-dim">
          <summary className="cursor-pointer text-fg">How to sync this folder between devices</summary>
          <ul className="mt-2 grid list-disc gap-1 pl-5">
            <li>Add <b>this one folder</b> to Syncthing, Nextcloud, Dropbox, Google Drive or OneDrive on every device. All workspaces and the Inbox are inside it.</li>
            <li>Search indexes stay on each device and rebuild on their own, so only your files travel.</li>
            <li>Syncthing: the folder already has a <code className="font-mono text-xs">.stignore</code>; share it with the same folder path on each device, or change this setting to where it syncs.</li>
            <li>Workspaces synced from another device show up in the workspace list automatically.</li>
          </ul>
        </details>
      )}
      {outside.length > 0 && <OutsideList items={outside} compact={compact} onMoved={refresh} />}
      {!compact && <Conflicts />}
    </div>
  );
}

function OutsideList({ items, compact, onMoved }: { items: WorkspaceSummary[]; compact: boolean; onMoved: () => Promise<void> }) {
  const [confirming, setConfirming] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const move = async (item: WorkspaceSummary) => {
    setBusy(item.id);
    try {
      const wasCurrent = useWorkspace.getState().current?.id === item.id;
      const moved = await workspaceMoveToLibrary(item.id);
      if (wasCurrent) await useWorkspace.getState().open(moved.root);
      else await useWorkspace.getState().refreshRecents();
      notify(`${item.name} moved to ${moved.root}`);
      await onMoved();
    } catch (e) {
      reportError(e);
    } finally {
      setBusy(null);
      setConfirming(null);
    }
  };
  return (
    <section aria-label="Workspaces outside the library" className={`grid gap-2 rounded-md border border-warn/40 p-3 ${compact ? "bg-surface" : ""}`}>
      <p className="text-sm">
        <span className="font-medium">{items.length === 1 ? "1 workspace is" : `${items.length} workspaces are`} outside the library</span>
        <span className="text-dim"> and will not sync. Moving keeps every file; the original folder goes to the trash if it was on another disk.</span>
      </p>
      <ul className="grid gap-1.5">
        {items.map((item) => (
          <li key={item.id} className="flex flex-wrap items-center gap-2 text-sm">
            <span className="min-w-0 flex-1">
              <span className="block truncate font-medium">{item.name}</span>
              <span className="block truncate font-mono text-2xs text-faint" title={item.root}>{item.root}</span>
            </span>
            {confirming === item.id ? (
              <>
                <button type="button" className={btnPrimary} disabled={busy !== null} onClick={() => void move(item)}>{busy === item.id ? "Moving…" : "Confirm move"}</button>
                <button type="button" className={btn} disabled={busy !== null} onClick={() => setConfirming(null)}>Cancel</button>
              </>
            ) : (
              <button type="button" className={btn} disabled={busy !== null} onClick={() => setConfirming(item.id)}>Move into library</button>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}

function Conflicts() {
  const [found, setFound] = useState<SyncConflict[] | null>(null);
  const [busy, setBusy] = useState(false);
  const check = async () => {
    setBusy(true);
    try {
      setFound(await libraryConflicts());
    } catch (e) {
      reportError(e);
    } finally {
      setBusy(false);
    }
  };
  return (
    <section aria-label="Sync conflicts" className="grid gap-2">
      <div className="flex items-center gap-2 text-sm">
        <button type="button" className={`${btn} shrink-0 whitespace-nowrap`} disabled={busy} onClick={() => void check()}>{busy ? "Checking…" : "Check for sync conflicts"}</button>
        {found && <span className="text-dim">{found.length === 0 ? "No conflict copies found." : `${found.length} conflict ${found.length === 1 ? "copy" : "copies"}: compare each with the original, keep what you want and delete the copy.`}</span>}
      </div>
      {found && found.length > 0 && (
        <ul aria-label="Conflict copies" className="grid gap-1 font-mono text-xs">
          {found.map((c) => (
            <li key={c.path} className="flex items-center gap-2">
              <span className="min-w-0 flex-1 truncate" title={c.path}>{c.relative}</span>
              <span className="shrink-0 font-sans text-2xs text-faint">{TOOL_LABEL[c.tool]}</span>
              <button type="button" className={btn} onClick={() => void libraryReveal(c.path).catch(reportError)}>Show</button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
