import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { formatTokens } from "../../lib/agentFormat";
import { chipKey } from "../../lib/chips";
import { useAgent } from "../../stores/agent";
import { useAgentContext } from "../../stores/agentContext";
import { CloseIcon, PinIcon } from "../Icons";

interface Props {
  sessionId: string | null;
  streaming: boolean;
  onSend: (text: string) => void;
  onStop: () => void;
}

const KIND_TONE: Record<string, string> = {
  note: "bg-kind-note", paper: "bg-kind-paper", hypothesis: "bg-kind-hypothesis", run: "bg-kind-run",
  sota: "bg-kind-sota", sotaCell: "bg-kind-sota", highlight: "bg-kind-paper",
};

export function ChipBar() {
  const chips = useAgentContext((s) => s.chips);
  const unpin = useAgentContext((s) => s.unpin);
  const clear = useAgentContext((s) => s.clear);

  if (chips.length === 0) {
    return (
      <p className="flex items-center gap-1.5 px-3 pt-1.5 text-2xs text-faint">
        <PinIcon /> Pin notes, papers, runs or highlights from the palette (Ctrl+Enter on a result) to send them as context.
      </p>
    );
  }
  return (
    <div className="flex flex-wrap items-center gap-1 px-3 pt-1.5">
      <ul aria-label="Pinned context" className="flex flex-wrap gap-1">
        {chips.map((c, i) => {
          const flagged = c.label.endsWith("(missing)") || c.label.endsWith("(truncated)");
          return (
            <li
              key={chipKey(c.target)}
              className={`flex max-w-[30ch] items-center gap-1.5 rounded border bg-raised py-0.5 pl-1.5 pr-0.5 text-xs ${
                flagged ? "border-warn/60 text-warn" : "border-line-strong"
              }`}
            >
              <span className={`size-1.5 shrink-0 rounded-full ${KIND_TONE[c.target.type] ?? "bg-kind-command"}`} aria-hidden="true" />
              <span className="truncate" title={c.label}>{c.label}</span>
              <span className="shrink-0 font-mono text-2xs tabular-nums text-faint">{c.estTokens > 0 ? `${formatTokens(c.estTokens)} tok` : "…"}</span>
              <button type="button" aria-label={`Unpin ${c.label}`} onClick={() => unpin(i)} className="shrink-0 rounded p-0.5 text-faint hover:bg-hover hover:text-fg">
                <CloseIcon />
              </button>
            </li>
          );
        })}
      </ul>
      {chips.length >= 2 && (
        <button
          type="button"
          onClick={clear}
          className="ml-1 rounded px-1.5 py-0.5 text-2xs text-dim hover:bg-hover hover:text-fg"
        >
          Clear all
        </button>
      )}
    </div>
  );
}

export function Composer({ sessionId, streaming, onSend, onStop }: Props) {
  const [draft, setDraft] = useState("");
  const chips = useAgentContext((s) => s.chips);
  const seed = useAgent((s) => s.draftSeed);
  const ref = useRef<HTMLTextAreaElement>(null);
  const schedule = useAgentContext((s) => s.scheduleEstimate);

  // Re-estimate (debounced) whenever the draft, the pinned set or the session changes.
  useEffect(() => {
    schedule(sessionId, draft);
  }, [schedule, sessionId, draft, chips]);

  useEffect(() => {
    if (sessionId) ref.current?.focus();
  }, [sessionId]);

  useEffect(() => {
    if (seed) {
      setDraft(seed.text);
      ref.current?.focus();
    }
  }, [seed]);

  const send = () => {
    if (draft.trim() === "" || streaming || !sessionId) return;
    onSend(draft);
    setDraft("");
  };
  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      send();
    } else if (e.key === "Escape" && streaming) {
      e.preventDefault();
      e.stopPropagation();
      onStop();
    }
  };

  return (
    <div className="shrink-0 border-t border-line bg-surface">
      <ChipBar />
      <div className="flex items-end gap-2 px-3 py-2">
        <textarea
          ref={ref}
          aria-label="Message to the agent"
          rows={Math.min(6, Math.max(2, draft.split("\n").length))}
          value={draft}
          disabled={!sessionId}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={onKey}
          placeholder={sessionId ? "Message  ·  Enter to send, Shift+Enter for a new line" : "Start a chat from the list on the left"}
          className="selectable max-h-40 min-h-[2.75rem] flex-1 resize-none rounded-md border border-line-strong bg-bg px-2.5 py-1.5 text-base leading-snug placeholder:text-faint focus:border-accent disabled:opacity-50"
        />
        {streaming ? (
          <button type="button" onClick={onStop} className="h-8 shrink-0 rounded-md border border-err/60 px-3 text-sm text-err hover:bg-err/10" title="Stop (Esc)">
            Stop
          </button>
        ) : (
          <button
            type="button"
            onClick={send}
            disabled={!sessionId || draft.trim() === ""}
            className="h-8 shrink-0 rounded-md bg-accent px-3 text-sm font-medium text-accent-fg hover:opacity-90 disabled:opacity-40"
          >
            Send
          </button>
        )}
      </div>
    </div>
  );
}
