import { describe, expect, it } from "vitest";
import { archParams, butterflyParams } from "./params";
import { defaultRecipe } from "../state/recipe";

describe("DataClient 参数投影", () => {
  it("过滤器、展开容器和约简变更完整传给架构客户端", () => {
    const recipe = defaultRecipe();
    recipe.filters = {
      hide_tests: true,
      extracted_only: true,
      relations: ["imports", "calls"],
    };
    recipe.expanded = ["crates/core"];
    recipe.reduce = true;
    recipe.expandCross = true;
    expect(archParams(recipe)).toEqual({
      hide_tests: true,
      extracted_only: true,
      relations: ["imports", "calls"],
      expanded: ["crates/core"],
      reduce: true,
      expand_cross: true,
    });
  });

  it("蝴蝶流传递焦点、深度、关系与类型镜头", () => {
    const recipe = defaultRecipe();
    recipe.focus = "src/lib.rs::run";
    recipe.hopsIn = 2;
    recipe.hopsOut = 3;
    recipe.filters.relations = ["references"];
    expect(butterflyParams(recipe)).toMatchObject({
      target: "src/lib.rs::run",
      hops_in: 2,
      hops_out: 3,
      relations: ["references"],
      type_only: false,
    });
    recipe.typeOnly = true;
    expect(butterflyParams(recipe).relations).toEqual(["implements", "inherits", "references"]);
    expect(butterflyParams(recipe).type_only).toBe(true);
  });
});
