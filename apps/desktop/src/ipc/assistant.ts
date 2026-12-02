import { Channel } from "@tauri-apps/api/core";
import type { AssistantMode } from "../bindings/AssistantMode";
import type { AssistantRequest } from "../bindings/AssistantRequest";
import type { AssistantStatus } from "../bindings/AssistantStatus";
import type { AssistantTurn } from "../bindings/AssistantTurn";
import type { CitationTarget } from "../bindings/CitationTarget";
import type { CliEvent } from "../bindings/CliEvent";
import type { NlmAnswer } from "../bindings/NlmAnswer";
import type { NlmQuery } from "../bindings/NlmQuery";
import { call } from "./core";

export const assistantStatus = () => call<AssistantStatus>("assistant_status");
export const assistantHistory = () => call<AssistantTurn[]>("assistant_history");
export const assistantClear = (mode: AssistantMode) => call<void>("assistant_clear", { mode });
/** NotebookLM mode: grounded answer from the linked notebook (recorded in the history). */
export const assistantAskNotebook = (query: NlmQuery) => call<NlmAnswer>("assistant_ask_notebook", { query });
/** The prompt a Verifier/Editor request sends (typed into `agy` in the terminal). */
export const assistantCompose = (request: AssistantRequest) => call<string>("assistant_compose", { request });
export const assistantRecord = (mode: AssistantMode, prompt: string) => call<void>("assistant_record", { mode, prompt });
export const assistantLocate = (path: string, citedText: string) => call<CitationTarget>("assistant_locate", { path, citedText });

/** Verifier/Editor with Claude Code; events stream through `onEvent`. Resolves to the pid. */
export function assistantRun(request: AssistantRequest, onEvent: (e: CliEvent) => void): Promise<number> {
  const channel = new Channel<CliEvent>();
  channel.onmessage = onEvent;
  return call<number>("assistant_run", { request, onEvent: channel });
}
