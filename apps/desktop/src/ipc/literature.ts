import type { CitationGraph } from "../bindings/CitationGraph";
import type { CitationQuery } from "../bindings/CitationQuery";
import type { HighlightEdit } from "../bindings/HighlightEdit";
import type { HighlightPage } from "../bindings/HighlightPage";
import type { PaperDetail } from "../bindings/PaperDetail";
import type { PaperImport } from "../bindings/PaperImport";
import type { PaperImportResult } from "../bindings/PaperImportResult";
import type { PaperPage } from "../bindings/PaperPage";
import type { PaperRelation } from "../bindings/PaperRelation";
import type { PaperRelations } from "../bindings/PaperRelations";
import type { PdfAsset } from "../bindings/PdfAsset";
import type { PdfMatch } from "../bindings/PdfMatch";
import type { SotaEdit } from "../bindings/SotaEdit";
import type { SotaPage } from "../bindings/SotaPage";
import type { SotaSummary } from "../bindings/SotaSummary";
import { call } from "./core";

export const papersList = (text: string, offset = 0, limit = 50) =>
  call<PaperPage>("papers_list", { text, offset, limit });
export const paperDetail = (key: string) =>
  call<PaperDetail>("paper_detail", { key });
export const paperImport = (source: PaperImport) =>
  call<PaperImportResult>("paper_import", { source });
export const pdfOpen = (key: string) =>
  call<PdfAsset>("paper_pdf_open", { key });
export const pdfRange = (handle: string, offset: number, length: number) =>
  call<ArrayBuffer>("paper_pdf_range", { handle, offset, length });
export const pdfClose = (handle: string) =>
  call<void>("paper_pdf_close", { handle });
export const pdfFind = (key: string, text: string) =>
  call<PdfMatch[]>("paper_pdf_find", { key, text });
export const paperHighlights = (key: string) =>
  call<HighlightPage>("paper_highlights", { key });
export const editHighlight = (
  key: string,
  revision: string,
  edit: HighlightEdit,
) => call<HighlightPage>("paper_highlight_edit", { key, revision, edit });
export const paperRelations = (key: string) =>
  call<PaperRelations>("paper_relations", { key });
export const editRelation = (
  key: string,
  revision: string,
  relation: PaperRelation,
  remove = false,
) =>
  call<PaperRelations>("paper_relation_edit", {
    key,
    revision,
    relation,
    remove,
  });
export const citationGraph = (scope: CitationQuery) =>
  call<CitationGraph>("citation_graph", { scope });
export const sotaList = () => call<SotaSummary[]>("sota_list");
export const sotaCreate = (
  id: string,
  name: string,
  description: string | null,
) => call<SotaSummary>("sota_create", { id, name, description });
export const sotaPage = (
  id: string,
  offset = 0,
  limit = 50,
  sort: string | null = null,
  descending: boolean | null = null,
  paper: string | null = null,
) =>
  call<SotaPage>("sota_page", { id, offset, limit, sort, descending, paper });
export const sotaEdit = (id: string, revision: string, edit: SotaEdit) =>
  call<string>("sota_edit", { id, revision, edit });
export const sotaExport = (id: string) => call<string>("sota_export", { id });
