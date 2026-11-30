import { useCallback } from "react";
import { createRoot } from "react-dom/client";
import { cellText } from "../components/literature/SotaView";
import {
  Alert,
  useLiteratureRevision,
  useRequest,
} from "../components/literature/shared";
import { sotaPage } from "../ipc/literature";
import { literatureTarget } from "../lib/literatureLinks";
import { usePanes } from "../stores/panes";

function Preview({
  id,
  row,
  column,
}: {
  id: string;
  row?: string;
  column?: string;
}) {
  const [revision] = useLiteratureRevision("sota", id);
  const get = useCallback(
    () => sotaPage(id, 0, 8, null, null, row ?? null),
    [id, row, revision],
  );
  const { value, error } = useRequest(get);
  return (
    <div className="grid gap-2 p-2">
      <div className="flex justify-between gap-3">
        <strong>{value?.name ?? id}</strong>
        <button
          type="button"
          className="cm-embed-open"
          onClick={() =>
            usePanes
              .getState()
              .showLiterature({ type: "sota", id, row, column })
          }
        >
          Open matrix
        </button>
      </div>
      <Alert message={error} />
      {!value && !error && <span>Loading matrix…</span>}
      {value && value.rows.length === 0 && (
        <span>
          {row ? "Linked row was removed." : "This matrix has no rows."}
        </span>
      )}
      {value && value.rows.length > 0 && (
        <div className="overflow-x-auto">
          <table className="min-w-full whitespace-nowrap text-xs">
            <thead>
              <tr className="border-b border-line">
                <th className="px-2 py-1 text-left">Paper</th>
                {value.columns
                  .filter((c) => !column || c.key === column)
                  .map((c) => (
                    <th key={c.key} className="px-2 py-1 text-left">
                      {c.label}
                      {c.unit ? ` (${c.unit})` : ""}
                    </th>
                  ))}
              </tr>
            </thead>
            <tbody>
              {value.rows.map((r) => (
                <tr key={r.paper} className="border-b border-line">
                  <td className="px-2 py-1">
                    <button
                      className="font-mono text-accent"
                      onClick={() =>
                        usePanes
                          .getState()
                          .showLiterature({ type: "paper", key: r.paper })
                      }
                    >
                      @{r.paper}
                    </button>
                  </td>
                  {value.columns
                    .filter((c) => !column || c.key === column)
                    .map((c) => (
                      <td
                        key={c.key}
                        className={`px-2 py-1 font-mono tabular-nums ${value.best[c.key] === r.paper ? "font-semibold text-ok" : ""}`}
                      >
                        {cellText(r.cells[c.key])}
                      </td>
                    ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {value && value.total > value.rows.length && (
        <span className="text-2xs text-dim">
          Showing {value.rows.length} of {value.total} rows
        </span>
      )}
    </div>
  );
}

export function mountSotaEmbed(element: HTMLElement, target: string) {
  const root = createRoot(element);
  const ref = literatureTarget(target);
  if (ref?.type === "sotaCell")
    root.render(<Preview id={ref.matrix} row={ref.row} column={ref.column} />);
  else if (ref?.type === "sota") root.render(<Preview id={ref.matrix} />);
  else root.render(<Alert message="Invalid SOTA embed target" />);
  return () => root.unmount();
}
