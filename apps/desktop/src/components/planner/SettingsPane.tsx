import { useEffect, useState, type ReactNode } from "react";
import { runCommand } from "../../actions";
import type { NotifySettings } from "../../bindings/NotifySettings";
import { toIpcError } from "../../ipc/core";
import { notifySettingsGet, notifySettingsSet, notifyTest, plannerIcsExport } from "../../ipc/planner";
import { workbenchVisible } from "../../lib/workbenchVisibility";
import { useTheme, type Theme } from "../../stores/theme";
import { notify, reportError } from "../../stores/toast";
import { LibraryPanel } from "../LibraryPanel";
import { NotebookLmSettings } from "../notebooklm/NotebookLmSettings";
import { Segmented } from "../Segmented";
import { ImportLockedIn } from "./ImportLockedIn";
import { btn, btnPrimary, field, Loading } from "./ui";

const THEMES = ["dark", "light"] as const satisfies readonly Theme[];

function Section({ title, hint, children }: { title: string; hint?: string; children: ReactNode }) {
  return (
    <section aria-label={title} className="grid gap-2.5 border-b border-line py-5 first:pt-0 last:border-b-0">
      <div>
        <h3 className="text-base font-semibold">{title}</h3>
        {hint && <p className="mt-0.5 max-w-prose text-sm text-dim">{hint}</p>}
      </div>
      {children}
    </section>
  );
}

export default function SettingsPane() {
  const theme = useTheme((s) => s.theme);
  const [exporting, setExporting] = useState(false);
  const exportIcs = async () => {
    setExporting(true);
    try {
      notify(`Calendar saved to ${await plannerIcsExport()}`);
    } catch (e) {
      reportError(toIpcError(e));
    } finally {
      setExporting(false);
    }
  };
  return (
    <div className="h-full overflow-auto px-5 py-4">
      <div className="max-w-2xl">
        <Section title="Library & sync" hint="Every workspace and the Inbox live in this folder. Sync it with Syncthing, Nextcloud, Dropbox or Google Drive to have everything on all your devices.">
          <LibraryPanel />
        </Section>
        <Section title="Gemini Notebook" hint="Link this workspace to a NotebookLM notebook through the nlm CLI. Synced files become its sources; the Assistant's NotebookLM mode answers only from them.">
          <NotebookLmSettings />
        </Section>
        <Section title="Appearance">
          <Segmented label="Theme" options={THEMES} value={theme} onChange={(t) => useTheme.getState().set(t)} />
        </Section>
        <Section title="Notifications" hint="Reminders are sent by the desktop app while it is running.">
          <NotifyForm />
        </Section>
        <Section title="Import from Locked-In" hint="Reads a Locked-In JSON export into the active workspace. You see what will be added before anything is written; importing the same file twice skips what already exists.">
          <ImportLockedIn />
        </Section>
        <Section title="Export calendar" hint="Saves your classes and dated tasks as an .ics file for any calendar app.">
          <div><button type="button" className={btn} disabled={exporting} onClick={() => void exportIcs()}>{exporting ? "Exporting…" : "Export .ics…"}</button></div>
        </Section>
        {workbenchVisible.agent && (
          <Section title="Agents" hint="The Workspace Assistant runs your local CLI agents (Claude Code, Antigravity) with their own sign-in; no API keys are stored. The MCP server gives them this workspace's notes.">
            <div className="flex gap-2">
              <button type="button" className={btn} onClick={() => runCommand("agent.open")}>Toggle Assistant</button>
              <button type="button" className={btn} onClick={() => runCommand("agent.mcp")}>MCP server settings</button>
            </div>
          </Section>
        )}
      </div>
    </div>
  );
}

/** Optional minutes: empty field = disabled (`null`). */
function MinutesField({ label, value, onChange }: { label: string; value: number | null; onChange: (v: number | null) => void }) {
  return (
    <label className="flex items-center gap-2 text-sm">
      <span className="w-52 text-dim">{label}</span>
      <input type="number" min={1} max={720} placeholder="Off" value={value ?? ""} aria-label={label}
        onChange={(e) => { const n = Math.round(Number(e.target.value)); onChange(e.target.value === "" || !(n >= 1) ? null : Math.min(720, n)); }}
        className={`${field} w-20 tabular-nums`} />
      <span className="text-xs text-faint">min</span>
    </label>
  );
}

function NotifyForm() {
  const [saved, setSaved] = useState<NotifySettings | null>(null);
  const [draft, setDraft] = useState<NotifySettings | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    notifySettingsGet().then((s) => {
      if (live) {
        setSaved(s);
        setDraft(s);
      }
    }, (e) => reportError(toIpcError(e)));
    return () => { live = false; };
  }, []);

  if (!draft || !saved) return <Loading />;
  const set = <K extends keyof NotifySettings>(k: K, v: NotifySettings[K]) => setDraft({ ...draft, [k]: v });
  const dirty = JSON.stringify(draft) !== JSON.stringify(saved);
  const save = async () => {
    setBusy(true);
    try {
      const next = await notifySettingsSet({ ...draft, timezone: draft.timezone?.trim() || null });
      setSaved(next);
      setDraft(next);
      notify("Notification settings saved");
    } catch (e) {
      reportError(toIpcError(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form className="grid gap-2" aria-label="Notification settings" onSubmit={(e) => { e.preventDefault(); void save(); }}>
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={draft.enabled} onChange={(e) => set("enabled", e.target.checked)} className="accent-[var(--color-accent)]" /> Enable notifications
      </label>
      <fieldset disabled={!draft.enabled} className="grid gap-2 disabled:opacity-50">
        <label className="flex items-center gap-2 text-sm">
          <span className="w-52 text-dim">Morning digest at</span>
          <input type="time" aria-label="Morning digest time" value={draft.digestAt ?? ""} onChange={(e) => set("digestAt", e.target.value || null)} className={`${field} tabular-nums`} />
          <span className="text-xs text-faint">{draft.digestAt ? "" : "Off"}</span>
        </label>
        <MinutesField label="Before a class or activity" value={draft.beforeBlockMin} onChange={(v) => set("beforeBlockMin", v)} />
        <MinutesField label="Before a task is due" value={draft.beforeDueMin} onChange={(v) => set("beforeDueMin", v)} />
        <label className="flex items-center gap-2 text-sm">
          <input type="checkbox" checked={draft.focusEnd} onChange={(e) => set("focusEnd", e.target.checked)} className="accent-[var(--color-accent)]" /> When a focus session ends
        </label>
      </fieldset>
      <label className="flex items-center gap-2 text-sm">
        <span className="w-52 text-dim">Time zone</span>
        <input aria-label="Time zone" value={draft.timezone ?? ""} placeholder="System default, e.g. Europe/Madrid" onChange={(e) => set("timezone", e.target.value)} className={`${field} w-64`} />
      </label>
      <div className="flex gap-2">
        <button type="submit" disabled={!dirty || busy} className={btnPrimary}>Save settings</button>
        <button type="button" className={btn} onClick={() => void notifyTest().then(() => notify("Test notification sent"), (e) => reportError(toIpcError(e)))}>
          Send test notification
        </button>
      </div>
    </form>
  );
}
