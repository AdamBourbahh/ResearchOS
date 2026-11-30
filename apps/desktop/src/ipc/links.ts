import type { Backlink } from "../bindings/Backlink";
import type { CompletionItem } from "../bindings/CompletionItem";
import type { CompletionQuery } from "../bindings/CompletionQuery";
import type { NoteId } from "../bindings/NoteId";
import type { UnlinkedMention } from "../bindings/UnlinkedMention";
import { call } from "./core";

export const linksBacklinks = (id: NoteId) => call<Backlink[]>("links_backlinks", { id });
export const linksUnlinked = (id: NoteId) => call<UnlinkedMention[]>("links_unlinked", { id });
export const completeLinks = (query: CompletionQuery) => call<CompletionItem[]>("complete_links", { query });
