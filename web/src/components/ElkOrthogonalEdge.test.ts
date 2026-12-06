import { describe, expect, it } from "vitest";
import { roundedOrthogonalPath } from "./ElkOrthogonalEdge";
import { diamondBack, diamondHeadPath, makeArrowHead, shrinkLastSegment } from "./arrowGeometry";

describe("正交边 SVG", () => {
  it("拐角回缩为二次贝塞尔，不产生越界坐标", () => {
    expect(roundedOrthogonalPath([
      { x: 0, y: 0 },
      { x: 20, y: 0 },
      { x: 20, y: 20 },
    ], 5)).toBe("M 0,0 L 15,0 Q 20,0 20,5 L 20,20");
  });

  it("终点向上一段回缩，避免箭头被目标边框覆盖", () => {
    expect(shrinkLastSegment([
      { x: 0, y: 0 },
      { x: 20, y: 0 },
      { x: 20, y: 20 },
    ])).toEqual([
      { x: 0, y: 0 },
      { x: 20, y: 0 },
      { x: 20, y: 17 },
    ]);
  });

  it("重复点和短末段不会产生 NaN", () => {
    const points = [{ x: 0, y: 0 }, { x: 0, y: 0 }, { x: 1, y: 0 }];
    const shortened = shrinkLastSegment(points);
    expect(shortened[0]).toEqual({ x: 0, y: 0 });
    expect(shortened[1]?.x).toBeCloseTo(2 / 3);
    expect(shortened[1]?.y).toBe(0);
    expect(roundedOrthogonalPath(points)).not.toContain("NaN");
  });

  it("领域菱形有独立远端顶点，线身可止于符号之外", () => {
    const head = makeArrowHead({ x: 20, y: 10 }, { x: 1, y: 0 }, 2);
    expect(head).not.toBeNull();
    if (!head) return;
    const back = diamondBack(head);
    expect(back.x).toBeLessThan(head.base.x);
    expect(diamondHeadPath(head)).toContain(`${back.x},${back.y}`);
    expect(back).not.toEqual(head.base);
  });
});
