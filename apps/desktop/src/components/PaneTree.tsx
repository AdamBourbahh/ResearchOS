import { Group, Panel, Separator } from "react-resizable-panels";
import { leaves, type PaneLeaf, type PaneNode } from "../lib/paneTree";
import { formatShortcut } from "../keymap";
import { usePanes } from "../stores/panes";
import { CloseIcon } from "./Icons";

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

function PaneView({ leaf }: { leaf: PaneLeaf }) {
  const focused = usePanes((s) => s.focusedId === leaf.id);
  const multi = usePanes((s) => leaves(s.root).length > 1);
  const content = usePanes((s) => (leaf.noteId ? s.contents[leaf.noteId] : undefined));
  const error = usePanes((s) => (leaf.noteId ? s.failed[leaf.noteId] : undefined));
  const focus = usePanes((s) => s.focus);
  const close = usePanes((s) => s.close);

  return (
    <section
      aria-label={content ? `Pane: ${content.title}` : "Empty pane"}
      data-focused={focused}
      onMouseDownCapture={() => focus(leaf.id)}
      onFocusCapture={() => focus(leaf.id)}
      className="relative flex h-full min-h-0 min-w-0 flex-col bg-surface"
    >
      <header className="flex h-7 shrink-0 items-center gap-2 border-b border-line px-3 text-sm">
        <span className={`truncate ${focused ? "text-fg" : "text-dim"}`}>{content?.title ?? (leaf.noteId ? "Loading\u2026" : "Empty")}</span>
        {content && <span className="truncate font-mono text-2xs text-faint">{content.path}</span>}
        {multi && (
          <button type="button" aria-label="Close pane" title="Close pane" onClick={() => close(leaf.id)} className="ml-auto rounded p-1 text-faint hover:bg-hover hover:text-fg">
            <CloseIcon />
          </button>
        )}
      </header>
      <div className="min-h-0 flex-1 overflow-auto">
        {content ? (
          <pre className="m-0 whitespace-pre-wrap break-words px-4 py-3 font-mono text-sm leading-relaxed">{content.text}</pre>
        ) : error ? (
          <p className="px-4 py-3 text-sm text-err">{error}</p>
        ) : leaf.noteId ? (
          <p className="px-4 py-3 text-sm text-faint">Loading{"\u2026"}</p>
        ) : (
          <div className="flex h-full flex-col items-center justify-center gap-1.5 text-center text-sm text-faint">
            <p>Nothing open in this pane.</p>
            <p>
              Pick a note in the sidebar or press <kbd className="rounded border border-line-strong px-1 font-mono text-2xs text-dim">{formatShortcut("Ctrl+K")}</kbd>
            </p>
          </div>
        )}
      </div>
      <div aria-hidden="true" className={`pointer-events-none absolute inset-0 border ${focused && multi ? "border-accent" : "border-transparent"}`} />
    </section>
  );
}