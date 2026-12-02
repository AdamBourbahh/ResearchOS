import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { NbCell } from "../../bindings/NbCell";
import type { KernelEvent } from "../../bindings/KernelEvent";

// ─── Hoist mocks ──────────────────────────────────────────────────────────────

const ipcNotebooks = vi.hoisted(() => ({
  notebookOpen: vi.fn(),
  notebookSave: vi.fn(),
  pythonEnvs: vi.fn(),
  kernelStart: vi.fn(),
  kernelStatus: vi.fn(),
  kernelExecute: vi.fn(),
  kernelInterrupt: vi.fn(),
  kernelRestart: vi.fn(),
  kernelShutdown: vi.fn(),
}));

const ipcNotebooklm = vi.hoisted(() => ({
  nlmBinding: vi.fn(),
  nlmPreferences: vi.fn(),
}));

vi.mock("../../ipc/notebooks", () => ipcNotebooks);
vi.mock("../../ipc/notebooklm", () => ipcNotebooklm);

// Mock CodeMirror — not meaningful in jsdom.
vi.mock("@codemirror/lang-python", () => ({ python: () => [] }));
vi.mock("@codemirror/lang-markdown", () => ({ markdown: () => [] }));
vi.mock("@codemirror/commands", () => ({
  defaultKeymap: [],
  history: () => [],
  historyKeymap: [],
}));
vi.mock("@codemirror/view", () => ({
  drawSelection: () => [],
  EditorView: class {
    static updateListener = { of: () => [] };
    static theme = () => [];
    state = { doc: { toString: () => "" } };
    dispatch = vi.fn();
    focus = vi.fn();
    destroy = vi.fn();
    constructor({ parent }: { parent?: Element }) {
      if (parent) parent.setAttribute("data-cm", "true");
    }
  },
  keymap: { of: () => [] },
}));
vi.mock("@codemirror/state", () => ({
  Annotation: { define: () => ({ of: (v: unknown) => v }) },
  EditorState: {
    create: () => ({ doc: { toString: () => "" } }),
  },
}));

import NotebookView from "./NotebookView";
import { useAssistant } from "../../stores/assistant";
import { useUi } from "../../stores/ui";

// ─── Helpers ──────────────────────────────────────────────────────────────────

const codeCell = (id: string, source = "print(1)"): NbCell => ({
  id, cellType: "code", source, executionCount: null, outputs: [],
});
const mdCell = (id: string, source = "# Hello"): NbCell => ({
  id, cellType: "markdown", source, executionCount: null, outputs: [],
});

const ENV = { id: "/usr/bin/python3", label: "Python 3.11", kind: "system" as const, hasIpykernel: true };
const KERNEL_INFO = { backend: "jupyter" as const, env: ENV };
const DOC = (cells: NbCell[]) => ({ path: "nb.ipynb", language: "python", cells, mtime: 100 });

function setupMocks(cells: NbCell[] = [codeCell("c1"), mdCell("m1")]) {
  ipcNotebooks.notebookOpen.mockResolvedValue(DOC(cells));
  ipcNotebooks.pythonEnvs.mockResolvedValue([ENV]);
  ipcNotebooks.kernelStatus.mockResolvedValue(null);
  ipcNotebooks.kernelStart.mockResolvedValue(KERNEL_INFO);
  ipcNotebooks.kernelExecute.mockResolvedValue(undefined);
  ipcNotebooks.notebookSave.mockResolvedValue(200);
  ipcNotebooklm.nlmBinding.mockResolvedValue(null);
}

/** Wait until all mock promises have resolved (env loaded, cell selected, etc.). */
async function waitForLoad() {
  await waitFor(() => expect(ipcNotebooks.notebookOpen).toHaveBeenCalled());
  // Also wait until the env select appears (proves state updates applied)
  await screen.findByLabelText("Python environment");
}

// ─── Tests ────────────────────────────────────────────────────────────────────

describe("NotebookView", () => {
  beforeEach(() => {
    Object.values(ipcNotebooks).forEach((f) => f.mockReset());
    Object.values(ipcNotebooklm).forEach((f) => f.mockReset());
    useAssistant.getState().reset();
    useUi.setState({ assistantOpen: false });
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("loads the notebook and shows the env selector and save status", async () => {
    setupMocks();
    render(<NotebookView path="nb.ipynb" />);
    await waitForLoad();
    expect(screen.getByLabelText("Python environment")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /run all/i })).toBeInTheDocument();
    expect(screen.getByText("Saved")).toBeInTheDocument();
    expect(screen.getByText("no kernel")).toBeInTheDocument();
  });

  it("renders code and markdown cells from the doc", async () => {
    setupMocks([codeCell("c1", "1+1"), mdCell("m1", "## Title")]);
    render(<NotebookView path="nb.ipynb" />);
    await waitForLoad();
    // Markdown cell is rendered with Markdown component
    expect(screen.getByText("Title")).toBeInTheDocument();
  });

  it("Shift+Enter on code cell starts kernel, executes, and applies streamed outputs", async () => {
    setupMocks([codeCell("c1", "1+1")]);

    ipcNotebooks.kernelExecute.mockImplementation(
      (_path: string, _cellId: string, _code: string, onEvent: (e: KernelEvent) => void) => {
        onEvent({ type: "status", state: "busy" });
        onEvent({ type: "output", cell_id: "c1", output: { output_type: "stream", name: "stdout", text: "2\n" } });
        onEvent({ type: "done", cell_id: "c1", execution_count: 1, ok: true });
        onEvent({ type: "status", state: "idle" });
        return Promise.resolve();
      },
    );

    render(<NotebookView path="nb.ipynb" />);
    await waitForLoad();

    const runBtn = screen.getByRole("button", { name: /run cell/i });
    await userEvent.click(runBtn);

    // kernelStart called with positional (path, envId)
    await waitFor(() => expect(ipcNotebooks.kernelStart).toHaveBeenCalledWith("nb.ipynb", ENV.id));
    await waitFor(() => expect(ipcNotebooks.kernelExecute).toHaveBeenCalled());

    // The output text "2\n" appears
    await waitFor(() => {
      const pres = document.querySelectorAll("pre");
      expect([...pres].some((p) => p.textContent?.includes("2"))).toBe(true);
    });
  });

  it("error output shows 'Fix Cell with Agent' which sets assistant draft and opens assistant", async () => {
    const errorOutput = {
      output_type: "error",
      ename: "NameError",
      evalue: "name 'x' is not defined",
      traceback: ["\x1b[31mTraceback\x1b[0m", "NameError: name 'x' is not defined"],
    };
    setupMocks([{ ...codeCell("c1", "print(x)"), outputs: [errorOutput] }]);
    render(<NotebookView path="nb.ipynb" />);

    const fixBtn = await screen.findByRole("button", { name: /fix cell with agent/i });
    await userEvent.click(fixBtn);

    expect(useUi.getState().assistantOpen).toBe(true);
    expect(useAssistant.getState().mode).toBe("editor");
    expect(useAssistant.getState().tab).toBe("chat");
    const draft = useAssistant.getState().draft;
    expect(draft).toContain("nb.ipynb");
    expect(draft).toContain("print(x)");
    expect(draft).toContain("NameError");
    // ANSI should be stripped
    expect(draft).not.toContain("\x1b[");
  });

  it("autosave calls notebookSave after a cell run makes the model dirty", async () => {
    setupMocks([codeCell("c1", "1+1")]);

    ipcNotebooks.kernelExecute.mockImplementation(
      (_path: string, _cellId: string, _code: string, onEvent: (e: KernelEvent) => void) => {
        onEvent({ type: "done", cell_id: "c1", execution_count: 2, ok: true });
        return Promise.resolve();
      },
    );

    render(<NotebookView path="nb.ipynb" />);
    await waitForLoad();

    const runBtn = screen.getByRole("button", { name: /run cell/i });
    await userEvent.click(runBtn);
    await waitFor(() => expect(ipcNotebooks.kernelExecute).toHaveBeenCalled());

    // Wait for 800ms debounce + a bit (real timers, so test just waits)
    await waitFor(
      () => expect(ipcNotebooks.notebookSave).toHaveBeenCalled(),
      { timeout: 2000 },
    );

    // notebookSave called with positional (path, cells, baseMtime)
    const [calledPath, calledCells, calledMtime] = ipcNotebooks.notebookSave.mock.calls[0] as [string, NbCell[], number];
    expect(calledPath).toBe("nb.ipynb");
    expect(Array.isArray(calledCells)).toBe(true);
    expect(calledMtime).toBe(100); // mtime from the loaded doc
  });
});
