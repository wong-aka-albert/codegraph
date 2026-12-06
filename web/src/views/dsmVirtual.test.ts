import { describe, expect, it } from "vitest";
import {
  DSM_CELL,
  DSM_COL_HEADER,
  DSM_ROW_HEADER,
  dsmWindow,
  visibleRange,
  type VirtualRange,
} from "./dsmVirtual";

/** 列区间右边界像素（含固定行表头偏移）。 */
const columnRight = (range: VirtualRange) => DSM_ROW_HEADER + range.end * DSM_CELL;
/** 行区间下边界像素（含固定列表头偏移）。 */
const rowBottom = (range: VirtualRange) => DSM_COL_HEADER + range.end * DSM_CELL;
/** 滚动 scroll 时第一个仍可见的列号（列 c 占 [ROW_HEADER + c*CELL, 右边界)）。 */
const firstVisibleColumn = (scroll: number) => Math.max(0, Math.ceil((scroll - DSM_ROW_HEADER) / DSM_CELL));

/** 真实浏览器（5173，2560×1264）里 .dsm-scroll 的实测 clientWidth/clientHeight。 */
const VIEWPORT_2560 = { width: 2293, height: 1165 };
const VIEWPORT_1440 = { width: 1173, height: 801 };
const VIEWPORT_920 = { width: 653, height: 801 };
/** file 粒度 limit=200 的实际轴数。 */
const FILE_200_COUNT = 163;

describe("DSM 行列虚拟化", () => {
  it("2560×1264 file/200：首屏 78 列 × 44 行铺满实测视口，不是占位 800×600 的 24×24", () => {
    const { rows, columns } = dsmWindow({ top: 0, left: 0 }, VIEWPORT_2560, FILE_200_COUNT);
    expect(columns).toEqual({ start: 0, end: 78 });
    expect(rows).toEqual({ start: 0, end: 44 });
    expect(columnRight(columns)).toBeGreaterThanOrEqual(VIEWPORT_2560.width);
    expect(rowBottom(rows)).toBeGreaterThanOrEqual(VIEWPORT_2560.height);
    expect(78 * 44).toBe(3_432);
    // 仍然只渲染视口窗口，没有退回 161/163 全量。
    expect(3_432).toBeLessThan(FILE_200_COUNT * FILE_200_COUNT);
  });

  it("scrollLeft=1000：覆盖真实右边界，左侧从可视列前 overscan 开始", () => {
    const { columns } = dsmWindow({ top: 0, left: 1_000 }, VIEWPORT_2560, FILE_200_COUNT);
    // 实测渲染列 24..112，最后一列右边界 3384 ≥ 1000+2293。
    expect(columns).toEqual({ start: 24, end: 113 });
    expect(columnRight(columns)).toBeGreaterThanOrEqual(1_000 + VIEWPORT_2560.width);
    expect(columnRight(columns)).toBe(3_384);
    // 左边界：起点不超过第一个仍可见的列，且最多回退一个格。
    expect(columns.start).toBeLessThanOrEqual(firstVisibleColumn(1_000));
    expect(DSM_ROW_HEADER + columns.start * DSM_CELL).toBeLessThanOrEqual(1_000 + DSM_CELL);
    // 最右侧可见列 109 必须落在区间内。
    const lastVisible = Math.ceil((1_000 + VIEWPORT_2560.width - DSM_ROW_HEADER) / DSM_CELL) - 1;
    expect(lastVisible).toBe(109);
    expect(columns.end - 1).toBeGreaterThanOrEqual(lastVisible);
  });

  it("滚到最右下（2491, 3437）：末列/末行恰好铺到边界且不越界", () => {
    const { rows, columns } = dsmWindow({ top: 3_437, left: 2_491 }, VIEWPORT_2560, FILE_200_COUNT);
    expect(columns).toEqual({ start: 78, end: FILE_200_COUNT });
    expect(rows).toEqual({ start: 118, end: FILE_200_COUNT });
    expect(columnRight(columns)).toBe(2_491 + VIEWPORT_2560.width);
    expect(rowBottom(rows)).toBe(3_437 + VIEWPORT_2560.height);
  });

  it("纵向滚动 2000px 后行区间覆盖底边（实测 67..114）", () => {
    const { rows } = dsmWindow({ top: 2_000, left: 0 }, VIEWPORT_2560, FILE_200_COUNT);
    expect(rows).toEqual({ start: 67, end: 115 });
    expect(rowBottom(rows)).toBeGreaterThanOrEqual(2_000 + VIEWPORT_2560.height);
    expect(DSM_COL_HEADER + rows.start * DSM_CELL).toBeLessThanOrEqual(2_000 + DSM_CELL);
  });

  it("1440×900 / 920×900 实测视口同样覆盖右边界与底边", () => {
    const cases = [
      { viewport: VIEWPORT_1440, columns: { start: 24, end: 73 }, rows: { start: 27, end: 63 } },
      { viewport: VIEWPORT_920, columns: { start: 24, end: 55 }, rows: { start: 27, end: 63 } },
    ];
    for (const item of cases) {
      const { rows, columns } = dsmWindow({ top: 900, left: 1_000 }, item.viewport, FILE_200_COUNT);
      expect(columns).toEqual(item.columns);
      expect(rows).toEqual(item.rows);
      expect(columnRight(columns)).toBeGreaterThanOrEqual(1_000 + item.viewport.width);
      expect(rowBottom(rows)).toBeGreaterThanOrEqual(900 + item.viewport.height);
      expect((columns.end - columns.start) * (rows.end - rows.start)).toBeLessThan(2_500);
    }
  });

  it("固定表头偏移与 overscan：窗口两端各多 3 格", () => {
    // 列表头 38px、行表头 220px 都要从可视尺寸里扣掉。
    expect(visibleRange(0, 500, DSM_CELL, 100, DSM_ROW_HEADER)).toEqual({ start: 0, end: 13 });
    const aligned = visibleRange(500, 560, DSM_CELL, 100, DSM_ROW_HEADER);
    expect(aligned).toEqual({ start: 7, end: 33 });
    // 去掉 overscan 就是 10..30 这 20 个整格。
    expect(visibleRange(500, 560, DSM_CELL, 100, DSM_ROW_HEADER, 0)).toEqual({ start: 10, end: 30 });
    // 极小视口 + 边界夹取。
    expect(visibleRange(0, 0, DSM_CELL, 200, 142)).toEqual({ start: 0, end: 3 });
    expect(visibleRange(5_600, 600, DSM_CELL, 200, 142)).toEqual({ start: 191, end: 200 });
  });

  it("矩阵变小而滚动状态滞后时仍渲染最后一行/列，不整片空白", () => {
    expect(visibleRange(999_999, 1_165, DSM_CELL, 10, DSM_COL_HEADER)).toEqual({ start: 9, end: 10 });
    expect(visibleRange(999_999, 2_293, DSM_CELL, 10, DSM_ROW_HEADER)).toEqual({ start: 9, end: 10 });
    expect(visibleRange(0, 800, DSM_CELL, 0, DSM_ROW_HEADER)).toEqual({ start: 0, end: 0 });
  });

  it("默认占位 800×600 会漏掉右侧 1393px / 底部 455px —— 这就是空白的来源", () => {
    const stale = dsmWindow({ top: 0, left: 1_000 }, { width: 800, height: 600 }, FILE_200_COUNT);
    // 旧实现固定渲染 24 行 × 36 列（scrollLeft=1000）/ 24×24（scrollLeft=0）。
    expect(stale.columns).toEqual({ start: 24, end: 60 });
    expect(stale.rows).toEqual({ start: 0, end: 24 });
    expect(columnRight(stale.columns)).toBe(1_900);
    expect(columnRight(stale.columns) - (1_000 + VIEWPORT_2560.width)).toBe(-1_393);
    expect(rowBottom(stale.rows)).toBe(710);
    expect(rowBottom(stale.rows) - VIEWPORT_2560.height).toBe(-455);
    // 占位视口在首屏就只有 24×24=576 格，右侧/底部完全空白。
    expect(dsmWindow({ top: 0, left: 0 }, { width: 800, height: 600 }, FILE_200_COUNT)).toEqual({
      rows: { start: 0, end: 24 },
      columns: { start: 0, end: 24 },
    });
  });
});