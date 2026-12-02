import type { NoteViewPage } from "../bindings/NoteViewPage";
import type { NoteViewQuery } from "../bindings/NoteViewQuery";
import type { SheetEdit } from "../bindings/SheetEdit";
import type { SheetFile } from "../bindings/SheetFile";
import type { SheetPage } from "../bindings/SheetPage";
import type { SheetQuery } from "../bindings/SheetQuery";
import { decodeSeries } from "./binary";
import { call } from "./core";

export const openSheet = (path?: string) => call<SheetFile | null>("sheet_open", { path });
export const sheetPage = (query: SheetQuery) => call<SheetPage>("sheet_page", { query });
export const saveSheet = (file: SheetFile, edits: SheetEdit[]) =>
  call<SheetFile>("sheet_save", { path: file.path, revision: file.revision, edits });
export const sheetChart = (file: SheetFile, column: number) =>
  call<ArrayBuffer>("sheet_chart", { path: file.path, revision: file.revision, column }).then((value) => decodeSeries(value)[0]);
/** Writes the CSV as Parquet next to it; resolves to the new file's workspace-relative path. */
export const exportSheetParquet = (file: SheetFile) => call<string>("sheet_export_parquet", { path: file.path });
export const queryNoteViews = (query: NoteViewQuery) => call<NoteViewPage>("note_view_query", { query });
