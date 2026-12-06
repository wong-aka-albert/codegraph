import { ALL_RELATIONS, defaultRecipe, normalizeRecipe, type ViewRecipe } from "./recipe";
import type { Relation, ViewKind } from "../api/types";

const views = new Set<ViewKind>(["architecture", "butterfly", "path", "dsm", "treemap"]);

function boolValue(value: string | null, fallback: boolean): boolean {
  if (value === "1" || value === "true") return true;
  if (value === "0" || value === "false") return false;
  return fallback;
}

function numberValue(value: string | null, fallback: number): number {
  if (value === null) return fallback;
  const parsed = Number(value);
  return Number.isFinite(parsed) ? parsed : fallback;
}

export function serializeRecipe(recipe: ViewRecipe): string {
  const normalized = normalizeRecipe(recipe);
  const params = new URLSearchParams();
  params.set("v", normalized.view);
  if (normalized.focus) params.set("focus", normalized.focus);
  if (normalized.from) params.set("from", normalized.from);
  if (normalized.to) params.set("to", normalized.to);
  params.set("in", String(normalized.hopsIn));
  params.set("out", String(normalized.hopsOut));
  params.set("depth", String(normalized.pathDepth));
  params.set("expanded", [...normalized.expanded].sort().join(","));
  params.set("hide_tests", normalized.filters.hide_tests ? "1" : "0");
  params.set("extracted", normalized.filters.extracted_only ? "1" : "0");
  params.set("relations", [...new Set(normalized.filters.relations)].sort().join(","));
  params.set("reduce", normalized.reduce ? "1" : "0");
  params.set("expand_cross", normalized.expandCross ? "1" : "0");
  params.set("type", normalized.typeOnly ? "1" : "0");
  params.set("audit", normalized.audit ? "1" : "0");
  params.set("impact", normalized.impact ? "1" : "0");
  return params.toString();
}

export function parseRecipe(hash: string): ViewRecipe {
  const defaults = defaultRecipe();
  const raw = hash.startsWith("#") ? hash.slice(1) : hash;
  if (!raw) return defaults;
  const params = new URLSearchParams(raw);
  const requestedView = params.get("v") as ViewKind | null;
  const relations = params.has("relations")
    ? (params.get("relations") ?? "").split(",").filter((value): value is Relation => ALL_RELATIONS.includes(value as Relation))
    : defaults.filters.relations;
  return normalizeRecipe({
    view: requestedView && views.has(requestedView) ? requestedView : defaults.view,
    focus: params.get("focus") || null,
    from: params.get("from") || null,
    to: params.get("to") || null,
    expanded: (params.get("expanded") ?? "").split(",").filter(Boolean),
    filters: {
      hide_tests: boolValue(params.get("hide_tests"), defaults.filters.hide_tests),
      extracted_only: boolValue(params.get("extracted"), defaults.filters.extracted_only),
      relations,
    },
    reduce: boolValue(params.get("reduce"), defaults.reduce),
    expandCross: boolValue(params.get("expand_cross"), defaults.expandCross),
    typeOnly: boolValue(params.get("type"), defaults.typeOnly),
    audit: boolValue(params.get("audit"), defaults.audit),
    impact: boolValue(params.get("impact"), defaults.impact),
    hopsIn: numberValue(params.get("in"), defaults.hopsIn),
    hopsOut: numberValue(params.get("out"), defaults.hopsOut),
    pathDepth: numberValue(params.get("depth"), defaults.pathDepth),
  });
}
