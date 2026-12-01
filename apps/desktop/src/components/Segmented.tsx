import { useRef, type KeyboardEvent } from "react";

interface Props<T extends string> {
  label: string;
  value: T;
  options: readonly T[];
  onChange: (v: T) => void;
  disabled?: boolean;
}

export function Segmented<T extends string>({ label, value, options, onChange, disabled }: Props<T>) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const onKey = (e: KeyboardEvent, i: number) => {
    const d = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (!d) return;
    e.preventDefault();
    const n = (i + d + options.length) % options.length;
    const next = options[n];
    if (next === undefined) return;
    onChange(next);
    refs.current[n]?.focus();
  };
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex rounded-md border border-line bg-bg p-0.5">
      {options.map((o, i) => (
        <button
          key={o}
          ref={(el) => { refs.current[i] = el; }}
          type="button"
          role="radio"
          disabled={disabled}
          aria-checked={o === value}
          tabIndex={o === value ? 0 : -1}
          onClick={() => onChange(o)}
          onKeyDown={(e) => onKey(e, i)}
          className={`rounded-[5px] px-2.5 py-1 text-sm ${o === value ? "bg-accent-dim text-fg" : "text-dim hover:text-fg"}`}
        >
          {o}
        </button>
      ))}
    </div>
  );
}
