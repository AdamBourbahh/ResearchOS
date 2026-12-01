import { useState } from "react";
import type { ExportProgress } from "../../bindings/ExportProgress";
import type { ExportReceipt } from "../../bindings/ExportReceipt";
import type { StudyExport } from "../../bindings/StudyExport";
import { toIpcError } from "../../ipc/core";
import { studyExport } from "../../ipc/study";
import { button as studyButton } from "../literature/shared";

const actions = [
  { kind: "capsule", title: "Reproducibility capsule", detail: "Workspace notes, hypotheses, experiment data, bibliography sources, SOTA matrices, and course definitions. The manifest records Git HEAD and file checksums." },
  { kind: "latex", title: "LaTeX study sheet", detail: "Questions and answers with references back to their source notes." },
  { kind: "bibtex", title: "BibTeX bibliography", detail: "One bibliography entry for each indexed citation key." },
] as const;

export function ExportView() {
  const [busy, setBusy] = useState<StudyExport | null>(null);
  const [progress, setProgress] = useState<ExportProgress | null>(null);
  const [receipt, setReceipt] = useState<ExportReceipt | null>(null);
  const [error, setError] = useState("");
  async function save(kind: StudyExport) {
    setBusy(kind);
    setError("");
    setReceipt(null);
    setProgress(null);
    try {
      setReceipt(await studyExport(kind, setProgress));
    } catch (error) {
      setError(toIpcError(error).message);
    } finally {
      setBusy(null);
    }
  }
  return (
    <div className="mx-auto max-w-[48rem] px-4 py-4 text-sm">
      {actions.map(({ kind, title, detail }) => (
        <section key={kind} className="flex flex-wrap items-start justify-between gap-2 border-b border-line py-3 first:pt-0">
          <div className="max-w-[52ch]">
            <h2 className="font-medium">{title}</h2>
            <p className="mt-0.5 text-xs leading-relaxed text-dim">{detail}</p>
          </div>
          <button type="button" className={studyButton} disabled={busy !== null} onClick={() => void save(kind)} aria-label={`Save ${title}`}>
            {busy === kind ? "Saving…" : "Save as…"}
          </button>
        </section>
      ))}
      {busy && progress && <p role="status" className="mt-3 break-all text-xs text-dim">{progress.files} files added. Writing {progress.current}.</p>}
      {receipt && <p role="status" className="mt-3 break-all text-xs text-ok">Saved {receipt.path}{receipt.gitSha ? ` · Git ${receipt.gitSha.slice(0, 12)}` : ""}</p>}
      {error && <p role="alert" className="mt-3 text-err">{error}</p>}
    </div>
  );
}
