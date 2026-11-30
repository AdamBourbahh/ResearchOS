/**
 * Batches CLI output into one terminal write per frame. Chunks are plain JS strings (Rust decodes
 * the PTY bytes as UTF-8), so concatenation keeps multi-byte characters and escape sequences
 * intact and in order.
 */
export interface OutputSink {
  push: (data: string) => void;
  /** Write whatever is pending right now (before exit notices, on dispose). */
  flush: () => void;
  dispose: () => void;
}

export function createOutputSink(write: (data: string) => void, schedule: (fn: () => void) => number = (fn) => requestAnimationFrame(fn), cancel: (h: number) => void = (h) => cancelAnimationFrame(h)): OutputSink {
  let pending = "";
  let handle: number | null = null;
  const flush = () => {
    if (handle !== null) {
      cancel(handle);
      handle = null;
    }
    if (pending === "") return;
    const out = pending;
    pending = "";
    write(out);
  };
  return {
    push: (data) => {
      pending += data;
      if (handle === null) handle = schedule(() => {
        handle = null;
        flush();
      });
    },
    flush,
    dispose: () => {
      if (handle !== null) cancel(handle);
      handle = null;
      pending = "";
    },
  };
}
