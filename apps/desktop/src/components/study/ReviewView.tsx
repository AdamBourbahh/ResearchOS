import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import type { DueCard } from "../../bindings/DueCard";
import type { ReviewRating } from "../../bindings/ReviewRating";
import { toIpcError } from "../../ipc/core";
import { studyQueue, studyReview } from "../../ipc/study";
import { emitApp } from "../../lib/bus";
import { Markdown } from "../agent/Markdown";
import { button as studyButton, useRequest } from "../literature/shared";

const RATINGS = [
  { value: "again", label: "Again" },
  { value: "hard", label: "Hard" },
  { value: "good", label: "Good" },
  { value: "easy", label: "Easy" },
] as const;
const date = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

export function ReviewView({ revision, onRefresh, openNote }: {
  revision: number;
  onRefresh: () => void;
  openNote: (id: string, line: number) => void;
}) {
  const refreshRef = useRef(onRefresh);
  useEffect(() => { refreshRef.current = onRefresh; }, [onRefresh]);
  const load = useCallback(() => studyQueue(), [revision]);
  const { value, error, pending } = useRequest(load, 80);
  const nextAt = value?.nextDueMs;
  useEffect(() => {
    if (nextAt == null) return;
    const timer = setTimeout(() => refreshRef.current(), Math.min(2_147_483_647, Math.max(100, nextAt - Date.now() + 100)));
    return () => clearTimeout(timer);
  }, [nextAt, revision]);

  if (error) return <p role="alert" className="p-4 text-sm text-err">{error}</p>;
  if (!value) return <p role="status" className="p-4 text-sm text-dim">Loading study cards…</p>;
  const upcoming = value.nextDueMs == null ? "" : `Next review ${date.format(value.nextDueMs)}.`;
  return (
    <div className="mx-auto max-w-[48rem] px-4 py-4 sm:px-6">
      <div className="mb-4 flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="text-sm font-semibold">Review queue</h2>
        <span aria-live="polite" className="font-mono text-xs tabular-nums text-dim">{value.due} due / {value.total} cards</span>
      </div>
      {value.next ? (
        <ReviewCard key={`${value.next.card.id}:${value.next.revision}:${value.next.lastReviewMs}`} next={value.next} pending={pending} openNote={openNote} />
      ) : value.total ? (
        <div className="border-t border-line py-5">
          <h3 className="text-base font-medium">You’re caught up</h3>
          <p className="mt-1 text-sm text-dim">{upcoming}</p>
        </div>
      ) : (
        <div className="border-t border-line py-5 text-sm text-dim">
          <p>Add a study card to a Markdown note, then return to the queue.</p>
          <pre className="mt-3 whitespace-pre-wrap rounded border border-line bg-bg p-3 font-mono text-xs text-fg">{`::recall [example] What is the question?\nWrite the answer on the next line.\n:::`}</pre>
          <p className="mt-3">Use <code className="font-mono">#derivation</code> for a proof or worked derivation.</p>
        </div>
      )}
    </div>
  );
}

function ReviewCard({ next, pending, openNote }: { next: DueCard; pending: boolean; openNote: (id: string, line: number) => void }) {
  const [revealed, setRevealed] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const answer = useRef<HTMLDivElement>(null);
  const card = next.card;
  useEffect(() => {
    if (revealed) answer.current?.focus();
  }, [revealed]);
  async function rate(rating: ReviewRating) {
    if (pending || saving) return;
    setSaving(true);
    setError("");
    try {
      await studyReview({ id: card.id, revision: next.revision, rating, lastReviewMs: next.lastReviewMs });
      emitApp({ type: "study-reviewed" });
    } catch (e) {
      const error = toIpcError(e);
      setError(error.message);
      if (error.code === "conflict" || error.code === "notFound") emitApp({ type: "study-reviewed" });
    } finally {
      setSaving(false);
    }
  }
  function onKey(event: KeyboardEvent) {
    if (event.ctrlKey || event.metaKey || event.altKey || event.repeat) return;
    const rating = RATINGS[Number(event.key) - 1];
    if (!revealed || !rating) return;
    event.preventDefault();
    void rate(rating.value);
  }
  return (
    <article aria-label="Study card" className="overflow-hidden rounded-md border border-line-strong bg-raised" onKeyDown={onKey}>
      <header className="flex flex-wrap items-baseline justify-between gap-2 border-b border-line px-4 py-2">
        <span className="text-xs font-medium text-dim">{card.kind === "derivation" ? "Derivation" : "Recall"}</span>
        <button type="button" className="truncate text-xs text-accent hover:underline" onClick={() => openNote(card.noteId, card.line)}>{card.noteTitle} · line {card.line}</button>
      </header>
      <div className="px-4 py-5 text-base font-medium text-fg"><Markdown text={card.front} /></div>
      {revealed && (
        <div aria-label="Answer" tabIndex={-1} ref={answer} className="border-t border-line bg-surface px-4 py-4 text-sm text-fg">
          <Markdown text={card.back} />
        </div>
      )}
      <footer className="flex flex-wrap gap-2 border-t border-line px-4 py-3">
        {!revealed ? <button type="button" className="rounded bg-accent px-3 py-1.5 text-sm font-medium text-accent-fg" onClick={() => setRevealed(true)}>Show answer</button> : RATINGS.map(({ value, label }, i) => (
          <button key={value} type="button" className={studyButton} disabled={pending || saving} aria-keyshortcuts={String(i + 1)} onClick={() => void rate(value)}>
            {label} <kbd className="ml-1 font-mono text-faint">{i + 1}</kbd>
          </button>
        ))}
        {error && <p role="alert" className="w-full text-sm text-err">{error}</p>}
      </footer>
    </article>
  );
}
