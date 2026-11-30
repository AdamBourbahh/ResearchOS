import type { NoteContent } from "../bindings/NoteContent";
import type { NoteId } from "../bindings/NoteId";
import type { NoteSummary } from "../bindings/NoteSummary";
import { call } from "./core";

export const notesList = () => call<NoteSummary[]>("notes_list");
export const noteRead = (id: NoteId) => call<NoteContent>("note_read", { id });