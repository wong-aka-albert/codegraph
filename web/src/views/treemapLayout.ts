import type { TreemapNode } from "../api/types";

export type TreemapMetric = "loc" | "symbol_count" | "cross_coupling" | "unresolved_count" | "isolated_symbol_count";

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface PositionedTreemapNode extends Rect {
  node: TreemapNode;
  depth: number;
}

interface Weighted {
  node: TreemapNode;
  area: number;
}

export function metricValue(node: TreemapNode, metric: TreemapMetric): number {
  return Math.max(0, node[metric]);
}

/** 纯递归 squarify；同一父节点下，面积与指标权重成正比。 */
export function layoutTreemap(
  roots: TreemapNode[],
  bounds: Rect,
  metric: TreemapMetric,
): PositionedTreemapNode[] {
  const output: PositionedTreemapNode[] = [];
  layoutLevel(roots, bounds, metric, 0, output);
  return output;
}

function layoutLevel(
  nodes: TreemapNode[],
  bounds: Rect,
  metric: TreemapMetric,
  depth: number,
  output: PositionedTreemapNode[],
): void {
  if (bounds.width <= 0 || bounds.height <= 0 || nodes.length === 0) return;
  const sorted = [...nodes].sort((left, right) =>
    metricValue(right, metric) - metricValue(left, metric) || left.path.localeCompare(right.path));
  let total = sorted.reduce((sum, node) => sum + metricValue(node, metric), 0);
  if (total === 0) total = sorted.length;
  const scale = bounds.width * bounds.height / total;
  let remaining: Weighted[] = sorted.map((node) => ({
    node,
    area: (total === sorted.length && sorted.every((node) => metricValue(node, metric) === 0)
      ? 1
      : metricValue(node, metric)) * scale,
  })).filter((item) => item.area > 0);
  const free = { ...bounds };

  let cursor = 0;
  while (cursor < remaining.length) {
    const side = Math.max(Number.EPSILON, Math.min(free.width, free.height));
    const sideSq = side * side;
    const first = remaining[cursor]!;
    const rowStart = cursor;
    cursor += 1;
    let rowSum = first.area;
    let rowMax = first.area;
    let rowMin = first.area;
    let curWorst = rowSum > 0 && rowMin > 0
      ? Math.max((sideSq * rowMax) / (rowSum * rowSum), (rowSum * rowSum) / (sideSq * rowMin))
      : Number.POSITIVE_INFINITY;

    while (cursor < remaining.length) {
      const candidate = remaining[cursor]!;
      const nextSum = rowSum + candidate.area;
      const nextMax = Math.max(rowMax, candidate.area);
      const nextMin = Math.min(rowMin, candidate.area);
      const nextWorst = nextSum > 0 && nextMin > 0
        ? Math.max((sideSq * nextMax) / (nextSum * nextSum), (nextSum * nextSum) / (sideSq * nextMin))
        : Number.POSITIVE_INFINITY;
      if (nextWorst <= curWorst) {
        rowSum = nextSum;
        rowMax = nextMax;
        rowMin = nextMin;
        curWorst = nextWorst;
        cursor += 1;
      } else {
        break;
      }
    }
    const rowEnd = cursor;
    if (free.width >= free.height) {
      const thickness = Math.min(free.width, rowSum / Math.max(Number.EPSILON, free.height));
      let y = free.y;
      for (let idx = rowStart; idx < rowEnd; idx += 1) {
        const item = remaining[idx]!;
        const height = item.area / Math.max(Number.EPSILON, thickness);
        const rect = { x: free.x, y, width: thickness, height };
        output.push({ ...rect, node: item.node, depth });
        layoutChildren(item.node, rect, metric, depth, output);
        y += height;
      }
      free.x += thickness;
      free.width = Math.max(0, free.width - thickness);
    } else {
      const thickness = Math.min(free.height, rowSum / Math.max(Number.EPSILON, free.width));
      let x = free.x;
      for (let idx = rowStart; idx < rowEnd; idx += 1) {
        const item = remaining[idx]!;
        const width = item.area / Math.max(Number.EPSILON, thickness);
        const rect = { x, y: free.y, width, height: thickness };
        output.push({ ...rect, node: item.node, depth });
        layoutChildren(item.node, rect, metric, depth, output);
        x += width;
      }
      free.y += thickness;
      free.height = Math.max(0, free.height - thickness);
    }
  }
}

function layoutChildren(
  node: TreemapNode,
  rect: Rect,
  metric: TreemapMetric,
  depth: number,
  output: PositionedTreemapNode[],
): void {
  if (node.children.length === 0 || rect.width < 8 || rect.height < 8) return;
  const header = rect.height > 30 ? 18 : 0;
  const padding = rect.width > 20 && rect.height > 20 ? 3 : 0;
  layoutLevel(node.children, {
    x: rect.x + padding,
    y: rect.y + header + padding,
    width: Math.max(0, rect.width - 2 * padding),
    height: Math.max(0, rect.height - header - 2 * padding),
  }, metric, depth + 1, output);
}

export function hitTest(
  nodes: PositionedTreemapNode[],
  x: number,
  y: number,
): PositionedTreemapNode | null {
  return nodes
    .filter((item) => x >= item.x && x <= item.x + item.width && y >= item.y && y <= item.y + item.height)
    .sort((left, right) => right.depth - left.depth || left.width * left.height - right.width * right.height)[0] ?? null;
}

const DARK_STEPS = [
  "rgb(24, 32, 41)",   // #182029 Level 0
  "rgb(16, 50, 67)",   // #103243 Level 1
  "rgb(13, 76, 76)",   // #0D4C4C Level 2
  "rgb(107, 81, 16)",  // #6B5110 Level 3
  "rgb(145, 40, 15)",  // #91280F Level 4
] as const;

const LIGHT_STEPS = [
  "rgb(244, 242, 238)",
  "rgb(223, 236, 247)",
  "rgb(180, 214, 224)",
  "rgb(244, 211, 154)",
  "rgb(232, 134, 114)",
] as const;

export function metricColor(
  value: number,
  maximum: number,
  theme: "dark" | "light" = "dark",
): string {
  const palette = theme === "dark" ? DARK_STEPS : LIGHT_STEPS;
  if (value <= 0 || maximum <= 0) return palette[0];
  const ratio = Math.min(1, Math.max(0, Math.log1p(value) / Math.log1p(maximum)));
  const bucket = Math.min(4, Math.max(1, Math.ceil(ratio * 4)));
  return palette[bucket] ?? palette[0];
}

/** 按真实目录树返回从根到目标目录的路径链，兼容单子目录折叠。 */
export function findDirAncestors(roots: TreemapNode[], targetPath: string): TreemapNode[] {
  for (const node of roots) {
    if (node.kind !== "directory") continue;
    if (node.path === targetPath) return [node];
    const nested = findDirAncestors(node.children, targetPath);
    if (nested.length > 0) return [node, ...nested];
  }
  return [];
}
