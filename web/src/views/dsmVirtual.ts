export interface VirtualRange {
  start: number;
  end: number;
}

/** DSM 网格几何，与 styles.css 中 .dsm-cell / .dsm-row-header / .dsm-column-header 的尺寸一致。 */
export const DSM_CELL = 28;
export const DSM_ROW_HEADER = 220;
export const DSM_COL_HEADER = 38;

/** 计算含固定表头偏移的可见区间，end 为开区间。 */
export function visibleRange(
  scroll: number,
  viewport: number,
  itemSize: number,
  count: number,
  headerSize: number,
  overscan = 3,
): VirtualRange {
  const visibleStart = Math.max(0, scroll - headerSize);
  const visibleEnd = Math.max(visibleStart, scroll + viewport - headerSize);
  // start 夹到 count-1：矩阵变小（粒度切换/筛选）而滚动状态还没跟上时，
  // 仍渲染最后一行/列，而不是整片空白等下一帧。
  const start = Math.min(Math.max(0, count - 1), Math.max(0, Math.floor(visibleStart / itemSize) - overscan));
  const end = Math.min(count, Math.max(start, Math.ceil(visibleEnd / itemSize) + overscan));
  return { start, end };
}

export interface DsmScroll {
  top: number;
  left: number;
}

export interface DsmViewport {
  width: number;
  height: number;
}

/**
 * 行列两个方向的虚拟窗口。
 *
 * `viewport` 必须是 .dsm-scroll 实测的 clientWidth/clientHeight：用占位默认值会让
 * 右/下边界漏渲染（2560 宽窗口只画 800 宽时，右侧整片空白），所以测量必须随容器挂载。
 */
export function dsmWindow(
  scroll: DsmScroll,
  viewport: DsmViewport,
  count: number,
  overscan = 3,
): { rows: VirtualRange; columns: VirtualRange } {
  return {
    rows: visibleRange(scroll.top, viewport.height, DSM_CELL, count, DSM_COL_HEADER, overscan),
    columns: visibleRange(scroll.left, viewport.width, DSM_CELL, count, DSM_ROW_HEADER, overscan),
  };
}