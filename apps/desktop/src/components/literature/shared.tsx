import { useEffect, useState } from "react";
import type { EntityRef } from "../../bindings/EntityRef";
import { toIpcError } from "../../ipc/core";
import { subscribeApp } from "../../lib/bus";
import { literatureTarget } from "../../lib/literatureLinks";
import { workbenchVisible } from "../../lib/workbenchVisibility";
import { usePanes } from "../../stores/panes";

export const button =
  "rounded border border-line-strong px-2.5 py-1 text-xs hover:bg-hover disabled:opacity-40";
export const input =
  "min-w-0 rounded border border-line-strong bg-bg px-2 py-1 text-sm focus:border-accent";
export const toolbar =
  "flex shrink-0 flex-wrap items-center gap-2 border-b border-line px-3 py-2";

export function useLiteratureRevision(kind: "paper" | "sota", id?: string) {
  const [revision, increment] = useState(0);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    const unsubscribe = subscribeApp((event) => {
      if (event.type === "entity") {
        const e = event.entity;
        if (kind === "paper" && (e.type !== "paper" || (id && e.key !== id)))
          return;
        if (kind === "sota" && (e.type !== "sota" || (id && e.matrix !== id)))
          return;
      } else if (event.type === "index") {
        if (
          event.paths &&
          !event.paths.some((p) =>
            kind === "sota"
              ? p === "sota" || p.startsWith("sota/")
              : p === "library" ||
                p.startsWith("library/") ||
                /\.(bib|pdf)$/i.test(p) ||
                !p.split("/").at(-1)?.includes("."),
          )
        )
          return;
      } else return;
      clearTimeout(timer);
      timer = setTimeout(() => increment((value) => value + 1), 100);
    });
    return () => {
      clearTimeout(timer);
      unsubscribe();
    };
  }, [kind, id]);
  return [revision, () => increment((value) => value + 1)] as const;
}

export function useRequest<T>(fetch: () => Promise<T>, delay = 0) {
  const [state, setState] = useState<{
    value: T | null;
    error: string;
    pending: boolean;
  }>({ value: null, error: "", pending: true });
  useEffect(() => {
    let current = true;
    setState((previous) => ({ ...previous, error: "", pending: true }));
    const timer = setTimeout(() => {
      void fetch().then(
        (value) => {
          if (current) setState({ value, error: "", pending: false });
        },
        (error: unknown) => {
          if (current)
            setState({
              value: null,
              error: toIpcError(error).message,
              pending: false,
            });
        },
      );
    }, delay);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [fetch, delay]);
  return state;
}

export function Alert({ message }: { message: string }) {
  return message ? (
    <p
      role="alert"
      className="border-l-2 border-err px-3 py-2 text-sm text-err"
    >
      {message}
    </p>
  ) : null;
}

export function entityLabel(e: EntityRef): string {
  switch (e.type) {
    case "note":
      return e.id;
    case "paper":
      return `@${e.key}`;
    case "highlight":
      return `@${e.key}#p${e.page}.${e.highlight}`;
    case "sota":
      return `sota:${e.matrix}`;
    case "sotaCell":
      return `sota:${e.matrix}#${e.row}.${e.column}`;
    case "hypothesis":
      return `hypothesis:${e.id}`;
    case "run":
      return `run:${e.id}`;
  }
}

export function parseEntity(text: string): EntityRef | null {
  const value = text.trim().replace(/^\[\[|\]\]$/g, "");
  if (!value) return null;
  const literature = literatureTarget(value);
  if (literature) return literature;
  if (value.startsWith("hypothesis:"))
    return /^H-\d{2,6}$/.test(value.slice(11))
      ? { type: "hypothesis", id: value.slice(11) }
      : null;
  if (value.startsWith("run:"))
    return value.length > 4 ? { type: "run", id: value.slice(4) } : null;
  if (
    /^[^\s@#|:\\]+$/.test(value) &&
    value.split("/").every((s) => s && s !== "." && s !== "..")
  )
    return { type: "note", id: value };
  return null;
}

export function labLinkVisible(e: EntityRef) {
  return workbenchVisible.lab || (e.type !== "hypothesis" && e.type !== "run");
}

export function openEntity(e: EntityRef) {
  if (!labLinkVisible(e)) return;
  const panes = usePanes.getState();
  switch (e.type) {
    case "note":
      void panes.openNote(e.id);
      break;
    case "hypothesis":
      panes.showLab("hypotheses", e.id);
      break;
    case "run":
      panes.showLab("runs", e.id);
      break;
    case "paper":
      panes.showLiterature({ type: "paper", key: e.key });
      break;
    case "highlight":
      panes.showLiterature({
        type: "paper",
        key: e.key,
        page: e.page,
        highlight: e.highlight,
      });
      break;
    case "sota":
      panes.showLiterature({ type: "sota", id: e.matrix });
      break;
    case "sotaCell":
      panes.showLiterature({
        type: "sota",
        id: e.matrix,
        row: e.row,
        column: e.column,
      });
      break;
  }
}
