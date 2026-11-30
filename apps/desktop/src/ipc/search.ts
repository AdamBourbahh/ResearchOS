import type { SearchHit } from "../bindings/SearchHit";
import type { SearchQuery } from "../bindings/SearchQuery";
import { call } from "./core";

export const searchQuery = (query: SearchQuery) => call<SearchHit[]>("search_query", { query });