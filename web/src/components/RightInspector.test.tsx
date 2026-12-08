import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { DataClient, PathEdge } from "../api/types";
import { RightInspector } from "./RightInspector";
import type { InspectorNode, InspectorValue } from "./ui";

const noop = () => {};

const client = {
  mode: "http",
  capabilities: { source: false, gitDiff: false },
} as unknown as DataClient;

function node(overrides: Partial<InspectorNode> = {}): InspectorNode {
  return {
    id: "crates/codegraph-core/src/view/arch.rs::architecture_view",
    label: "architecture_view",
    kind: "function",
    file: "crates/codegraph-core/src/view/arch.rs",
    line: 41,
    end_line: 96,
    ...overrides,
  };
}

function markup(
  value: InspectorValue | null,
  handlers: { onFocusButterfly?: (id: string) => void; onBlast?: (id: string) => void; onTraceFlow?: (id: string) => void } = {},
): string {
  return renderToStaticMarkup(
    <RightInspector
      client={client}
      root="E:/repo"
      value={value}
      sourceRequest={null}
      onSource={noop}
      onClose={noop}
      {...handlers}
    />,
  );
}

function link(overrides: Partial<PathEdge> = {}): PathEdge {
  const base: PathEdge = {
    src: "a.rs::caller",
    dst: "b.rs::callee",
    relation: "calls",
    confidence: "EXTRACTED",
    file: "a.rs",
    line: 7,
  };
  return { ...base, ...overrides };
}

describe("右侧检视器：源码 | 引用 双标签与跨视图枢纽", () => {
  const handlers = { onFocusButterfly: noop, onBlast: noop, onTraceFlow: noop };

  it("节点模式给出两个标签、可点的入/出度与三个跨视图动作", () => {
    const html = markup(
      { type: "node", node: node({ in_degree: 2, out_degree: 5 }) },
      handlers,
    );
    expect(html).toContain('class="inspector-tabs"');
    expect(html).toContain("源码");
    expect(html).toContain("引用 (0)");
    expect(html).toContain('class="degree-pill-btn"');
    expect(html).toContain("入度 2");
    expect(html).toContain("出度 5");
    expect(html).toContain("聚焦蝴蝶流");
    expect(html).toContain("查看爆炸半径");
    expect(html).toContain("追踪执行流");
    // 后端模式（http/wasm）不再作为调试标签裸露在标题栏。
    expect(html).not.toContain(">http<");
    expect(html).not.toContain(">wasm<");
  });

  it("非可执行符号没有「追踪执行流」；容器节点降级成只读度数且不给空引用页", () => {
    const struct = markup({ type: "node", node: node({ kind: "struct", in_degree: 1 }) }, handlers);
    expect(struct).toContain("聚焦蝴蝶流");
    expect(struct).not.toContain("追踪执行流");
    expect(struct).toContain("结构体");

    const group = markup({ type: "node", node: node({ id: "group:crates", kind: "group", in_degree: 4, out_degree: 2 }) }, handlers);
    expect(group).not.toContain('class="inspector-actions"');
    expect(group).not.toContain("聚焦蝴蝶流");
    expect(group).not.toContain("查看爆炸半径");
    // 没有符号级引用：不渲染空「引用」标签，度数只读，并给出跨组依赖的指引。
    expect(group).not.toContain('class="inspector-tabs"');
    expect(group).not.toContain("引用 (");
    expect(group).toContain('class="degree-static"');
    expect(group).not.toContain('class="degree-pill-btn"');
    expect(group).toContain("跨组依赖请点画布上的聚合边查看明细");
  });

  it("搜索命中的节点没有度数时不先摆一个 0", () => {
    const html = markup({ type: "node", node: node() }, handlers);
    expect(html).not.toContain("入度 0");
    expect(html).not.toContain("出度 0");
    expect(html).not.toContain('class="degree-cards');
  });

  it("带明细的节点（业务域可能放错的文件）在检视器里逐行列出并可点", () => {
    const html = markup({
      type: "node",
      node: node({
        id: "cluster:7",
        label: "web · types.ts",
        kind: "domain",
        file: null,
        line: 0,
        end_line: 900,
        details: [
          {
            title: "可能放错目录的文件 · 2",
            hint: "这些文件跟本域的来往比跟自己所在目录还多。",
            items: [
              {
                label: "web/src/views/arch/ArchCanvas.tsx",
                note: "现在在 web · 本域 6.5 / 本目录 0.5",
                file: "web/src/state/recipe.ts",
                line: 42,
              },
              { label: "web/src/components/ui.ts" },
            ],
          },
        ],
      }),
    }, handlers);
    expect(html).toContain('class="inspector-details"');
    expect(html).toContain("可能放错目录的文件 · 2");
    expect(html).toContain("本域 6.5 / 本目录 0.5");
    expect(html).toContain("ArchCanvas.tsx");
    // 有证据的行可点，没有位置的行禁用（不假装能跳）。
    expect(html).toContain('class="detail-row"');
    expect(html).toContain("disabled");
  });

  it("边模式不显示双标签，直接列出全部关系证据", () => {
    const html = markup({ type: "edge", title: "Contributing · a → b", links: [link(), link({ line: 9 })] });
    expect(html).not.toContain('class="inspector-tabs"');
    expect(html).toContain("全部关系 · 2");
    expect(html).toContain("Contributing · a → b");
  });
});