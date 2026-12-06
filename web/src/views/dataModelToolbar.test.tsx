import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { DataModelView, DataTableNode } from "../api/types";
import { defaultRecipe } from "../state/recipe";
import { DataModelToolbar } from "./DataModelToolbar";

const noop = () => {};

function table(overrides: Partial<DataTableNode> = {}): DataTableNode {
  return {
    id: "table:orders",
    label: "orders",
    ownership_status: "shared_write",
    file: "db/migrations/001_init.sql",
    line: 12,
    signature: "id: bigint PK, user_id: bigint FK",
    columns_summary: "id: bigint PK, user_id: bigint FK",
    is_implicit: false,
    is_shared_write: true,
    read_count: 3,
    write_count: 4,
    writer_groups: ["crates/orders", "crates/billing"],
    reader_groups: ["crates/reports"],
    foreign_key_out_count: 1,
    foreign_key_in_count: 0,
    degree: 8,
    hop: 0,
    container_id: "container:db",
    group: "db",
    ...overrides,
  };
}

function fixture(overrides: Partial<DataModelView> = {}): DataModelView {
  return {
    mode: "ownership",
    erd_hops: 1,
    summary: {
      total_tables: 7,
      shared_write_count: 2,
      implicit_count: 1,
      single_owner_count: 3,
      read_only_count: 2,
      foreign_key_count: 5,
    },
    containers: [],
    tables: [table()],
    parties: [],
    edges: [],
    truncated: false,
    total_count: 7,
    hints: [],
    ...overrides,
  };
}

interface Options {
  table?: DataTableNode | null;
  view?: Partial<DataModelView>;
  recipe?: Partial<ReturnType<typeof defaultRecipe>>;
  canResetLayout?: boolean;
}

function markup({ table: selected = null, view, recipe, canResetLayout = false }: Options = {}): string {
  return renderToStaticMarkup(
    <DataModelToolbar
      recipe={{ ...defaultRecipe(), view: "data_model", ...recipe }}
      data={fixture(view)}
      table={selected}
      onRecipe={noop}
      onResetLayout={noop}
      canResetLayout={canResetLayout}
      onImpact={noop}
    />,
  );
}

describe("数据模型工具栏（不是全局第二行）", () => {
  it("只留模式切换、汇总、Blast 与重置：筛选全部收归左栏", () => {
    const html = markup();
    expect((html.match(/business-toolbar/g) ?? []).length).toBe(1);
    expect(html.startsWith('<div class="business-toolbar data-model-toolbar">')).toBe(true);
    expect(html).toContain("DATA MODEL");
    expect(html).toContain("表读写所有权");
    expect(html).toContain("所有权");
    expect(html).toContain("局部 ERD");
    expect(html).toContain("共 7");
    expect(html).toContain("⚠ 2 共写");
    expect(html).toContain("隐式 1");
    expect(html).toContain("单域 3");
    expect(html).toContain("只读 2");
    expect(html).toContain("FK 5");
    expect(html).toContain("重置筛选");
    expect(html).toContain("重置布局");
    // 这些筛选控件的新家在左栏，工具栏不再重复渲染。
    expect(html).not.toContain('class="contract-field"');
    expect(html).not.toContain('class="data-hops"');
    expect(html).not.toContain("仅多域共写");
  });

  it("未选中表时不渲染 Blast Radius；选中表时给出真实 impact 动作", () => {
    expect(markup()).not.toContain("Blast Radius");
    const selected = markup({ table: table() });
    expect(selected).toContain("view-action");
    expect(selected).toContain("Blast Radius · orders");
    expect(selected).toContain("以 table:orders 为目标运行真实 impact 查询");
  });

  it("ERD 模式下标题与焦点表跟随投影，不再渲染跳数按钮", () => {
    const erd = markup({
      view: { mode: "erd", erd_hops: 2, focus_table: "table:orders" },
      recipe: { dataMode: "erd", dataErdHops: 2, dataFocusTable: "table:orders" },
    });
    expect(erd).toContain("局部聚合 ERD");
    expect(erd).toContain("table:orders");
    expect(erd).not.toContain("ERD 外键跳数");
  });

  it("焦点表 chip 自带一键清除：左栏折叠时也能退出单表视图", () => {
    const html = markup({
      view: { focus_table: "table:orders" },
      recipe: { dataMode: "ownership", dataFocusTable: "table:orders" },
    });
    expect(html).toContain('class="focus-chip"');
    expect(html).toContain('aria-label="清除焦点表"');
    expect(html).toContain("清除焦点表，回到自动选择");
    // 没有焦点表时不该出现清除按钮。
    expect(markup()).not.toContain('aria-label="清除焦点表"');
  });

  it("截断时保留预算提示，与汇总同属一行工具栏", () => {
    const html = markup({ view: { truncated: true, total_count: 40 }, table: table() });
    expect(html).toContain("显示 1/40 表");
    expect(html).toContain("Blast Radius · orders");
    expect((html.match(/business-toolbar/g) ?? []).length).toBe(1);
  });
});