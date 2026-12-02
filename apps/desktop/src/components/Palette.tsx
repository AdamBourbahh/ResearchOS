import { useEffect, useRef, type KeyboardEvent } from "react";
import type { SearchHit } from "../bindings/SearchHit";
import { runCommand } from "../actions";
import { shortcutFor } from "../commands";
import { formatShortcut } from "../keymap";
import { highlightSegments } from "../lib/highlight";
import { chipFromHit } from "../lib/chips";
import { workbenchVisible } from "../lib/workbenchVisibility";
import { openNoteIn } from "../lib/noteActions";
import { workspaceTag } from "../lib/workspace/subjects";
import { useAgentContext } from "../stores/agentContext";
import { useFiles } from "../stores/files";
import { useSubjects } from "../stores/subjects";
import { useWorkspace } from "../stores/workspace";
import { isQuickAdd, quickAddText, usePalette } from "../stores/palette";
import { QuickPreview, submitQuickAdd } from "./planner/QuickAdd";
import { usePanes } from "../stores/panes";
import { notify } from "../stores/toast";
import { PinIcon } from "./Icons";
import { SearchKindDot } from "./KindDot";

const KIND_LABEL: Record<SearchHit["kind"], string> = {
  note: "Notes",
  paper: "Papers",
  hypothesis: "Hypotheses",
  run: "Runs",
  sota: "SOTA matrices",
  command: "Commands",
};

/** Search hits for workspace files carry a `file:<workspace-relative path>` ref. */
export const FILE_REF = "file:";
export const isFileHit = (hit: Pick<SearchHit, "refId">): boolean => hit.refId.startsWith(FILE_REF);
const kindLabel = (hit: SearchHit): string => (isFileHit(hit) ? "Files" : KIND_LABEL[hit.kind]);

export function activateHit(hit: SearchHit): void {
  usePalette.getState().hide();
  if (hit.workspace) void openNoteIn(hit.workspace, hit.refId);
  else if (isFileHit(hit)) {
    usePanes.getState().showPlanner("files");
    void useFiles.getState().reveal(hit.refId.slice(FILE_REF.length));
  } else if (hit.kind === "command") runCommand(hit.refId);
  else if (hit.kind === "note") void usePanes.getState().openNote(hit.refId);
  else if (hit.kind === "run") usePanes.getState().showLab("runs",hit.refId);
  else if (hit.kind === "hypothesis") usePanes.getState().showLab("hypotheses",hit.refId);
  else if (hit.kind === "paper") usePanes.getState().showLiterature({ type: "paper", key: hit.refId });
  else if (hit.kind === "sota") usePanes.getState().showLiterature({ type: "sota", id: hit.refId });
  else notify(`${kindLabel(hit)} get a viewer in a later phase.`);
}

/** "Pin to agent context": adds the hit as a context chip without leaving the palette. */
export function pinHit(hit: SearchHit): boolean {
  if (isFileHit(hit) || hit.workspace) return false;
  const chip = chipFromHit(hit);
  if (!chip) return false;
  useAgentContext.getState().pin(chip);
  return true;
}

export function Palette() {
  const open = usePalette((s) => s.open);
  if (!open) return null;
  return <PaletteDialog />;
}

function PaletteDialog() {
  const query = usePalette((s) => s.query);
  const hits = usePalette((s) => s.hits);
  const selected = usePalette((s) => s.selected);
  const recents = useWorkspace((s) => s.recents);
  const subjects = useSubjects((s) => s.subjects);
  const listRef = useRef<HTMLUListElement>(null);
  const quickMode = isQuickAdd(query);

  useEffect(() => {
    listRef.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.scrollIntoView?.({ block: "nearest" });
  }, [selected, hits]);

  const onKey = (e: KeyboardEvent) => {
    const p = usePalette.getState();
    if (e.key === "ArrowDown") {
      e.preventDefault();
      p.move(1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      p.move(-1);
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (isQuickAdd(p.query)) {
        const text = quickAddText(p.query);
        if (text.trim()) void submitQuickAdd(text).then((task) => task && usePalette.getState().hide());
        return;
      }
      const hit = p.hits[p.selected];
      if (hit && workbenchVisible.agent && (e.ctrlKey || e.metaKey)) pinHit(hit);
      else if (hit) activateHit(hit);
    } else if (e.key === "Escape") {
      e.preventDefault();
      p.hide();
    }
  };

  return (
    <div className="fixed inset-0 z-40 flex items-start justify-center bg-black/45 pt-[12vh]" onMouseDown={() => usePalette.getState().hide()}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Command palette"
        onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={onKey}
        className="flex max-h-[62vh] w-[600px] max-w-[92vw] animate-rise flex-col overflow-hidden rounded-lg border border-line-strong bg-raised shadow-2xl"
      >
        <input
          autoFocus
          role="combobox"
          aria-expanded="true"
          aria-controls="palette-list"
          aria-activedescendant={hits[selected] ? `hit-${selected}` : undefined}
          aria-label="Search notes, entities and commands"
          value={query}
          onChange={(e) => usePalette.getState().setQuery(e.target.value)}
          placeholder={workbenchVisible.lab ? "Search notes, papers, lab, commands. Start with + to add a task" : "Search notes, papers, commands. Start with + to add a task"}
          className="border-b border-line bg-transparent px-3.5 py-2.5 text-lg outline-none placeholder:text-faint"
        />
        {quickMode && (
          <div className="grid gap-1.5 px-3.5 py-3" aria-label="Quick add task">
            <span className="text-2xs text-faint">New task</span>
            <QuickPreview text={quickAddText(query)} />
          </div>
        )}
        <ul id="palette-list" hidden={quickMode} ref={listRef} role="listbox" className="min-h-0 flex-1 overflow-auto py-1">
          {hits.length === 0 && <li className="px-3.5 py-6 text-center text-sm text-faint">{query ? "No matches" : "Type to search"}</li>}
          {hits.map((h, i) => {
            const prev = hits[i - 1];
            const sc = h.kind === "command" ? shortcutFor(h.refId) : null;
            const tag = workspaceTag(h.workspace, recents, subjects);
            return (
              <li key={`${h.kind}:${h.workspace ?? ""}:${h.refId}`} role="presentation">
                {kindLabel(h) !== (prev ? kindLabel(prev) : null) && <div className="px-3.5 pb-0.5 pt-2 text-2xs text-faint">{kindLabel(h)}</div>}
                <div
                  id={`hit-${i}`}
                  role="option"
                  aria-selected={i === selected}
                  onMouseMove={() => i !== selected && usePalette.setState({ selected: i })}
                  onClick={() => activateHit(h)}
                  className={`mx-1 flex items-baseline gap-2 rounded-md px-2.5 py-1.5 ${i === selected ? "bg-accent-dim" : ""}`}
                >
                  <SearchKindDot kind={h.kind} />
                  <span className="min-w-0 flex-1 truncate">
                    <span className="text-base">
                      {highlightSegments(h.title, h.titleMatches).map((s, j) =>
                        s.hit ? (
                          <mark key={j} className="bg-transparent font-semibold text-accent">{s.text}</mark>
                        ) : (
                          <span key={j}>{s.text}</span>
                        ),
                      )}
                    </span>
                    {h.snippet && <span className="ml-2 text-sm text-faint">{h.snippet}</span>}
                  </span>
                  {h.workspace && (
                    <span className="flex max-w-[11rem] shrink-0 items-center gap-1 text-2xs text-dim" title={`In ${tag?.label ?? "another workspace"}: opening it switches workspace`}>
                      {tag?.color && <span className="size-2 shrink-0 rounded-sm" style={{ backgroundColor: tag.color }} aria-hidden="true" />}
                      <span className="truncate">{tag?.label ?? "Other workspace"}</span>
                    </span>
                  )}
                  {workbenchVisible.agent && h.kind !== "command" && !isFileHit(h) && !h.workspace && (
                    <button
                      type="button"
                      tabIndex={-1}
                      aria-label={`Pin ${h.title} to agent context`}
                      title="Pin to agent context (Ctrl+Enter)"
                      onClick={(e) => {
                        e.stopPropagation();
                        pinHit(h);
                      }}
                      className="shrink-0 rounded p-0.5 text-faint hover:bg-hover hover:text-fg"
                    >
                      <PinIcon />
                    </button>
                  )}
                  {sc && <kbd className="shrink-0 font-mono text-2xs text-dim">{formatShortcut(sc)}</kbd>}
                </div>
              </li>
            );
          })}
        </ul>
        <div className="flex gap-3 border-t border-line px-3.5 py-1.5 font-mono text-2xs text-faint">
          <span>{"\u2191\u2193"} navigate</span>
          <span>{"\u21B5"} open</span>
          {workbenchVisible.agent && <span>{formatShortcut("Ctrl")}{"↵"} pin to agent</span>}
          <span>esc close</span>
          {!quickMode && <span className="ml-auto tabular-nums">{hits.length} results</span>}
        </div>
      </div>
    </div>
  );
}
