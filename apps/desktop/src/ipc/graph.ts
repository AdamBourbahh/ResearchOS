import type { GraphData } from "../bindings/GraphData";
import type { GraphScope } from "../bindings/GraphScope";
import { call } from "./core";

/** Positions are laid out by Rust; the UI only draws them. */
export const graphQuery = (scope: GraphScope) => call<GraphData>("graph_query", { scope });
