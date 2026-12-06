import { describe, expect, it } from "vitest";
import type { ElkNode } from "elkjs/lib/elk-api";
import { extractElkLayout, routeLabelPosition } from "./routes";

describe("ELK 路由提取", () => {
  it("保留父相对节点坐标，并把嵌套边转换为画布绝对坐标", () => {
    const layout: ElkNode = {
      id: "root",
      edges: [{
        id: "outer",
        container: "root",
        sources: ["a"],
        targets: ["b"],
        sections: [{ id: "s", startPoint: { x: 1, y: 2 }, endPoint: { x: 11, y: 2 } }],
      }],
      children: [{
        id: "group",
        x: 100,
        y: 50,
        width: 300,
        height: 200,
        children: [{ id: "leaf", x: 10, y: 20, width: 30, height: 40 }],
        edges: [{
          id: "inner",
          container: "group",
          sources: ["leaf"],
          targets: ["leaf"],
          sections: [{
            id: "s",
            startPoint: { x: 0, y: 0 },
            bendPoints: [{ x: 10, y: 0 }],
            endPoint: { x: 10, y: 20 },
          }],
        }],
      }],
    };
    const result = extractElkLayout(layout);
    expect(result.positions.group).toMatchObject({ x: 100, y: 50 });
    expect(result.positions.leaf).toMatchObject({ x: 10, y: 20, parent: "group" });
    expect(result.edges.outer?.points).toEqual([{ x: 1, y: 2 }, { x: 11, y: 2 }]);
    expect(result.edges.inner?.points).toEqual([
      { x: 100, y: 50 },
      { x: 110, y: 50 },
      { x: 110, y: 70 },
    ]);
    expect(result.edges.inner?.labelPos).toEqual({ x: 110, y: 55 });
  });

  it("标签位置按弧长而不是按拐点个数的 50%", () => {
    expect(routeLabelPosition([
      { x: 0, y: 0 },
      { x: 30, y: 0 },
      { x: 30, y: 10 },
    ])).toEqual({ x: 20, y: 0 });
    expect(routeLabelPosition([{ x: 4, y: 6 }, { x: 4, y: 6 }])).toEqual({ x: 4, y: 6 });
  });
});
