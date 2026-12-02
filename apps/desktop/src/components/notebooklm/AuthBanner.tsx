import { useNotebookLm } from "../../stores/notebooklm";

/** Non-intrusive strip shown when an `nlm` call reports an expired Gemini Notebook login. */
export function AuthBanner() {
  const expired = useNotebookLm((s) => s.authExpired);
  const loggingIn = useNotebookLm((s) => s.loggingIn);
  if (!expired) return null;
  return (
    <div role="status" aria-label="Gemini Notebook login expired" className="flex shrink-0 items-center gap-3 border-b border-line bg-raised px-3 py-1.5 text-sm">
      <span className="size-2 shrink-0 rounded-full bg-warn" aria-hidden="true" />
      <span className="min-w-0 flex-1 truncate text-dim">Your Gemini Notebook login expired. Grounded answers and source sync need it.</span>
      <button type="button" disabled={loggingIn} onClick={() => void useNotebookLm.getState().login()}
        className="shrink-0 rounded-md bg-accent px-2.5 py-1 text-xs font-medium text-bg hover:opacity-90 disabled:opacity-50">
        {loggingIn ? "Waiting for the browser…" : "Renew Gemini Notebook Login"}
      </button>
      <button type="button" aria-label="Dismiss" onClick={() => useNotebookLm.setState({ authExpired: false })} className="shrink-0 rounded px-1.5 text-faint hover:bg-hover hover:text-fg">×</button>
    </div>
  );
}
