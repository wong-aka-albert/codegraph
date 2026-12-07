import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { EntryCandidate } from "../api/types";
import { defaultRecipe } from "../state/recipe";
import { FlowToolbar } from "./FlowToolbar";

const noop = () => {};

function entry(overrides: Partial<EntryCandidate> = {}): EntryCandidate {
  return {
    id: "crates/codegraph-cli/src/main.rs::run",
    label: "run",
    kind: "function",
    entry_kind: "binary_main",
    file: "crates/codegraph-cli/src/main.rs",
    line: 241,
    group: "codegraph-cli",
    reachable_groups: 3,
    out_degree: 14,
    ...overrides,
  };
}

function markup(recipe: ReturnType<typeof defaultRecipe>, entryValue = entry()): string {
  return renderToStaticMarkup(
    <FlowToolbar
      entry={entryValue}
      nodeCount={70}
      stepCount={107}
      laneCount={3}
      truncated
      truncateReason="max_steps"
      recipe={recipe}
      onRecipe={noop}
    />,
  );
}

describe("执行流工具栏（不是全局第二行）", () => {
  it("入口详情工具栏在同一行渲染视图内控件，并带上「在路径追踪中查下游 →」", () => {
    const html = markup({ ...defaultRecipe(), view: "flow", focus: entry().id });
    // 动作在既有 business-toolbar 内，没有额外的全宽行容器。
    expect((html.match(/business-toolbar/g) ?? []).length).toBe(1);
    expect(html.startsWith('<div class="business-toolbar">')).toBe(true);
    expect(html.endsWith("</div>")).toBe(true);
    expect(html).toContain("← 入口候选");
    expect(html).toContain("70 节点 · 107 步 · 3 泳道");
    expect(html).toContain("泳道时序");
    expect(html).toContain("垂直切片");
    expect(html).toContain("已按步数上限截断");
    // 置信度枚举不外露。
    expect(html).not.toContain("EXTRACTED");
    expect(html).not.toContain("INFERRED");
    expect(html).toContain('class="view-action"');
    expect(html).toContain("在路径追踪中查下游 →");
    expect(html).toContain("以 crates/codegraph-cli/src/main.rs::run 为起点追踪下游");
  });

  it("未选入口（旧默认交互）时工具栏照旧，但没有跨视图动作", () => {
    const html = markup({ ...defaultRecipe(), view: "flow", focus: null });
    expect(html).not.toContain("view-action");
    expect(html).not.toContain("在路径追踪中查下游");
    expect(html).toContain("← 入口候选");
  });
});