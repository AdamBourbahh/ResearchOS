import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { WorkspaceSummary } from "../bindings/WorkspaceSummary";

const ws = vi.hoisted(() => ({
  pickFolder: vi.fn(), workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceCreate: vi.fn(),
  workspaceOpen: vi.fn(), workspaceForget: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(),
  commandsRegister: vi.fn(), appReady: vi.fn(),
}));
const planner = vi.hoisted(() => ({ pickLockedInJson: vi.fn(), plannerImportLockedin: vi.fn(), plannerSubjects: vi.fn() }));
vi.mock("../ipc/workspace", () => ws);
vi.mock("../ipc/planner", () => planner);
vi.mock("../ipc/notes", () => ({ notesList: vi.fn().mockResolvedValue([]), noteRead: vi.fn() }));
vi.mock("../ipc/search", () => ({ searchQuery: vi.fn() }));
vi.mock("../ipc/files", () => ({ filesList: vi.fn(), filesTags: vi.fn() }));

import { leaves } from "../lib/paneTree";
import { shouldOnboard, useOnboarding } from "../stores/onboarding";
import { usePanes } from "../stores/panes";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { Onboarding } from "./Onboarding";

const summary = (o: Partial<WorkspaceSummary> = {}): WorkspaceSummary => ({ id: "lab", name: "Lab", kind: "research", subject: null, root: "C:/lab", lastOpened: 1, available: true, ...o });
const opened = { id: "new", root: "C:/work/proj", config: { name: "Proj", kind: "project" }, lastOpened: 0 };

beforeEach(() => {
  Object.values(ws).forEach((f) => f.mockReset());
  Object.values(planner).forEach((f) => f.mockReset());
  ws.workspaceList.mockResolvedValue([]);
  ws.workspaceEvents.mockResolvedValue(undefined);
  ws.indexStatus.mockResolvedValue({ files: 0, notes: 0, indexed: 0, removed: 0, elapsedMs: 0 });
  planner.plannerSubjects.mockResolvedValue([]);
  localStorage.clear();
  usePanes.getState().reset();
  useUi.setState({ welcomeOpen: false });
  useOnboarding.setState({ phase: "off" });
  useWorkspace.setState({ current: null, recents: [], booted: true });
});

describe("first-run detection", () => {
  const facts = { booted: true, hasCurrent: false, workspaceCount: 0, skipped: false };

  it("is shown only when nothing is open, nothing is registered and it was not skipped", () => {
    expect(shouldOnboard(facts)).toBe(true);
    expect(shouldOnboard({ ...facts, booted: false })).toBe(false);
    expect(shouldOnboard({ ...facts, hasCurrent: true })).toBe(false);
    expect(shouldOnboard({ ...facts, workspaceCount: 1 })).toBe(false);
    expect(shouldOnboard({ ...facts, skipped: true })).toBe(false);
  });

  it("evaluate starts it on a clean install", () => {
    useOnboarding.getState().evaluate();
    expect(useOnboarding.getState().phase).toBe("workspace");
  });

  it("never starts once a workspace exists, open or merely registered", () => {
    useWorkspace.setState({ recents: [summary()] });
    useOnboarding.getState().evaluate();
    expect(useOnboarding.getState().phase).toBe("off");
    useWorkspace.setState({ recents: [], current: opened as never });
    useOnboarding.getState().evaluate();
    expect(useOnboarding.getState().phase).toBe("off");
  });

  it("the Inbox does not count as a workspace", async () => {
    ws.workspaceList.mockResolvedValue([summary({ id: "inbox", name: "Inbox", kind: "general" })]);
    await useWorkspace.getState().refreshRecents();
    expect(useWorkspace.getState().recents).toEqual([]);
    useOnboarding.getState().evaluate();
    expect(useOnboarding.getState().phase).toBe("workspace");
  });
});

describe("Onboarding screen", () => {
  it("renders nothing when it is off", () => {
    render(<Onboarding />);
    expect(screen.queryByTestId("onboarding")).toBeNull();
  });

  it("offers create, open and skip", () => {
    useOnboarding.setState({ phase: "workspace" });
    render(<Onboarding />);
    expect(screen.getByTestId("onboarding-create")).toBeEnabled();
    expect(screen.getByTestId("onboarding-open")).toBeEnabled();
    expect(screen.getByTestId("onboarding-skip")).toBeEnabled();
  });

  it("creates a workspace, offers the Locked-In import, then lands on Today", async () => {
    const user = userEvent.setup();
    ws.pickFolder.mockResolvedValue("C:/work/proj");
    ws.workspaceCreate.mockResolvedValue(opened);
    useOnboarding.setState({ phase: "workspace" });
    render(<Onboarding />);
    await user.click(screen.getByTestId("onboarding-create"));
    await user.click(screen.getByTestId("workspace-browse"));
    await user.click(screen.getByTestId("workspace-create"));
    await waitFor(() => expect(ws.workspaceCreate).toHaveBeenCalledWith({ root: "C:/work/proj", name: "proj", kind: "research" }));
    expect(await screen.findByTestId("onboarding-import")).toHaveTextContent("Import from Locked-In");
    expect(useOnboarding.getState().phase).toBe("import");
    await user.click(screen.getByTestId("onboarding-finish"));
    expect(useOnboarding.getState().phase).toBe("off");
    expect(screen.queryByTestId("onboarding")).toBeNull();
    expect(leaves(usePanes.getState().root).map((l) => l.content?.kind)).toEqual(["today"]);
  });

  it("opens an existing folder and can skip the import step", async () => {
    const user = userEvent.setup();
    ws.pickFolder.mockResolvedValue("C:/existing");
    ws.workspaceOpen.mockResolvedValue(opened);
    useOnboarding.setState({ phase: "workspace" });
    render(<Onboarding />);
    await user.click(screen.getByTestId("onboarding-open"));
    await waitFor(() => expect(ws.workspaceOpen).toHaveBeenCalledWith("C:/existing"));
    await user.click(await screen.findByTestId("onboarding-skip-import"));
    expect(useOnboarding.getState().phase).toBe("off");
    expect(leaves(usePanes.getState().root).map((l) => l.content?.kind)).toEqual(["today"]);
  });

  it("skipping is remembered, so it does not come back on the next start", async () => {
    const user = userEvent.setup();
    useOnboarding.setState({ phase: "workspace" });
    render(<Onboarding />);
    await user.click(screen.getByTestId("onboarding-skip"));
    expect(useOnboarding.getState().phase).toBe("off");
    useOnboarding.getState().evaluate();
    expect(useOnboarding.getState().phase).toBe("off");
    expect(localStorage.getItem("researchos.onboarding.skipped")).toBe("1");
  });
});
