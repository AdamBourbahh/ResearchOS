import { useEffect } from "react";
import { subscribeApp } from "../lib/bus";
import { useInbox } from "../stores/inbox";
import { useNotebookLm } from "../stores/notebooklm";
import { Group, Panel, Separator } from "react-resizable-panels";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { NoteList } from "./NoteList";
import { Rail } from "./Rail";
import { useFocusEngine } from "./planner/useFocusEngine";
import { PaneTree } from "./PaneTree";
import { StatusBar } from "./StatusBar";
import { TopBar } from "./TopBar";
import { AuthBanner } from "./notebooklm/AuthBanner";
import { AssistantPanel } from "./assistant/AssistantPanel";

export function Shell() {
  useEffect(() => {
    void useInbox.getState().load();
  }, []);
  const sidebar = useUi((s) => s.sidebarOpen);
  const assistant = useUi((s) => s.assistantOpen);
  const root = useWorkspace((s) => s.current?.root);
  useFocusEngine();
  useEffect(() => {
    void useNotebookLm.getState().loadHealth();
  }, []);
  useEffect(() => {
    const nlm = useNotebookLm.getState();
    nlm.reset();
    void nlm.loadBinding().then(() => useNotebookLm.getState().loadStatuses());
    let timer: ReturnType<typeof setTimeout> | undefined;
    // Sync badges follow edits on disk (hashes are recomputed only for changed files).
    const off = subscribeApp((e) => {
      if (e.type !== "index") return;
      clearTimeout(timer);
      timer = setTimeout(() => void useNotebookLm.getState().loadStatuses(), 1500);
    });
    return () => { off(); clearTimeout(timer); };
  }, [root]);
  return (
    <div className="flex h-full flex-col bg-bg">
      <TopBar />
      <AuthBanner />
      <div className="flex min-h-0 flex-1">
        <Rail />
        <div className="min-h-0 min-w-0 flex-1">
          <Group id="workbench" orientation="horizontal" className="h-full">
            <Panel id="content" minSize="35%">
              {sidebar ? (
                <Group id="shell" orientation="horizontal" className="h-full">
                  <Panel id="sidebar" defaultSize="240px" minSize="160px" maxSize="50%" className="bg-surface">
                    <nav aria-label="Notes sidebar" className="h-full">
                      <NoteList key={root} />
                    </nav>
                  </Panel>
                  <Separator className="relative w-px shrink-0 bg-line transition-colors after:absolute after:inset-y-0 after:-left-1 after:-right-1 hover:bg-accent data-[separator=active]:bg-accent" />
                  <Panel id="main" minSize="30%">
                    <PaneTree />
                  </Panel>
                </Group>
              ) : (
                <PaneTree />
              )}
            </Panel>
            {assistant && (
              <>
                <Separator className="relative w-px shrink-0 bg-line transition-colors after:absolute after:inset-y-0 after:-left-1 after:-right-1 hover:bg-accent data-[separator=active]:bg-accent" />
                <Panel id="assistant" defaultSize="380px" minSize="280px" maxSize="60%">
                  <AssistantPanel />
                </Panel>
              </>
            )}
          </Group>
        </div>
      </div>
      <StatusBar />
    </div>
  );
}
