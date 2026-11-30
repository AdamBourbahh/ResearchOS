import { autocompletion, closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { searchKeymap, search } from "@codemirror/search";
import { Annotation, Compartment, EditorState, Transaction, type Extension } from "@codemirror/state";
import { drawSelection, EditorView, highlightActiveLine, keymap, type KeyBinding } from "@codemirror/view";
import { useEffect, useRef, useState } from "react";
import type { NoteContent } from "../bindings/NoteContent";
import { markdownExt } from "../editor/markdown";
import { linkSource } from "../editor/completion";
import { clearEmbedCache } from "../editor/embeds";
import { katexLoaded, loadKatex } from "../editor/katex";
import { hasMath, livePreview, mathReady, parsedLinks, refreshEmbeds } from "../editor/livePreview";
import { editorTheme, markdownHighlight } from "../editor/theme";
import { noteRead, noteWrite } from "../ipc/notes";
import { emitApp, registerFlush, subscribeApp } from "../lib/bus";
import { diffRange } from "../lib/diff";
import { detectEol, type Eol } from "../lib/eol";
import { linkAt } from "../lib/links";
import { followLink } from "../lib/noteActions";
import { NoteSession } from "../lib/noteSession";
import { useDocStatus } from "../stores/docStatus";
import { useEditorPrefs } from "../stores/editorPrefs";
import { usePanes } from "../stores/panes";
import { reportError } from "../stores/toast";
import { useWorkspace } from "../stores/workspace";

/** Transactions we dispatch ourselves (disk text going in) must not count as user edits. */
const FromDisk = Annotation.define<boolean>();

/** Global shortcuts that CodeMirror's own keymaps would otherwise also react to. */
const GLOBAL_KEYS = new Set(["Mod-]", "Mod-[", "Shift-Mod-\\", "Mod-\\", "Shift-Mod-g", "Shift-Mod-b", "Mod-n"]);
const withoutGlobal = (map: readonly KeyBinding[]): KeyBinding[] =>
  map.filter((b) => ![b.key, b.win, b.linux, b.mac].some((k) => k !== undefined && GLOBAL_KEYS.has(k)));

interface Props { leafId: string; content: NoteContent }

export default function NoteEditor({ leafId, content }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const sessionRef = useRef<NoteSession | null>(null);
  const vimRef = useRef(new Compartment());
  const [conflict, setConflict] = useState(false);
  const noteId = content.id;
  const vim = useEditorPrefs((s) => s.vim);
  const reveal = usePanes((s) => s.reveal);
  const focused = usePanes((s) => s.focusedId === leafId);

  useEffect(() => {
    const parent = host.current;
    if (!parent) return;
    const setStatus = useDocStatus.getState().set;

    // CodeMirror normalises line breaks; the file keeps its own line endings
    let eol: Eol = detectEol(content.text);
    const getText = () => {
      const doc = viewRef.current?.state.doc;
      return doc ? doc.sliceString(0, doc.length, eol) : "";
    };
    const session = new NoteSession(
      noteId,
      content.mtime,
      { write: noteWrite, read: noteRead },
      {
        getText,
        replaceText: (text) => {
          const view = viewRef.current;
          if (!view) return;
          // minimal diff keeps the selection and scroll position where they were
          eol = detectEol(text);
          const change = diffRange(view.state.doc.toString(), text.replace(/\r\n?/g, "\n"));
          if (change) view.dispatch({ changes: change, annotations: [FromDisk.of(true), Transaction.addToHistory.of(false)] });
        },
        onState: (s) => {
          setStatus(leafId, s.status);
          setConflict(s.status === "conflict");
        },
        onSaved: (saved, text) => {
          const prev = usePanes.getState().contents[noteId];
          usePanes.getState().setContent({ ...(prev ?? content), id: noteId, title: saved.title, mtime: saved.mtime, text });
          if (prev?.title !== saved.title) void useWorkspace.getState().refreshNotes();
          emitApp({ type: "saved", id: noteId });
        },
        onRead: (c) => usePanes.getState().setContent(c),
        onError: reportError,
      },
    );
    sessionRef.current = session;

    const extensions: Extension[] = [
      vimRef.current.of([]),
      history(),
      drawSelection(),
      highlightActiveLine(),
      EditorView.lineWrapping,
      EditorState.allowMultipleSelections.of(true),
      markdownExt,
      markdownHighlight,
      editorTheme,
      livePreview,
      closeBrackets(),
      autocompletion({ override: [linkSource], icons: false, maxRenderedOptions: 20 }),
      search({ top: true }),
      keymap.of([
        { key: "Mod-s", preventDefault: true, run: () => (void session.save(), true) },
        { key: "Mod-Enter", run: (view) => {
          const token = linkAt(parsedLinks(view.state), view.state.selection.main.head);
          if (!token) return false;
          void followLink(token);
          return true;
        } },
        ...closeBracketsKeymap,
        ...withoutGlobal(defaultKeymap),
        ...historyKeymap,
        ...withoutGlobal(searchKeymap),
      ]),
      EditorView.domEventHandlers({
        mousedown(e, view) {
          if (e.button !== 0 || !(e.ctrlKey || e.metaKey)) return false;
          const mark = e.target instanceof Element ? e.target.closest(".cm-wikilink, .cm-transclude, .cm-cite") : null;
          const pos = mark ? view.posAtDOM(mark) : view.posAtCoords({ x: e.clientX, y: e.clientY });
          const tok = pos === null ? null : linkAt(parsedLinks(view.state), pos);
          if (!tok) return false;
          e.preventDefault();
          void followLink(tok);
          return true;
        },
      }),
      EditorView.contentAttributes.of({ "aria-label": `Editor: ${content.title}`, spellcheck: "true" }),
      EditorView.updateListener.of((u) => {
        if (u.docChanged && !u.transactions.some((tr) => tr.annotation(FromDisk))) session.edit();
        if (u.docChanged && !katexLoaded() && hasMath(u.state)) void loadKatex().then(() => viewRef.current?.dispatch({ effects: mathReady.of(null) }));
      }),
    ];

    const view = new EditorView({ state: EditorState.create({ doc: content.text, extensions }), parent });
    viewRef.current = view;
    setStatus(leafId, "clean");
    if (hasMath(view.state)) void loadKatex().then(() => viewRef.current?.dispatch({ effects: mathReady.of(null) }));

    const off = subscribeApp((e) => {
      if (e.type === "index") {
        clearEmbedCache();
        viewRef.current?.dispatch({ effects: refreshEmbeds.of(null) });
        if (e.paths === null || e.paths.includes(content.path)) void session.externalChanged();
      } else if (e.type === "saved") {
        clearEmbedCache();
        viewRef.current?.dispatch({ effects: refreshEmbeds.of(null) });
      }
    });
    const unflush = registerFlush(() => session.save());
    // the cached text may predate edits made on disk while this note was closed
    void session.externalChanged();

    return () => {
      off();
      unflush();
      session.dispose();
      sessionRef.current = null;
      view.destroy();
      viewRef.current = null;
      useDocStatus.getState().clear(leafId);
    };
    // one editor per (pane, note): the parent keys this component on the note id
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    let cancelled = false;
    if (vim) {
      void import("@replit/codemirror-vim").then((m) => {
        if (!cancelled) view.dispatch({ effects: vimRef.current.reconfigure(m.vim()) });
      });
    } else {
      view.dispatch({ effects: vimRef.current.reconfigure([]) });
    }
    return () => {
      cancelled = true;
    };
  }, [vim]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view || !reveal || reveal.noteId !== noteId || !focused) return;
    const doc = view.state.doc;
    const pos = reveal.at === "end" ? doc.length : doc.line(Math.min(Math.max(1, reveal.at), doc.lines)).from;
    view.dispatch({ selection: { anchor: pos }, effects: EditorView.scrollIntoView(pos, { y: reveal.at === "end" ? "end" : "center" }) });
    view.focus();
    usePanes.getState().clearReveal(reveal.nonce);
  }, [reveal, focused, noteId]);

  return (
    <div className="flex h-full min-h-0 flex-col">
      {conflict && (
        <div role="alert" className="flex shrink-0 items-center gap-3 border-b border-warn/50 bg-raised px-3 py-1.5 text-sm">
          <span className="size-1.5 shrink-0 rounded-full bg-warn" aria-hidden="true" />
          <span className="min-w-0 flex-1 text-fg">Changed on disk {"—"} this note was modified outside the editor.</span>
          <button type="button" onClick={() => void sessionRef.current?.reload()} className="rounded border border-line-strong px-2 py-0.5 hover:bg-hover">
            Reload
          </button>
          <button type="button" onClick={() => sessionRef.current?.keepMine()} className="rounded border border-line-strong px-2 py-0.5 text-warn hover:bg-hover">
            Keep mine (overwrite)
          </button>
        </div>
      )}
      <div ref={host} className="min-h-0 flex-1 overflow-hidden" />
    </div>
  );
}
