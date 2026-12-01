import { useEffect, useState } from "react";
import type { StudyTab } from "../../lib/paneTree";
import { leaves } from "../../lib/paneTree";
import { subscribeApp } from "../../lib/bus";
import { usePanes } from "../../stores/panes";
import { Segmented } from "../Segmented";
import { button as studyButton } from "../literature/shared";
import { ReviewView } from "./ReviewView";
import { ConceptsView } from "./ConceptsView";
import { ExportView } from "./ExportView";

const TABS = ["Review", "Concepts", "Export"] as const;

export default function StudyPane({ tab, leafId }: { tab: StudyTab; leafId: string }) {
  const [revision, setRevision] = useState(0);
  const refresh = () => setRevision((value) => value + 1);
  useEffect(() => subscribeApp((event) => {
    if (event.type === "study-reviewed" || event.type === "saved" ||
      (event.type === "index" && (!event.paths || event.paths.some((path) =>
        /\.md$/i.test(path) || path === "courses" || path.startsWith("courses/") ||
        !path.split("/").at(-1)?.includes("."),
      )))) {
      setRevision((value) => value + 1);
    }
  }), []);

  function openNote(id: string, line?: number) {
    const panes = usePanes.getState();
    if (leaves(panes.root).length === 1) {
      panes.split("row");
      void panes.openNote(id, line);
    } else {
      void panes.openNoteBeside(id, leafId, line);
    }
  }

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex items-center justify-between gap-2 border-b border-line px-3 py-2">
        <Segmented label="Study tools" value={tab} options={TABS} onChange={(next) => usePanes.getState().showStudy(next)} />
        {tab !== "Export" && <button type="button" className={studyButton} onClick={refresh}>Refresh</button>}
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        {tab === "Review" && <ReviewView revision={revision} onRefresh={refresh} openNote={openNote} />}
        {tab === "Concepts" && <ConceptsView revision={revision} openNote={openNote} />}
        {tab === "Export" && <ExportView />}
      </div>
    </div>
  );
}
