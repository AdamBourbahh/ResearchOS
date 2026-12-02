/** Pure notebook state model and reducer. No I/O; no imports from React or Tauri. */

import type { KernelEvent } from "../../bindings/KernelEvent";
import type { NbCell } from "../../bindings/NbCell";
import type { NbCellType } from "../../bindings/NbCellType";

export interface CellState extends NbCell {
  /**
   * True when a clearOutput(wait=true) arrived but the next output hasn't yet;
   * the actual clear is deferred until the first following output.
   */
  pendingClear: boolean;
}

export interface NotebookModel {
  cells: CellState[];
  /** True if any change has not yet been persisted. */
  dirty: boolean;
  /** mtime value from the last successful load or save (null = force-save). */
  baseMtime: number | null;
}

export type NotebookAction =
  | { type: "load"; cells: NbCell[]; mtime: number }
  | { type: "editSource"; id: string; source: string }
  | { type: "insertAbove"; id: string; cellType: NbCellType }
  | { type: "insertBelow"; id: string; cellType: NbCellType }
  | { type: "deleteCell"; id: string }
  | { type: "moveUp"; id: string }
  | { type: "moveDown"; id: string }
  | { type: "changeType"; id: string; cellType: NbCellType }
  | { type: "clearOutputs"; id: string }
  | { type: "applyEvent"; event: KernelEvent }
  | { type: "saved"; mtime: number };

export const INITIAL_MODEL: NotebookModel = { cells: [], dirty: false, baseMtime: null };

function makeCell(cellType: NbCellType): CellState {
  return {
    id: crypto.randomUUID().slice(0, 8),
    cellType,
    source: "",
    executionCount: null,
    outputs: [],
    pendingClear: false,
  };
}

function toCellState(c: NbCell): CellState {
  return { ...c, pendingClear: false };
}

export function notebookReducer(state: NotebookModel, action: NotebookAction): NotebookModel {
  switch (action.type) {
    case "load": {
      return {
        cells: action.cells.map(toCellState),
        dirty: false,
        baseMtime: action.mtime,
      };
    }

    case "editSource": {
      return {
        ...state,
        dirty: true,
        cells: state.cells.map((c) => c.id === action.id ? { ...c, source: action.source } : c),
      };
    }

    case "insertAbove": {
      const idx = state.cells.findIndex((c) => c.id === action.id);
      if (idx === -1) return state;
      const cells = [...state.cells];
      cells.splice(idx, 0, makeCell(action.cellType));
      return { ...state, dirty: true, cells };
    }

    case "insertBelow": {
      const idx = state.cells.findIndex((c) => c.id === action.id);
      // id not found or empty string → append at end
      const insertAt = idx === -1 ? state.cells.length : idx + 1;
      const cells = [...state.cells];
      cells.splice(insertAt, 0, makeCell(action.cellType));
      return { ...state, dirty: true, cells };
    }

    case "deleteCell": {
      return {
        ...state,
        dirty: true,
        cells: state.cells.filter((c) => c.id !== action.id),
      };
    }

    case "moveUp": {
      const idx = state.cells.findIndex((c) => c.id === action.id);
      if (idx <= 0) return state;
      const cells = [...state.cells];
      [cells[idx - 1], cells[idx]] = [cells[idx]!, cells[idx - 1]!];
      return { ...state, dirty: true, cells };
    }

    case "moveDown": {
      const idx = state.cells.findIndex((c) => c.id === action.id);
      if (idx < 0 || idx >= state.cells.length - 1) return state;
      const cells = [...state.cells];
      [cells[idx], cells[idx + 1]] = [cells[idx + 1]!, cells[idx]!];
      return { ...state, dirty: true, cells };
    }

    case "changeType": {
      return {
        ...state,
        dirty: true,
        cells: state.cells.map((c) =>
          c.id === action.id
            ? { ...c, cellType: action.cellType, outputs: [], executionCount: null, pendingClear: false }
            : c,
        ),
      };
    }

    case "clearOutputs": {
      return {
        ...state,
        dirty: true,
        cells: state.cells.map((c) =>
          c.id === action.id ? { ...c, outputs: [], pendingClear: false } : c,
        ),
      };
    }

    case "applyEvent": {
      const e = action.event;

      if (e.type === "output") {
        return {
          ...state,
          dirty: true,
          cells: state.cells.map((c) => {
            if (c.id !== e.cell_id) return c;
            if (c.pendingClear) {
              return { ...c, outputs: [e.output], pendingClear: false };
            }
            return { ...c, outputs: [...c.outputs, e.output] };
          }),
        };
      }

      if (e.type === "clearOutput") {
        if (e.wait) {
          // Defer: set flag; clear happens on next output.
          return {
            ...state,
            cells: state.cells.map((c) =>
              c.id === e.cell_id ? { ...c, pendingClear: true } : c,
            ),
          };
        }
        // Immediate clear.
        return {
          ...state,
          dirty: true,
          cells: state.cells.map((c) =>
            c.id === e.cell_id ? { ...c, outputs: [], pendingClear: false } : c,
          ),
        };
      }

      if (e.type === "done") {
        return {
          ...state,
          dirty: true,
          cells: state.cells.map((c) =>
            c.id === e.cell_id
              ? { ...c, executionCount: e.execution_count, pendingClear: false }
              : c,
          ),
        };
      }

      // "status" and "exited" don't affect cell data.
      return state;
    }

    case "saved": {
      return { ...state, dirty: false, baseMtime: action.mtime };
    }

    default:
      return state;
  }
}
