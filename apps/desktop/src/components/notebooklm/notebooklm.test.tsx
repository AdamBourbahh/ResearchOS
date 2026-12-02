import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const nlm = vi.hoisted(() => ({
  nlmHealth: vi.fn(), nlmLogin: vi.fn(), nlmNotebooks: vi.fn(), nlmBinding: vi.fn(), nlmBind: vi.fn(),
  nlmSync: vi.fn(), nlmSyncStatus: vi.fn(), nlmPreferences: vi.fn(),
}));
vi.mock("../../ipc/notebooklm", () => nlm);

import { menuFor } from "../../lib/files/menu";
import { canSync } from "../../lib/notebooklm";
import { useNotebookLm } from "../../stores/notebooklm";
import { reportError, useToasts } from "../../stores/toast";
import { AuthBanner } from "./AuthBanner";

const binding = { notebookId: "nb", notebookTitle: "Physics", syncedSources: {}, preferredAgent: "claudeCode" as const, preferredPythonEnv: null };
const file = (path: string, kind = "pdf") => ({ path, name: path, kind, size: 1, modified: 0, tags: [], children: null }) as never;

describe("Gemini Notebook UI", () => {
  beforeEach(() => {
    Object.values(nlm).forEach((f) => f.mockReset());
    useNotebookLm.setState({ health: null, binding: null, statuses: {}, authExpired: false, loggingIn: false, syncing: false });
    useToasts.setState({ toasts: [] } as never);
  });

  it("an expired login turns into the renew banner instead of an error toast", async () => {
    render(<AuthBanner />);
    expect(screen.queryByRole("status")).toBeNull();
    reportError({ code: "authExpired", message: "Gemini Notebook login expired: cookies" });
    const banner = await screen.findByRole("status", { name: "Gemini Notebook login expired" });
    expect(useToasts.getState().toasts).toHaveLength(0);

    nlm.nlmLogin.mockResolvedValue({ type: "authenticated", profile: "default", account: null, usage: null });
    await userEvent.click(screen.getByRole("button", { name: "Renew Gemini Notebook Login" }));
    await waitFor(() => expect(screen.queryByRole("status", { name: /expired/ })).toBeNull());
    expect(nlm.nlmLogin).toHaveBeenCalledTimes(1);
    expect(banner).not.toBeInTheDocument();
  });

  it("sync reports the result and refreshes the badges", async () => {
    useNotebookLm.setState({ binding });
    nlm.nlmSync.mockResolvedValue({ synced: ["a.pdf"], failed: [] });
    nlm.nlmBinding.mockResolvedValue(binding);
    nlm.nlmSyncStatus.mockResolvedValue([{ path: "a.pdf", state: "synced", remoteSourceId: "s1" }]);
    await useNotebookLm.getState().sync(["a.pdf"]);
    expect(nlm.nlmSync).toHaveBeenCalledWith(["a.pdf"]);
    expect(useNotebookLm.getState().statuses).toEqual({ "a.pdf": "synced" });
    expect(useToasts.getState().toasts.at(-1)?.message).toBe("1 file synced to the notebook");
  });

  it("badges are not loaded for unlinked workspaces", async () => {
    await useNotebookLm.getState().loadStatuses();
    expect(nlm.nlmSyncStatus).not.toHaveBeenCalled();
  });

  it("only source-capable files get the sync action", () => {
    expect(canSync("notes/a.tex")).toBe(true);
    expect(canSync("lab/fit.ipynb")).toBe(true);
    expect(canSync("photo.jpg")).toBe(false);
    expect(canSync("folder.pdf/readme")).toBe(false);
    expect(menuFor([file("paper.pdf")]).map((m) => m.id)).toContain("syncNotebook");
    expect(menuFor([file("photo.jpg", "image")]).map((m) => m.id)).not.toContain("syncNotebook");
  });
});
