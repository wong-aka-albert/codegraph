import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { defaultRecipe } from "../state/recipe";
import { LeftSidebar } from "./LeftSidebar";

const noop = () => {};

function markup(options: {
  view: "contracts" | "data_model";
  recipe?: Partial<ReturnType<typeof defaultRecipe>>;
  businessEmpty?: boolean;
}): string {
  const recipe = { ...defaultRecipe(), view: options.view, ...options.recipe };
  return renderToStaticMarkup(
    <LeftSidebar
      architecture={null}
      recipe={recipe}
      filters={recipe.filters}
      businessEmpty={options.businessEmpty ?? false}
      onRecipe={noop}
      reduce={recipe.reduce}
      expandCross={recipe.expandCross}
      onFilters={noop}
      onReduce={noop}
      onExpandCross={noop}
      onSelect={noop}
      onClose={noop}
    />,
  );
}

describe("左栏：业务视图筛选的唯一入口", () => {
  it("接口契约：健康态/协议/scope/path 前缀/端点上限都在左栏", () => {
    const html = markup({ view: "contracts" });
    expect(html).toContain("接口契约筛选");
    expect(html).toContain("仅已联通");
    expect(html).toContain("仅漂移/孤立");
    expect(html).toContain("HTTP");
    expect(html).toContain("RPC");
    expect(html).toContain("MCP");
    expect(html).toContain("scope");
    expect(html).toContain("path 前缀");
    expect(html).toContain("端点上限");
    // 重置入口只留在工具栏，左栏不重复。
    expect(html).not.toContain("清除契约筛选");
  });

  it("数据模型：焦点表带内联 ×、scope、共写过滤与表上限都在左栏", () => {
    const html = markup({
      view: "data_model",
      recipe: { dataMode: "ownership", dataFocusTable: "table:orders" },
    });
    expect(html).toContain("数据模型筛选");
    expect(html).toContain("焦点表");
    expect(html).toContain("清除焦点表");
    expect(html).toContain("scope");
    expect(html).toContain("只看多域共写");
    expect(html).toContain("表上限");
    // 模式切换在画布工具栏，不在这里重复。
    expect(html).not.toContain("局部聚合 ERD");
  });

  it("ERD 模式下左栏出现 1–2 跳选择", () => {
    const html = markup({
      view: "data_model",
      recipe: { dataMode: "erd", dataErdHops: 2 },
    });
    expect(html).toContain("外键跳数");
    expect(html).toContain("2 跳");
  });

  it("仓库没有该类资产时，左栏只留一句说明而不是整套无效筛选", () => {
    const contracts = markup({ view: "contracts", businessEmpty: true });
    expect(contracts).toContain("没有识别到任何接口契约");
    expect(contracts).not.toContain("仅已联通");
    expect(contracts).not.toContain("端点上限");

    const data = markup({ view: "data_model", businessEmpty: true });
    expect(data).toContain("没有扫描到数据库");
    expect(data).not.toContain("表上限");
    expect(data).not.toContain("只看多域共写");
  });
});