import type { AgentEvent } from "../bindings/AgentEvent";
import type { StopReason } from "../bindings/StopReason";
import type { TokenUsage } from "../bindings/TokenUsage";

/** Live state of one assistant turn, folded from the AgentEvent stream. */
export interface Turn {
  status: "idle" | "streaming" | "done" | "error";
  model: string | null;
  text: string;
  thinking: string;
  usage: TokenUsage | null;
  stopReason: StopReason | null;
  detail: string | null;
  error: { code: string; message: string } | null;
  /** Stop was requested; the stream is still draining. */
  cancelling: boolean;
}

export type TurnAction = AgentEvent | { type: "cancelRequested" };

export const IDLE_TURN: Turn = { status: "idle", model: null, text: "", thinking: "", usage: null, stopReason: null, detail: null, error: null, cancelling: false };
export const freshTurn = (): Turn => ({ ...IDLE_TURN, status: "streaming" });

export function reduceTurn(turn: Turn, ev: TurnAction): Turn {
  switch (ev.type) {
    case "started":
      return { ...turn, status: "streaming", model: ev.model };
    case "textDelta":
      return { ...turn, status: turn.status === "idle" ? "streaming" : turn.status, text: turn.text + ev.text };
    case "thinkingDelta":
      return { ...turn, status: turn.status === "idle" ? "streaming" : turn.status, thinking: turn.thinking + ev.text };
    case "usage":
      return { ...turn, usage: ev.usage };
    case "completed":
      return {
        ...turn,
        status: "done",
        text: ev.message.text !== "" ? ev.message.text : turn.text,
        usage: ev.usage,
        stopReason: ev.stop_reason,
        detail: ev.detail,
        cancelling: false,
      };
    case "error":
      return { ...turn, status: "error", error: { code: ev.code, message: ev.message }, stopReason: "error", cancelling: false };
    case "cancelRequested":
      return turn.status === "streaming" ? { ...turn, cancelling: true } : turn;
  }
}

export const isLive = (t: Turn): boolean => t.status === "streaming";

/** Short human hint for a stop reason that the user may want to act on. */
export function stopHint(reason: StopReason | null, detail: string | null): string | null {
  switch (reason) {
    case "refusal":
      return detail ? `The model declined this request (${detail}).` : "The model declined this request.";
    case "maxTokens":
      return "The reply hit the output limit. Send “continue” to get the rest.";
    case "cancelled":
      return "Stopped. The partial reply is kept.";
    case "other":
      return detail ? `Stopped: ${detail}` : null;
    default:
      return null;
  }
}
