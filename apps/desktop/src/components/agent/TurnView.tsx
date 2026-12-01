import { useState } from "react";
import type { ChatMessage } from "../../bindings/ChatMessage";
import { stopHint, type Turn } from "../../lib/agentStream";
import { CheckIcon, ChevronIcon, CopyIcon } from "../Icons";
import { Markdown } from "./Markdown";
import { copyText } from "./McpView";

export function MessageBubble({ message }: { message: ChatMessage }) {
  const user = message.role === "user";
  const [copied, setCopied] = useState(false);

  const onCopy = async () => {
    if (await copyText(message.text, "Message copied")) {
      setCopied(true);
      setTimeout(() => setCopied(false), 1400);
    }
  };

  return (
    <article aria-label={user ? "You" : "Assistant"} className={`group flex flex-col gap-0.5 px-4 py-1.5 ${user ? "items-end" : "items-start"}`}>
      <div className="flex items-center gap-1.5">
        <span className="font-mono text-2xs text-faint">{user ? "you" : "assistant"}</span>
        {!user && message.text !== "" && (
          <button
            type="button"
            aria-label="Copy message"
            title="Copy message"
            onClick={() => void onCopy()}
            className="rounded p-0.5 text-faint opacity-0 transition-opacity hover:bg-hover hover:text-fg group-hover:opacity-100 focus:opacity-100"
          >
            {copied ? <CheckIcon /> : <CopyIcon />}
          </button>
        )}
      </div>
      <div className={`max-w-[78ch] rounded-lg border px-3 py-2 text-base ${user ? "border-accent/40 bg-accent-dim" : "border-line bg-raised"}`}>
        {user ? <p className="selectable whitespace-pre-wrap break-words">{message.text}</p> : <Markdown text={message.text} />}
      </div>
    </article>
  );
}

function Reasoning({ text, live }: { text: string; live: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="mb-1.5 rounded-md border border-line bg-bg/60 text-sm text-dim">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="flex w-full items-center gap-1.5 px-2 py-1 text-left hover:text-fg"
      >
        <span className={`transition-transform ${open ? "" : "-rotate-90"}`}><ChevronIcon /></span>
        <span>Reasoning</span>
        {live && <span className="font-mono text-2xs text-accent">streaming</span>}
      </button>
      {open && <p className="selectable max-h-48 overflow-auto whitespace-pre-wrap border-t border-line px-2.5 py-1.5 text-xs italic leading-relaxed">{text}</p>}
    </div>
  );
}

const BADGE_TONE: Record<string, string> = { endTurn: "text-ok", maxTokens: "text-warn", refusal: "text-warn", cancelled: "text-dim", error: "text-err", other: "text-dim" };

/** The assistant bubble being streamed, plus stop-reason badge / error banner once it ends. */
export function LiveTurn({ turn }: { turn: Turn }) {
  const streaming = turn.status === "streaming";
  const hasBody = turn.text !== "" || turn.thinking !== "";
  const hint = stopHint(turn.stopReason, turn.detail);
  if (turn.status === "idle") return null;
  const showBadge = turn.status === "done" && turn.stopReason !== null && turn.stopReason !== "endTurn";
  return (
    <div className="flex flex-col gap-1 px-4 py-1.5" aria-live="off">
      {(streaming || hasBody) && (
        <article aria-label="Assistant" aria-busy={streaming} className="flex flex-col items-start gap-0.5">
          <div className="flex items-center gap-2 font-mono text-2xs text-faint">
            <span>{turn.model ?? "assistant"}</span>
            {streaming && turn.cancelling && <span className="text-warn">stopping…</span>}
          </div>
          <div className="min-h-[2.4rem] max-w-[78ch] rounded-lg border border-line bg-raised px-3 py-2 text-base">
            {turn.thinking !== "" && <Reasoning text={turn.thinking} live={streaming && turn.text === ""} />}
            {turn.text !== "" ? <Markdown text={turn.text} /> : streaming && turn.thinking === "" ? <span className="font-mono text-faint">{"…"}</span> : null}
          </div>
        </article>
      )}
      {showBadge && (
        <div className="flex items-baseline gap-2 text-xs">
          <span data-testid="stop-badge" className={`rounded border border-line-strong px-1.5 py-px font-mono text-2xs ${BADGE_TONE[turn.stopReason ?? "other"]}`}>{turn.stopReason}</span>
          {hint && <span className="text-dim">{hint}</span>}
        </div>
      )}
      {turn.error && (
        <p role="alert" className="selectable flex items-baseline gap-2 rounded-md border border-err/60 bg-err/10 px-3 py-2 text-sm">
          <span className="font-mono text-2xs text-err">{turn.error.code}</span>
          <span>{turn.error.message}</span>
        </p>
      )}
    </div>
  );
}
