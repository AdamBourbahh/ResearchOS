/** Workspace-relative, `/`-separated paths. The workspace root is `null` (or "" for map keys). */
export const parentOf = (path: string): string | null => (path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : null);
export const nameOf = (path: string): string => path.slice(path.lastIndexOf("/") + 1);
export const joinPath = (folder: string | null, name: string): string => (folder ? `${folder}/${name}` : name);
/** `path` is `folder` itself or lies below it. */
export const within = (path: string, folder: string): boolean => path === folder || path.startsWith(`${folder}/`);

export interface Crumb { label: string; path: string | null }

/** `a/b` -> Workspace, a, b (each with the folder path it navigates to). */
export function breadcrumbs(folder: string | null, rootLabel = "Workspace"): Crumb[] {
  const crumbs: Crumb[] = [{ label: rootLabel, path: null }];
  if (!folder) return crumbs;
  let acc: string | null = null;
  for (const part of folder.split("/")) {
    acc = joinPath(acc, part);
    crumbs.push({ label: part, path: acc });
  }
  return crumbs;
}

/** `a/b.md` -> `a/b` (note id), only for Markdown. */
export const noteIdOf = (path: string): string => path.replace(/\.md$/i, "");

/** Normalise user-typed folder text: forward slashes, no leading or trailing slash, no empty parts. */
export const cleanFolder = (text: string): string => text.replace(/\\/g, "/").split("/").map((p) => p.trim()).filter(Boolean).join("/");
