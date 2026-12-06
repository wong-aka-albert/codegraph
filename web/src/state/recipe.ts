import type { Relation, ViewFilters, ViewKind } from "../api/types";

/** 语义视图配方：不保存任何屏幕坐标。 */
export interface ViewRecipe {
  view: ViewKind;
  focus: string | null;
  from: string | null;
  to: string | null;
  expanded: string[];
  filters: ViewFilters;
  reduce: boolean;
  expandCross: boolean;
  typeOnly: boolean;
  audit: boolean;
  impact: boolean;
  hopsIn: number;
  hopsOut: number;
  pathDepth: number;
}

export const ALL_RELATIONS: Relation[] = [
  "calls",
  "references",
  "imports",
  "implements",
  "inherits",
  "uses",
];

export function defaultRecipe(): ViewRecipe {
  return {
    view: "architecture",
    focus: null,
    from: null,
    to: null,
    expanded: [],
    filters: {
      hide_tests: false,
      extracted_only: false,
      relations: [...ALL_RELATIONS],
    },
    reduce: true,
    expandCross: false,
    typeOnly: false,
    audit: false,
    impact: false,
    hopsIn: 1,
    hopsOut: 1,
    pathDepth: 4,
  };
}

export function normalizeRecipe(recipe: ViewRecipe): ViewRecipe {
  return {
    ...recipe,
    expanded: [...new Set(recipe.expanded)].sort(),
    filters: {
      ...recipe.filters,
      relations: [...new Set(recipe.filters.relations)],
    },
    hopsIn: Math.max(1, Math.min(3, recipe.hopsIn)),
    hopsOut: Math.max(1, Math.min(3, recipe.hopsOut)),
    pathDepth: Math.max(1, Math.min(4, recipe.pathDepth)),
  };
}
