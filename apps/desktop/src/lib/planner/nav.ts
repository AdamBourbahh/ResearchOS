import { workbenchVisible } from "../workbenchVisibility";

export type NavIcon = "today" | "tasks" | "schedule" | "focus" | "grades" | "notes" | "library" | "lab" | "study" | "data" | "graph" | "agents" | "cli" | "settings";
export type NavGroup = "plan" | "work" | "tools" | "system";

export interface NavItem {
  id: string;
  label: string;
  title: string;
  command: string;
  /** Second key of the `g <key>` chord. */
  chord: string;
  icon: NavIcon;
  group: NavGroup;
  /** Pane kinds that mark this entry as current. */
  kinds: readonly string[];
  workbench?: keyof typeof workbenchVisible;
}

/** Rail entries in display order. New areas (Files, Inbox, ...) are appended here, nothing else changes. */
const ALL_ITEMS: readonly NavItem[] = [
  { id: "today", label: "Today", title: "Today: current class, due tasks, focus", command: "planner.today", chord: "h", icon: "today", group: "plan", kinds: ["today"] },
  { id: "tasks", label: "Tasks", title: "Tasks grouped by urgency", command: "planner.tasks", chord: "t", icon: "tasks", group: "plan", kinds: ["tasks"] },
  { id: "schedule", label: "Schedule", title: "Weekly class schedule", command: "planner.schedule", chord: "s", icon: "schedule", group: "plan", kinds: ["schedule"] },
  { id: "focus", label: "Focus", title: "Pomodoro timer and stats", command: "planner.focus", chord: "f", icon: "focus", group: "plan", kinds: ["focus"] },
  { id: "grades", label: "Grades", title: "Grades, averages and needed scores", command: "planner.grades", chord: "g", icon: "grades", group: "plan", kinds: ["grades"] },
  { id: "notes", label: "Notes", title: "Notes sidebar", command: "nav.notes", chord: "n", icon: "notes", group: "work", kinds: ["note"] },
  { id: "library", label: "Library", title: "Paper library and SOTA matrices", command: "literature.library", chord: "l", icon: "library", group: "work", kinds: ["literature"] },
  { id: "lab", label: "Lab", title: "Experiments and hypotheses", command: "lab.runs", chord: "b", icon: "lab", group: "work", kinds: ["lab"], workbench: "lab" },
  { id: "study", label: "Study", title: "Review cards and concepts", command: "study.review", chord: "u", icon: "study", group: "work", kinds: ["study"] },
  { id: "data", label: "Data", title: "CSV sheets and note views", command: "data.sheet", chord: "d", icon: "data", group: "work", kinds: ["data"] },
  { id: "graph", label: "Graph", title: "Knowledge graph", command: "graph.global", chord: "m", icon: "graph", group: "work", kinds: ["graph"] },
  { id: "agents", label: "Agents", title: "Agent Hub", command: "agent.open", chord: "a", icon: "agents", group: "tools", kinds: ["agent"], workbench: "agent" },
  { id: "cli", label: "Terminal", title: "Agent terminal", command: "cli.open", chord: "c", icon: "cli", group: "tools", kinds: ["cli"], workbench: "cli" },
  { id: "settings", label: "Settings", title: "Theme, notifications, import and export", command: "planner.settings", chord: ",", icon: "settings", group: "system", kinds: ["settings"] },
];

export const NAV_ITEMS: readonly NavItem[] = ALL_ITEMS.filter((i) => !i.workbench || workbenchVisible[i.workbench]);

export const NAV_GROUP_ORDER: readonly NavGroup[] = ["plan", "work", "tools", "system"];

/** Second chord key -> command id. */
export const CHORD_MAP: Readonly<Record<string, string>> = Object.fromEntries(NAV_ITEMS.map((i) => [i.chord, i.command]));

export const navItemFor = (kind: string | null): NavItem | undefined => (kind ? NAV_ITEMS.find((i) => i.kinds.includes(kind)) : undefined);
