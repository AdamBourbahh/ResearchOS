import { call } from "./core";

/** Opens (creating when missing) the PDF's `<name>.notes.md`; resolves to its note id. */
export const pdfNotesOpen = (path: string) => call<string>("pdf_notes_open", { path });
/** Appends a highlight with its page number to the PDF's notes; resolves to the note id. */
export const pdfNotesAdd = (path: string, page: number, text: string, comment: string) => call<string>("pdf_notes_add", { path, page, text, comment });
/** Saves a rendered page (PNG, base64) for the agent; resolves to its workspace-relative path. */
export const pdfPageImage = (path: string, page: number, pngBase64: string) => call<string>("pdf_page_image", { path, page, pngBase64 });
