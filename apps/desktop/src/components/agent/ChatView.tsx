import { useVirtualizer } from "@tanstack/react-virtual";
import { useLayoutEffect, useRef } from "react";
import type { TokenUsage } from "../../bindings/TokenUsage";
import { IDLE_TURN } from "../../lib/agentStream";
import { useAgent } from "../../stores/agent";
import { Composer } from "./Composer";
import { Telemetry } from "./Telemetry";
import { LiveTurn, MessageBubble } from "./TurnView";

const STICK_PX = 56;

export function ChatView() {
  const id = useAgent((s) => s.activeId);
  const transcript = useAgent((s) => (s.activeId ? s.transcripts[s.activeId] : undefined));
  const turn = useAgent((s) => (s.activeId ? (s.turns[s.activeId] ?? IDLE_TURN) : IDLE_TURN));
  const streaming = turn.status === "streaming";
  const messages = transcript?.messages ?? [];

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

  const usage: TokenUsage | null = transcript
    ? streaming && turn.usage
      ? sum(transcript.session.usage, turn.usage)
      : transcript.session.usage
    : null;

  if (!id) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-1 text-center text-sm text-faint">
        <p>No chat selected.</p>
        <p>Pick a session on the left or start a new chat.</p>
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 flex-col">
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
          <p className="px-4 py-6 text-center text-sm text-faint">Ask something. Pinned context is sent with your message.</p>
        )}
      </div>
      <Composer
        sessionId={id}
        streaming={streaming}
        onSend={(t) => void useAgent.getState().send(t)}
        onStop={() => void useAgent.getState().cancel()}
      />
      <Telemetry usage={usage} />
    </div>
  );
}

function sum(a: TokenUsage, b: TokenUsage): TokenUsage {
  return { input: a.input + b.input, output: a.output + b.output, cacheRead: a.cacheRead + b.cacheRead, cacheWrite: a.cacheWrite + b.cacheWrite, costMicroUsd: a.costMicroUsd + b.costMicroUsd };
}
