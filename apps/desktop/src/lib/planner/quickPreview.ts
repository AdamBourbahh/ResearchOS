import { useEffect, useState } from "react";
import type { QuickTask } from "../../bindings/QuickTask";
import { toIpcError } from "../../ipc/core";
import { plannerQuickParse } from "../../ipc/planner";

export interface QuickPreview { task: QuickTask | null; error: string | null; pending: boolean }

const EMPTY = { text: "", task: null, error: null } as const;

/**
 * Debounced live parse of quick-add text by Rust. A response is dropped when the text changed
 * again before it arrived, so the chips never describe an older input.
 */
export function useQuickPreview(text: string, delayMs = 150): QuickPreview {
  const trimmed = text.trim();
  const [state, setState] = useState<{ text: string; task: QuickTask | null; error: string | null }>(EMPTY);

  useEffect(() => {
    if (!trimmed) {
      setState(EMPTY);
      return;
    }
    let live = true;
    const timer = setTimeout(() => {
      plannerQuickParse(trimmed).then(
        (task) => live && setState({ text: trimmed, task, error: null }),
        (e) => live && setState({ text: trimmed, task: null, error: toIpcError(e).message }),
      );
    }, delayMs);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [trimmed, delayMs]);

  return { task: state.task, error: state.error, pending: !!trimmed && state.text !== trimmed };
}
