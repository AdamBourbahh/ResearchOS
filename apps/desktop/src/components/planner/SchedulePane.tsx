import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import type { BlockOccurrence } from "../../bindings/BlockOccurrence";
import type { ScheduleBlock } from "../../bindings/ScheduleBlock";
import type { Subject } from "../../bindings/Subject";
import { WEEKDAYS, addDays, dayLabel, fromMinutes, parseYmd, toMinutes, weekLabel, ymd } from "../../lib/planner/dates";
import {
  applySlot, assignLanes, deltaMin, hourRange, minToPx, moveSlot, pxToMin, resizeSlot, slotAt, slotOf, type Slot,
} from "../../lib/planner/scheduleMath";
import { subjectColor } from "../../lib/planner/subjects";
import { useNow } from "../../lib/useNow";
import { useSchedule } from "../../stores/schedule";
import { useSubjects } from "../../stores/subjects";
import { useWorkspace } from "../../stores/workspace";
import { ChevronLeftIcon, ChevronRightIcon, PlusIcon } from "../Icons";
import { BlockDialog } from "./BlockDialog";
import { Empty, PaneBar, SubjectChip, WorkspaceBadge, btn, mono } from "./ui";

export const PX_PER_MIN = 0.9;
export const AGENDA_BELOW_PX = 900;
const DRAG_THRESHOLD_PX = 4;
const GUTTER = "3rem";

const keyOf = (o: BlockOccurrence) => `${o.workspace}:${o.block.id}`;
const titleOf = (b: ScheduleBlock) => b.title ?? b.subject ?? (b.kind === "class" ? "Class" : "Activity");

interface Drag { key: string; mode: "move" | "start" | "end"; x: number; y: number; base: Slot; slot: Slot; moved: boolean }
interface Editing { workspace: string; block: ScheduleBlock; existing: boolean }

function useWidth(ref: React.RefObject<HTMLElement | null>): number {
  const [w, setW] = useState(() => ref.current?.clientWidth || 1200);
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(([e]) => e && setW(e.contentRect.width));
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return w;
}

export default function SchedulePane() {
  const weekStart = useSchedule((s) => s.weekStart);
  const occurrences = useSchedule((s) => s.occurrences);
  const loading = useSchedule((s) => s.loading);
  const subjects = useSubjects((s) => s.subjects);
  const activeWs = useWorkspace((s) => s.current?.id ?? "");
  const [editing, setEditing] = useState<Editing | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const narrow = useWidth(root) < AGENDA_BELOW_PX;

  useEffect(() => {
    void useSchedule.getState().load();
    void useSubjects.getState().load();
  }, []);

  const range = useMemo(() => hourRange(occurrences.map((o) => o.block)), [occurrences]);
  const newBlock = (day: number, startMin: number): void => {
    const slot = slotAt(day, startMin);
    setEditing({
      workspace: activeWs, existing: false,
      block: { id: "", subject: null, kind: "class", title: null, room: null, day, start: fromMinutes(slot.start), end: fromMinutes(slot.end), from: null, until: null, component: null, task: null },
    });
  };
  const edit = (o: BlockOccurrence) => setEditing({ workspace: o.workspace, block: o.block, existing: true });

  return (
    <div ref={root} className="flex h-full min-h-0 flex-col">
      <PaneBar label="Week navigation">
        <button type="button" aria-label="Previous week" title="Previous week" className={btn} onClick={() => useSchedule.getState().shiftWeek(-1)}><ChevronLeftIcon /></button>
        <button type="button" aria-label="Next week" title="Next week" className={btn} onClick={() => useSchedule.getState().shiftWeek(1)}><ChevronRightIcon /></button>
        <button type="button" className={btn} onClick={() => useSchedule.getState().goToday()}>This week</button>
        <h2 className={`${mono} text-base font-semibold`} aria-live="polite">{weekLabel(weekStart)}</h2>
        {loading && <span className="text-xs text-faint">Loading{"…"}</span>}
        <button type="button" className={`${btn} ml-auto flex items-center gap-1`} onClick={() => newBlock(1, 9 * 60)}><PlusIcon /> New block</button>
      </PaneBar>
      {narrow ? (
        <Agenda weekStart={weekStart} occurrences={occurrences} onOpen={edit} />
      ) : (
        <WeekGrid weekStart={weekStart} occurrences={occurrences} subjects={subjects} startHour={range.startHour} endHour={range.endHour} onCreate={newBlock} onOpen={edit} />
      )}
      {editing && (
        <BlockDialog block={editing.block} existing={editing.existing} onClose={() => setEditing(null)}
          onSave={(b) => useSchedule.getState().edit(editing.workspace, b)}
          onDelete={() => useSchedule.getState().remove(editing.workspace, editing.block.id)} />
      )}
    </div>
  );
}

interface GridProps {
  weekStart: string;
  occurrences: BlockOccurrence[];
  subjects: Subject[];
  startHour: number;
  endHour: number;
  onCreate: (day: number, startMin: number) => void;
  onOpen: (o: BlockOccurrence) => void;
}

function WeekGrid({ weekStart, occurrences, subjects, startHour, endHour, onCreate, onOpen }: GridProps) {
  const originMin = startHour * 60;
  const height = (endHour - startHour) * 60 * PX_PER_MIN;
  const [drag, setDrag] = useState<Drag | null>(null);
  const dragRef = useRef<Drag | null>(null);
  const cols = useRef<HTMLDivElement>(null);
  const now = useNow(30_000);
  const today = ymd(new Date(now));
  const days = Array.from({ length: 7 }, (_, i) => addDays(weekStart, i));
  const nowMin = new Date(now).getHours() * 60 + new Date(now).getMinutes();

  const setBoth = (d: Drag | null) => {
    dragRef.current = d;
    setDrag(d);
  };

  const byDay = useMemo(() => {
    const items = occurrences.map((occ) => {
      const s = drag && drag.key === keyOf(occ) ? drag.slot : slotOf(occ.block);
      return { occ, day: s.day, start: s.start, end: s.end };
    });
    return Array.from({ length: 7 }, (_, i) => assignLanes(items.filter((x) => x.day === i + 1)));
  }, [occurrences, drag]);

  const begin = (e: PointerEvent<HTMLElement>, occ: BlockOccurrence, mode: Drag["mode"]) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    // Capture on the stable column container: a block is re-mounted under another day column
    // as soon as the drag crosses a day boundary, which would drop a capture held by the block.
    cols.current?.setPointerCapture?.(e.pointerId);
    const base = slotOf(occ.block);
    setBoth({ key: keyOf(occ), mode, x: e.clientX, y: e.clientY, base, slot: base, moved: false });
  };
  const move = (e: PointerEvent<HTMLElement>) => {
    const d = dragRef.current;
    if (!d) return;
    const dx = e.clientX - d.x;
    const dy = e.clientY - d.y;
    const moved = d.moved || Math.hypot(dx, dy) > DRAG_THRESHOLD_PX;
    if (!moved) return;
    const colW = (cols.current?.getBoundingClientRect().width || 700) / 7;
    const dMin = deltaMin(dy, PX_PER_MIN);
    const slot = d.mode === "move" ? moveSlot(d.base, dMin, Math.round(dx / colW)) : resizeSlot(d.base, d.mode, dMin);
    setBoth({ ...d, slot, moved: true });
  };
  const end = (e: PointerEvent<HTMLElement>) => {
    const d = dragRef.current;
    setBoth(null);
    cols.current?.releasePointerCapture?.(e.pointerId);
    if (!d) return;
    const occ = occurrences.find((o) => keyOf(o) === d.key);
    if (!occ) return;
    if (!d.moved) return onOpen(occ);
    const changed = d.slot.day !== d.base.day || d.slot.start !== d.base.start || d.slot.end !== d.base.end;
    if (changed) void useSchedule.getState().edit(occ.workspace, applySlot(occ.block, d.slot));
  };
  const onKey = (e: KeyboardEvent<HTMLElement>, occ: BlockOccurrence) => {
    if (e.key === "Enter") {
      e.preventDefault();
      return onOpen(occ);
    }
    if (!e.altKey) return;
    const base = slotOf(occ.block);
    const step = e.key === "ArrowUp" ? -5 : e.key === "ArrowDown" ? 5 : 0;
    const dDays = e.key === "ArrowLeft" ? -1 : e.key === "ArrowRight" ? 1 : 0;
    if (!step && !dDays) return;
    e.preventDefault();
    const slot = e.shiftKey ? resizeSlot(base, "end", step) : moveSlot(base, step, dDays);
    void useSchedule.getState().edit(occ.workspace, applySlot(occ.block, slot));
  };

  const hours = Array.from({ length: endHour - startHour + 1 }, (_, i) => startHour + i);
  const showNow = days.includes(today) && nowMin >= originMin && nowMin <= endHour * 60;

  return (
    <div className="min-h-0 flex-1 overflow-auto" aria-label="Week grid" role="region">
      <div className="min-w-[44rem]">
        <div className="sticky top-0 z-20 grid border-b border-line bg-surface" style={{ gridTemplateColumns: `${GUTTER} repeat(7, minmax(0, 1fr))` }}>
          <div />
          {days.map((d, i) => (
            <div key={d} className={`px-2 py-1 text-xs ${d === today ? "text-accent" : "text-dim"}`} aria-current={d === today ? "date" : undefined}>
              <span className="font-medium">{WEEKDAYS[i]}</span> <span className={mono}>{parseYmd(d).getDate()}</span>
            </div>
          ))}
        </div>
        <div className="relative grid" style={{ gridTemplateColumns: `${GUTTER} repeat(7, minmax(0, 1fr))`, height }}>
          <div className="relative" aria-hidden="true">
            {hours.slice(0, -1).map((h) => (
              <span key={h} className={`${mono} absolute right-1.5 -translate-y-1/2 text-2xs text-faint`} style={{ top: minToPx(h * 60, originMin, PX_PER_MIN) }}>{h > startHour ? `${String(h).padStart(2, "0")}:00` : ""}</span>
            ))}
          </div>
          <div ref={cols} className="relative col-span-7 grid grid-cols-7" onPointerMove={move} onPointerUp={end} onPointerCancel={() => setBoth(null)}>
            {hours.map((h) => (
              <div key={h} aria-hidden="true" className="pointer-events-none absolute inset-x-0 border-t border-line/70" style={{ top: minToPx(h * 60, originMin, PX_PER_MIN) }} />
            ))}
            {days.map((d, i) => (
              <div key={d} data-day={i + 1} role="group" aria-label={dayLabel(d)} title="Click an empty slot to add a block"
                onClick={(e) => {
                  if (e.target !== e.currentTarget) return;
                  const y = e.clientY - e.currentTarget.getBoundingClientRect().top;
                  onCreate(i + 1, pxToMin(y, originMin, PX_PER_MIN));
                }}
                className={`relative border-l border-line/70 ${d === today ? "bg-accent-dim/20" : ""}`}>
                {byDay[i]?.map(({ occ, start, end: endMin, lane, lanes }) => {
                  const color = subjectColor(occ.block.subject, subjects);
                  const k = keyOf(occ);
                  const active = drag?.key === k && drag.moved;
                  return (
                    <div key={k + occ.date} data-block={occ.block.id} role="button" tabIndex={0}
                      aria-label={`${titleOf(occ.block)}, ${fromMinutes(start)} to ${fromMinutes(endMin)}. Enter to edit, Alt+arrows to move`}
                      onPointerDown={(e) => begin(e, occ, "move")} onKeyDown={(e) => onKey(e, occ)}
                      className={`absolute z-10 touch-none overflow-hidden rounded-[3px] border border-l-[3px] px-1.5 py-0.5 text-xs leading-tight ${active ? "cursor-grabbing shadow-lg" : "cursor-grab"}`}
                      style={{
                        top: minToPx(start, originMin, PX_PER_MIN), height: Math.max(14, (endMin - start) * PX_PER_MIN - 1),
                        left: `calc(${(lane / lanes) * 100}% + 2px)`, width: `calc(${100 / lanes}% - 4px)`,
                        borderColor: color ?? undefined, backgroundColor: `color-mix(in srgb, ${color ?? "var(--color-faint)"} 24%, var(--color-raised))`,
                      }}>
                      <div className="truncate font-medium">{titleOf(occ.block)}</div>
                      <div className={`${mono} truncate text-2xs text-dim`}>{fromMinutes(start)}{"–"}{fromMinutes(endMin)}{occ.block.room ? ` ${occ.block.room}` : ""}</div>
                      <span aria-hidden="true" data-handle="start" onPointerDown={(e) => begin(e, occ, "start")} className="absolute inset-x-0 top-0 h-1.5 cursor-ns-resize" />
                      <span aria-hidden="true" data-handle="end" onPointerDown={(e) => begin(e, occ, "end")} className="absolute inset-x-0 bottom-0 h-1.5 cursor-ns-resize" />
                    </div>
                  );
                })}
              </div>
            ))}
            {showNow && (
              <div aria-hidden="true" data-testid="now-line" className="pointer-events-none absolute inset-x-0 z-20 border-t border-err" style={{ top: minToPx(nowMin, originMin, PX_PER_MIN) }}>
                <span className="absolute -left-1 -top-[3px] size-1.5 rounded-full bg-err" />
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

/** Narrow panes: a plain day-by-day list. */
function Agenda({ weekStart, occurrences, onOpen }: { weekStart: string; occurrences: BlockOccurrence[]; onOpen: (o: BlockOccurrence) => void }) {
  const days = Array.from({ length: 7 }, (_, i) => addDays(weekStart, i));
  const today = ymd(new Date());
  if (occurrences.length === 0) return <Empty title="No blocks this week" hint="Use New block to add a class or activity." />;
  return (
    <div className="min-h-0 flex-1 overflow-auto px-3 py-2" aria-label="Week agenda" role="region">
      {days.map((d, i) => {
        const list = occurrences.filter((o) => o.block.day === i + 1).sort((a, b) => toMinutes(a.block.start) - toMinutes(b.block.start));
        if (!list.length) return null;
        return (
          <section key={d} aria-label={dayLabel(d)} className="mb-3">
            <h3 className={`mb-1 text-xs font-medium ${d === today ? "text-accent" : "text-dim"}`}>{dayLabel(d)}</h3>
            <ul className="grid gap-px">
              {list.map((o) => (
                <li key={keyOf(o) + o.date}>
                  <button type="button" onClick={() => onOpen(o)} className="flex w-full items-baseline gap-2 rounded px-2 py-1 text-left hover:bg-hover">
                    <span className={`${mono} w-[7.5rem] shrink-0 text-xs text-dim`}>{o.block.start}{"–"}{o.block.end}</span>
                    <span className="min-w-0 flex-1 truncate text-base">{titleOf(o.block)}</span>
                    <SubjectChip name={o.block.subject} />
                    {o.block.room && <span className="shrink-0 text-xs text-faint">{o.block.room}</span>}
                    <WorkspaceBadge id={o.workspace} />
                  </button>
                </li>
              ))}
            </ul>
          </section>
        );
      })}
    </div>
  );
}
