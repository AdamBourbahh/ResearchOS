import { useVirtualizer } from "@tanstack/react-virtual";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { AgentProvider } from "../../bindings/AgentProvider";
import type { TokenUsage } from "../../bindings/TokenUsage";
import { formatTokens } from "../../lib/agentFormat";
import { IDLE_TURN } from "../../lib/agentStream";
import { useAgent } from "../../stores/agent";
import { usePanes } from "../../stores/panes";
import { EditIcon, PlusIcon, TerminalIcon } from "../Icons";
import { Composer } from "./Composer";
import { KeyForm } from "./KeyForm";
import { Telemetry } from "./Telemetry";
import { LiveTurn, MessageBubble } from "./TurnView";

const STICK_PX = 56;

const STARTERS = [
  "Summarize the key claims and assumptions in the pinned context",
  "Compare methodology and metrics across the pinned papers or runs",
  "Propose the next falsifiable hypothesis based on these results",
] as const;

function sameProvider(a: AgentProvider, b: AgentProvider): boolean {
  if (a.type !== b.type) return false;
  if (a.type === "openAiCompatible" && b.type === "openAiCompatible") return a.endpoint === b.endpoint;
  if (a.type === "cli" && b.type === "cli") return a.command === b.command;
  return true;
}

export function ChatView() {
  const id = useAgent((s) => s.activeId);
  const transcript = useAgent((s) => (s.activeId ? s.transcripts[s.activeId] : undefined));
  const sessions = useAgent((s) => s.sessions);
  const providers = useAgent((s) => s.providers);
  const turn = useAgent((s) => (s.activeId ? (s.turns[s.activeId] ?? IDLE_TURN) : IDLE_TURN));
  const streaming = turn.status === "streaming";
  const messages = transcript?.messages ?? [];

  const [editingTitle, setEditingTitle] = useState(false);
  const [titleDraft, setTitleDraft] = useState("");
  const [showKeyPanel, setShowKeyPanel] = useState(false);

  const scroller = useRef<HTMLDivElement>(null);
  const stuck = useRef(true);
  const v = useVirtualizer({
    count: messages.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => 96,
    overscan: 8,
    initialRect: { width: 800, height: 600 },
  });

  // Follow the stream only while the reader is at the bottom; scrolling up pins the view.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && stuck.current) el.scrollTop = el.scrollHeight;
  }, [messages.length, turn.text.length, turn.thinking.length, turn.status, id]);

  const providerStatus = useMemo(() => {
    if (!transcript) return undefined;
    return providers.find((p) => sameProvider(p.provider, transcript.session.provider));
  }, [providers, transcript]);

  const modelInfo = useMemo(() => {
    if (!transcript || !providerStatus) return undefined;
    return providerStatus.models.find((m) => m.id === transcript.session.model);
  }, [providerStatus, transcript]);

  const summaryTitle = useMemo(() => {
    if (!id) return "";
    return transcript?.session.title ?? sessions.find((s) => s.id === id)?.title ?? "";
  }, [id, sessions, transcript]);

  const usage: TokenUsage | null = transcript
    ? streaming && turn.usage
      ? sum(transcript.session.usage, turn.usage)
      : transcript.session.usage
    : null;

  if (!id) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-3 px-6 text-center">
        <div className="max-w-[44ch] space-y-1">
          <p className="text-sm font-medium text-fg">No chat selected</p>
          <p className="text-xs text-dim">
            Pick a session on the left, start a new API conversation with pinned notes and papers, or open a local CLI agent.
          </p>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => useAgent.getState().requestNewChat()}
            className="flex items-center gap-1.5 rounded-md bg-accent px-3 py-1.5 text-xs font-medium text-accent-fg hover:opacity-90"
          >
            <PlusIcon /> New chat
          </button>
          <button
            type="button"
            onClick={() => usePanes.getState().showCli(null)}
            className="flex items-center gap-1.5 rounded-md border border-line-strong px-3 py-1.5 text-xs text-dim hover:bg-hover hover:text-fg"
          >
            <TerminalIcon /> Open CLI agent
          </button>
        </div>
      </div>
    );
  }

  const keyMissing = !!providerStatus && providerStatus.needsKey && !providerStatus.hasKey;
  const saveTitle = async () => {
    setEditingTitle(false);
    await useAgent.getState().renameSession(id, titleDraft);
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      {transcript && (
        <header className="flex shrink-0 flex-col border-b border-line bg-surface">
          <div className="flex h-8 items-center gap-2 px-3">
            {editingTitle ? (
              <input
                type="text"
                aria-label="Edit chat title"
                autoFocus
                value={titleDraft}
                onChange={(e) => setTitleDraft(e.target.value)}
                onBlur={() => void saveTitle()}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void saveTitle();
                  } else if (e.key === "Escape") {
                    e.preventDefault();
                    setEditingTitle(false);
                  }
                }}
                className="min-w-0 flex-1 rounded border border-accent bg-bg px-1.5 py-0.5 text-xs text-fg"
              />
            ) : (
              <button
                type="button"
                title="Rename chat"
                onClick={() => {
                  setTitleDraft(summaryTitle);
                  setEditingTitle(true);
                }}
                className="group flex min-w-0 items-center gap-1.5 truncate text-left text-xs font-medium text-fg hover:text-accent"
              >
                <span className="truncate">{summaryTitle || "Untitled chat"}</span>
                <span className="opacity-0 transition-opacity group-hover:opacity-70"><EditIcon /></span>
              </button>
            )}
            <div className="ml-auto flex shrink-0 items-center gap-2 font-mono text-2xs text-dim">
              {providerStatus && <span className="text-faint">{providerStatus.label}</span>}
              <span className="rounded border border-line bg-bg px-1.5 py-px text-fg">{transcript.session.model}</span>
              {modelInfo?.contextTokens && (
                <span className="hidden text-faint sm:inline">{formatTokens(modelInfo.contextTokens)} ctx</span>
              )}
              {providerStatus?.needsKey && (
                <button
                  type="button"
                  onClick={() => setShowKeyPanel((v) => !v)}
                  className={`rounded border px-1.5 py-px font-sans text-2xs ${
                    keyMissing
                      ? "border-warn/60 text-warn hover:bg-warn/10"
                      : "border-line text-dim hover:bg-hover hover:text-fg"
                  }`}
                >
                  {keyMissing ? "Set API key" : "API key ✓"}
                </button>
              )}
            </div>
          </div>
          {(keyMissing || showKeyPanel) && providerStatus && providerStatus.needsKey && (
            <div className="border-t border-line bg-raised px-3 py-2">
              <KeyForm providerId={providerStatus.id} label={providerStatus.label} hasKey={providerStatus.hasKey} />
            </div>
          )}
        </header>
      )}
      <div
        ref={scroller}
        role="log"
        aria-label="Conversation"
        onScroll={(e) => {
          const el = e.currentTarget;
          stuck.current = el.scrollHeight - el.scrollTop - el.clientHeight < STICK_PX;
        }}
        className="min-h-0 flex-1 overflow-auto py-2"
      >
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {v.getVirtualItems().map((vi) => {
            const m = messages[vi.index];
            if (!m) return null;
            return (
              <div key={vi.index} data-index={vi.index} ref={v.measureElement} style={{ position: "absolute", top: 0, left: 0, width: "100%", transform: `translateY(${vi.start}px)` }}>
                <MessageBubble message={m} />
              </div>
            );
          })}
        </div>
        <LiveTurn turn={turn} />
        {messages.length === 0 && turn.status === "idle" && (
          <div className="mx-auto flex max-w-[60ch] flex-col items-center gap-3 px-4 py-8 text-center">
            <p className="text-sm text-faint">Ask something. Pinned context is sent with your message.</p>
            <div className="flex flex-wrap justify-center gap-1.5">
              {STARTERS.map((prompt) => (
                <button
                  key={prompt}
                  type="button"
                  onClick={() => useAgent.getState().seedDraft(prompt)}
                  className="rounded-md border border-line bg-raised px-2.5 py-1 text-left text-xs text-dim hover:border-line-strong hover:bg-hover hover:text-fg"
                >
                  {prompt}
                </button>
              ))}
            </div>
          </div>
        )}
      </div>
      <Composer
        sessionId={id}
        streaming={streaming}
        onSend={(t) => void useAgent.getState().send(t)}
        onStop={() => void useAgent.getState().cancel()}
      />
      <Telemetry usage={usage} contextLimit={modelInfo?.contextTokens ?? null} />
    </div>
  );
}

function sum(a: TokenUsage, b: TokenUsage): TokenUsage {
  return { input: a.input + b.input, output: a.output + b.output, cacheRead: a.cacheRead + b.cacheRead, cacheWrite: a.cacheWrite + b.cacheWrite, costMicroUsd: a.costMicroUsd + b.costMicroUsd };
}
