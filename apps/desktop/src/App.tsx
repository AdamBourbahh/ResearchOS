import { useEffect } from "react";
import { runCommand } from "./actions";
import { NewNotePrompt } from "./components/NewNotePrompt";
import { Palette } from "./components/Palette";
import { Shell } from "./components/Shell";
import { Toasts } from "./components/Toasts";
import { Welcome } from "./components/Welcome";
import { commandEntries } from "./commands";
import { commandsRegister, appReady } from "./ipc/workspace";
import { installKeymap } from "./keymap";
import { installChords } from "./lib/planner/chords";
import { CHORD_MAP } from "./lib/planner/nav";
import { installPlannerSync } from "./lib/planner/sync";
import { ShortcutHelp } from "./components/ShortcutHelp";
import { reportError } from "./stores/toast";
import { useUi } from "./stores/ui";
import { useWorkspace } from "./stores/workspace";

export function App() {
  const booted = useWorkspace((s) => s.booted);
  const hasWorkspace = useWorkspace((s) => s.current !== null);
  const welcomeOpen = useUi((s) => s.welcomeOpen);

  useEffect(() => {
    const off = installKeymap(window, runCommand);
    const offChords = installChords(window, { map: CHORD_MAP, run: runCommand, onHelp: () => runCommand("help.shortcuts") });
    const offSync = installPlannerSync();
    void commandsRegister(commandEntries()).catch(reportError);
    void useWorkspace.getState().boot();
    const raf = requestAnimationFrame(() => {
      appReady()
        .then((ms) => console.info(`[researchos] first paint ready ${ms} ms after process start`))
        .catch(() => undefined);
    });
    return () => {
      off();
      offChords();
      offSync();
      cancelAnimationFrame(raf);
    };
  }, []);

  return (
    <>
      {!booted ? null : hasWorkspace && !welcomeOpen ? <Shell /> : <Welcome />}
      <Palette />
      <NewNotePrompt />
      <ShortcutHelp />
      <Toasts />
    </>
  );
}