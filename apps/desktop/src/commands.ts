import type { CommandEntry } from "./bindings/CommandEntry";
import type { WorkspaceSummary } from "./bindings/WorkspaceSummary";
import { workbenchVisible } from "./lib/workbenchVisibility";

export interface CommandDef {
  id: string;
  title: string;
  shortcut: string | null;
  keywords: string[];
}

const commandDefinitions: readonly CommandDef[] = [
  { id: "planner.today", title: "Open Today", shortcut: null, keywords: ["today", "agenda", "class", "next", "due", "planner"] },
  { id: "planner.tasks", title: "Open Tasks", shortcut: null, keywords: ["tasks", "todo", "due", "homework", "exam", "assignments"] },
  { id: "planner.schedule", title: "Open Schedule", shortcut: null, keywords: ["schedule", "week", "timetable", "classes", "calendar", "blocks"] },
  { id: "planner.focus", title: "Open Focus timer", shortcut: null, keywords: ["focus", "pomodoro", "timer", "study", "break"] },
  { id: "planner.subjects", title: "Open Subjects (groups, colours)", shortcut: null, keywords: ["subjects", "courses", "groups", "university", "add subject", "classes"] },
  { id: "planner.grades", title: "Open Grades", shortcut: null, keywords: ["grades", "marks", "average", "needed", "score", "subjects"] },
  { id: "planner.settings", title: "Open Settings", shortcut: null, keywords: ["settings", "preferences", "theme", "notifications", "import", "export", "ics", "locked-in"] },
  { id: "planner.quickAdd", title: "Quick add task", shortcut: "Ctrl+Shift+N", keywords: ["task", "add", "new", "todo", "quick", "capture"] },
  { id: "focus.start", title: "Start focus timer", shortcut: null, keywords: ["focus", "pomodoro", "start", "timer", "resume"] },
  { id: "focus.stop", title: "Stop focus timer", shortcut: null, keywords: ["focus", "pomodoro", "stop", "reset", "timer", "end"] },
  { id: "files.open", title: "Open Files", shortcut: null, keywords: ["files", "folders", "browse", "explorer", "tags", "move", "rename", "organize"] },
  { id: "files.duplicates", title: "Find duplicate files", shortcut: null, keywords: ["files", "duplicates", "same", "copies", "hash", "clean", "trash"] },
  { id: "inbox.open", title: "Open Inbox", shortcut: null, keywords: ["inbox", "captured", "triage", "file to", "dropped", "links"] },
  { id: "inbox.capture", title: "Quick capture to Inbox", shortcut: "Ctrl+Shift+I", keywords: ["inbox", "capture", "link", "url", "text", "note", "paste", "add"] },
  { id: "nav.notes", title: "Show notes sidebar", shortcut: null, keywords: ["notes", "sidebar", "files", "tree"] },
  { id: "rail.toggle", title: "Collapse or expand navigation rail", shortcut: "Ctrl+Shift+E", keywords: ["navigation", "rail", "menu", "collapse", "expand", "icons"] },
  { id: "help.shortcuts", title: "Show keyboard shortcuts", shortcut: null, keywords: ["help", "shortcuts", "keys", "chords", "cheatsheet", "?"] },
  { id: "data.sheet", title: "Open CSV spreadsheet", shortcut: null, keywords: ["data", "table", "csv", "spreadsheet", "hoja", "formula"] },
  { id: "data.notes", title: "Open note views", shortcut: null, keywords: ["metadata", "frontmatter", "dataview", "database", "table", "board", "kanban", "calendar", "calendario"] },
  { id: "study.review", title: "Open study review", shortcut: null, keywords: ["study", "cards", "FSRS", "recall", "derivation"] },
  { id: "study.concepts", title: "Open concept map", shortcut: null, keywords: ["study", "concepts", "prerequisites", "mastery", "courses"] },
  { id: "study.export", title: "Export reproducibility capsule", shortcut: null, keywords: ["study", "export", "zip", "git", "latex", "bibtex"] },
  { id: "literature.library", title: "Open paper library", shortcut: null, keywords: ["literature", "library", "paper", "PDF"] },
  { id: "literature.import", title: "Import paper", shortcut: null, keywords: ["arXiv", "DOI", "BibTeX", "PDF", "paper"] },
  { id: "literature.sota", title: "Open SOTA matrices", shortcut: null, keywords: ["table", "SOTA", "matrix", "benchmark"] },
  { id: "literature.citations", title: "Open citation graph", shortcut: null, keywords: ["paper", "citations", "lineage", "references"] },
  { id: "lab.runs", title: "Open experiment ledger", shortcut: null, keywords: ["lab","runs","experiments","chart","diff","latex"] },
  { id: "lab.hypotheses", title: "Open hypothesis registry", shortcut: null, keywords: ["lab","hypotheses","registry","new","create"] },
  { id: "agent.open", title: "Open Agent Hub", shortcut: "Ctrl+Shift+A", keywords: ["agent", "chat", "AI", "assistant", "LLM", "claude", "model"] },
  { id: "agent.newChat", title: "New agent chat", shortcut: null, keywords: ["agent", "chat", "new", "provider", "model", "key"] },
  { id: "agent.pinCurrent", title: "Pin current note/selection to agent context", shortcut: null, keywords: ["agent", "pin", "context", "chip", "attach", "note", "paper"] },
  { id: "agent.ledger", title: "Open agent cost ledger", shortcut: null, keywords: ["agent", "cost", "tokens", "usage", "spend", "cache", "ledger"] },
  { id: "agent.mcp", title: "Open MCP server settings", shortcut: null, keywords: ["agent", "mcp", "tools", "server", "config"] },
  { id: "cli.open", title: "Open CLI agent terminal", shortcut: null, keywords: ["cli", "terminal", "claude code", "codex", "aider", "agent"] },
  { id: "pane.splitRight", title: "Split pane right", shortcut: "Ctrl+\\", keywords: ["split", "pane", "vertical", "side"] },
  { id: "pane.splitDown", title: "Split pane down", shortcut: "Ctrl+Shift+\\", keywords: ["split", "pane", "horizontal", "below"] },
  { id: "pane.close", title: "Close pane", shortcut: "Ctrl+W", keywords: ["close", "pane", "remove"] },
  { id: "pane.focusNext", title: "Focus next pane", shortcut: "Ctrl+]", keywords: ["focus", "pane", "cycle", "next"] },
  { id: "note.toggleReading", title: "Toggle reading view (rendered Markdown)", shortcut: "Ctrl+Shift+M", keywords: ["preview", "render", "markdown", "read", "reading", "view"] },
  { id: "pane.toggleBacklinks", title: "Toggle backlinks panel", shortcut: "Ctrl+Shift+B", keywords: ["backlinks", "links", "mentions", "linked", "unlinked"] },
  { id: "note.new", title: "New note", shortcut: "Ctrl+N", keywords: ["note", "create", "new", "file"] },
  { id: "graph.global", title: "Open global graph", shortcut: "Ctrl+Shift+G", keywords: ["graph", "network", "map", "links", "global"] },
  { id: "graph.library", title: "Open library graph (every subject)", shortcut: null, keywords: ["graph", "library", "subjects", "asignaturas", "all", "workspaces"] },
  { id: "graph.local", title: "Open local graph of current note", shortcut: null, keywords: ["graph", "neighbours", "local", "links", "note"] },
  { id: "editor.toggleVim", title: "Toggle Vim mode in the editor", shortcut: null, keywords: ["vim", "editor", "keybindings", "modal"] },
  { id: "theme.toggle", title: "Toggle light/dark theme", shortcut: null, keywords: ["theme", "dark", "light", "appearance"] },
  { id: "workspace.open", title: "Open workspace\u2026", shortcut: null, keywords: ["workspace", "folder", "open"] },
  { id: "workspace.create", title: "New workspace\u2026", shortcut: null, keywords: ["workspace", "folder", "create", "new"] },
  { id: "workspace.switch", title: "Switch workspace\u2026", shortcut: null, keywords: ["workspace", "recent", "switch"] },
  { id: "sidebar.toggle", title: "Toggle sidebar", shortcut: "Ctrl+B", keywords: ["sidebar", "notes", "hide", "show"] },
  { id: "index.status", title: "Show index status", shortcut: null, keywords: ["index", "status", "files", "notes", "scan"] },
];

export const COMMANDS = commandDefinitions.filter(({ id }) =>
  Object.entries(workbenchVisible).every(([name, visible]) => visible || !id.startsWith(`${name}.`)),
);

export const PALETTE_SHORTCUT = "Ctrl+K";

export function commandEntries(): CommandEntry[] {
  return COMMANDS.map((c) => ({ id: c.id, title: c.title, keywords: c.keywords, shortcut: c.shortcut }));
}

/** Palette commands `subject.open:<workspace id>`, one per workspace linked to a subject. */
export const SUBJECT_OPEN_PREFIX = "subject.open:";

export function subjectCommands(recents: readonly WorkspaceSummary[]): CommandEntry[] {
  return recents
    .filter((w) => w.available && w.subject)
    .map((w) => ({
      id: `${SUBJECT_OPEN_PREFIX}${w.id}`,
      title: `Open subject: ${w.subject}`,
      keywords: ["subject", "asignatura", "workspace", "switch", w.name],
      shortcut: null,
    }));
}

export function shortcutFor(commandId: string): string | null {
  return COMMANDS.find((c) => c.id === commandId)?.shortcut ?? null;
}
