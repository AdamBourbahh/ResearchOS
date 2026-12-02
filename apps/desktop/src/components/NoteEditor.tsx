import { autocompletion, closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { DiffDialog } from "./DiffDialog";
import { mergeWithMarkers } from "../lib/lineDiff";
import { agentEditing } from "../stores/assistant";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { ensureSyntaxTree } from "@codemirror/language";
import { searchKeymap, search } from "@codemirror/search";
import { Annotation, Compartment, EditorState, Transaction, type Extension, type Text } from "@codemirror/state";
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
import { embedTypeOf, linkAt } from "../lib/links";
import { findNoteSection, paragraphAnchor } from "../lib/noteAnchors";
import { followLink } from "../lib/noteActions";
import { NoteSession } from "../lib/noteSession";
import { workbenchVisible } from "../lib/workbenchVisibility";
import { useDocStatus } from "../stores/docStatus";
import { useEditorPrefs } from "../stores/editorPrefs";
import { usePanes } from "../stores/panes";
import { notify, reportError } from "../stores/toast";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { BacklinksIcon, CopyIcon } from "./Icons";
import { NoteLinkForm } from "./NoteLinkForm";

/** Transactions we dispatch ourselves (disk text going in) must not count as user edits. */
const FromDisk = Annotation.define<boolean>();

/** Global shortcuts that CodeMirror's own keymaps would otherwise also react to. */
const GLOBAL_KEYS = new Set(["Mod-]", "Mod-[", "Shift-Mod-\\", "Mod-\\", "Shift-Mod-g", "Shift-Mod-b", "Mod-n"]);
const withoutGlobal = (map: readonly KeyBinding[]): KeyBinding[] =>
  map.filter((b) => ![b.key, b.win, b.linux, b.mac].some((k) => k !== undefined && GLOBAL_KEYS.has(k)));

interface Props { leafId: string; content: NoteContent }
interface LinkDraft { doc: Text; from: number; to: number; label: string }

function paragraphAt(state: EditorState, position: number) {
  const tree = ensureSyntaxTree(state, position, 40);
  for (let node = tree?.resolveInner(position, -1) ?? null; node; node = node.parent) {
    if (node.name === "Paragraph") return node;
  }
  for (let node = tree?.resolveInner(position, 1) ?? null; node; node = node.parent) {
    if (node.name === "Paragraph") return node;
  }
  return null;
}

function canFollow(target: string) {
  const embed = embedTypeOf(target);
  return workbenchVisible.lab || (embed !== "chart" && embed !== "hypothesis");
}

export default function NoteEditor({ leafId, content }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const sessionRef = useRef<NoteSession | null>(null);
  const vimRef = useRef(new Compartment());
  const fileEditRef = useRef(new Compartment());
  const [conflict, setConflict] = useState(false);
  /** Diff shown after an agent changed the note (clean buffer) or to resolve a conflict. */
  const [diff, setDiff] = useState<{ kind: "agent" | "conflict"; before: string; after: string } | null>(null);
  const [draft, setDraft] = useState<LinkDraft | null>(null);
  const noteId = content.id;
  const vim = useEditorPrefs((s) => s.vim);
  const reveal = usePanes((s) => s.reveal);
  const focused = usePanes((s) => s.focusedId === leafId);
  const filesBusy = useUi((s) => s.noteFilesBusy);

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
          const before = getText();
          // minimal diff keeps the selection and scroll position where they were
          eol = detectEol(text);
          const change = diffRange(view.state.doc.toString(), text.replace(/\r\n?/g, "\n"));
          if (change) view.dispatch({ changes: change, annotations: [FromDisk.of(true), Transaction.addToHistory.of(false)] });
          if (change && agentEditing()) {
            notify(`Updated by agent: ${content.title}`, { label: "View diff / Undo", run: () => setDiff({ kind: "agent", before, after: getText() }) });
          }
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
      fileEditRef.current.of([]),
      closeBrackets(),
      autocompletion({ override: [linkSource], icons: false, maxRenderedOptions: 20 }),
      search({ top: true }),
      keymap.of([
        { key: "Mod-s", preventDefault: true, run: () => (void session.save(), true) },
        { key: "Mod-Enter", run: (view) => {
          const token = linkAt(parsedLinks(view.state), view.state.selection.main.head);
          if (!token || !canFollow(token.target)) return false;
          void followLink(token, noteId);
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
          if (!tok || !canFollow(tok.target)) return false;
          e.preventDefault();
          void followLink(tok, noteId);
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
    const unflush = registerFlush(() => session.save(), () => session.flushBeforeFileChange());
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
    viewRef.current?.dispatch({ effects: fileEditRef.current.reconfigure([
      EditorState.readOnly.of(filesBusy), EditorView.editable.of(!filesBusy),
    ]) });
  }, [filesBusy]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view || !reveal || reveal.noteId !== noteId || !focused) return;
    const doc = view.state.doc;
    const section = typeof reveal.at === "object" ? reveal.at.section : null;
    const lineNumber = section ? findNoteSection(doc.toString(), section) : reveal.at;
    if (lineNumber === undefined) notify(`Section "${section}" was not found`);
    const line = doc.line(typeof lineNumber === "number" ? Math.min(Math.max(1, lineNumber), doc.lines) : 1);
    const paragraph = section?.startsWith("^") && lineNumber !== undefined ? paragraphAt(view.state, line.to) : null;
    const pos = reveal.at === "end" ? doc.length : paragraph?.from ?? line.from;
    view.dispatch({ selection: { anchor: pos }, effects: EditorView.scrollIntoView(pos, { y: reveal.at === "end" ? "end" : "center" }) });
    view.focus();
    usePanes.getState().clearReveal(reveal.nonce);
  }, [reveal, focused, noteId]);

  /** Put `text` in the editor as a user edit (it autosaves like typing). */
  function setAsEdit(text: string) {
    const view = viewRef.current;
    if (!view) return;
    const change = diffRange(view.state.doc.toString(), text.replace(/\r\n?/g, "\n"));
    if (change) view.dispatch({ changes: change, userEvent: "input" });
  }

  async function openConflictDiff() {
    try {
      const disk = await noteRead(noteId);
      const doc = viewRef.current?.state.doc;
      setDiff({ kind: "conflict", before: doc ? doc.toString() : "", after: disk.text.replace(/\r\n?/g, "\n") });
    } catch (e) {
      reportError(e);
    }
  }

  function startLink() {
    const view = viewRef.current;
    if (!view) return;
    const { from, to } = view.state.selection.main;
    const label = view.state.sliceDoc(from, to);
    if (/[[\]|\r\n]/.test(label)) {
      notify("Select a word or phrase on one line");
      return;
    }
    setDraft({ doc: view.state.doc, from, to, label });
  }

  function closeLink() {
    setDraft(null);
    viewRef.current?.focus();
  }

  function insertLink(link: string) {
    const view = viewRef.current;
    if (!view || !draft || useUi.getState().noteFilesBusy) return;
    if (draft.doc === view.state.doc) {
      view.dispatch({
        changes: { from: draft.from, to: draft.to, insert: link },
        selection: { anchor: draft.from + link.length },
        userEvent: "input",
      });
    } else {
      notify("The note changed. Select the text again.");
    }
    closeLink();
  }

  async function copyParagraph() {
    const view = viewRef.current;
    if (!view) return;
    const paragraph = paragraphAt(view.state, view.state.selection.main.head);
    if (!paragraph) {
      notify("Place the cursor in a Markdown paragraph");
      return;
    }
    const last = view.state.doc.lineAt(paragraph.to);
    const following = last.number < view.state.doc.lines ? view.state.doc.line(last.number + 1).text : "";
    const existing = paragraphAnchor.exec(last.text)?.[1]
      ?? (/^[ \t]*\^([\w-]+)[ \t]*$/.exec(following)?.[1]);
    let marker = existing;
    if (!marker) {
      marker = `p-${crypto.randomUUID().slice(0, 13)}`;
      const end = last.from + last.text.trimEnd().length;
      view.dispatch({ changes: { from: end, insert: ` ^${marker}` }, userEvent: "input" });
    }
    const link = `[[${noteId}#^${marker}]]`;
    try {
      await navigator.clipboard.writeText(link);
      notify("Paragraph link copied");
      if (!existing) void sessionRef.current?.save();
    } catch (e) {
      reportError(e);
    }
  }

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex shrink-0 flex-wrap gap-1 border-b border-line px-2 py-1">
        <button type="button" disabled={filesBusy} aria-expanded={!!draft} title="Link selected text to a note, heading or paragraph"
          className="flex items-center gap-1 rounded px-2 py-1 text-xs text-dim hover:bg-hover hover:text-fg"
          onClick={draft ? closeLink : startLink}><BacklinksIcon /> Insert link</button>
        <button type="button" disabled={filesBusy} title="Copy a link to the paragraph at the cursor"
          className="flex items-center gap-1 rounded px-2 py-1 text-xs text-dim hover:bg-hover hover:text-fg"
          onClick={() => void copyParagraph()}><CopyIcon /> Copy paragraph link</button>
      </div>
      {draft && <NoteLinkForm initialLabel={draft.label} onInsert={insertLink} onClose={closeLink} />}
      {conflict && (
        <div role="alert" className="flex shrink-0 items-center gap-3 border-b border-warn/50 bg-raised px-3 py-1.5 text-sm">
          <span className="size-1.5 shrink-0 rounded-full bg-warn" aria-hidden="true" />
          <span className="min-w-0 flex-1 text-fg">Changed on disk {"—"} {agentEditing() ? "the agent edited this note while you had unsaved changes." : "this note was modified outside the editor."}</span>
          <button type="button" onClick={() => void openConflictDiff()} className="rounded border border-line-strong px-2 py-0.5 hover:bg-hover">
            View diff / merge
          </button>
          <button type="button" onClick={() => void sessionRef.current?.reload()} className="rounded border border-line-strong px-2 py-0.5 hover:bg-hover">
            Reload
          </button>
          <button type="button" onClick={() => sessionRef.current?.keepMine()} className="rounded border border-line-strong px-2 py-0.5 text-warn hover:bg-hover">
            Keep mine (overwrite)
          </button>
        </div>
      )}
      <div ref={host} className="min-h-0 flex-1 overflow-hidden" />
      {diff?.kind === "agent" && (
        <DiffDialog title={`Agent changes to ${content.title}`} before={diff.before} after={diff.after} beforeLabel="before" afterLabel="agent"
          actions={[{ label: "Undo agent change", danger: true, run: () => setAsEdit(diff.before) }]} onClose={() => setDiff(null)} />
      )}
      {diff?.kind === "conflict" && (
        <DiffDialog title={`Your edits vs the file on disk: ${content.title}`} before={diff.before} after={diff.after} beforeLabel="your edits" afterLabel="on disk"
          actions={[
            { label: "Use the disk version", run: () => void sessionRef.current?.reload() },
            { label: "Merge both (markers)", run: () => { setAsEdit(mergeWithMarkers(diff.before, diff.after, "on disk")); sessionRef.current?.keepMine(); } },
            { label: "Keep mine (overwrite)", danger: true, run: () => sessionRef.current?.keepMine() },
          ]}
          onClose={() => setDiff(null)} />
      )}
    </div>
  );
}
