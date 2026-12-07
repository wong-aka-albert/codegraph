/**
 * 顶栏导航分组、「大类最近访问视图」记忆与锚定浮层的键盘语义。
 *
 * 本文件包含:
 * - [`ViewCategory`]/[`VIEW_CATEGORIES`]/[`VIEW_LABELS`] —3 大类与 9 个子视图的纯数据映射;
 * - [`VIEW_DESCRIPTIONS`]/[`subviewDescription`] —浮层里每个子视图的一句话说明;
 * - [`categoryOfView`]/[`isViewKind`]/[`viewsOfCategory`]/[`targetViewForCategory`] —纯函数派生，
 *   不改 URL 中扁平 `v=` 的语义;
 * - [`menuKeyCommand`] —浮层按键语义（Escape/Tab 关闭，↑↓←→/Home/End 组内移动）;
 * - [`createCategoryMemory`] —最近视图记忆;`localStorage` 不可用或写入失败时退化为内存记忆。
 *
 * 约束:大类只是 UI 分组;子视图只出现在锚定浮层里，不占顶栏之外的文档流高度;
 * 所有旧 `#v=...` 链接必须 100% 继续可解析。
 */

import type { ViewKind } from "../api/types";

export type ViewCategory = "structure" | "flow" | "domain";

export interface ViewCategoryMeta {
  id: ViewCategory;
  label: string;
  views: readonly ViewKind[];
}

export const VIEW_CATEGORIES: readonly ViewCategoryMeta[] = [
  { id: "structure", label: "模块结构", views: ["architecture", "dsm", "treemap", "reflexion"] },
  { id: "flow", label: "调用流转", views: ["flow", "butterfly", "path", "events"] },
  { id: "domain", label: "领域与契约", views: ["domain", "contracts", "data_model"] },
];

export const VIEW_LABELS: Record<ViewKind, string> = {
  architecture: "分层架构",
  dsm: "DSM",
  treemap: "Treemap",
  reflexion: "域聚类与反射",
  events: "异步事件流",
  flow: "执行流",
  butterfly: "蝴蝶流",
  path: "路径追踪",
  domain: "领域模型",
  contracts: "接口契约",
  data_model: "数据模型",
};

/** 浮层条目的一句话说明；纯展示数据，不新增任何分类语义。 */
export const VIEW_DESCRIPTIONS: Record<ViewKind, string> = {
  architecture: "分层与依赖推断出的模块层级",
  dsm: "模块 × 模块依赖矩阵与环路",
  treemap: "按代码体积铺排并着色依赖",
  reflexion: "确定性业务域聚类与 arch.toml 四态校验",
  events: "发布方 → 事件通道 → 消费方的异步消息链路",
  flow: "从业务入口展开的有序调用",
  butterfly: "选中符号的上下游调用扇面",
  path: "两个符号之间的最短依赖链",
  domain: "领域类型、角色与实现关系",
  contracts: "HTTP / RPC / MCP 端点与处理方",
  data_model: "数据表读写所有权与 1–2 跳局部 ERD",
};

export function subviewDescription(view: ViewKind): string {
  return VIEW_DESCRIPTIONS[view];
}

const ALL_VIEWS: readonly ViewKind[] = VIEW_CATEGORIES.flatMap((category) => [...category.views]);
const viewSet = new Set<string>(ALL_VIEWS);

/** 扁平 `v=` 值的合法集合;旧 7 个值与新增 2 个值都包含在内。 */
export function isViewKind(value: string | null | undefined): value is ViewKind {
  return value !== null && value !== undefined && viewSet.has(value);
}

/** 大类由视图纯函数派生;不存在第二份分类表。 */
export function categoryOfView(view: ViewKind): ViewCategory {
  switch (view) {
    case "architecture":
    case "dsm":
    case "treemap":
    case "reflexion":
      return "structure";
    case "flow":
    case "butterfly":
    case "path":
    case "events":
      return "flow";
    case "domain":
    case "contracts":
    case "data_model":
      return "domain";
  }
}

export function categoryLabel(category: ViewCategory): string {
  return VIEW_CATEGORIES.find((item) => item.id === category)?.label ?? category;
}

export function viewsOfCategory(category: ViewCategory): readonly ViewKind[] {
  return VIEW_CATEGORIES.find((item) => item.id === category)?.views ?? [];
}

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export const CATEGORY_STORAGE_KEY = "codegraph.view-category.v1";

export interface CategoryMemory {
  /** 该大类最近访问的子视图;没有有效记忆时返回 `null`。 */
  get(category: ViewCategory): ViewKind | null;
  /** 记录一次访问;只保留每个大类最近的一个子视图。 */
  remember(view: ViewKind): void;
}

type CategoryMap = Partial<Record<ViewCategory, ViewKind>>;

function parseCategoryMap(raw: string): CategoryMap {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return {};
    const result: CategoryMap = {};
    for (const category of VIEW_CATEGORIES) {
      const candidate = (parsed as Record<string, unknown>)[category.id];
      if (typeof candidate !== "string" || !isViewKind(candidate)) continue;
      if (categoryOfView(candidate) !== category.id) continue;
      result[category.id] = candidate;
    }
    return result;
  } catch {
    return {};
  }
}

/**
 * 创建最近视图记忆。
 *
 * `storage` 为 `null` 或读写抛错（隐私模式、配额、跨域沙箱）时，本次会话仍保留内存记忆，
 * 只是刷新后回到该大类的默认首视图。
 */
export function createCategoryMemory(
  storage: StorageLike | null,
  key = CATEGORY_STORAGE_KEY,
): CategoryMemory {
  let memory: CategoryMap = {};
  if (storage) {
    try {
      const raw = storage.getItem(key);
      if (raw) memory = parseCategoryMap(raw);
    } catch {
      memory = {};
    }
  }
  return {
    get(category) {
      const view = memory[category];
      if (!view) return null;
      return categoryOfView(view) === category ? view : null;
    },
    remember(view) {
      const category = categoryOfView(view);
      memory = { ...memory, [category]: view };
      if (!storage) return;
      try {
        storage.setItem(key, JSON.stringify(memory));
      } catch {
        // 写入被禁用时保留内存记忆，UI 行为不退化。
      }
    },
  };
}

/** 浏览器存储访问本身也可能抛错，因此在这里统一兜底。 */
export function browserCategoryStorage(): StorageLike | null {
  if (typeof window === "undefined") return null;
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

/**
 * 点击大类时应该切换到哪个子视图:
 * - 已在该大类 → 保持当前视图（重复点击不跳走）;
 * - 否则恢复该大类最近访问视图;
 * - 没有记忆 → 该大类第一个子视图。
 */
export function targetViewForCategory(
  category: ViewCategory,
  current: ViewKind,
  memory: Pick<CategoryMemory, "get">,
): ViewKind {
  if (categoryOfView(current) === category) return current;
  const remembered = memory.get(category);
  if (remembered && categoryOfView(remembered) === category) return remembered;
  return viewsOfCategory(category)[0] ?? current;
}

export type MenuMove = "next" | "prev" | "first" | "last";

/** 浮层按键语义：Escape/Tab 关闭，↑/→ 下一个、↑/← 上一个，Home/End 首尾，其余不拦截。 */
export type MenuKeyCommand =
  | { type: "close" }
  | { type: "focus"; index: number }
  | null;

function menuMoveFor(key: string): MenuMove | null {
  switch (key) {
    case "ArrowDown":
    case "ArrowRight":
      return "next";
    case "ArrowUp":
    case "ArrowLeft":
      return "prev";
    case "Home":
      return "first";
    case "End":
      return "last";
    default:
      return null;
  }
}

/** 计算移动后的焦点下标；首尾循环，`count<=0` 时回到 0。 */
function menuIndexAfter(move: MenuMove, index: number, count: number): number {
  if (count <= 0) return 0;
  const safe = ((index % count) + count) % count;
  switch (move) {
    case "next":
      return (safe + 1) % count;
    case "prev":
      return (safe - 1 + count) % count;
    case "first":
      return 0;
    case "last":
      return count - 1;
  }
}

export function menuKeyCommand(key: string, index: number, count: number): MenuKeyCommand {
  if (key === "Escape" || key === "Tab") return { type: "close" };
  const move = menuMoveFor(key);
  if (!move) return null;
  return { type: "focus", index: menuIndexAfter(move, index, count) };
}