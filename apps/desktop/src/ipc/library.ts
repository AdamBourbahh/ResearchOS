import type { LibraryInfo } from "../bindings/LibraryInfo";
import type { SyncConflict } from "../bindings/SyncConflict";
import type { Workspace } from "../bindings/Workspace";
import type { WorkspaceId } from "../bindings/WorkspaceId";
import { call } from "./core";

/** The library folder (`~/ALL-IN-ONE` by default) holds every workspace and the Inbox. */
export const libraryInfo = () => call<LibraryInfo>("library_info");
/** Use another folder as the library; nothing is moved. */
export const librarySetRoot = (root: string) => call<LibraryInfo>("library_set_root", { root });
/** Conflict copies left by Syncthing, Dropbox or Nextcloud anywhere in the library. */
export const libraryConflicts = () => call<SyncConflict[]>("library_conflicts");
/** Show a path inside the library in the OS file manager; "" is the library itself. */
export const libraryReveal = (path: string) => call<void>("library_reveal", { path });
/** Move a workspace folder into the library (its id changes with its path). */
export const workspaceMoveToLibrary = (id: WorkspaceId) => call<Workspace>("workspace_move_to_library", { id });
