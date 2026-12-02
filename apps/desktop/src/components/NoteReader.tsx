import { lazy, Suspense, useMemo } from "react";
import type { NoteContent } from "../bindings/NoteContent";
import { formatShortcut } from "../keymap";
import { docOptions } from "../lib/files/docLinks";
import { frontmatterEnd } from "../lib/frontmatter";
import { useUi } from "../stores/ui";

const Markdown = lazy(() => import("./agent/Markdown").then((m) => ({ default: m.Markdown })));

/** Rendered, read-only view of a note: images from the workspace, KaTeX math, clickable [[links]]. */
export default function NoteReader({ leafId, note }: { leafId: string; note: NoteContent }) {
  const body = useMemo(() => {
    const end = frontmatterEnd(note.text);
    return end === null ? note.text : note.text.slice(end);
  }, [note.text]);
  const options = useMemo(() => docOptions(note.path), [note.path]);
  return (
    <div className="h-full overflow-auto" onDoubleClick={(e) => {
      if ((e.target as HTMLElement).closest("a,button,input,img")) return;
      useUi.getState().toggleReading(leafId);
    }}>
      <article aria-label="Rendered note" className="mx-auto max-w-3xl px-6 py-5 text-[0.95rem]">
        {body.trim() === "" ? (
          <p className="text-sm text-faint">This note is empty.</p>
        ) : (
          <Suspense fallback={<p className="text-sm text-faint">Rendering…</p>}><Markdown text={body} options={options} /></Suspense>
        )}
        <p className="mt-6 border-t border-line pt-2 text-2xs text-faint">Reading view · double-click or {formatShortcut("Ctrl+Shift+M")} to edit</p>
      </article>
    </div>
  );
}
