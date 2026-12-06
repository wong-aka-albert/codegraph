import { describe, expect, it } from "vitest";
import {
  ALL_RELATIONS,
  BOUNDARY_RELATIONS,
  LEGACY_DEFAULT_RELATIONS,
  defaultRecipe,
  migrateLegacyRecipe,
} from "./recipe";

describe("v1 缓存配方迁移", () => {
  it("旧默认的 7 条源码关系会补齐 5 条跨边界关系", () => {
    const legacy = defaultRecipe();
    legacy.filters.relations = [...LEGACY_DEFAULT_RELATIONS];
    const migrated = migrateLegacyRecipe(legacy);
    expect(migrated.filters.relations).toEqual(ALL_RELATIONS);
    for (const relation of BOUNDARY_RELATIONS) {
      expect(migrated.filters.relations).toContain(relation);
    }
  });

  it("顺序不同但集合相同的旧默认也会被识别", () => {
    const legacy = defaultRecipe();
    legacy.filters.relations = [...LEGACY_DEFAULT_RELATIONS].reverse();
    expect(migrateLegacyRecipe(legacy).filters.relations).toHaveLength(ALL_RELATIONS.length);
  });

  it("用户自定义的关系组合原样保留，不被强行加回跨边界关系", () => {
    const custom = defaultRecipe();
    custom.filters.relations = ["calls", "imports"];
    const migrated = migrateLegacyRecipe(custom);
    expect(migrated).toBe(custom);
    expect(migrated.filters.relations).toEqual(["calls", "imports"]);
  });

  it("已经关掉全部跨边界关系（仍是源码 7 条）的显式选择也按旧默认升级", () => {
    // 旧版本无法区分「没动过」与「显式只选 7 条」，按保守口径升级；这是已知取舍。
    const explicit = defaultRecipe();
    explicit.filters.relations = [...LEGACY_DEFAULT_RELATIONS];
    expect(migrateLegacyRecipe(explicit).filters.relations).toContain("calls_endpoint");
  });
});