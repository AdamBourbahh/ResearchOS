import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { QuickTask } from "../../bindings/QuickTask";

const ipc = vi.hoisted(() => ({ plannerQuickParse: vi.fn() }));
vi.mock("../../ipc/planner", () => ipc);

import { useQuickPreview } from "./quickPreview";

const parsed = (title: string): QuickTask => ({ title, due: "2025-03-07", dueTime: "18:00", subject: "math", kind: "practice" });
const deferred = <T,>() => {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => { resolve = r; });
  return { promise, resolve };
};

beforeEach(() => {
  vi.useFakeTimers();
  ipc.plannerQuickParse.mockReset();
});
afterEach(() => vi.useRealTimers());

it("debounces typing into one parse request", async () => {
  ipc.plannerQuickParse.mockResolvedValue(parsed("Practice"));
  const { result, rerender } = renderHook(({ text }) => useQuickPreview(text, 150), { initialProps: { text: "P" } });
  rerender({ text: "Pr" });
  rerender({ text: "Practice 2 fri" });
  await act(() => vi.advanceTimersByTimeAsync(149));
  expect(ipc.plannerQuickParse).not.toHaveBeenCalled();
  await act(() => vi.advanceTimersByTimeAsync(2));
  expect(ipc.plannerQuickParse).toHaveBeenCalledTimes(1);
  expect(ipc.plannerQuickParse).toHaveBeenCalledWith("Practice 2 fri");
  expect(result.current.task?.title).toBe("Practice");
  expect(result.current.pending).toBe(false);
});

it("drops a slow response for old text when newer text already answered", async () => {
  const slow = deferred<QuickTask>();
  ipc.plannerQuickParse.mockReturnValueOnce(slow.promise).mockResolvedValueOnce(parsed("newer"));
  const { result, rerender } = renderHook(({ text }) => useQuickPreview(text, 100), { initialProps: { text: "older" } });
  await act(() => vi.advanceTimersByTimeAsync(101));
  rerender({ text: "newer" });
  await act(() => vi.advanceTimersByTimeAsync(101));
  expect(result.current.task?.title).toBe("newer");
  await act(async () => slow.resolve(parsed("older")));
  expect(result.current.task?.title).toBe("newer");
});

it("shows a parse error from Rust and clears when the text is emptied", async () => {
  ipc.plannerQuickParse.mockRejectedValue({ code: "invalidInput", message: "Unknown date" });
  const { result, rerender } = renderHook(({ text }) => useQuickPreview(text, 50), { initialProps: { text: "x blah" } });
  await act(() => vi.advanceTimersByTimeAsync(60));
  expect(result.current.error).toBe("Unknown date");
  rerender({ text: "  " });
  expect(result.current).toEqual({ task: null, error: null, pending: false });
});
