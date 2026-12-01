import { useEffect, useState } from "react";
import type { ChecklistItem } from "../../bindings/ChecklistItem";
import type { CompletionItem } from "../../bindings/CompletionItem";
import { completeLinks } from "../../ipc/links";
import { moveItem } from "../../lib/planner/taskDraft";
import { ArrowDownIcon, ArrowUpIcon, CloseIcon, PlusIcon } from "../Icons";
import { field, iconBtn } from "./ui";

/** Pick a note/task for `[[ ]]` through Rust's link completion (same source as the editor). */
function LinkPicker({ onPick, onClose }: { onPick: (item: CompletionItem) => void; onClose: () => void }) {
  const [prefix, setPrefix] = useState("");
  const [items, setItems] = useState<CompletionItem[]>([]);
  const [active, setActive] = useState(0);
  useEffect(() => {
    let live = true;
    const timer = setTimeout(() => {
      completeLinks({ kind: "note", prefix: prefix.trim(), limit: 6 }).then((r) => {
        if (live) {
          setItems(r);
          setActive(0);
        }
      }, () => undefined);
    }, 60);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [prefix]);
  return (
    <div className="mt-1 rounded border border-line-strong bg-raised p-1" onKeyDown={(e) => {
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); onClose(); }
      else if (e.key === "ArrowDown") { e.preventDefault(); setActive((i) => Math.min(i + 1, items.length - 1)); }
      else if (e.key === "ArrowUp") { e.preventDefault(); setActive((i) => Math.max(i - 1, 0)); }
      else if (e.key === "Enter" && items[active]) { e.preventDefault(); onPick(items[active]); }
    }}>
      <input autoFocus aria-label="Find a task or note to link" value={prefix} onChange={(e) => setPrefix(e.target.value)} placeholder="Link to a task or note" className={`${field} w-full`} />
      {items.length > 0 && (
        <ul aria-label="Matching notes" className="mt-1 grid max-h-32 overflow-auto">
          {items.map((it, i) => (
            <li key={it.detail ?? it.insert}>
              <button type="button" onClick={() => onPick(it)} className={`flex w-full items-baseline gap-2 rounded px-2 py-0.5 text-left hover:bg-hover ${i === active ? "bg-hover" : ""}`}>
                <span className="shrink-0 text-sm">{it.label}</span>
                <span className="min-w-0 truncate text-xs text-faint">{it.detail}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export const linkTarget = (item: CompletionItem): string => item.detail?.replace(/\.md$/i, "") || item.insert;

interface Props { items: ChecklistItem[]; onChange: (items: ChecklistItem[]) => void }

/** Checklist with add, reorder (buttons or Alt+Arrow), remove and link-to-task. */
export function ChecklistEditor({ items, onChange }: Props) {
  const [draft, setDraft] = useState("");
  const [linking, setLinking] = useState<number | null>(null);
  const patch = (i: number, p: Partial<ChecklistItem>) => onChange(items.map((it, j) => (j === i ? { ...it, ...p } : it)));
  const add = () => {
    const text = draft.trim();
    if (!text) return;
    onChange([...items, { text, done: false, link: null }]);
    setDraft("");
  };
  return (
    <div>
      <ul aria-label="Checklist" className="grid gap-1">
        {items.map((it, i) => (
          <li key={i}>
            <div className="flex items-center gap-1.5">
              <input type="checkbox" aria-label={`Done: ${it.text}`} checked={it.done} onChange={(e) => patch(i, { done: e.target.checked })} className="size-3.5 accent-[var(--color-accent)]" />
              <input aria-label={`Checklist item ${i + 1}`} value={it.text} onChange={(e) => patch(i, { text: e.target.value })}
                onKeyDown={(e) => {
                  if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
                    e.preventDefault();
                    onChange(moveItem(items, i, i + (e.key === "ArrowUp" ? -1 : 1)));
                  }
                }}
                className={`${field} flex-1 ${it.done ? "text-faint line-through" : ""}`} />
              {it.link ? (
                <button type="button" title={`Linked to ${it.link}. Click to unlink`} aria-label={`Unlink ${it.link}`} onClick={() => patch(i, { link: null })}
                  className="max-w-[7rem] shrink-0 truncate rounded-sm border border-accent/50 px-1 text-2xs text-accent">[[{it.link}]]</button>
              ) : (
                <button type="button" aria-label={`Link item ${i + 1} to a task`} title="Link to a task or note" onClick={() => setLinking(linking === i ? null : i)} className={`${iconBtn} text-2xs`}>[[</button>
              )}
              <button type="button" aria-label={`Move item ${i + 1} up`} disabled={i === 0} onClick={() => onChange(moveItem(items, i, i - 1))} className={iconBtn}><ArrowUpIcon /></button>
              <button type="button" aria-label={`Move item ${i + 1} down`} disabled={i === items.length - 1} onClick={() => onChange(moveItem(items, i, i + 1))} className={iconBtn}><ArrowDownIcon /></button>
              <button type="button" aria-label={`Remove item ${i + 1}`} onClick={() => onChange(items.filter((_, j) => j !== i))} className={iconBtn}><CloseIcon /></button>
            </div>
            {linking === i && (
              <LinkPicker onClose={() => setLinking(null)} onPick={(c) => { patch(i, { link: linkTarget(c), text: it.text.trim() ? it.text : c.label }); setLinking(null); }} />
            )}
          </li>
        ))}
      </ul>
      <div className="mt-1.5 flex items-center gap-1.5">
        <input aria-label="New checklist item" value={draft} onChange={(e) => setDraft(e.target.value)} placeholder="Add an item" className={`${field} flex-1`}
          onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); add(); } }} />
        <button type="button" aria-label="Add checklist item" onClick={add} disabled={!draft.trim()} className={iconBtn}><PlusIcon /></button>
      </div>
    </div>
  );
}
