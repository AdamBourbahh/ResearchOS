/** Locked-In style `g <key>` navigation chords and the `?` help key; inactive while typing. */
export interface ChordKeyEvent {
  key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; target: EventTarget | null;
}

export function isTypingTarget(t: EventTarget | null): boolean {
  if (!(t instanceof HTMLElement)) return false;
  if (t.isContentEditable || t.closest(".cm-editor, [contenteditable='true'], [role='textbox'], [role='combobox']")) return true;
  return ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName);
}

export interface Chords {
  /** second key -> command id */
  map: Readonly<Record<string, string>>;
  run: (commandId: string) => void;
  onHelp: () => void;
  timeoutMs?: number;
}

export function installChords(target: Window, { map, run, onHelp, timeoutMs = 1200 }: Chords): () => void {
  let armed = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const disarm = () => {
    armed = false;
    clearTimeout(timer);
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.ctrlKey || e.metaKey || e.altKey || e.isComposing || isTypingTarget(e.target)) return disarm();
    if (e.key === "?") {
      e.preventDefault();
      disarm();
      return onHelp();
    }
    if (armed) {
      disarm();
      const id = map[e.key.toLowerCase()];
      if (id) {
        e.preventDefault();
        run(id);
      }
      return;
    }
    if (e.key === "g" && !e.shiftKey) {
      armed = true;
      timer = setTimeout(disarm, timeoutMs);
    }
  };
  target.addEventListener("keydown", onKey);
  return () => {
    disarm();
    target.removeEventListener("keydown", onKey);
  };
}
