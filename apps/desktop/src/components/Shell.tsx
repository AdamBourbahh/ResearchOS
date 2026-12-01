import { Group, Panel, Separator } from "react-resizable-panels";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { NoteList } from "./NoteList";
import { PaneTree } from "./PaneTree";
import { StatusBar } from "./StatusBar";
import { TopBar } from "./TopBar";

export function Shell() {
  const sidebar = useUi((s) => s.sidebarOpen);
  const root = useWorkspace((s) => s.current?.root);
  return (
    <div className="flex h-full flex-col bg-bg">
      <TopBar />
      <div className="min-h-0 flex-1">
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
      </div>
      <StatusBar />
    </div>
  );
}
