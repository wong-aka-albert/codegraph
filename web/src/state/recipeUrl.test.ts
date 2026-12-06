import { describe, expect, it } from "vitest";
import { defaultRecipe } from "./recipe";
import { parseRecipe, serializeRecipe } from "./recipeUrl";

describe("View Recipe URL 持久化", () => {
  it("所有语义字段完整往返且坐标不存在", () => {
    const recipe = defaultRecipe();
    recipe.view = "path";
    recipe.focus = "src/lib.rs::run";
    recipe.from = "a";
    recipe.to = "b";
    recipe.expanded = ["crates/z", "crates/a", "crates/a"];
    recipe.filters = { hide_tests: true, extracted_only: true, relations: ["uses", "calls"] };
    recipe.reduce = true;
    recipe.expandCross = true;
    recipe.typeOnly = true;
    recipe.audit = true;
    recipe.impact = true;
    recipe.hopsIn = 3;
    recipe.hopsOut = 2;
    recipe.pathDepth = 2;
    recipe.flowGranularity = "file";
    recipe.flowDepth = 7;
    recipe.flowSteps = 200;
    recipe.flowNodes = 100;
    recipe.flowHideTests = false;
    recipe.collapseSameLane = true;
    recipe.collapseFanoutOver = 12;
    recipe.flowMode = "topology";
    recipe.domainScope = "crates/codegraph-core";
    recipe.domainLimit = 120;
    recipe.domainHideTests = false;
    recipe.hideIsolated = false;
    recipe.hideScaffolding = false;
    recipe.includeSignatureRefs = true;
    const encoded = serializeRecipe(recipe);
    const decoded = parseRecipe(`#${encoded}`);
    expect(decoded).toEqual({
      ...recipe,
      expanded: ["crates/a", "crates/z"],
      filters: { ...recipe.filters, relations: ["calls", "uses"] },
    });
    expect(serializeRecipe(decoded)).toBe(encoded);
    expect(encoded).not.toContain("position");
    expect(encoded).not.toContain("x=");
  });

  it("未知视图、非法数字和关系使用安全回退", () => {
    const decoded = parseRecipe("v=unknown&in=NaN&out=99&depth=99&relations=calls,invalid,calls");
    expect(decoded.view).toBe("architecture");
    expect(decoded.hopsIn).toBe(1);
    expect(decoded.hopsOut).toBe(3);
    expect(decoded.pathDepth).toBe(4);
    expect(decoded.filters.relations).toEqual(["calls"]);
    expect(decoded.flowDepth).toBe(5);
    expect(decoded.flowHideTests).toBe(true);
    expect(decoded.domainLimit).toBe(36);
    expect(decoded.hideScaffolding).toBe(true);
    expect(parseRecipe("").view).toBe("architecture");
    expect(parseRecipe("v=flow").flowGranularity).toBe("group");
    expect(parseRecipe("v=domain").domainScope).toBeNull();
  });
});
