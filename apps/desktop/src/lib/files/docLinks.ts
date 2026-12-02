import type { MarkdownOptions } from "../../components/agent/Markdown";
import { noteLocate } from "../../ipc/notes";
import { notify, reportError } from "../../stores/toast";
import { openNoteIn } from "../noteActions";
import { parentOf } from "./path";
import { fileUrl } from "./url";

/**
 * Workspace path of an image referenced from the document at `docPath`: relative to its folder
 * (`../`, `./` and `%20` understood), or to the workspace root with a leading `/`. `null` for
 * web URLs (the app's CSP never loads them) and paths that leave the workspace.
 */
export function resolveDocPath(src: string, docPath: string): string | null {
  if (/^[a-z][a-z0-9+.-]*:/i.test(src)) return null;
  let decoded: string;
  try {
    decoded = decodeURIComponent(src.split("#")[0] ?? "");
  } catch {
    decoded = src;
  }
  const parts = decoded.startsWith("/") ? [] : (parentOf(docPath) ?? "").split("/").filter(Boolean);
  for (const seg of decoded.split("/")) {
    if (seg === "" || seg === ".") continue;
    if (seg === "..") {
      if (!parts.length) return null;
      parts.pop();
    } else parts.push(seg);
  }
  return parts.length ? parts.join("/") : null;
}

/** Markdown hooks for a workspace document: local images and clickable [[note links]]. */
export function docOptions(docPath: string): MarkdownOptions {
  return {
    resolveImage: (src) => {
      if (/^data:image\//.test(src)) return src;
      const path = resolveDocPath(src, docPath);
      return path ? fileUrl(path) : null;
    },
    onWikilink: (target) => {
      void noteLocate(target.split("#")[0] ?? target).then((found) => {
        if (found) void openNoteIn(found.workspace, found.id);
        else notify(`No note called "${target}" yet`);
      }, reportError);
    },
  };
}
