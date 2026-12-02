import type { ArchiveEntry } from "../../bindings/ArchiveEntry";
import type { FileEntry } from "../../bindings/FileEntry";
import type { FilePreview } from "../../bindings/FilePreview";
import type { NotebookCell } from "../../bindings/NotebookCell";
import { nameOf, noteIdOf } from "./path";
import { fileUrl } from "./url";

/** What the preview panel renders for a `FilePreview` of `entry`. */
export type PreviewView =
  | { view: "text"; text: string; truncated: boolean; language: string | null; asNote: string | null; extracted: boolean }
  | { view: "image"; url: string; width: number | null; height: number | null }
  | { view: "archive"; entries: ArchiveEntry[]; total: number }
  | { view: "hex"; text: string; truncated: boolean }
  | { view: "notebook"; language: string | null; cells: NotebookCell[]; truncated: boolean }
  | { view: "pdf"; path: string; pages: number | null; paperKey: string | null }
  | { view: "csv"; path: string }
  | { view: "meta"; reason: "tooLarge" | "unsupported"; detail: string };

/** The PDF reader opens library papers by cite key; their files live at `library/pdf/<key>.pdf`. */
export function paperKeyForPdf(path: string): string | null {
  const m = /^library\/pdf\/([^/]+)\.pdf$/i.exec(path);
  return m?.[1] ?? null;
}

export function previewView(entry: Pick<FileEntry, "path" | "kind">, preview: FilePreview): PreviewView {
  switch (preview.type) {
    case "text":
      return {
        view: "text", text: preview.text, truncated: preview.truncated, language: preview.language,
        asNote: entry.kind === "note" ? noteIdOf(entry.path) : null, extracted: entry.kind === "office",
      };
    case "image": return { view: "image", url: fileUrl(preview.path), width: preview.width, height: preview.height };
    case "archive": return { view: "archive", entries: preview.entries, total: preview.total };
    case "hex": return { view: "hex", text: preview.text, truncated: preview.truncated };
    case "notebook": return { view: "notebook", language: preview.language, cells: preview.cells, truncated: preview.truncated };
    case "pdf": return { view: "pdf", path: preview.path, pages: preview.pages, paperKey: paperKeyForPdf(preview.path) };
    case "csv": return { view: "csv", path: preview.path };
    case "tooLarge": return { view: "meta", reason: "tooLarge", detail: `${nameOf(entry.path)} is ${formatKib(preview.kilobytes)}, too large to preview` };
    case "unsupported": return { view: "meta", reason: "unsupported", detail: `No preview for ${preview.kind} files` };
  }
}

export function formatKib(kb: number): string {
  if (kb < 1024) return `${kb} KiB`;
  const mb = kb / 1024;
  return mb < 1024 ? `${mb.toFixed(1)} MiB` : `${(mb / 1024).toFixed(1)} GiB`;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  return formatKib(Math.round(bytes / 1024));
}
