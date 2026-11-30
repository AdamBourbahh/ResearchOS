import { render, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";

const getDocument = vi.hoisted(() =>
  vi.fn(() => ({ promise: new Promise(() => {}), destroy: async () => {} })),
);
vi.mock("pdfjs-dist", () => ({
  AnnotationMode: { ENABLE: 1 },
  GlobalWorkerOptions: {},
  PDFDataRangeTransport: class {
    constructor(..._args: unknown[]) {}
    abort() {}
  },
  TextLayer: class {},
  getDocument,
}));
vi.mock("pdfjs-dist/build/pdf.worker.min.mjs?url", () => ({ default: "worker.js" }));
vi.mock("pdfjs-dist/web/pdf_viewer.css", () => ({}));
vi.mock("../../ipc/literature", () => ({
  pdfOpen: vi.fn(async () => ({ handle: "h", length: 10, fingerprint: "fp" })),
  pdfClose: vi.fn(async () => {}),
  pdfRange: vi.fn(),
}));
import PdfReader from "./PdfReader";

it("opens documents with the hardened loader options", async () => {
  class RO {
    observe() {}
    disconnect() {}
  }
  vi.stubGlobal("ResizeObserver", RO);
  HTMLElement.prototype.scrollTo = () => {};
  render(
    <PdfReader
      citeKey="k"
      page={1}
      selected={undefined}
      highlights={[]}
      saving={false}
      setPage={() => {}}
      onOpen={() => {}}
      onHighlight={() => {}}
    />,
  );
  await waitFor(() => expect(getDocument).toHaveBeenCalled());
  expect(getDocument).toHaveBeenCalledWith(
    expect.objectContaining({ useWasm: false, disableStream: true, disableWorkerRendering: true }),
  );
  // pdfjs-dist 6.x has no eval font path (isEvalSupported was removed) and scripting is a viewer-level
  // option we never instantiate, so neither is a getDocument option.
  const opts = getDocument.mock.calls[0] as unknown as [Record<string, unknown>];
  expect(opts[0]).not.toHaveProperty("enableScripting");
});
