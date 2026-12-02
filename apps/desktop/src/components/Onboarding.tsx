import { useEffect, useState } from "react";
import { openWorkspaceDialog } from "../actions";
import { useOnboarding } from "../stores/onboarding";
import { useWorkspace } from "../stores/workspace";
import { FolderIcon, PlusIcon } from "./Icons";
import { ImportLockedIn } from "./planner/ImportLockedIn";
import { CreateWorkspace } from "./Welcome";

const primary = "inline-flex min-h-10 items-center justify-center gap-2 rounded-md bg-accent px-4 py-2 text-sm font-semibold text-accent-fg hover:brightness-110 disabled:opacity-50";
const secondary = "inline-flex min-h-10 items-center justify-center gap-2 rounded-md border border-line-strong bg-surface px-4 py-2 text-sm font-medium hover:bg-hover disabled:opacity-50";
const skipLink = "rounded px-1 py-1 text-sm text-dim hover:text-fg";

/** First run: make or open a workspace, optionally bring a Locked-In plan along, then land on Today. */
export function Onboarding() {
  const phase = useOnboarding((s) => s.phase);
  const hasWorkspace = useWorkspace((s) => s.current !== null);

  // The workspace appearing (created here or opened from the picker) is what moves the flow on.
  useEffect(() => {
    if (phase === "workspace" && hasWorkspace) useOnboarding.getState().workspaceReady();
  }, [phase, hasWorkspace]);

  if (phase === "off") return null;
  return (
    <main data-testid="onboarding" className="h-full overflow-y-auto bg-bg">
      <div className="flex min-h-full items-start justify-center px-5 pt-[min(11vh,7rem)] pb-8 sm:px-8">
        <div className="w-full max-w-[34rem]">{phase === "import" ? <ImportStep /> : <WorkspaceStep />}</div>
      </div>
    </main>
  );
}

function WorkspaceStep() {
  const [creating, setCreating] = useState(false);
  const [opening, setOpening] = useState(false);

  const open = async () => {
    if (opening) return;
    setOpening(true);
    try {
      await openWorkspaceDialog();
    } finally {
      setOpening(false);
    }
  };

  if (creating) return <CreateWorkspace hasWorkspace={false} backLabel="Back" onCancel={() => setCreating(false)} />;
  return (
    <section aria-labelledby="onboarding-title">
      <h1 id="onboarding-title" className="text-[2rem] leading-tight font-semibold tracking-tight">Welcome to ALL-IN-ONE</h1>
      <p className="mt-2 max-w-[44ch] text-base text-dim">Your notes, papers, files and study plan live in a normal folder on this computer. Pick a folder to start with.</p>
      <div className="mt-6 grid gap-2 sm:flex">
        <button type="button" data-testid="onboarding-create" className={primary} onClick={() => setCreating(true)} disabled={opening}><PlusIcon /> Create a workspace</button>
        <button type="button" data-testid="onboarding-open" className={secondary} onClick={() => void open()} disabled={opening}><FolderIcon /> Open an existing folder</button>
      </div>
      <p className="mt-4 text-sm text-faint">A workspace is just a folder. Existing Markdown notes in it are picked up as they are.</p>
      <button type="button" data-testid="onboarding-skip" className={`${skipLink} mt-6`} onClick={() => useOnboarding.getState().skip()}>Skip for now</button>
    </section>
  );
}

function ImportStep() {
  const name = useWorkspace((s) => s.current?.config.name);
  return (
    <section aria-labelledby="onboarding-title">
      <h1 id="onboarding-title" className="text-[2rem] leading-tight font-semibold tracking-tight">{name ? `${name} is ready` : "Workspace ready"}</h1>
      <p className="mt-2 max-w-[44ch] text-base text-dim">Coming from Locked-In? Bring your subjects, tasks, schedule and grades along. You can also do this later in Settings.</p>
      <div className="mt-5 rounded-lg border border-line bg-surface p-4" data-testid="onboarding-import">
        <h2 className="mb-2 text-base font-semibold">Import from Locked-In</h2>
        <ImportLockedIn />
      </div>
      <div className="mt-6 flex items-center gap-3">
        <button type="button" data-testid="onboarding-finish" className={primary} onClick={() => useOnboarding.getState().finish()}>Continue to Today</button>
        <button type="button" data-testid="onboarding-skip-import" className={skipLink} onClick={() => useOnboarding.getState().finish()}>Skip this step</button>
      </div>
    </section>
  );
}
