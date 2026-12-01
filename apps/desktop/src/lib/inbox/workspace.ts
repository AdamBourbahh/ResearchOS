import type { WorkspaceSummary } from "../../bindings/WorkspaceSummary";

/**
 * The global Inbox is registered like any workspace (name "Inbox", kind general) so Rust can reuse
 * its machinery; it must never appear as a place to work in or to file into.
 */
export const isInboxWorkspace = (w: Pick<WorkspaceSummary, "name" | "kind">): boolean => w.name === "Inbox" && w.kind === "general";

export const withoutInbox = (list: readonly WorkspaceSummary[]): WorkspaceSummary[] => list.filter((w) => !isInboxWorkspace(w));
