import { describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/notes", () => ({ noteResolve: vi.fn() }));
import { docOptions, resolveDocPath } from "./docLinks";

describe("document links", () => {
  it("resolves images relative to the document, the root, and refuses escapes and web URLs", () => {
    expect(resolveDocPath("img/flow 1.png", "P2/DFD/notes.md")).toBe("P2/DFD/img/flow 1.png");
    expect(resolveDocPath("../DFD/a%20b.png", "P2/Memoria/main.md")).toBe("P2/DFD/a b.png");
    expect(resolveDocPath("./x.png", "root.md")).toBe("x.png");
    expect(resolveDocPath("/assets/logo.svg", "deep/a/b.md")).toBe("assets/logo.svg");
    expect(resolveDocPath("../../x.png", "a/b.md")).toBeNull();
    expect(resolveDocPath("https://example.com/x.png", "a.md")).toBeNull();
    expect(docOptions("P2/notes.md").resolveImage?.("fig.png")).toBe("wsfile://localhost/P2%2Ffig.png");
    expect(docOptions("a.md").resolveImage?.("data:image/png;base64,AA")).toBe("data:image/png;base64,AA");
  });
});
