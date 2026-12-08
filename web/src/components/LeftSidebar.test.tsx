import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { defaultRecipe } from "../state/recipe";
import { LeftSidebar } from "./LeftSidebar";

const noop = () => {};

function markup(options: {
  view: "contracts" | "data_model" | "architecture";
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
      onToggleExpand={noop}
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
    expect(html).toContain("作用域");
    expect(html).toContain("路径前缀");
    expect(html).toContain("端点上限");
    // 后端枚举不再出现在界面上。
    expect(html).not.toContain("EXTRACTED");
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
    expect(html).toContain("作用域");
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

  it("结构视图左栏给物理目录；业务视图默认「当前筛选」，目录大纲退为次级标签", () => {
    const arch = markup({ view: "architecture" });
    expect(arch).toContain('class="outline-tree"');
    expect(arch).toContain("目录大纲");
    expect(arch).not.toContain('class="sidebar-tabs"');

    const contracts = markup({ view: "contracts" });
    expect(contracts).toContain('class="sidebar-tabs"');
    expect(contracts).toContain('class="active" aria-pressed="true">当前筛选');
    expect(contracts).toContain("目录大纲");
    // 默认停在任务筛选：目录树不再把业务控件挤到折叠线以下。
    expect(contracts).not.toContain('class="outline-tree"');
    expect(contracts.indexOf("接口契约筛选")).toBeGreaterThan(-1);
    expect(contracts.indexOf("接口契约筛选")).toBeLessThan(contracts.indexOf("降噪与投影"));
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