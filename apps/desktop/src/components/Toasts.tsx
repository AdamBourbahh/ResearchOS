import { useToasts } from "../stores/toast";
import { CloseIcon } from "./Icons";

export function Toasts() {
  const toasts = useToasts((s) => s.toasts);
  const dismiss = useToasts((s) => s.dismiss);
  return (
    <div className="pointer-events-none fixed bottom-8 right-3 z-50 flex w-[360px] flex-col gap-1.5" role="status" aria-live="polite">
      {toasts.map((t) => (
        <div
          key={t.id}
          className={`pointer-events-auto flex animate-rise items-start gap-2 rounded-md border bg-raised px-3 py-2 text-sm shadow-lg ${t.tone === "error" ? "border-err/60" : "border-line-strong"}`}
        >
          <span className={`mt-1.5 size-1.5 shrink-0 rounded-full ${t.tone === "error" ? "bg-err" : "bg-accent"}`} aria-hidden="true" />
          <div className="selectable min-w-0 flex-1 break-words">
            {t.code && <span className="mr-1.5 font-mono text-2xs text-faint">{t.code}</span>}
            {t.message}
          </div>
          {t.action && (
            <button
              type="button"
              className="shrink-0 rounded border border-line-strong px-2 py-0.5 text-accent hover:bg-hover"
              onClick={() => {
                t.action?.run();
                dismiss(t.id);
              }}
            >
              {t.action.label}
            </button>
          )}
          <button type="button" aria-label="Dismiss" className="rounded p-0.5 text-faint hover:text-fg" onClick={() => dismiss(t.id)}>
            <CloseIcon />
          </button>
        </div>
      ))}
    </div>
  );
}