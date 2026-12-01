import { useEffect, useState } from "react";
import type { CompletionItem } from "../bindings/CompletionItem";
import { completeLinks } from "../ipc/links";
import { makeNoteLink } from "../lib/noteAnchors";

const field = "min-w-0 rounded border border-line-strong bg-surface px-2 py-1 text-sm outline-none focus:border-accent";

export function NoteLinkForm({ initialLabel, onInsert, onClose }: {
  initialLabel: string; onInsert: (link: string) => void; onClose: () => void;
}) {
  const [destination, setDestination] = useState("");
  const [label, setLabel] = useState(initialLabel);
  const [options, setOptions] = useState<CompletionItem[]>([]);
  const [picked, setPicked] = useState(false);
  const [active, setActive] = useState(-1);
  const prefix = destination.trim();
  const link = makeNoteLink(destination, label);

  useEffect(() => {
    if (picked || /[#[\]|]/.test(prefix)) return;
    let active = true;
    const timer = setTimeout(() => {
      void completeLinks({ kind: "note", prefix, limit: 6 }).then((items) => {
        if (active) setOptions(items);
      }, () => {});
    }, 60);
    return () => { active = false; clearTimeout(timer); };
  }, [picked, prefix]);

  function choose(item: CompletionItem) {
    setDestination(item.detail?.replace(/\.md$/i, "") || item.insert);
    setOptions([]);
    setActive(-1);
    setPicked(true);
  }

  return (
    <form aria-label="Insert note link" className="shrink-0 border-b border-line bg-raised px-3 py-2"
      onSubmit={(e) => { e.preventDefault(); if (link) onInsert(link); }}
      onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); onClose(); } }}>
      <div className="flex flex-wrap items-end gap-2">
        <label className="grid min-w-40 flex-1 gap-1 text-xs text-dim">
          Destination
          <input autoFocus className={field} value={destination} placeholder="Find a note or paste a paragraph link"
            onChange={(e) => { setDestination(e.target.value); setOptions([]); setPicked(false); setActive(-1); }}
            onKeyDown={(e) => {
              if (!options.length) return;
              if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                e.preventDefault();
                setActive((i) => e.key === "ArrowDown" ? Math.min(i + 1, options.length - 1) : Math.max(i - 1, 0));
              } else if (e.key === "Enter" && options[active]) {
                e.preventDefault();
                choose(options[active]);
              }
            }} />
        </label>
        <label className="grid min-w-28 flex-1 gap-1 text-xs text-dim">
          Link text
          <input className={field} value={label} placeholder="Optional" onChange={(e) => setLabel(e.target.value)} />
        </label>
        <button type="button" className="px-2 py-1.5 text-xs text-dim hover:text-fg" onClick={onClose}>Cancel</button>
        <button type="submit" disabled={!link} className="rounded bg-accent-dim px-2 py-1.5 text-xs text-accent disabled:opacity-40">Insert</button>
      </div>
      {options.length > 0 && <ul aria-label="Matching notes" className="mt-1 grid max-h-36 overflow-auto">
        {options.map((item, index) => (
          <li key={item.detail ?? item.insert}>
            <button type="button" onClick={() => choose(item)} title={item.detail ?? undefined}
              className={`flex w-full items-baseline gap-2 rounded px-2 py-1 text-left hover:bg-hover ${index === active ? "bg-hover" : ""}`}>
              <span className="shrink-0 text-sm">{item.label}</span>
              <span className="min-w-0 truncate text-xs text-dim">{item.detail}</span>
            </button>
          </li>
        ))}
      </ul>}
    </form>
  );
}
