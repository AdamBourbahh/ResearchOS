import { useState } from "react";
import type { DataTab } from "../../lib/paneTree";
import { useFiles } from "../../stores/files";
import { usePanes } from "../../stores/panes";
import { Segmented } from "../Segmented";
import { NoteViews } from "./NoteViews";
import { SheetView } from "./SheetView";

const TABS = ["CSV sheet", "Note views"] as const;

export default function DataPane({ tab, leafId }: { tab: DataTab; leafId: string }) {
  const [visited, setVisited] = useState([tab]);
  const sheetRequest = useFiles((s) => s.sheetRequest);
  // Keep the CSV draft mounted when the user switches to note views.
  if (!visited.includes(tab)) setVisited([...visited, tab]);
  return (
    <div className="flex h-full min-h-0 min-w-0 flex-col">
      <header className="flex shrink-0 border-b border-line px-3 py-2">
        <Segmented label="Data workbench" options={TABS} value={tab} onChange={(next) => usePanes.getState().showData(next)} />
      </header>
      {visited.includes("CSV sheet") && <div className="min-h-0 min-w-0 flex-1" hidden={tab !== "CSV sheet"}><SheetView initialPath={sheetRequest} onOpened={() => useFiles.getState().requestSheet(null)} /></div>}
      {visited.includes("Note views") && <div className="min-h-0 min-w-0 flex-1" hidden={tab !== "Note views"}><NoteViews leafId={leafId} /></div>}
    </div>
  );
}
