import type { DuplicateGroup } from "../bindings/DuplicateGroup";
import type { FileEntry } from "../bindings/FileEntry";
import type { FileListQuery } from "../bindings/FileListQuery";
import type { FileOp } from "../bindings/FileOp";
import type { FileOpResult } from "../bindings/FileOpResult";
import type { FilePreview } from "../bindings/FilePreview";
import type { FileTo } from "../bindings/FileTo";
import type { InboxCapture } from "../bindings/InboxCapture";
import type { InboxItem } from "../bindings/InboxItem";
import type { PdfAsset } from "../bindings/PdfAsset";
import type { TagCount } from "../bindings/TagCount";
import { call } from "./core";

/** Everything below works on the ACTIVE workspace; paths are workspace-relative and `/`-separated. */
export const filesList = (query: FileListQuery) => call<FileEntry[]>("files_list", { query });
export const filesPreview = (path: string) => call<FilePreview>("files_preview", { path });
export const filesOp = (op: FileOp) => call<FileOpResult>("files_op", { op });
export const filesTagsSet = (path: string, tags: string[]) => call<FileEntry>("files_tags_set", { path, tags });
export const filesTags = () => call<TagCount[]>("files_tags");
export const filesDuplicates = () => call<DuplicateGroup[]>("files_duplicates");
/** Show the file in the OS file manager. */
export const filesReveal = (path: string) => call<void>("files_reveal", { path });
/** Open with the default OS application. */
export const filesOpenExternal = (path: string) => call<void>("files_open_external", { path });
/** Every non-note file of the workspace, for the note tree (sorted by path). */
export const filesTree = () => call<FileEntry[]>("files_tree");
/** Any workspace PDF for the PDF reader; ranges/close use `pdfRange`/`pdfClose`. */
export const filesPdfOpen = (path: string) => call<PdfAsset>("files_pdf_open", { path });

/** The Inbox lives in its own global workspace, independent of the active one. */
export const inboxList = () => call<InboxItem[]>("inbox_list");
export const inboxCapture = (capture: InboxCapture) => call<InboxItem[]>("inbox_capture", { capture });
export const inboxFileTo = (fileTo: FileTo) => call<FileEntry>("inbox_file_to", { fileTo });
/** Move Inbox items to the OS Recycle Bin. */
export const inboxDiscard = (items: string[]) => call<void>("inbox_discard", { items });
