import type { ExperimentRun } from "../bindings/ExperimentRun";
import type { Hypothesis } from "../bindings/Hypothesis";
import type { RunDiff } from "../bindings/RunDiff";
import type { RunPage } from "../bindings/RunPage";
import type { RunQuery } from "../bindings/RunQuery";
import type { SeriesRequest } from "../bindings/SeriesRequest";
import { call } from "./core";
import { decodeSeries } from "./binary";
export const labRuns = (query: RunQuery) =>
  call<RunPage>("lab_runs", { query });
export const labRun = (id: string) => call<ExperimentRun>("lab_run", { id });
export const labSeries = async (request: SeriesRequest) =>
  decodeSeries(await call<ArrayBuffer>("lab_series", { request }));
export const labDiff = (left: string, right: string) =>
  call<RunDiff>("lab_diff", { left, right });
export const labExportTable = (runIds: string[], metrics: string[]) =>
  call<string>("lab_export_table", { runIds, metrics });
export const hypothesesList = (offset = 0, limit = 50) =>
  call<Hypothesis[]>("hypotheses_list", { offset, limit });
export const hypothesisRead = (id: string) =>
  call<Hypothesis>("hypothesis_read", { id });
export const hypothesisCreate = (statement: string) =>
  call<Hypothesis>("hypothesis_create", { statement });
