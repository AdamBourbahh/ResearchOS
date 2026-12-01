import { runCommand } from "../../actions";
import { clock } from "../../lib/planner/dates";
import { PHASE_LABEL, remaining } from "../../lib/planner/pomodoro";
import { useNow } from "../../lib/useNow";
import { leaves } from "../../lib/paneTree";
import { useFocus } from "../../stores/focus";
import { usePanes } from "../../stores/panes";

/** Status-bar timer shown while a phase runs or is paused and the Focus pane is not on screen. */
export function FocusPill() {
  const st = useFocus((s) => s.state);
  const visible = usePanes((s) => leaves(s.root).some((l) => l.content?.kind === "focus"));
  const active = st.status !== "idle" && !visible;
  const now = useNow(active && st.status === "running" ? 1000 : 60_000);
  if (!active) return null;
  return (
    <button type="button" onClick={() => runCommand("planner.focus")} title="Open the focus timer"
      className="flex items-center gap-1.5 rounded px-1.5 text-fg hover:bg-hover">
      <span className={`size-1.5 rounded-full ${st.phase === "focus" ? "bg-accent" : "bg-ok"} ${st.status === "running" ? "" : "opacity-40"}`} aria-hidden="true" />
      <span>{PHASE_LABEL[st.phase]}</span>
      <span aria-label="Time remaining">{clock(remaining(st, now))}</span>
      {st.status === "paused" && <span className="text-faint">paused</span>}
    </button>
  );
}
