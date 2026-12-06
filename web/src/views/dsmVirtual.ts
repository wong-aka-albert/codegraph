export interface VirtualRange {
  start: number;
  end: number;
}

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
  const start = Math.max(0, Math.floor(visibleStart / itemSize) - overscan);
  const end = Math.min(count, Math.ceil(visibleEnd / itemSize) + overscan);
  return { start, end: Math.max(start, end) };
}
