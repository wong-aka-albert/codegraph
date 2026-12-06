import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { ContractPartyNode, ContractsView as ContractsViewModel } from "../api/types";
import { defaultRecipe } from "../state/recipe";
import { ContractsToolbar } from "./ContractsToolbar";

const noop = () => {};

function fixture(): ContractsViewModel {
  return {
    summary: {
      total_endpoints: 4,
      connected_count: 3,
      dangling_client_count: 1,
      orphan_server_count: 0,
    },
    client_groups: [],
    server_groups: [],
    endpoints: [],
    parties: [],
    edges: [],
    truncated: false,
    total_count: 4,
  };
}

function party(overrides: Partial<ContractPartyNode> = {}): ContractPartyNode {
  return {
    side: "server",
    container_id: "container:crates/codegraph-viz-server",
    id: "crates/codegraph-viz-server/src/api.rs::Bridge::api",
    label: "Bridge::api",
    kind: "method",
    file: "crates/codegraph-viz-server/src/api.rs",
    line: 42,
    ...overrides,
  };
}

function markup(handler: ContractPartyNode | null): string {
  return renderToStaticMarkup(
    <ContractsToolbar
      recipe={{ ...defaultRecipe(), view: "contracts" }}
      data={fixture()}
      handler={handler}
      onRecipe={noop}
      onResetLayout={noop}
      canResetLayout={false}
    />,
  );
}

describe("接口契约工具栏（不是全局第二行）", () => {
  it("选中服务端 Handler 时，在既有工具栏内出现「展开执行流 →」", () => {
    const html = markup(party());
    expect((html.match(/business-toolbar/g) ?? []).length).toBe(1);
    expect(html.startsWith('<div class="business-toolbar contracts-toolbar">')).toBe(true);
    expect(html).toContain('class="view-action"');
    expect(html).toContain("展开执行流 →");
    expect(html).toContain("以 Bridge::api 为入口展开执行流");
    // 汇总、重置与上下文动作留在工具栏；筛选已全部收归左栏，这里不再重复。
    expect(html).toContain("✓ 3");
    expect(html).toContain("重置筛选");
    expect(html).toContain("重置布局");
    expect(html).not.toContain("仅已联通");
    expect(html).not.toContain("path 前缀");
    expect(html).not.toContain('class="contract-protocols"');
  });

  it("未选中服务端 Handler 时不渲染跨视图动作，工具栏高度不变", () => {
    for (const handler of [null, party({ side: "client" }), party({ kind: "file" })]) {
      const html = markup(handler);
      expect(html).not.toContain("view-action");
      expect(html).not.toContain("展开执行流");
      expect(html).toContain("接口契约与跨端通信");
    }
  });

  it("截断时保留预算提示，动作与提示同属一行工具栏", () => {
    const data = { ...fixture(), truncated: true, total_count: 40 };
    const html = renderToStaticMarkup(
      <ContractsToolbar
        recipe={{ ...defaultRecipe(), view: "contracts" }}
        data={data}
        handler={party()}
        onRecipe={noop}
        onResetLayout={noop}
        canResetLayout
      />,
    );
    expect(html).toContain("显示 0/40 端点");
    expect(html).toContain("展开执行流 →");
  });
});