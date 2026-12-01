import { useState, type KeyboardEvent } from "react";
import { formatShortcut } from "../../keymap";
import { captureLabel, classifyCapture } from "../../lib/inbox/capture";
import { useInbox } from "../../stores/inbox";

/** Ctrl+Shift+I from anywhere: one line of text or a URL goes straight into the Inbox. */
export function QuickCapture() {
  const open = useInbox((s) => s.captureOpen);
  if (!open) return null;
  return <CaptureDialog />;
}

function CaptureDialog() {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const capture = classifyCapture(text);
  const close = () => useInbox.getState().setCaptureOpen(false);

  const submit = async () => {
    if (!capture || busy) return;
    setBusy(true);
    const created = await useInbox.getState().capture(capture, { announce: true });
    setBusy(false);
    if (created.length) close();
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "Enter") {
      e.preventDefault();
      void submit();
    }
  };

  return (
    <div className="fixed inset-0 z-40 flex items-start justify-center bg-black/45 pt-[12vh]" onMouseDown={close}>
      <div role="dialog" aria-modal="true" aria-label="Quick capture" onMouseDown={(e) => e.stopPropagation()} onKeyDown={onKey}
        className="flex w-[560px] max-w-[92vw] animate-rise flex-col overflow-hidden rounded-lg border border-line-strong bg-raised shadow-2xl">
        <input autoFocus data-testid="quick-capture-input" aria-label="Capture a link or text" value={text} disabled={busy} onChange={(e) => setText(e.target.value)}
          placeholder="Paste a link or type a thought to send to the Inbox"
          className="border-b border-line bg-transparent px-3.5 py-2.5 text-lg outline-none placeholder:text-faint" />
        <div className="flex items-center gap-3 px-3.5 py-1.5 font-mono text-2xs text-faint">
          <span data-testid="quick-capture-kind" aria-live="polite">{capture ? `${captureLabel(capture)} · ` : ""}{"\u21B5"} add to Inbox</span>
          <span>esc close</span>
          <span className="ml-auto">{formatShortcut("Ctrl+Shift+I")}</span>
        </div>
      </div>
    </div>
  );
}
