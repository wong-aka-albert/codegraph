import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { defaultRecipe } from "../state/recipe";
import { categoryOfView } from "../state/navCategories";
import type { DataClient } from "../api/types";
import { TopBar } from "./TopBar";

const noop = () => {};
const client = { mode: "http" } as unknown as DataClient;

function markup(options: {
  view?: ReturnType<typeof defaultRecipe>["view"];
  scope?: string | null;
  stale?: { changed: number; removed: number; sample: string[] } | null;
} = {}): string {
  const recipe = defaultRecipe();
  recipe.view = options.view ?? "architecture";
  recipe.contractScope = options.scope ?? null;
  return renderToStaticMarkup(
    <TopBar
      client={client}
      recipe={recipe}
      activeCategory={categoryOfView(recipe.view)}
      theme="light"
      leftOpen
      rightOpen={false}
      canBack={false}
      canForward={false}
      onToggleLeft={noop}
      onToggleRight={noop}
      onToggleTheme={noop}
      onBack={noop}
      onForward={noop}
      onView={noop}
      onCategory={noop}
      onSearch={noop}
      onAudit={noop}
      onImpact={noop}
      onCopyRecipe={noop}
      onImportRecipe={noop}
      stale={options.stale ?? null}
      onDismissStale={noop}
    />,
  );
}

describe("顶栏：单行 44px + 大类 split 按钮", () => {
  it("只渲染一行：没有二级子视图条、没有 tablist、没有第二行占位", () => {
    const html = markup({ view: "flow" });
    expect(html.startsWith('<header class="topbar"')).toBe(true);
    expect(html.endsWith("</header>")).toBe(true);
    expect((html.match(/<header/g) ?? []).length).toBe(1);
    expect(html).not.toContain("subview");
    expect(html).not.toContain('role="tab"');
    // 浮层是 overlay，未展开时完全不在文档里。
    expect(html).not.toContain('role="menu"');
    expect(html).not.toContain('class="nav-menu');
  });

  it("3 个大类都是 split 按钮：主按钮进入最近视图，独立 chevron 控制浮层", () => {
    const html = markup({ view: "flow" });
    expect(html).toContain("模块结构");
    expect(html).toContain("调用流转");
    expect(html).toContain("领域与契约");
    // 每个大类一个主按钮 + 一个 chevron。
    expect((html.match(/class="nav-main"/g) ?? []).length).toBe(3);
    expect((html.match(/class="nav-chevron"/g) ?? []).length).toBe(3);
    // 主按钮仍是一键进入该组最近视图：只有当前大类 aria-pressed。
    expect((html.match(/aria-pressed="true"/g) ?? []).length).toBe(1);
    // chevron 独立开合：初始都是收起的，并声明 aria-controls / aria-haspopup。
    // 第四处 aria-expanded 是「导出 ▾」浮层（同样默认收起）。
    expect((html.match(/aria-expanded="false"/g) ?? []).length).toBe(4);
    // 3 个大类 chevron + 1 个「导出 ▾」。
    expect((html.match(/aria-haspopup="menu"/g) ?? []).length).toBe(4);
    expect(html).toContain('aria-controls="nav-menu-structure"');
    expect(html).toContain('aria-controls="nav-menu-flow"');
    expect(html).toContain('aria-controls="nav-menu-domain"');
  });

  it("激活大类在同一按钮内显示当前子视图名，非激活大类保持紧凑", () => {
    const html = markup({ view: "contracts" });
    expect((html.match(/class="nav-main-view"/g) ?? []).length).toBe(1);
    expect(html).toContain("当前子视图：接口契约");
    expect(html).toContain("· 接口契约");

    const chunks = html.split('<div class="nav-split').slice(1);
    expect(chunks).toHaveLength(3);
    // 只有第三个（领域与契约）带子视图名，其余两组保持紧凑。
    expect(chunks.map((chunk) => chunk.includes("nav-main-view"))).toEqual([false, false, true]);
  });

  it("其他顶栏功能与面包屑 scope 保持完整", () => {
    const html = markup({
      view: "contracts",
      scope: "web",
      stale: { changed: 2, removed: 1, sample: [] },
    });
    expect(html).toContain("工作区");
    expect(html).toContain("web");
    expect(html).toContain("索引过期");
    expect(html).toContain("Audit");
    expect(html).toContain("Blast");
    expect(html).toContain("Ctrl K");
    expect(html).toContain("复制");
    expect(html).toContain("导入");
    expect(html).toContain("切换主题");
    expect(html).toContain("切换左侧导览栏");
    expect(html).toContain("切换右侧检视器");
  });

  it("大类主按钮的 title 仍列出该组 3 个子视图，供窄宽下的无障碍提示", () => {
    const html = markup({ view: "treemap" });
    expect(html).toContain("模块结构：分层架构 / DSM / Treemap");
    expect(html).toContain("调用流转：执行流 / 蝴蝶流 / 路径追踪");
    expect(html).toContain("领域与契约：领域模型 / 接口契约 / 数据模型");
  });

  it("激活大类的主按钮提示改为开合浮层，未激活大类仍是直达最近视图", () => {
    const html = markup({ view: "treemap" });
    const chunks = html.split('<div class="nav-split').slice(1);
    expect(chunks[0]).toContain("点击展开/收起子视图浮层");
    expect(chunks[1]).toContain("点击进入该组最近访问的视图");
    expect(chunks[2]).toContain("点击进入该组最近访问的视图");
  });

  it("面包屑只留视图内定位信息，不再重复大类与子视图名", () => {
    const crumbsOf = (html: string) =>
      html.match(/<div class="breadcrumbs[^>]*>[\s\S]*?<\/div>/)?.[0] ?? "";

    const plain = crumbsOf(markup({ view: "architecture" }));
    expect(plain).toContain("工作区");
    expect(plain).not.toContain("›");
    expect(plain).not.toContain("分层架构");

    const scoped = crumbsOf(markup({ view: "contracts", scope: "web" }));
    expect(scoped).toContain("工作区");
    expect(scoped).toContain("web");
    expect(scoped).not.toContain("接口契约");
    expect(scoped).not.toContain("领域与契约");
  });

  it("索引过期是只读浮层按钮：声明 dialog 语义、默认收起、不提供写盘动作", () => {
    const html = markup({
      view: "contracts",
      stale: { changed: 2, removed: 1, sample: ["crates/codegraph-core/src/lib.rs"] },
    });
    const button = html.match(/<button[^>]*class="stale-status[^"]*"[^>]*>/)?.[0] ?? "";
    expect(button).toContain('aria-haspopup="dialog"');
    expect(button).toContain('aria-expanded="false"');
    expect(html).toContain("索引过期 · 3");
    // 未展开时面板不在文档里；界面没有任何「重建索引」的写盘入口。
    expect(html).not.toContain("stale-popover");
    expect(html).not.toContain("重建索引");
  });
});