import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { VIEW_CATEGORIES } from "../state/navCategories";
import { CategoryMenu, NAV_MENU_WIDTH, navMenuId } from "./CategoryMenu";

const noop = () => {};

function markup(category: "structure" | "flow" | "domain", current: Parameters<typeof CategoryMenu>[0]["current"]): string {
  return renderToStaticMarkup(
    <CategoryMenu
      category={category}
      current={current}
      top={48}
      left={12}
      onPick={noop}
      onClose={noop}
    />,
  );
}

describe("大类锚定浮层", () => {
  it("列出该组 3 个子视图、当前态与一句话说明，自身是 overlay 不占文档流", () => {
    const html = markup("domain", "contracts");
    expect(html).toContain('role="menu"');
    expect(html).toContain(`id="${navMenuId("domain")}"`);
    expect(html).toContain('aria-label="领域与契约子视图"');
    expect((html.match(/role="menuitemradio"/g) ?? []).length).toBe(3);
    expect((html.match(/aria-checked="true"/g) ?? []).length).toBe(1);
    expect(html).toContain("领域模型");
    expect(html).toContain("接口契约");
    expect(html).toContain("数据模型");
    // 每个条目都带一句纯函数提供的说明。
    expect(html).toContain("领域类型、角色与实现关系");
    expect(html).toContain("HTTP / RPC / MCP 端点与处理方");
    expect(html).toContain("数据表读写所有权与 1–2 跳局部 ERD");
    // 定位与宽度由 TopBar 以 fixed 坐标传入，浮层不撑开布局。
    expect(html).toContain(`width:${NAV_MENU_WIDTH}px`);
    expect(html).toContain("top:48px");
    expect(html).toContain("left:12px");
  });

  it("当前子视图标为选中，其余条目仍是单 Tab 停留的 roving 焦点", () => {
    const html = markup("flow", "butterfly");
    const items = html.split('role="menuitemradio"').slice(1);
    // 调用流转在第三阶段扩到 4 个子视图（新增 events）。
    expect(items).toHaveLength(4);
    expect(items.map((item) => item.includes('aria-checked="true"'))).toEqual([false, true, false, false]);
    expect((html.match(/tabindex="0"/g) ?? []).length).toBe(1);
    expect((html.match(/tabindex="-1"/g) ?? []).length).toBe(3);
    expect(items[1]).toContain("nav-menu-check");
  });

  it("不在该大类的视图（理论上不会发生）也不会让浮层崩溃", () => {
    const html = markup("structure", "domain");
    expect((html.match(/aria-checked="true"/g) ?? []).length).toBe(0);
    // 模块结构大类在第三阶段扩到 4 个子视图（新增 reflexion）。
    expect((html.match(/role="menuitemradio"/g) ?? []).length).toBe(4);
  });

  it("3 个大类的浮层 id 都唯一可寻址", () => {
    const ids = VIEW_CATEGORIES.map((category) => navMenuId(category.id));
    expect(new Set(ids).size).toBe(3);
    expect(ids).toEqual(["nav-menu-structure", "nav-menu-flow", "nav-menu-domain"]);
  });
});