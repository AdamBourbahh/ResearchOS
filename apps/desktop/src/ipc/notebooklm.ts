import type { AgentKind } from "../bindings/AgentKind";
import type { NlmAnswer } from "../bindings/NlmAnswer";
import type { NlmHealth } from "../bindings/NlmHealth";
import type { NlmNotebook } from "../bindings/NlmNotebook";
import type { NlmQuery } from "../bindings/NlmQuery";
import type { NlmSource } from "../bindings/NlmSource";
import type { NotebookBinding } from "../bindings/NotebookBinding";
import type { SourceSyncStatus } from "../bindings/SourceSyncStatus";
import type { StudioArtifact } from "../bindings/StudioArtifact";
import type { StudioKind } from "../bindings/StudioKind";
import type { SyncReport } from "../bindings/SyncReport";
import { call } from "./core";

export const nlmHealth = () => call<NlmHealth>("nlm_health");
/** Opens the browser to renew the Gemini Notebook login, then re-checks it. */
export const nlmLogin = () => call<NlmHealth>("nlm_login");
export const nlmNotebooks = () => call<NlmNotebook[]>("nlm_notebooks");
export const nlmBinding = () => call<NotebookBinding>("nlm_binding");
/** Link to `notebookId`, to a new notebook called `createTitle`, or (both null) unlink. */
export const nlmBind = (notebookId: string | null, createTitle: string | null) => call<NotebookBinding>("nlm_bind", { notebookId, createTitle });
export const nlmPreferences = (preferredAgent: AgentKind, preferredPythonEnv: string | null) =>
  call<NotebookBinding>("nlm_preferences", { preferredAgent, preferredPythonEnv });
export const nlmSyncStatus = () => call<SourceSyncStatus[]>("nlm_sync_status");
export const nlmSync = (paths: string[]) => call<SyncReport>("nlm_sync", { paths });
export const nlmSources = () => call<NlmSource[]>("nlm_sources");
export const nlmQuery = (query: NlmQuery) => call<NlmAnswer>("nlm_query", { query });
export const nlmStudioCreate = (kind: StudioKind, sourceIds: string[]) => call<StudioArtifact>("nlm_studio_create", { kind, sourceIds });
export const nlmStudioStatus = () => call<StudioArtifact[]>("nlm_studio_status");
/** Returns the workspace-relative path the artifact was saved to. */
export const nlmStudioDownload = (kind: StudioKind, artifactId: string) => call<string>("nlm_studio_download", { kind, artifactId });
