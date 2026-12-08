import { describe, expect, it } from "vitest";
import type { DsmItem } from "../api/types";
import { dsmParams } from "../api/params";
import { defaultRecipe } from "../state/recipe";
import {
  DSM_LIMITS,
  autoCellForCount,
  canDrillItem,
  commonDirectory,
  drillRecipe,
  dsmLimitLabel,
  cycleLabel,
  scopeTrail,
  withDsmGranularity,
  withDsmLimit,
  withDsmScope,
} from "./dsmDrill";

describe("DSM 工具栏：全量默认值与三档粒度", () => {
  it("默认就是「全部（不截断）」，请求里如实发出 limit=0", () => {
    const recipe = defaultRecipe();
    expect(recipe.dsmLimit).toBe(0);
    expect(DSM_LIMITS[0]).toBe(0);
    expect(dsmLimitLabel(0)).toBe("全部（不截断）");
    expect(dsmLimitLabel(2_000)).toBe("2000");
    expect(dsmParams(recipe).limit).toBe(0);
  });

  it("下拉切到 500 再切回 0，配方与请求参数同步", () => {
    const capped = withDsmLimit(defaultRecipe(), "500");
    expect(capped.dsmLimit).toBe(500);
    expect(dsmParams(capped).limit).toBe(500);
    const restored = withDsmLimit(capped, "0");
    expect(restored.dsmLimit).toBe(0);
    expect(dsmParams(restored).limit).toBe(0);
    // 非法输入回落到「全部」，不会把 0 误判成空值。
    expect(withDsmLimit(capped, "").dsmLimit).toBe(0);
    expect(withDsmLimit(capped, "-5").dsmLimit).toBe(0);
  });

  it("粒度切到目录，面包屑「全部」把作用域清空", () => {
    const scoped = withDsmScope(withDsmGranularity(defaultRecipe(), "directory"), "src/api");
    expect(scoped.dsmGranularity).toBe("directory");
    expect(scoped.dsmScope).toBe("src/api");
    expect(dsmParams(scoped)).toMatchObject({ granularity: "directory", scope: "src/api" });

    const back = withDsmScope(scoped, null);
    expect(back.dsmScope).toBeNull();
    expect(dsmParams(back).scope).toBeNull();
    expect(withDsmGranularity(scoped, "module").dsmGranularity).toBe("group");
  });

  it("作用域面包屑按层级给出可点路径", () => {
    expect(scopeTrail(null)).toEqual([{ label: "全部", path: null }]);
    expect(scopeTrail("src/api")).toEqual([
      { label: "全部", path: null },
      { label: "src", path: "src" },
      { label: "api", path: "src/api" },
    ]);
  });
});

describe("DSM 行头下钻", () => {
  const item = (overrides: Partial<DsmItem> = {}): DsmItem => ({
    id: "group:src",
    label: "src",
    path: "src",
    kind: "group",
    file_count: 40,
    symbol_count: 120,
    loc: 3_000,
    scc_id: null,
    topo_layer: 0,
    is_cycle: false,
    ...overrides,
  });

  it("只有还有文件的聚合项才可下钻", () => {
    expect(canDrillItem(item(), null)).toBe(true);
    expect(canDrillItem(item({ kind: "directory", path: "src/api", file_count: 3 }), "src")).toBe(true);
    expect(canDrillItem(item({ kind: "file", file_count: 1 }), null)).toBe(false);
    expect(canDrillItem(item({ file_count: 0 }), null)).toBe(false);
    expect(canDrillItem(item({ path: "(root)" }), null)).toBe(false);
    // 已经在同一个作用域里，再钻一次矩阵不会变化。
    expect(canDrillItem(item(), "src")).toBe(false);
    expect(canDrillItem(undefined, null)).toBe(false);
  });

  it("下钻配方：分组先看目录聚合，目录直接摊成文件级，并重置为全部不截断", () => {
    const recipe = { ...defaultRecipe(), view: "dsm" as const, dsmLimit: 500, dsmScope: null };
    expect(drillRecipe(recipe, item())).toMatchObject({
      view: "dsm",
      dsmScope: "src",
      dsmGranularity: "directory",
      dsmLimit: 0,
    });
    expect(drillRecipe(recipe, item({ kind: "directory", path: "src/api" }))).toMatchObject({
      dsmScope: "src/api",
      dsmGranularity: "file",
    });
  });

  it("大矩阵首屏自适应格子边长", () => {
    expect(autoCellForCount(5_000)).toBe(3);
    expect(autoCellForCount(2_001)).toBe(3);
    expect(autoCellForCount(2_000)).toBe(6);
    expect(autoCellForCount(900)).toBe(6);
    expect(autoCellForCount(800)).toBe(12);
    expect(autoCellForCount(401)).toBe(12);
  });
});

describe("DSM → 架构图的定位", () => {
  it("取两条耦合路径的最深共同目录作为作用域", () => {
    expect(commonDirectory(["src/api/routes.rs", "src/db/repo.rs"])).toBe("src");
    expect(commonDirectory(["src/api/routes.rs", "src/api/auth.rs"])).toBe("src/api");
    expect(commonDirectory(["crates/a", "crates/b"])).toBe("crates");
    // 同一条路径就是它自己所在的目录。
    expect(commonDirectory(["src/api/routes.rs", "src/api/routes.rs"])).toBe("src/api");
  });

  it("没有共同目录时回到全仓顶层分组", () => {
    expect(commonDirectory(["main.rs", "lib.rs"])).toBeNull();
    expect(commonDirectory(["src/a.rs", "web/b.ts"])).toBeNull();
    expect(commonDirectory([])).toBeNull();
  });
});
describe("「下一循环」的计数口径", () => {
  it("还没跳过时只说总数，跳过之后显示当前是第几个", () => {
    expect(cycleLabel(null, 3)).toBe("(共 3 个)");
    expect(cycleLabel(0, 3)).toBe("(1/3)");
    expect(cycleLabel(2, 3)).toBe("(3/3)");
    expect(cycleLabel(0, 0)).toBe("");
  });
});
