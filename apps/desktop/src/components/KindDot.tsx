import type { SearchKind } from "../bindings/SearchKind";
import type { WorkspaceKind } from "../bindings/WorkspaceKind";

const SEARCH: Record<SearchKind, string> = {
  note: "bg-kind-note",
  paper: "bg-kind-paper",
  hypothesis: "bg-kind-hypothesis",
  run: "bg-kind-run",
  sota: "bg-kind-sota",
  command: "bg-kind-command",
};
const WS: Record<WorkspaceKind, string> = {
  research: "bg-kind-ws-research",
  project: "bg-kind-ws-project",
  course: "bg-kind-ws-course",
  general: "bg-kind-ws-general",
};

export function SearchKindDot({ kind }: { kind: SearchKind }) {
  return <span className={`inline-block size-1.5 shrink-0 rounded-full ${SEARCH[kind]}`} aria-hidden="true" />;
}

export function WorkspaceKindBadge({ kind }: { kind: WorkspaceKind }) {
  return (
    <span className="inline-flex items-center gap-1.5 rounded-sm border border-line px-1.5 py-px text-2xs text-dim">
      <span className={`inline-block size-1.5 rounded-full ${WS[kind]}`} aria-hidden="true" />
      {kind}
    </span>
  );
}