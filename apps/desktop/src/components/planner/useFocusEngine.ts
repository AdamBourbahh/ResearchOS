import { useEffect } from "react";
import { useFocus } from "../../stores/focus";

/** Drives the pomodoro: completes overdue phases on mount, then ticks while running. */
export function useFocusEngine(): void {
  const running = useFocus((s) => s.state.status === "running");
  useEffect(() => {
    const f = useFocus.getState();
    f.tick();
    void f.loadStats();
  }, []);
  useEffect(() => {
    if (!running) return;
    const tick = () => useFocus.getState().tick();
    const timer = setInterval(tick, 500);
    document.addEventListener("visibilitychange", tick);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", tick);
    };
  }, [running]);
}
