import { useInbox } from "../../stores/inbox";

/** Shown while OS files are dragged over the window; the drop itself is handled by `installDropRouting`. */
export function DropOverlay() {
  const dragging = useInbox((s) => s.dragging);
  if (!dragging) return null;
  return (
    <div data-testid="inbox-drop-overlay" role="status" aria-live="polite" className="pointer-events-none fixed inset-0 z-50 grid place-items-center bg-black/50 p-8">
      <div className="rounded-lg border-2 border-dashed border-accent bg-raised px-10 py-8 text-center shadow-2xl">
        <p className="text-xl font-semibold">Drop to add to the Inbox</p>
        <p className="mt-1 text-sm text-dim">Files are copied. File them into a workspace later.</p>
      </div>
    </div>
  );
}
