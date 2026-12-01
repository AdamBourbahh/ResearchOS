import type { TaskGroup } from "../../bindings/TaskGroup";

export const GROUP_LABEL: Record<TaskGroup, string> = {
  overdue: "Overdue", today: "Today", tomorrow: "Tomorrow", next7Days: "Next 7 days", later: "Later", noDate: "No date",
};
