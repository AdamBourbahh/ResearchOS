import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent, type MouseEvent } from "react";
import type { InboxItem } from "../../bindings/InboxItem";
import { relTime } from "../../lib/format";
import { classifyCapture, captureLabel } from "../../lib/inbox/capture";
import { triageAction } from "../../lib/inbox/triage";
import { actionTargets, useInbox } from "../../stores/inbox";
import { useFiles } from "../../stores/files";
import { Modal } from "../files/FileDialogs";
import { KindIcon } from "../files/KindIcon";
import { TagEditor } from "../files/TagEditor";
import { LinkIcon, TextIcon } from "../Icons";
import { btn, btnPrimary, Chip, Empty, field, Loading, mono, PaneBar } from "../planner/ui";

const ROW_H = 34;
const COLS = "grid-cols-[1.25rem_minmax(0,1fr)_minmax(0,12rem)_5.5rem]";

/** Triage list of everything captured from drops, links and text, newest first. */
export default function InboxPane() {
  const items = useInbox((s) => s.items);
  const loaded = useInbox((s) => s.loaded);
  const sel = useInbox((s) => s.sel);
  const staged = useInbox((s) => s.staged);
  const tagging = useInbox((s) => s.tagging);
  const filing = useInbox((s) => s.filing);
  const scroll = useRef<HTMLDivElement>(null);
  const dialogOpen = tagging !== null || filing !== null;
  const wasOpen = useRef(false);

  // Keyboard triage keeps working after a dialog closes: focus goes back to the list.
  useEffect(() => {
    if (wasOpen.current && !dialogOpen) scroll.current?.focus();
    wasOpen.current = dialogOpen;
  }, [dialogOpen]);

  useEffect(() => {
    void useInbox.getState().load();
    void useFiles.getState().loadTags();
  }, []);

  const v = useVirtualizer({ count: items.length, getScrollElement: () => scroll.current, estimateSize: () => ROW_H, overscan: 10 });
  useEffect(() => {
    if (items.length) v.scrollToIndex(sel.cursor);
  }, [sel.cursor, items.length, v]);

  const targets = () => actionTargets();
  const fileTo = () => {
    const t = targets();
    if (t.length) useInbox.getState().setFiling(t);
  };
  const tag = () => {
    const [first] = targets();
    if (first) useInbox.getState().setTagging(first);
  };
  const discard = () => void useInbox.getState().discard(targets());

  const onKey = (e: KeyboardEvent) => {
    if (e.target !== e.currentTarget) return;
    const action = triageAction(e);
    if (!action) return;
    e.preventDefault();
    const s = useInbox.getState();
    switch (action) {
      case "next": s.move(1, e.shiftKey); break;
      case "prev": s.move(-1, e.shiftKey); break;
      case "first": s.edge(false, e.shiftKey); break;
      case "last": s.edge(true, e.shiftKey); break;
      case "toggle": s.toggleCursor(); break;
      case "all": s.selectAll(); break;
      case "fileTo": fileTo(); break;
      case "tag": tag(); break;
      case "discard": discard(); break;
    }
  };

  const row = (item: InboxItem, index: number) => {
    const selected = sel.selected.has(item.path);
    const extra = staged[item.path] ?? [];
    const all = [...new Set([...item.tags, ...extra])];
    return (
      <div key={item.path} id={`inbox-${index}`} role="option" aria-selected={selected} data-testid="inbox-row" data-path={item.path} title={item.name}
        onClick={(e: MouseEvent) => useInbox.getState().click(index, { shift: e.shiftKey, ctrl: e.ctrlKey || e.metaKey })}
        onDoubleClick={() => useInbox.getState().setFiling([item.path])}
        onContextMenu={(e) => { e.preventDefault(); useInbox.getState().contextClick(index); }}
        className={`grid ${COLS} h-full select-none items-center gap-2 px-3 text-sm ${index === sel.cursor ? "ring-1 ring-inset ring-accent/60" : ""} ${selected ? "bg-accent-dim text-fg" : "hover:bg-hover"}`}>
        <SourceIcon item={item} />
        <span className="min-w-0 truncate">
          {item.source === "file" ? item.name : (item.summary ?? item.name)}
          {item.source === "file" && item.summary && <span className="ml-2 text-xs text-faint">{item.summary}</span>}
        </span>
        <span className="flex min-w-0 gap-1 overflow-hidden">{all.map((t) => <Chip key={t}>#{t}</Chip>)}</span>
        <span className={`${mono} text-right text-xs text-dim`}>{relTime(item.added)}</span>
      </div>
    );
  };

  return (
    <div data-testid="inbox-pane" className="flex h-full min-h-0 min-w-0 flex-col">
      <CaptureBar />
      <PaneBar label="Inbox actions">
        <button type="button" data-testid="inbox-file-to" className={btnPrimary} title="File to… (F)" disabled={items.length === 0} onClick={fileTo}>File to…</button>
        <button type="button" data-testid="inbox-tag" className={btn} title="Tag (T)" disabled={items.length === 0} onClick={tag}>Tag…</button>
        <button type="button" data-testid="inbox-discard" className={`${btn} hover:text-err`} title="Move to Recycle Bin (Delete)" disabled={items.length === 0} onClick={discard}>Move to Recycle Bin</button>
        <span aria-live="polite" data-testid="inbox-count" className={`${mono} ml-auto text-xs text-faint`}>
          {!loaded ? "Loading…" : `${items.length} ${items.length === 1 ? "item" : "items"}${sel.selected.size > 1 ? ` · ${sel.selected.size} selected` : ""}`}
        </span>
        <span className="hidden text-2xs text-faint lg:inline">J/K move · F file · T tag · Del discard</span>
      </PaneBar>

      {!loaded ? <Loading /> : items.length === 0 ? (
        <div data-testid="inbox-empty" className="m-4 rounded-md border border-dashed border-line-strong">
          <Empty title="Inbox is empty" hint="Drop files anywhere in the window, paste a link above, or press Ctrl+Shift+I from anywhere to capture a thought." />
        </div>
      ) : (
        <div ref={scroll} role="listbox" aria-label="Inbox items" aria-multiselectable="true" tabIndex={0} onKeyDown={onKey} data-testid="inbox-list"
          aria-activedescendant={items[sel.cursor] ? `inbox-${sel.cursor}` : undefined}
          className="min-h-0 flex-1 overflow-auto outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent">
          <div style={{ height: v.getTotalSize(), position: "relative" }}>
            {v.getVirtualItems().map((r) => (
              <div key={items[r.index]?.path ?? r.index} style={{ position: "absolute", top: 0, left: 0, width: "100%", height: ROW_H, transform: `translateY(${r.start}px)` }}>
                {items[r.index] && row(items[r.index] as InboxItem, r.index)}
              </div>
            ))}
          </div>
        </div>
      )}
      {tagging && <TagDialog path={tagging} />}
    </div>
  );
}

function SourceIcon({ item }: { item: InboxItem }) {
  if (item.source === "link") return <span role="img" aria-label="Link" title="Link" className="text-kind-paper"><LinkIcon /></span>;
  if (item.source === "text") return <span role="img" aria-label="Text" title="Text" className="text-dim"><TextIcon /></span>;
  return <KindIcon kind={item.kind} />;
}

/** Paste a link or type text; the kind is detected from what was entered. */
function CaptureBar() {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const capture = classifyCapture(text);

  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!capture || busy) return;
    setBusy(true);
    const created = await useInbox.getState().capture(capture, { announce: true });
    setBusy(false);
    if (created.length) setText("");
  };

  return (
    <form onSubmit={(e) => void submit(e)} aria-label="Capture" className="flex shrink-0 items-start gap-2 border-b border-line px-3 py-2">
      <textarea data-testid="inbox-capture-input" aria-label="Capture a link or text" rows={1} value={text} placeholder="Paste a link or type a thought, then press Enter" disabled={busy}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); void submit(); } }}
        className={`${field} min-h-7 flex-1 resize-y`} />
      <span data-testid="inbox-capture-kind" aria-live="polite" className="mt-1 w-9 text-xs text-faint">{captureLabel(capture)}</span>
      <button type="submit" data-testid="inbox-capture-submit" className={btnPrimary} disabled={!capture || busy}>Add to Inbox</button>
    </form>
  );
}

/** Tags staged on an item; they are written when the item is filed. */
function TagDialog({ path }: { path: string }) {
  const item = useInbox((s) => s.items.find((i) => i.path === path));
  const staged = useInbox((s) => s.staged[path]);
  const known = useFiles((s) => s.tagCounts);
  const close = () => useInbox.getState().setTagging(null);
  if (!item) return null;
  const tags = staged ?? item.tags;
  return (
    <Modal label="Inbox tags" onClose={close}>
      <h3 className="truncate text-lg font-semibold">Tags for {item.source === "file" ? item.name : (item.summary ?? item.name)}</h3>
      <div data-testid="inbox-tag-editor" onKeyDown={(e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) close(); }}>
        <TagEditor tags={tags} known={known} onChange={(next) => useInbox.getState().stageTags(path, next)} autoFocus />
      </div>
      <p className="text-xs text-faint">Enter or comma adds a tag. Tags are saved with the item when you file it.</p>
      <div className="flex justify-end">
        <button type="button" data-testid="inbox-tag-done" className={btnPrimary} onClick={close}>Done</button>
      </div>
    </Modal>
  );
}
