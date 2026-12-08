import { describe, expect, it } from "vitest";
import type { DsmCell } from "../api/types";
import {
  DSM_COL_HEADER,
  DSM_MIN_CELL,
  DSM_ROW_HEADER,
  cellBucket,
  cellFill,
  cycleScrollTarget,
  dsmCellAt,
  dsmItemLabels,
  dsmCellRect,
  dsmExtent,
  dsmGeometry,
  dsmLod,
  dsmRowHeaderAt,
  dsmWindow,
  formatCellCount,
  indexDsmCells,
  rowCellsInRange,
} from "./dsmCanvas";

function cell(row: number, column: number, count = 1): DsmCell {
  return {
    row,
    column,
    count,
    is_cycle: false,
    in_upper_triangle: false,
    sample_callsites: [],
  };
}

describe("DSM canvas 几何与命中测试", () => {
  it("格子尺寸夹在 1–36px，内容总尺寸包含冻结表头", () => {
    expect(dsmGeometry(0, 10).cell).toBe(1);
    expect(dsmGeometry(1, 10).cell).toBe(1);
    expect(dsmGeometry(99, 10).cell).toBe(36);
    const extent = dsmExtent(dsmGeometry(28, 10));
    expect(extent).toEqual({ width: DSM_ROW_HEADER + 280, height: DSM_COL_HEADER + 280 });
  });

  it("落在冻结表头上的点不算单元格", () => {
    const geometry = dsmGeometry(28, 10);
    const scroll = { top: 0, left: 0 };
    expect(dsmCellAt({ x: 0, y: 0 }, scroll, geometry)).toBeNull();
    expect(dsmCellAt({ x: DSM_ROW_HEADER - 1, y: DSM_COL_HEADER + 5 }, scroll, geometry)).toBeNull();
    expect(dsmCellAt({ x: DSM_ROW_HEADER + 5, y: DSM_COL_HEADER - 1 }, scroll, geometry)).toBeNull();
    expect(dsmCellAt({ x: DSM_ROW_HEADER, y: DSM_COL_HEADER }, scroll, geometry)).toEqual({ row: 0, col: 0 });
  });

  it("命中测试与绘制矩形完全互逆（含滚动偏移与右/下边界）", () => {
    const geometry = dsmGeometry(28, 200);
    const scroll = { top: 137, left: 421 };
    for (const [row, col] of [[0, 0], [3, 7], [42, 91], [199, 199]] as const) {
      const rect = dsmCellRect(row, col, scroll, geometry);
      // 只测视口内的格子；视口外的矩形坐标本来就可能是负的，那属于正常。
      if (rect.x < DSM_ROW_HEADER || rect.y < DSM_COL_HEADER) continue;
      expect(dsmCellAt({ x: rect.x, y: rect.y }, scroll, geometry)).toEqual({ row, col });
      expect(dsmCellAt({ x: rect.x + rect.size - 1, y: rect.y + rect.size - 1 }, scroll, geometry))
        .toEqual({ row, col });
    }
  });

  it("超出矩阵范围返回 null，不会命中越界行列", () => {
    const geometry = dsmGeometry(28, 4);
    const scroll = { top: 0, left: 0 };
    expect(dsmCellAt({ x: DSM_ROW_HEADER + 4 * 28, y: DSM_COL_HEADER + 2 }, scroll, geometry)).toBeNull();
    expect(dsmCellAt({ x: DSM_ROW_HEADER + 2, y: DSM_COL_HEADER + 4 * 28 }, scroll, geometry)).toBeNull();
  });
});

describe("DSM canvas 稀疏索引与 LOD", () => {
  it("按行建索引并保持列升序", () => {
    const rows = indexDsmCells([cell(1, 5), cell(0, 3), cell(1, 2), cell(0, 9)], 3);
    expect(rows.map((row) => row.map((item) => item.column))).toEqual([[3, 9], [2, 5], []]);
  });

  it("越界行不会被塞进矩阵", () => {
    const rows = indexDsmCells([cell(9, 0)], 2);
    expect(rows).toEqual([[], []]);
  });

  it("只取可见列区间的非空单元格（二分 + 顺序扫描）", () => {
    const row = indexDsmCells([cell(0, 1), cell(0, 4), cell(0, 7), cell(0, 10)], 1)[0]!;
    expect(rowCellsInRange(row, 4, 10).map((item) => item.column)).toEqual([4, 7]);
    expect(rowCellsInRange(row, 5, 6)).toEqual([]);
    expect(rowCellsInRange(row, 0, 99).map((item) => item.column)).toEqual([1, 4, 7, 10]);
  });

  it("LOD 阈值：2–7 热力、8–19 密度、≥20 精读", () => {
    expect(dsmLod(2)).toBe("heat");
    expect(dsmLod(7)).toBe("heat");
    expect(dsmLod(8)).toBe("dense");
    expect(dsmLod(19)).toBe("dense");
    expect(dsmLod(20)).toBe("detail");
    expect(dsmLod(36)).toBe("detail");
  });

  it("计数色阶与数字格式", () => {
    expect([0, 1, 3, 4, 15, 16, 99].map(cellBucket)).toEqual([0, 1, 1, 2, 2, 3, 3]);
    expect(formatCellCount(9)).toBe("9");
    expect(formatCellCount(100)).toBe("99+");
  });

  it("窗口大小只取决于视口，不随 2,000 项矩阵线性增长", () => {
    const geometry = dsmGeometry(28, 2_000);
    const window = dsmWindow({ top: 8_000, left: 8_000 }, { width: 1_500, height: 800 }, geometry);
    const rows = window.rows.end - window.rows.start;
    const columns = window.columns.end - window.columns.start;
    expect(rows).toBeLessThan(40);
    expect(columns).toBeLessThan(60);
    expect(window.rows.start).toBeGreaterThan(280);
    // 2px 热力档同理：视口只决定窗口大小，绘制成本与矩阵规模无关。
    const heat = dsmGeometry(2, 2_000);
    const heatWindow = dsmWindow({ top: 0, left: 0 }, { width: 1_500, height: 800 }, heat);
    expect(heatWindow.rows.end - heatWindow.rows.start).toBeLessThan(420);
    expect(heatWindow.columns.end - heatWindow.columns.start).toBeLessThan(660);
  });
});
describe("DSM canvas 窗口覆盖真实视口", () => {
  const geometry = dsmGeometry(28, 163);
  const extent = dsmExtent(geometry);

  it("滚动到任意位置都覆盖视口右边界与底边，不留下空白", () => {
    const size = { width: 2_293, height: 1_165 };
    const maxScroll = { left: extent.width - size.width, top: extent.height - size.height };
    const window = dsmWindow(maxScroll, size, geometry);
    expect(geometry.rowHeader + window.columns.end * geometry.cell)
      .toBeGreaterThanOrEqual(maxScroll.left + size.width);
    expect(geometry.colHeader + window.rows.end * geometry.cell)
      .toBeGreaterThanOrEqual(maxScroll.top + size.height);
  });

  it("矩阵变小而滚动状态滞后时仍给出最后一行/列", () => {
    const small = dsmGeometry(28, 10);
    const window = dsmWindow({ top: 999_999, left: 999_999 }, { width: 1_173, height: 801 }, small);
    expect(window.rows).toEqual({ start: 9, end: 10 });
    expect(window.columns).toEqual({ start: 9, end: 10 });
  });
});

describe("DSM 配色对比度", () => {
  const palette = {
    bg: "#fff", grid: "#eee", headerBg: "#f8f8f8", headerText: "#111", headerMuted: "#777",
    occ: ["#EDF4FF", "#C7DFFE", "#8FBDFC"] as [string, string, string],
    cycle: "#FEE4E2", cycleHi: "#FCA5A5", cycleText: "#C83226", diag: "#eee", upper: "#C83226",
    crosshair: "rgba(0,0,0,.05)", selection: "#2563eb", text: "#111", textOnCell: "#111",
    impact: ["#a", "#b", "#c", "#d"] as [string, string, string, string], audit: "#C83226",
  };

  it("热力档整体提一档饱和度：2px 的点不融进背景", () => {
    expect(cellFill(palette, 1, "heat", false, 1)).toBe(palette.occ[1]);
    expect(cellFill(palette, 3, "heat", false, 20)).toBe(palette.occ[2]);
    // 精读档仍按 1/2/≥16 三档
    expect(cellFill(palette, 1, "detail", false, 1)).toBe(palette.occ[0]);
    expect(cellFill(palette, 2, "detail", false, 5)).toBe(palette.occ[1]);
    expect(cellFill(palette, 3, "detail", false, 20)).toBe(palette.occ[2]);
  });

  it("循环格热力档用高饱和填充，精读档用浅填充", () => {
    expect(cellFill(palette, 1, "heat", true, 2)).toBe(palette.cycleHi);
    expect(cellFill(palette, 1, "detail", true, 2)).toBe(palette.cycle);
    expect(cellFill(palette, 1, "detail", true, 20)).toBe(palette.cycleHi);
  });
});

describe("行头命中与热力档最小格", () => {
  const scroll = { top: 0, left: 0 };
  const geometry = dsmGeometry(12, 40);

  it("行头内坐标返回行号，左上角交汇区与右侧矩阵区返回 null", () => {
    expect(dsmRowHeaderAt({ x: 10, y: geometry.colHeader + 3 }, scroll, geometry)).toBe(0);
    expect(dsmRowHeaderAt({ x: 10, y: geometry.colHeader + geometry.cell * 2 + 1 }, scroll, geometry)).toBe(2);
    // 左上角表头交汇区。
    expect(dsmRowHeaderAt({ x: 10, y: 4 }, scroll, geometry)).toBeNull();
    // 右侧矩阵网格区不属于行头。
    expect(dsmRowHeaderAt({ x: geometry.rowHeader + 5, y: geometry.colHeader + 5 }, scroll, geometry)).toBeNull();
    // 超出总行数。
    expect(dsmRowHeaderAt({ x: 10, y: geometry.colHeader + geometry.cell * geometry.count + 1 }, scroll, geometry)).toBeNull();
  });

  it("滚动后行头命中跟随滚动偏移", () => {
    const scrolled = { top: geometry.cell * 5, left: 0 };
    expect(dsmRowHeaderAt({ x: 10, y: geometry.colHeader + 1 }, scrolled, geometry)).toBe(5);
  });

  it("同名文件的行头标签退化到最短可区分路径，唯一名保持短名", () => {
    const labels = dsmItemLabels([
      { label: "App.tsx", path: "web/src/App.tsx" },
      { label: "lib.rs", path: "crates/codegraph-core/src/lib.rs" },
      { label: "lib.rs", path: "crates/codegraph-artifacts/src/lib.rs" },
      { label: "lib.rs", path: "crates/codegraph-langs/src/lib.rs" },
      { label: "tests.rs", path: "crates/codegraph-core/src/view/tests.rs" },
      { label: "tests.rs", path: "crates/codegraph-core/src/view/data_model/tests.rs" },
    ]);
    expect(labels[0]).toBe("App.tsx"); // 唯一名不动
    expect(labels[1]).toBe("codegraph-core/src/lib.rs");
    expect(labels[2]).toBe("codegraph-artifacts/src/lib.rs");
    expect(labels[3]).toBe("codegraph-langs/src/lib.rs");
    // 同一 crate 内重名：继续加段直到只剩最后一层目录还能区分
    expect(labels[4]).toBe("view/tests.rs");
    expect(labels[5]).toBe("data_model/tests.rs");
    // 标签唯一性:除唯一名外,两两不同
    expect(new Set(labels.slice(1)).size).toBe(5);
  });

  it("「下一循环」把整块居中，且绝不把块首藏进粘性表头", () => {
    // 实测参数：cell=28、219×219 矩阵、视口 1438×799、表头 220/38。
    const rowHeader = DSM_ROW_HEADER;
    const colHeader = DSM_COL_HEADER;
    const cell = 28;
    const max = { left: 4_914, top: 5_371 };
    const viewport = { width: 1_438, height: 799 };

    // 矩阵中段：块中心 ≈ 视口中心
    const midX = cycleScrollTarget(rowHeader + 70 * cell, 2 * cell, viewport.width, rowHeader, max.left);
    expect(midX).toBe(1_489);
    expect(rowHeader + 70 * cell - midX).toBe(691); // 块左缘落在视口 691px 处
    const midY = cycleScrollTarget(colHeader + 70 * cell, 2 * cell, viewport.height, colHeader, max.top);
    // 视口高 799 是奇数，竖直方向的居中量带 0.5px，属正常取整范围。
    expect(midY).toBe(1_626.5);
    expect(colHeader + 70 * cell - midY).toBe(371.5);

    // 靠开头的块：宁可贴表头，也不能滚进表头底下
    const nearStart = cycleScrollTarget(rowHeader + cell, 2 * cell, 400, rowHeader, 5_000);
    expect(rowHeader + cell - nearStart).toBeGreaterThanOrEqual(rowHeader);

    // 块比视口还大：左上角停在表头之后，而不是跑到负偏移
    const huge = cycleScrollTarget(1_000, 2_000, 800, rowHeader, 5_000);
    expect(1_000 - huge).toBe(rowHeader + 12);

    // 末尾与无滚动空间都被夹住
    expect(cycleScrollTarget(6_000, 56, viewport.width, rowHeader, max.left)).toBe(max.left);
    expect(cycleScrollTarget(0, 56, viewport.width, rowHeader, 0)).toBe(0);
  });

  it("1px 最小格下 5,000 行的虚拟窗口仍然有界", () => {
    expect(DSM_MIN_CELL).toBe(1);
    const tiny = dsmGeometry(DSM_MIN_CELL, 5_000);
    const window = dsmWindow({ top: 0, left: 0 }, { width: 1_200, height: 800 }, tiny);
    expect(window.rows.end - window.rows.start).toBeLessThan(900);
    expect(window.columns.end - window.columns.start).toBeLessThan(1_300);
    // 内容总尺寸仍是完整的 5,000 格：滚动条长度不被虚拟化偷掉。
    expect(dsmExtent(tiny).width).toBeGreaterThan(5_000);
  });
});
