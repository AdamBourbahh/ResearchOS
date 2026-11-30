import { useState, type KeyboardEvent } from "react";
import { createNote } from "../lib/noteActions";
import { useUi } from "../stores/ui";

/** Palette-style inline prompt for the title of a new note (Ctrl+N). */
export function NewNotePrompt() {
  const open = useUi((s) => s.newNoteOpen);
  if (!open) return null;
  return <PromptDialog />;
}

function PromptDialog() {
  const [title, setTitle] = useState("");
  const [busy, setBusy] = useState(false);
  const close = () => useUi.getState().setNewNoteOpen(false);

  const submit = async () => {
    if (busy || !title.trim()) return;
    setBusy(true);
    const created = await createNote(title);
    setBusy(false);
    if (created) close();
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Enter") {
      e.preventDefault();
      void submit();
    } else if (e.key === "Escape") {
      e.preventDefault();
      close();
    }
  };

  return (
    <div className="fixed inset-0 z-40 flex items-start justify-center bg-black/45 pt-[12vh]" onMouseDown={close}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label="New note"
        onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={onKey}
        className="flex w-[520px] max-w-[92vw] animate-rise flex-col overflow-hidden rounded-lg border border-line-strong bg-raised shadow-2xl"
      >
        <input
          autoFocus
          aria-label="Note title"
          value={title}
          disabled={busy}
          onChange={(e) => setTitle(e.target.value)}
          placeholder="Title of the new note"
          className="bg-transparent px-3.5 py-2.5 text-lg outline-none placeholder:text-faint"
        />
        <div className="flex gap-3 border-t border-line px-3.5 py-1.5 font-mono text-2xs text-faint">
          <span>{"↵"} create and open</span>
          <span>esc cancel</span>
        </div>
      </div>
    </div>
  );
}
