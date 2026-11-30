import { render } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import type { CliEvent } from "../../bindings/CliEvent";
import type { CliTemplate } from "../../bindings/CliTemplate";

const term = vi.hoisted(() => ({
  write: vi.fn(), dispose: vi.fn(), focus: vi.fn(), open: vi.fn(), loadAddon: vi.fn(),
  dataCb: null as null | ((d: string) => void), resizeCb: null as null | ((s: { cols: number; rows: number }) => void), cols: 100, rows: 30, options: {} as Record<string, unknown>,
}));
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = term.cols; rows = term.rows; options = term.options;
    write = term.write; dispose = term.dispose; focus = term.focus; open = term.open; loadAddon = term.loadAddon;
    onData(cb: (d: string) => void) { term.dataCb = cb; return { dispose() {} }; }
    onResize(cb: (s: { cols: number; rows: number }) => void) { term.resizeCb = cb; return { dispose() {} }; }
  },
}));
vi.mock("@xterm/xterm/css/xterm.css", () => ({}));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class { fit() {} } }));

const ipc = vi.hoisted(() => ({ cliSpawn: vi.fn(), cliWrite: vi.fn(), cliResize: vi.fn(), cliKill: vi.fn() }));
vi.mock("../../ipc/agents", () => ipc);

import XTermView, { RESIZE_DEBOUNCE_MS } from "./XTermView";

const template: CliTemplate = { id: "claude", label: "Claude Code", terminal: ["claude"], structured: null, builtin: true, trusted: true, available: true };
let emit!: (e: CliEvent) => void;

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  term.write.mockReset(); term.dispose.mockReset();
  ipc.cliSpawn.mockImplementation(async (_s, on: (e: CliEvent) => void) => { emit = on; return 42; });
  ipc.cliWrite.mockResolvedValue(undefined);
  ipc.cliResize.mockResolvedValue(undefined);
  ipc.cliKill.mockResolvedValue(undefined);
});

const frame = () => new Promise((r) => requestAnimationFrame(() => r(null)));

it("spawns with the fitted size and writes multi-byte output to xterm in order, once per frame", async () => {
  render(<XTermView template={template} onExit={() => {}} />);
  await vi.waitFor(() => expect(ipc.cliSpawn).toHaveBeenCalled());
  expect(ipc.cliSpawn.mock.calls[0]?.[0]).toMatchObject({ templateId: "claude", mode: "terminal", cols: 100, rows: 30 });
  emit({ type: "output", data: "h\u00e9llo \u65e5\u672c" });
  emit({ type: "output", data: "\u8a9e \u{1F642}\x1b[32mok\x1b[0m\r\n" });
  await frame();
  expect(term.write).toHaveBeenCalledTimes(1);
  expect(term.write).toHaveBeenCalledWith("h\u00e9llo \u65e5\u672c\u8a9e \u{1F642}\x1b[32mok\x1b[0m\r\n");
});

it("forwards keystrokes and debounced resizes to the process", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  render(<XTermView template={template} onExit={() => {}} />);
  await vi.waitFor(() => expect(ipc.cliSpawn).toHaveBeenCalled());
  await vi.waitFor(() => expect(term.focus).toHaveBeenCalled());
  term.dataCb?.("\u00f1\r");
  expect(ipc.cliWrite).toHaveBeenCalledWith(42, "\u00f1\r");
  term.resizeCb?.({ cols: 90, rows: 20 });
  term.resizeCb?.({ cols: 91, rows: 21 });
  expect(ipc.cliResize).not.toHaveBeenCalled();
  vi.advanceTimersByTime(RESIZE_DEBOUNCE_MS + 1);
  expect(ipc.cliResize).toHaveBeenCalledTimes(1);
  expect(ipc.cliResize).toHaveBeenCalledWith(42, 91, 21);
  vi.useRealTimers();
});

it("reports the exit code after flushing pending output, and kills only live processes on unmount", async () => {
  const onExit = vi.fn();
  const view = render(<XTermView template={template} onExit={onExit} />);
  await vi.waitFor(() => expect(ipc.cliSpawn).toHaveBeenCalled());
  emit({ type: "output", data: "bye" });
  emit({ type: "exited", code: 3 });
  expect(term.write).toHaveBeenCalledWith("bye");
  expect(onExit).toHaveBeenCalledWith(3);
  view.unmount();
  expect(ipc.cliKill).not.toHaveBeenCalled();
  expect(term.dispose).toHaveBeenCalled();
});

it("kills a running process when the pane closes", async () => {
  const view = render(<XTermView template={template} onExit={() => {}} />);
  await vi.waitFor(() => expect(term.focus).toHaveBeenCalled());
  view.unmount();
  expect(ipc.cliKill).toHaveBeenCalledWith(42);
});
