import type { ElkNode } from "elkjs/lib/elk-api";

export interface LayoutRequest {
  requestId: number;
  graph: ElkNode;
  options: Record<string, string>;
}

export interface LayoutPosition {
  x: number;
  y: number;
  width: number;
  height: number;
  parent?: string;
}

export interface LayoutPoint {
  x: number;
  y: number;
}

export interface LayoutEdgeRoute {
  /** 画布绝对坐标，已按 edge.container 的祖先原点转换。 */
  points: LayoutPoint[];
  /** 沿折线 50% 弧长处的标签位置。 */
  labelPos: LayoutPoint;
}

export interface LayoutSuccess {
  requestId: number;
  positions: Record<string, LayoutPosition>;
  edges: Record<string, LayoutEdgeRoute>;
}

export interface LayoutFailure {
  requestId: number;
  error: string;
}
