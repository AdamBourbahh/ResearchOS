import { useEffect } from "react";
import { runCommand } from "./actions";
import { NewNotePrompt } from "./components/NewNotePrompt";
import { Palette } from "./components/Palette";
import { Shell } from "./components/Shell";
import { Toasts } from "./components/Toasts";
import { Welcome } from "./components/Welcome";
import { Onboarding } from "./components/Onboarding";
import { DropOverlay } from "./components/inbox/DropOverlay";
import { FileToDialog } from "./components/inbox/FileToDialog";
import { QuickCapture } from "./components/inbox/QuickCapture";
import { installDropRouting } from "./lib/inbox/dragDrop";
import { useInbox } from "./stores/inbox";
import { useOnboarding } from "./stores/onboarding";
import { commandEntries, subjectCommands } from "./commands";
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
  const recents = useWorkspace((s) => s.recents);
  const welcomeOpen = useUi((s) => s.welcomeOpen);
  const onboarding = useOnboarding((s) => s.phase !== "off");

  useEffect(() => {
    const off = installKeymap(window, runCommand);
    const offChords = installChords(window, { map: CHORD_MAP, run: runCommand, onHelp: () => runCommand("help.shortcuts") });
    const offSync = installPlannerSync();
    const offDrop = installDropRouting({
      setActive: (active) => useInbox.getState().setDragging(active),
      capture: (capture) => void useInbox.getState().capture(capture, { announce: true }),
    });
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
      offDrop();
      cancelAnimationFrame(raf);
    };
  }, []);

  useEffect(() => {
    void commandsRegister([...commandEntries(), ...subjectCommands(recents)]).catch(reportError);
  }, [recents]);

  useEffect(() => {
    if (booted) useOnboarding.getState().evaluate();
  }, [booted]);

  return (
    <>
      {!booted ? null : onboarding ? <Onboarding /> : hasWorkspace && !welcomeOpen ? <Shell /> : <Welcome />}
      <Palette />
      <NewNotePrompt />
      <ShortcutHelp />
      <FileToDialog />
      <QuickCapture />
      <DropOverlay />
      <Toasts />
    </>
  );
}