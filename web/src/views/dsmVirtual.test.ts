import { describe, expect, it } from "vitest";
import { visibleRange } from "./dsmVirtual";

describe("DSM 行列虚拟化", () => {
  it("500×500 仅返回视口与 overscan 范围，DOM 少于 1500", () => {
    const rows = visibleRange(0, 600, 28, 500, 142);
    const columns = visibleRange(0, 800, 28, 500, 220);
    expect(rows.start).toBe(0);
    expect(columns.start).toBe(0);
    expect((rows.end - rows.start) * (columns.end - columns.start)).toBeLessThan(1_500);
    expect(rows.end).toBeLessThan(500);
    expect(columns.end).toBeLessThan(500);
  });

  it("滚动到底部仍不越界，极小视口也有稳定区间", () => {
    const bottom = visibleRange(5_600, 600, 28, 200, 142);
    expect(bottom.end).toBe(200);
    expect(bottom.start).toBeGreaterThan(150);
    expect(visibleRange(0, 0, 28, 200, 142)).toEqual({ start: 0, end: 3 });
  });
});
