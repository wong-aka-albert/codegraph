import type { ArchParams, ButterflyParams, DomainParams, FlowParams } from "./types";
import { ALL_RELATIONS, type ViewRecipe } from "../state/recipe";

export function archParams(recipe: ViewRecipe): ArchParams {
  return {
    ...recipe.filters,
    relations: [...recipe.filters.relations],
    expanded: [...recipe.expanded],
    reduce: recipe.reduce,
    expand_cross: recipe.expandCross,
  };
}

export function butterflyParams(recipe: ViewRecipe): ButterflyParams {
  const isDefaultRelationSet = recipe.filters.relations.length === ALL_RELATIONS.length
    && ALL_RELATIONS.every((relation) => recipe.filters.relations.includes(relation));
  return {
    ...recipe.filters,
    relations: recipe.typeOnly
      ? ["implements", "inherits", "references", "has_field"]
      : isDefaultRelationSet
        ? ["calls"]
        : [...recipe.filters.relations],
    target: recipe.focus,
    hops_in: recipe.hopsIn,
    hops_out: recipe.hopsOut,
    limit: 50,
    type_only: recipe.typeOnly,
  };
}

export function flowParams(recipe: ViewRecipe): FlowParams {
  return {
    hide_tests: recipe.flowHideTests,
    extracted_only: recipe.filters.extracted_only,
    relations: ["calls"],
    entry: recipe.focus,
    granularity: recipe.flowGranularity,
    max_depth: recipe.flowDepth,
    max_steps: recipe.flowSteps,
    max_nodes: recipe.flowNodes,
    max_visited: 5_000,
    collapse_same_lane: recipe.collapseSameLane,
    collapse_fanout_over: recipe.collapseFanoutOver,
  };
}

export function domainParams(recipe: ViewRecipe): DomainParams {
  return {
    hide_tests: recipe.domainHideTests,
    extracted_only: recipe.filters.extracted_only,
    // references 始终传入核心：旧图没有 has_field 时需要它做明确标记的降级。
    relations: ["has_field", "implements", "inherits", "references"],
    scope: recipe.domainScope,
    limit: recipe.domainLimit,
    hide_isolated: recipe.hideIsolated,
    hide_scaffolding: recipe.hideScaffolding,
    include_signature_refs: recipe.includeSignatureRefs,
  };
}
