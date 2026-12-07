import { describe, expect, it } from "vitest";
import type { ViewKind } from "../api/types";
import {
  CATEGORY_STORAGE_KEY,
  VIEW_CATEGORIES,
  VIEW_DESCRIPTIONS,
  VIEW_LABELS,
  categoryOfView,
  createCategoryMemory,
  isViewKind,
  menuKeyCommand,
  subviewDescription,
  targetViewForCategory,
  viewsOfCategory,
  type StorageLike,
} from "./navCategories";

function memoryStorage(initial: Record<string, string> = {}): StorageLike & { data: Record<string, string> } {
  const data = { ...initial };
  return {
    data,
    getItem: (key) => data[key] ?? null,
    setItem: (key, value) => {
      data[key] = value;
    },
  };
}

describe("顶栏三大类导航映射", () => {
  it("11 个扁平视图恰好分到 3 个正交大类（模块结构 4 个、调用流转 4 个、领域 3 个）", () => {
    const expected: Record<ViewKind, string> = {
      architecture: "structure",
      dsm: "structure",
      treemap: "structure",
      reflexion: "structure",
      flow: "flow",
      butterfly: "flow",
      path: "flow",
      events: "flow",
      domain: "domain",
      contracts: "domain",
      data_model: "domain",
    };
    for (const [view, category] of Object.entries(expected) as Array<[ViewKind, string]>) {
      expect(categoryOfView(view)).toBe(category);
    }
    expect(VIEW_CATEGORIES.map((category) => category.label)).toEqual([
      "模块结构",
      "调用流转",
      "领域与契约",
    ]);
    for (const category of VIEW_CATEGORIES) {
      expect(viewsOfCategory(category.id)).toHaveLength(
        category.id === "domain" ? 3 : 4,
      );
    }
    expect(Object.keys(VIEW_LABELS).sort()).toEqual(Object.keys(expected).sort());
  });

  it("合法视图包含旧 7 个值、契约/数据模型、reflexion 与 events，未知值一律拒绝", () => {
    for (const view of [
      "architecture", "dsm", "treemap", "flow", "butterfly", "path", "domain", "contracts", "data_model", "reflexion", "events",
    ]) {
      expect(isViewKind(view)).toBe(true);
    }
    expect(isViewKind("unknown")).toBe(false);
    expect(isViewKind("")).toBe(false);
    expect(isViewKind(null)).toBe(false);
    expect(isViewKind(undefined)).toBe(false);
  });

  it("点击大类恢复最近访问视图；已在同类时保持当前视图；无记忆回退首视图", () => {
    const storage = memoryStorage();
    const memory = createCategoryMemory(storage);
    memory.remember("treemap");
    memory.remember("butterfly");
    memory.remember("contracts");

    expect(targetViewForCategory("structure", "flow", memory)).toBe("treemap");
    expect(targetViewForCategory("flow", "architecture", memory)).toBe("butterfly");
    expect(targetViewForCategory("domain", "path", memory)).toBe("contracts");
    // 已在该大类：重复点击不跳回最近视图之外。
    expect(targetViewForCategory("domain", "domain", memory)).toBe("domain");

    const empty = createCategoryMemory(null);
    expect(targetViewForCategory("structure", "flow", empty)).toBe("architecture");
    expect(targetViewForCategory("flow", "architecture", empty)).toBe("flow");
    expect(targetViewForCategory("domain", "flow", empty)).toBe("domain");
  });

  it("最近视图按大类持久化，非法/跨类值被丢弃", () => {
    const storage = memoryStorage();
    const first = createCategoryMemory(storage);
    first.remember("dsm");
    first.remember("path");
    expect(JSON.parse(storage.data[CATEGORY_STORAGE_KEY] ?? "{}")).toEqual({
      structure: "dsm",
      flow: "path",
    });

    const reloaded = createCategoryMemory(storage);
    expect(reloaded.get("structure")).toBe("dsm");
    expect(reloaded.get("flow")).toBe("path");
    expect(reloaded.get("domain")).toBeNull();

    const corrupted = createCategoryMemory(memoryStorage({
      [CATEGORY_STORAGE_KEY]: JSON.stringify({
        structure: "contracts",
        flow: "unknown",
        domain: 42,
      }),
    }));
    expect(corrupted.get("structure")).toBeNull();
    expect(corrupted.get("flow")).toBeNull();
    expect(corrupted.get("domain")).toBeNull();
  });

  it("浮层说明对 11 个子视图齐全且互不相同", () => {
    const kinds = Object.keys(VIEW_DESCRIPTIONS) as ViewKind[];
    expect(kinds.sort()).toEqual(Object.keys(VIEW_LABELS).sort());
    for (const view of kinds) {
      const text = subviewDescription(view);
      expect(text.length).toBeGreaterThan(0);
      expect(text).not.toContain("undefined");
    }
    expect(new Set(kinds.map(subviewDescription)).size).toBe(kinds.length);
  });

  it("浮层键盘语义：Escape/Tab 关闭，方向键与 Home/End 组内循环", () => {
    expect(menuKeyCommand("Escape", 0, 3)).toEqual({ type: "close" });
    expect(menuKeyCommand("Tab", 1, 3)).toEqual({ type: "close" });
    expect(menuKeyCommand("ArrowDown", 0, 3)).toEqual({ type: "focus", index: 1 });
    expect(menuKeyCommand("ArrowRight", 2, 3)).toEqual({ type: "focus", index: 0 });
    expect(menuKeyCommand("ArrowUp", 0, 3)).toEqual({ type: "focus", index: 2 });
    expect(menuKeyCommand("ArrowLeft", 1, 3)).toEqual({ type: "focus", index: 0 });
    expect(menuKeyCommand("Home", 2, 3)).toEqual({ type: "focus", index: 0 });
    expect(menuKeyCommand("End", 0, 3)).toEqual({ type: "focus", index: 2 });
    // 其他按键不拦截：Tab 之外的回车/空格仍交给按钮自身的激活行为。
    expect(menuKeyCommand("Enter", 0, 3)).toBeNull();
    expect(menuKeyCommand(" ", 0, 3)).toBeNull();
    expect(menuKeyCommand("a", 0, 3)).toBeNull();
    // 空列表不会产生越界下标。
    expect(menuKeyCommand("ArrowDown", 0, 0)).toEqual({ type: "focus", index: 0 });
  });

  it("localStorage 读写抛错时退化为内存记忆而不是崩溃", () => {
    let writes = 0;
    const broken: StorageLike = {
      getItem: () => {
        throw new Error("private mode");
      },
      setItem: () => {
        writes += 1;
        throw new Error("quota exceeded");
      },
    };
    const memory = createCategoryMemory(broken);
    expect(memory.get("flow")).toBeNull();
    expect(() => memory.remember("contracts")).not.toThrow();
    expect(writes).toBe(1);
    expect(memory.get("domain")).toBe("contracts");
    expect(targetViewForCategory("domain", "architecture", memory)).toBe("contracts");
  });
});