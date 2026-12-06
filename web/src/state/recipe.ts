import type { FlowLaneGranularity, Relation, ViewFilters, ViewKind } from "../api/types";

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
  flowGranularity: FlowLaneGranularity;
  flowDepth: number;
  flowSteps: number;
  flowNodes: number;
  flowHideTests: boolean;
  collapseSameLane: boolean;
  collapseFanoutOver: number;
  flowMode: "timeline" | "topology";
  domainScope: string | null;
  domainLimit: number;
  domainHideTests: boolean;
  hideIsolated: boolean;
  hideScaffolding: boolean;
  includeSignatureRefs: boolean;
}

export const ALL_RELATIONS: Relation[] = [
  "calls",
  "references",
  "has_field",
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
    flowGranularity: "group",
    flowDepth: 5,
    flowSteps: 120,
    flowNodes: 80,
    flowHideTests: true,
    collapseSameLane: false,
    collapseFanoutOver: 25,
    flowMode: "timeline",
    domainScope: null,
    domainLimit: 36,
    domainHideTests: true,
    hideIsolated: true,
    hideScaffolding: true,
    includeSignatureRefs: false,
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
    flowDepth: Math.max(1, Math.min(8, Math.round(recipe.flowDepth))),
    flowSteps: Math.max(10, Math.min(400, Math.round(recipe.flowSteps))),
    flowNodes: Math.max(10, Math.min(200, Math.round(recipe.flowNodes))),
    collapseFanoutOver: Math.max(0, Math.min(10_000, Math.round(recipe.collapseFanoutOver))),
    domainLimit: Math.max(10, Math.min(200, Math.round(recipe.domainLimit))),
  };
}
