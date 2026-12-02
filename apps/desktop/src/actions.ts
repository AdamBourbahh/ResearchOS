import { SUBJECT_OPEN_PREFIX } from "./commands";
import { PALETTE_COMMAND } from "./keymap";
import { nf } from "./lib/format";
import { pickFolder } from "./ipc/workspace";
import { clock } from "./lib/planner/dates";
import { remaining, PHASE_LABEL } from "./lib/planner/pomodoro";
import { useFiles } from "./stores/files";
import { useFocus } from "./stores/focus";
import { useInbox } from "./stores/inbox";
import { useEditorPrefs } from "./stores/editorPrefs";
import { usePalette } from "./stores/palette";
import { usePanes } from "./stores/panes";
import { leaves, type PlannerKind } from "./lib/paneTree";
import { useAgent } from "./stores/agent";
import { useAgentContext } from "./stores/agentContext";
import { currentChip } from "./lib/pinning";
import { useTheme } from "./stores/theme";
import { notify, reportError } from "./stores/toast";
import { useUi } from "./stores/ui";
import { useWorkspace } from "./stores/workspace";

export async function openWorkspaceDialog(): Promise<void> {
  try {
    const root = await pickFolder();
    if (root) await useWorkspace.getState().open(root);
  } catch (e) {
    reportError(e);
  }
}

/** Every palette command and global shortcut ends up here. */
export function runCommand(id: string): void {
  const hasWorkspace = useWorkspace.getState().current !== null;
  const panes = usePanes.getState();
  if (id.startsWith(SUBJECT_OPEN_PREFIX)) {
    const { recents, current, open } = useWorkspace.getState();
    const target = recents.find((w) => w.id === id.slice(SUBJECT_OPEN_PREFIX.length));
    if (!target) notify("That subject workspace is not available on this device");
    else if (target.id !== current?.id) void open(target.root);
    return;
  }
  switch (id) {
    case PALETTE_COMMAND: {
      const p = usePalette.getState();
      if (p.open) p.hide();
      else p.show();
      break;
    }
    case "planner.today":
    case "planner.tasks":
    case "planner.schedule":
    case "planner.focus":
    case "planner.grades":
    case "planner.subjects":
    case "planner.settings":
      if (hasWorkspace) panes.showPlanner(id.slice("planner.".length) as PlannerKind);
      break;
    case "files.open":
      if (hasWorkspace) panes.showPlanner("files");
      break;
    case "files.duplicates":
      if (hasWorkspace) {
        panes.showPlanner("files");
        void useFiles.getState().showDuplicates();
      }
      break;
    case "inbox.open":
      if (hasWorkspace) panes.showPlanner("inbox");
      break;
    case "inbox.capture":
      useInbox.getState().setCaptureOpen(true);
      break;
    case "planner.quickAdd":
      if (hasWorkspace) usePalette.getState().show("+ ");
      break;
    case "focus.start": {
      if (!hasWorkspace) break;
      const f = useFocus.getState();
      if (f.state.status === "running") notify("The timer is already running");
      else {
        f.start();
        const st = useFocus.getState().state;
        notify(`${PHASE_LABEL[st.phase]} started: ${clock(remaining(st, Date.now()))}`);
      }
      break;
    }
    case "focus.stop": {
      const f = useFocus.getState();
      if (f.state.status === "idle") notify("The timer is not running");
      else f.stop();
      break;
    }
    case "nav.notes":
      if (hasWorkspace) {
        useUi.getState().showSidebar();
        requestAnimationFrame(() => document.querySelector<HTMLElement>('nav[aria-label="Notes sidebar"] button, nav[aria-label="Notes sidebar"] input')?.focus());
      }
      break;
    case "rail.toggle":
      useUi.getState().toggleRail();
      break;
    case "help.shortcuts":
      useUi.getState().setShortcutsOpen(true);
      break;
    case "pane.splitRight":
      if (hasWorkspace) panes.split("row");
      break;
    case "pane.splitDown":
      if (hasWorkspace) panes.split("column");
      break;
    case "pane.close":
      if (hasWorkspace) panes.close();
      break;
    case "pane.focusNext":
      if (hasWorkspace) panes.focusNext();
      break;
    case "note.toggleReading":
      if (hasWorkspace) {
        const leaf = leaves(panes.root).find((l) => l.id === panes.focusedId);
        if (leaf?.content?.kind === "note") useUi.getState().toggleReading(leaf.id);
      }
      break;
    case "pane.toggleBacklinks":
      if (hasWorkspace) useUi.getState().toggleBacklinks();
      break;
    case "note.new":
      if (hasWorkspace) useUi.getState().setNewNoteOpen(true);
      break;
    case "graph.global":
      if (hasWorkspace) panes.showGraph({ type: "global" });
      break;
    case "graph.library":
      if (hasWorkspace) panes.showGraph({ type: "library" });
      break;
    case "lab.runs":
      if (hasWorkspace) panes.showLab("runs");
      break;
    case "literature.library":
      if (hasWorkspace) panes.showLiterature({ type: "library" });
      break;
    case "literature.import":
      if (hasWorkspace) panes.showLiterature({ type: "library", importing: true });
      break;
    case "literature.sota":
      if (hasWorkspace) panes.showLiterature({ type: "sota" });
      break;
    case "literature.citations":
      if (hasWorkspace) panes.showLiterature({ type: "citations" });
      break;
    case "lab.hypotheses":
      if (hasWorkspace) panes.showLab("hypotheses");
      break;
    case "graph.local": {
      if (!hasWorkspace) break;
      const note = panes.lastNoteId;
      if (note) panes.showGraph({ type: "local", note, depth: 1 });
      else notify("Open a note first to see its local graph");
      break;
    }
    case "agent.open":
      if (hasWorkspace) panes.showAgent("chat");
      break;
    case "study.review":
      if (hasWorkspace) panes.showStudy("Review");
      break;
    case "data.sheet":
      if (hasWorkspace) panes.showData("CSV sheet");
      break;
    case "data.notes":
      if (hasWorkspace) panes.showData("Note views");
      break;
    case "study.concepts":
      if (hasWorkspace) panes.showStudy("Concepts");
      break;
    case "study.export":
      if (hasWorkspace) panes.showStudy("Export");
      break;
    case "agent.newChat":
      if (hasWorkspace) {
        panes.showAgent("chat");
        useAgent.getState().requestNewChat();
      }
      break;
    case "agent.ledger":
      if (hasWorkspace) panes.showAgent("ledger");
      break;
    case "agent.mcp":
      if (hasWorkspace) panes.showAgent("mcp");
      break;
    case "agent.pinCurrent": {
      if (!hasWorkspace) break;
      const chip = currentChip(panes);
      if (chip) useAgentContext.getState().pin(chip);
      else notify("Nothing to pin here. Focus a note, paper, SOTA matrix or selected run first");
      break;
    }
    case "cli.open":
      if (hasWorkspace) panes.showCli(null);
      break;
    case "editor.toggleVim":
      useEditorPrefs.getState().toggleVim();
      break;
    case "theme.toggle":
      useTheme.getState().toggle();
      break;
    case "workspace.open":
      void openWorkspaceDialog();
      break;
    case "workspace.create":
      useUi.getState().setWelcomeOpen(true);
      break;
    case "workspace.switch":
      useUi.getState().setSwitcherOpen(true);
      break;
    case "sidebar.toggle":
      useUi.getState().toggleSidebar();
      break;
    case "index.status": {
      const s = useWorkspace.getState().stats;
      notify(
        s
          ? `${nf.format(s.notes)} notes \u00b7 ${nf.format(s.files)} files \u00b7 last pass ${nf.format(s.indexed)} indexed, ${nf.format(s.removed)} removed in ${nf.format(s.elapsedMs)} ms`
          : "No index yet - open a workspace first",
      );
      break;
    }
  }
}
