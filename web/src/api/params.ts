import type { ArchParams, ButterflyParams } from "./types";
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
      ? ["implements", "inherits", "references"]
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
