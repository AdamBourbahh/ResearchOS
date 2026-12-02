import type { SearchHit } from "../bindings/SearchHit";
import type { SearchQuery } from "../bindings/SearchQuery";
import type { SearchScope } from "../bindings/SearchScope";
import { call } from "./core";

export const searchQuery = (query: SearchQuery, scope: SearchScope = "workspace") => call<SearchHit[]>("search_query", { query, scope });
