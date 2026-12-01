import { Channel } from "@tauri-apps/api/core";
import type { ConceptCatalog } from "../bindings/ConceptCatalog";
import type { ExportProgress } from "../bindings/ExportProgress";
import type { ExportReceipt } from "../bindings/ExportReceipt";
import type { ReviewQueue } from "../bindings/ReviewQueue";
import type { ReviewRequest } from "../bindings/ReviewRequest";
import type { StudyExport } from "../bindings/StudyExport";
import { call } from "./core";

export const studyQueue = () => call<ReviewQueue>("study_queue");
export const studyReview = (request: ReviewRequest) => call<void>("study_review", { request });
export const studyConcepts = () => call<ConceptCatalog>("study_concepts");
export const studyExport = (kind: StudyExport, onProgress: (progress: ExportProgress) => void) => {
  const progress = new Channel<ExportProgress>();
  progress.onmessage = onProgress;
  return call<ExportReceipt | null>("study_export", { kind, progress });
};
