import { createRoot } from "react-dom/client";
import { LabChart } from "../components/lab/LabChart";
import { HypothesisView } from "../components/lab/HypothesisView";
import { chartRequest } from "../lib/labEmbed";

export function mountLabEmbed(el: HTMLElement, target: string): () => void {
  const root = createRoot(el);
  try {
    if (target.trim().toLowerCase().startsWith("chart:"))
      root.render(<LabChart request={chartRequest(target.trim())} compact />);
    else
      root.render(
        <HypothesisView
          id={target
            .slice(target.indexOf(":") + 1)
            .split("|")[0]!
            .trim()}
          compact
        />,
      );
  } catch (e) {
    root.render(
      <p className="p-3 text-xs text-err">
        {e instanceof Error ? e.message : "Invalid lab embed"}
      </p>,
    );
  }
  return () => root.unmount();
}
