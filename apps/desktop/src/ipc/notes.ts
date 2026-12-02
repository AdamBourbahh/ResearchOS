import type { NoteContent } from "../bindings/NoteContent";
import type { NoteCreate } from "../bindings/NoteCreate";
import type { NoteFileOperation } from "../bindings/NoteFileOperation";
import type { NoteFileResult } from "../bindings/NoteFileResult";
import type { NoteId } from "../bindings/NoteId";
import type { NoteRef } from "../bindings/NoteRef";
import type { NoteSaved } from "../bindings/NoteSaved";
import type { NoteSummary } from "../bindings/NoteSummary";
import type { NoteWrite } from "../bindings/NoteWrite";
import { call } from "./core";

export const notesList = () => call<NoteSummary[]>("notes_list");
export const noteRead = (id: NoteId) => call<NoteContent>("note_read", { id });
/** Rejects with IpcError code `conflict` when the file changed since `write.baseMtime`. */
export const noteWrite = (write: NoteWrite) => call<NoteSaved>("note_write", { write });
export const noteCreate = (create: NoteCreate) => call<NoteContent>("note_create", { create });
export const noteFolderCreate = (parent: string | null, name: string) => call<string>("note_folder_create", { parent, name });
export const noteFolders = () => call<string[]>("note_folders");
export const noteFileOperation = (operation: NoteFileOperation) => call<NoteFileResult>("note_file_operation", { operation });
/** `target` as written inside `[[ ]]` (may carry `#heading` or `|alias`). Open workspace only. */
export const noteResolve = (target: string) => call<NoteId | null>("note_resolve", { target });
/** Like `noteResolve`, but also finds `[[Subject:Note]]` and notes only another workspace has. */
export const noteLocate = (target: string) => call<NoteRef | null>("note_locate", { target });
