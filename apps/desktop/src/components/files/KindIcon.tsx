import type { ReactElement } from "react";
import type { FileKind } from "../../bindings/FileKind";
import { BookIcon, DataIcon, FileIcon, FolderIcon, NotesIcon, TextIcon } from "../Icons";

const KIND: Record<FileKind, { icon: () => ReactElement; tone: string; label: string }> = {
  folder: { icon: FolderIcon, tone: "text-kind-hypothesis", label: "Folder" },
  note: { icon: NotesIcon, tone: "text-kind-note", label: "Note" },
  pdf: { icon: BookIcon, tone: "text-kind-paper", label: "PDF" },
  image: { icon: FileIcon, tone: "text-kind-sota", label: "Image" },
  office: { icon: FileIcon, tone: "text-kind-paper", label: "Office" },
  text: { icon: TextIcon, tone: "text-dim", label: "Text" },
  code: { icon: TextIcon, tone: "text-kind-run", label: "Code" },
  csv: { icon: DataIcon, tone: "text-kind-run", label: "CSV" },
  bib: { icon: BookIcon, tone: "text-kind-hypothesis", label: "BibTeX" },
  archive: { icon: FileIcon, tone: "text-faint", label: "Archive" },
  audio: { icon: FileIcon, tone: "text-kind-sota", label: "Audio" },
  video: { icon: FileIcon, tone: "text-kind-sota", label: "Video" },
  other: { icon: FileIcon, tone: "text-faint", label: "File" },
};

export const kindLabel = (kind: FileKind): string => KIND[kind].label;
export const FILE_KINDS = Object.keys(KIND) as FileKind[];

export function KindIcon({ kind, large }: { kind: FileKind; large?: boolean }) {
  const { icon: Icon, tone, label } = KIND[kind];
  return (
    <span role="img" aria-label={label} title={label} className={`inline-grid shrink-0 place-items-center ${tone} ${large ? "scale-[2.2]" : ""}`}>
      <Icon />
    </span>
  );
}
