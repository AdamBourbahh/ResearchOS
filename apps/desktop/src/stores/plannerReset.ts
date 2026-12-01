import { useGrades } from "./grades";
import { useSchedule } from "./schedule";
import { useSubjects } from "./subjects";
import { useTasks } from "./tasks";
import { useToday } from "./today";

/** Drop planner data of the previous workspace so panes never flash stale rows. */
export function resetPlannerStores(): void {
  useSubjects.getState().reset();
  useToday.setState({ view: null, error: null });
  useTasks.setState({ buckets: [], editing: null, creating: false });
  useGrades.setState({ grades: [], summaries: [], selected: null });
  useSchedule.setState({ occurrences: [] });
}
