import { useVirtualizer } from "@tanstack/react-virtual";
import { useMemo, useRef } from "react";
import type { PlannerTask } from "../../bindings/PlannerTask";
import type { TaskBucket } from "../../bindings/TaskBucket";
import type { TaskGroup } from "../../bindings/TaskGroup";
import { GROUP_LABEL } from "../../lib/planner/groups";
import { TaskRow } from "./TaskRow";
import { mono } from "./ui";

export const ROW_H = 32;
export const HEAD_H = 26;
/** Below this many rows a plain list is cheaper than a virtualizer. */
export const VIRTUALIZE_OVER = 100;

type Row = { kind: "head"; group: TaskGroup; count: number } | { kind: "task"; group: TaskGroup; task: PlannerTask };
const keyOf = (t: PlannerTask) => `${t.workspace}:${t.id}`;

export function flatten(buckets: readonly TaskBucket[]): Row[] {
  return buckets.flatMap((b) => (b.tasks.length === 0 ? [] : [{ kind: "head", group: b.group, count: b.tasks.length } as Row, ...b.tasks.map((task): Row => ({ kind: "task", group: b.group, task }))]));
}

interface Props {
  buckets: readonly TaskBucket[];
  today: string;
  onToggle: (t: PlannerTask) => void;
  onOpen: (t: PlannerTask) => void;
  activeKey?: string | null;
  /** Always virtualize (Tasks pane); otherwise only past `VIRTUALIZE_OVER` rows. */
  alwaysVirtual?: boolean;
}

/** Urgency-grouped task list: group headers + dense rows, virtualized when long. */
export function TaskGroups({ buckets, today, onToggle, onOpen, activeKey, alwaysVirtual }: Props) {
  const rows = useMemo(() => flatten(buckets), [buckets]);
  const virtual = alwaysVirtual || rows.length > VIRTUALIZE_OVER;
  const scroller = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({
    count: virtual ? rows.length : 0,
    getScrollElement: () => scroller.current,
    estimateSize: (i) => (rows[i]?.kind === "head" ? HEAD_H : ROW_H),
    overscan: 12,
    initialRect: { width: 800, height: 600 },
  });

  const render = (row: Row) =>
    row.kind === "head" ? (
      <div role="presentation" className={`flex h-full items-end gap-2 px-4 pb-0.5 text-xs ${row.group === "overdue" ? "text-err" : "text-dim"}`}>
        <span className="font-medium">{GROUP_LABEL[row.group]}</span>
        <span className={`${mono} text-faint`}>{row.count}</span>
      </div>
    ) : (
      <TaskRow task={row.task} today={today} hideDue={row.group === "today" || row.group === "tomorrow"} active={activeKey === keyOf(row.task)} onToggle={onToggle} onOpen={onOpen} />
    );

  return (
    <div ref={scroller} role="list" aria-label="Tasks" className="min-h-0 flex-1 overflow-auto">
      {virtual ? (
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {v.getVirtualItems().map((vi) => {
            const row = rows[vi.index];
            if (!row) return null;
            return (
              <div key={vi.index} role="listitem" style={{ position: "absolute", top: 0, left: 0, width: "100%", height: vi.size, transform: `translateY(${vi.start}px)` }}>
                {render(row)}
              </div>
            );
          })}
        </div>
      ) : (
        rows.map((row, i) => (
          <div key={i} role="listitem" style={{ height: row.kind === "head" ? HEAD_H : ROW_H }}>{render(row)}</div>
        ))
      )}
    </div>
  );
}
