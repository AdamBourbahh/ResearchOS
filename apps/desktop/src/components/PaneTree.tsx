import { Group, Panel, Separator } from "react-resizable-panels";
import { lazy, Suspense } from "react";
import { leaves, PLANNER_KINDS, type PaneLeaf, type PaneNode, type PlannerKind } from "../lib/paneTree";
import { emitApp } from "../lib/bus";
import { nameOf } from "../lib/files/path";
import { formatShortcut } from "../keymap";
import { runCommand } from "../actions";
import { useDocStatus } from "../stores/docStatus";
import { usePanes } from "../stores/panes";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { Backlinks } from "./Backlinks";
import { useAgentContext } from "../stores/agentContext";
import { workbenchVisible } from "../lib/workbenchVisibility";
import { BacklinksIcon, BookIcon, CloseIcon, FitIcon, PinIcon, PlusIcon, SearchIcon } from "./Icons";

const NoteEditor = lazy(() => import("./NoteEditor"));
const NoteReader = lazy(() => import("./NoteReader"));
const GraphPane = lazy(() => import("./GraphPane"));
const LabPane = lazy(() => import("./lab/LabPane"));
const LiteraturePane = lazy(() => import("./literature/LiteraturePane"));
const AgentPane = lazy(() => import("./agent/AgentPane"));
const StudyPane = lazy(() => import("./study/StudyPane"));
const DataPane = lazy(() => import("./data/DataPane"));
const CliPane = lazy(() => import("./agent/CliPane"));
const TodayPane = lazy(() => import("./planner/TodayPane"));
const TasksPane = lazy(() => import("./planner/TasksPane"));
const SchedulePane = lazy(() => import("./planner/SchedulePane"));
const FocusPane = lazy(() => import("./planner/FocusPane"));
const GradesPane = lazy(() => import("./planner/GradesPane"));
const SettingsPane = lazy(() => import("./planner/SettingsPane"));
const SubjectsPane = lazy(() => import("./planner/SubjectsPane"));

const FilesPane = lazy(() => import("./files/FilesPane"));
const FileViewer = lazy(() => import("./files/FileViewer"));
const InboxPane = lazy(() => import("./inbox/InboxPane"));

const PLANNER_TITLE: Record<PlannerKind, string> = { today: "Today", tasks: "Tasks", schedule: "Schedule", focus: "Focus", grades: "Grades", subjects: "Subjects", settings: "Settings", files: "Files", inbox: "Inbox" };
const isPlanner = (kind: string | undefined): kind is PlannerKind => PLANNER_KINDS.some((k) => k === kind);

export function PaneTree() {
  const root = usePanes((s) => s.root);
  return (
    <div className="h-full min-h-0 min-w-0">
      <NodeView node={root} />
    </div>
  );
}

function NodeView({ node }: { node: PaneNode }) {
  if (node.type === "leaf") return <PaneView leaf={node} />;
  const row = node.dir === "row";
  return (
    <Group id={node.id} orientation={row ? "horizontal" : "vertical"} className="h-full w-full">
      <Panel id={`${node.id}-a`} minSize="12%" defaultSize="50%">
        <NodeView node={node.a} />
      </Panel>
      <Separator
        className={`relative shrink-0 bg-line transition-colors hover:bg-accent data-[separator=active]:bg-accent ${row ? "w-px after:absolute after:inset-y-0 after:-left-1 after:-right-1" : "h-px after:absolute after:inset-x-0 after:-bottom-1 after:-top-1"}`}
      />
      <Panel id={`${node.id}-b`} minSize="12%" defaultSize="50%">
        <NodeView node={node.b} />
      </Panel>
    </Group>
  );
}

const headBtn = "rounded p-1 text-faint hover:bg-hover hover:text-fg";
const STATUS_LABEL = { clean: "", dirty: "Unsaved", saving: "Saving…", conflict: "Changed on disk", error: "Save failed" } as const;

function PaneView({ leaf }: { leaf: PaneLeaf }) {
  const focused = usePanes((s) => s.focusedId === leaf.id);
  const multi = usePanes((s) => leaves(s.root).length > 1);
  const content = leaf.content;
  const noteId = content?.kind === "note" ? content.id : null;
  const note = usePanes((s) => (noteId ? s.contents[noteId] : undefined));
  const error = usePanes((s) => (noteId ? s.failed[noteId] : undefined));
  const graphNote = usePanes((s) => (content?.kind === "graph" && content.scope.type === "local" ? s.contents[content.scope.note] : undefined));
  const status = useDocStatus((s) => s.byLeaf[leaf.id] ?? "clean");
  const backlinks = useUi((s) => s.backlinksOpen);
  const reading = useUi((s) => !!s.reading[leaf.id]);
  const focus = usePanes((s) => s.focus);
  const close = usePanes((s) => s.close);

  const planner = content && isPlanner(content.kind) ? content.kind : null;
  const title =
    planner ? PLANNER_TITLE[planner] : content?.kind === "file" ? nameOf(content.path) : content?.kind === "data" ? "Data" : content?.kind === "study" ? "Study" : content?.kind === "agent" ? "Agent Hub" : content?.kind === "cli" ? "CLI agent" : content?.kind === "literature" ? "Literature" : content?.kind === "lab" ? "Lab" : content?.kind === "graph"
      ? content.scope.type === "local"
        ? `Graph · ${graphNote?.title ?? content.scope.note}`
        : content.scope.type === "library" ? "Graph · Library" : "Graph"
      : (note?.title ?? (noteId ? "Loading…" : "Empty"));

  return (
    <section
      aria-label={planner ? `Pane: ${PLANNER_TITLE[planner].toLowerCase()}` : content?.kind === "file" ? `Pane: ${nameOf(content.path)}` : content?.kind === "data" ? "Pane: data" : content?.kind === "study" ? "Pane: study" : content?.kind === "agent" ? "Pane: agent hub" : content?.kind === "cli" ? "Pane: CLI agent" : content?.kind === "literature" ? "Pane: literature" : content?.kind === "lab" ? "Pane: lab" : content?.kind === "graph" ? "Pane: graph" : note ? `Pane: ${note.title}` : "Empty pane"}
      data-focused={focused}
      onMouseDownCapture={() => focus(leaf.id)}
      onFocusCapture={() => focus(leaf.id)}
      className="relative flex h-full min-h-0 min-w-0 flex-col bg-surface"
    >
      <header className="flex h-7 shrink-0 items-center gap-2 border-b border-line px-3 text-sm">
        {(leaf.back?.length ?? 0) > 0 && (
          <button type="button" aria-label="Go back" title={`Back (${formatShortcut("Alt+ArrowLeft")})`}
            className={`${headBtn} -ml-1.5`} onClick={() => usePanes.getState().back(leaf.id)}>←</button>
        )}
        <span className={`truncate ${focused ? "text-fg" : "text-dim"}`}>{title}</span>
        {note && <span className="truncate font-mono text-2xs text-faint">{note.path}</span>}
        {noteId && status !== "clean" && (
          <span
            className={`shrink-0 font-mono text-2xs ${status === "conflict" || status === "error" ? "text-warn" : "text-faint"}`}
            aria-live="polite"
          >
            {STATUS_LABEL[status]}
          </span>
        )}
        <div className="ml-auto flex shrink-0 items-center gap-0.5">
          {content?.kind === "graph" && (
            <>
              {content.scope.type === "local" && <DepthControl leafId={leaf.id} note={content.scope.note} depth={content.scope.depth} />}
              <button type="button" aria-label="Fit graph to view" title="Fit to view (F)" className={headBtn} onClick={() => emitApp({ type: "graph-fit", leafId: leaf.id })}>
                <FitIcon />
              </button>
            </>
          )}
          {note && (
            <button
              type="button"
              aria-label="Toggle reading view"
              aria-pressed={reading}
              title={`${reading ? "Edit" : "Reading view"} (${formatShortcut("Ctrl+Shift+M")})`}
              className={`${headBtn} ${reading ? "text-accent" : ""}`}
              onClick={() => useUi.getState().toggleReading(leaf.id)}
            >
              <BookIcon />
            </button>
          )}
          {note && workbenchVisible.agent && (
            <button
              type="button"
              aria-label="Pin note to agent context"
              title="Pin to agent context"
              className={headBtn}
              onClick={() => useAgentContext.getState().pin({ target: { type: "note", id: note.id }, label: note.title, estTokens: 0 })}
            >
              <PinIcon />
            </button>
          )}
          {note && (
            <button
              type="button"
              aria-label="Toggle backlinks"
              aria-pressed={backlinks}
              title={`Backlinks (${formatShortcut("Ctrl+Shift+B")})`}
              className={`${headBtn} ${backlinks ? "text-accent" : ""}`}
              onClick={() => runCommand("pane.toggleBacklinks")}
            >
              <BacklinksIcon />
            </button>
          )}
          {multi && (
            <button type="button" aria-label="Close pane" title="Close pane" onClick={() => close(leaf.id)} className={headBtn}>
              <CloseIcon />
            </button>
          )}
        </div>
      </header>
      <div className="min-h-0 flex-1 overflow-hidden">
        {content?.kind === "today" ? (
          <Suspense fallback={<Loading />}><TodayPane /></Suspense>
        ) : content?.kind === "tasks" ? (
          <Suspense fallback={<Loading />}><TasksPane /></Suspense>
        ) : content?.kind === "schedule" ? (
          <Suspense fallback={<Loading />}><SchedulePane /></Suspense>
        ) : content?.kind === "focus" ? (
          <Suspense fallback={<Loading />}><FocusPane /></Suspense>
        ) : content?.kind === "grades" ? (
          <Suspense fallback={<Loading />}><GradesPane /></Suspense>
        ) : content?.kind === "subjects" ? (
          <Suspense fallback={<Loading />}><SubjectsPane /></Suspense>
        ) : content?.kind === "settings" ? (
          <Suspense fallback={<Loading />}><SettingsPane /></Suspense>
        ) : content?.kind === "files" ? (
          <Suspense fallback={<Loading />}><FilesPane /></Suspense>
        ) : content?.kind === "inbox" ? (
          <Suspense fallback={<Loading />}><InboxPane /></Suspense>
        ) : content?.kind === "file" ? (
          <Suspense fallback={<Loading />}><FileViewer key={`${content.path}#${content.page ?? 1}`} path={content.path} fileKind={content.fileKind} page={content.page} /></Suspense>
        ) : content?.kind === "data" ? (
          <Suspense fallback={<Loading />}><DataPane tab={content.tab} leafId={leaf.id} /></Suspense>
        ) : content?.kind === "study" ? (
          <Suspense fallback={<Loading />}><StudyPane tab={content.tab} leafId={leaf.id} /></Suspense>
        ) : content?.kind === "agent" ? (
          <Suspense fallback={<Loading />}><AgentPane /></Suspense>
        ) : content?.kind === "cli" ? (
          <Suspense fallback={<Loading />}><CliPane templateId={content.templateId} /></Suspense>
        ) : content?.kind === "literature" ? (
          <Suspense fallback={<Loading />}><LiteraturePane view={content.view} /></Suspense>
        ) : content?.kind === "lab" ? (
          <Suspense fallback={<Loading />}><LabPane tab={content.tab} selected={content.selected} /></Suspense>
        ) : content?.kind === "graph" ? (
          <Suspense fallback={<Loading />}>
            <GraphPane key={leaf.id} leafId={leaf.id} scope={content.scope} />
          </Suspense>
        ) : note ? (
          <Suspense fallback={<Loading />}>
            {reading
              ? <NoteReader key={`${leaf.id}:${note.id}`} leafId={leaf.id} note={note} />
              : <NoteEditor key={`${leaf.id}:${note.id}`} leafId={leaf.id} content={note} />}
          </Suspense>
        ) : error ? (
          <p className="px-4 py-3 text-sm text-err">{error}</p>
        ) : noteId ? (
          <Loading />
        ) : (
          <EmptyPane compact={multi} onChoose={(command) => {
            focus(leaf.id);
            runCommand(command);
          }} />
        )}
      </div>
      {note && backlinks && <Backlinks noteId={note.id} title={note.title} />}
      <div aria-hidden="true" className={`pointer-events-none absolute inset-0 border ${focused && multi ? "border-accent" : "border-transparent"}`} />
    </section>
  );
}

function EmptyPane({ compact, onChoose }: { compact: boolean; onChoose: (command: string) => void }) {
  const name = useWorkspace((s) => s.current?.config.name);
  const shortcut = "shrink-0 rounded border border-line-strong px-1.5 py-0.5 font-mono text-2xs text-dim";
  const action = "flex min-w-0 items-center gap-2.5 rounded-md border border-line-strong bg-surface px-3 py-2.5 text-left text-sm hover:border-accent hover:bg-hover";
  return (
    <div className="h-full overflow-auto px-4 py-[min(9vh,6rem)] sm:px-7">
      <div className="mx-auto max-w-[26rem]">
        <h2 className={`mb-4 truncate font-semibold tracking-tight ${compact ? "text-lg" : "text-[1.65rem]"}`}>
          {compact ? "Open something here" : name ?? "Workspace"}
        </h2>
        <div className="grid gap-2">
          <button type="button" className={action} onClick={() => onChoose("note.new")}>
            <span className="shrink-0 text-accent"><PlusIcon /></span>
            <span className="min-w-0 flex-1 truncate font-medium">Create a note</span>
            {!compact && <kbd className={shortcut}>{formatShortcut("Ctrl+N")}</kbd>}
          </button>
          <button type="button" className={action} onClick={() => onChoose("palette.open")}>
            <span className="shrink-0 text-accent"><SearchIcon /></span>
            <span className="min-w-0 flex-1 truncate font-medium">Search workspace</span>
            {!compact && <kbd className={shortcut}>{formatShortcut("Ctrl+K")}</kbd>}
          </button>
        </div>
        {!compact && <button type="button" className="mt-3 flex items-center gap-2 rounded px-1.5 py-1 text-sm text-dim hover:text-accent" onClick={() => onChoose("literature.import")}>
          <BookIcon /> Import a paper
        </button>}
      </div>
    </div>
  );
}

function Loading() {
  return <p className="px-4 py-3 text-sm text-faint">Loading{"…"}</p>;
}

function DepthControl({ leafId, note, depth }: { leafId: string; note: string; depth: number }) {
  return (
    <div role="radiogroup" aria-label="Graph depth" className="mr-1 flex items-center gap-1 font-mono text-2xs text-faint">
      <span>depth</span>
      {[1, 2, 3].map((d) => (
        <button
          key={d}
          type="button"
          role="radio"
          aria-checked={d === depth}
          onClick={() => usePanes.getState().setGraphScope(leafId, { type: "local", note, depth: d })}
          className={`size-5 rounded tabular-nums ${d === depth ? "bg-accent-dim text-fg" : "hover:bg-hover hover:text-fg"}`}
        >
          {d}
        </button>
      ))}
    </div>
  );
}
