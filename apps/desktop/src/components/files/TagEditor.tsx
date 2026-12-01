import { useId, useMemo, useState, type KeyboardEvent } from "react";
import type { TagCount } from "../../bindings/TagCount";
import { normalizeTags, suggestTags } from "../../lib/files/tags";
import { CloseIcon } from "../Icons";

interface Props {
  tags: readonly string[];
  /** Known tags with usage counts (from Rust) for autocomplete. */
  known: readonly TagCount[];
  onChange: (tags: string[]) => void;
  label?: string;
  autoFocus?: boolean;
  disabled?: boolean;
}

/** Chips plus an input with autocomplete; Enter/comma/Tab commit, Backspace removes the last chip. */
export function TagEditor({ tags, known, onChange, label = "Tags", autoFocus, disabled }: Props) {
  const [draft, setDraft] = useState("");
  const [active, setActive] = useState(0);
  const listId = useId();
  const options = useMemo(() => (draft.trim() ? suggestTags(known, draft, tags) : []), [known, draft, tags]);

  const commit = (text: string) => {
    const next = normalizeTags([...tags, ...text.split(",")]);
    if (next.length !== tags.length) onChange(next);
    setDraft("");
    setActive(0);
  };

  const onKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "ArrowDown" && options.length) {
      e.preventDefault();
      setActive((a) => (a + 1) % options.length);
    } else if (e.key === "ArrowUp" && options.length) {
      e.preventDefault();
      setActive((a) => (a - 1 + options.length) % options.length);
    } else if (e.key === "Enter" || e.key === "," || (e.key === "Tab" && draft.trim())) {
      if (!draft.trim() && e.key !== ",") return; // let Enter submit surrounding forms
      e.preventDefault();
      commit(options[active]?.tag ?? draft);
    } else if (e.key === "Backspace" && !draft && tags.length) {
      onChange(tags.slice(0, -1));
    } else if (e.key === "Escape" && draft) {
      e.stopPropagation();
      setDraft("");
    }
  };

  return (
    <div className="relative">
      <div className="flex flex-wrap items-center gap-1 rounded border border-line-strong bg-bg px-1.5 py-1 focus-within:border-accent">
        {tags.map((t) => (
          <span key={t} className="inline-flex items-center gap-0.5 rounded-sm bg-accent-dim px-1.5 py-px text-2xs text-fg">
            #{t}
            <button type="button" disabled={disabled} aria-label={`Remove tag ${t}`} onClick={() => onChange(tags.filter((x) => x !== t))} className="rounded text-faint hover:text-fg"><CloseIcon /></button>
          </span>
        ))}
        <input
          autoFocus={autoFocus} disabled={disabled} value={draft} aria-label={label} placeholder={tags.length ? "" : "Add tag"}
          role="combobox" aria-expanded={options.length > 0} aria-controls={listId} aria-autocomplete="list"
          aria-activedescendant={options[active] ? `${listId}-${active}` : undefined}
          onChange={(e) => { setDraft(e.target.value); setActive(0); }} onKeyDown={onKey} onBlur={() => draft.trim() && commit(draft)}
          className="min-w-16 flex-1 bg-transparent text-sm outline-none placeholder:text-faint"
        />
      </div>
      {options.length > 0 && (
        <ul id={listId} role="listbox" aria-label="Tag suggestions" className="absolute left-0 right-0 top-full z-30 mt-0.5 max-h-40 overflow-auto rounded border border-line-strong bg-raised py-0.5 shadow-lg">
          {options.map((o, i) => (
            <li key={o.tag} id={`${listId}-${i}`} role="option" aria-selected={i === active}
              onMouseDown={(e) => { e.preventDefault(); commit(o.tag); }}
              className={`flex cursor-pointer items-center justify-between px-2 py-1 text-sm ${i === active ? "bg-accent-dim" : "hover:bg-hover"}`}>
              <span>#{o.tag}</span><span className="font-mono text-2xs tabular-nums text-faint">{o.count}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
