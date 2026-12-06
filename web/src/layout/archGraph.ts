import type { ElkNode } from "elkjs/lib/elk-api";
import type { ArchNode, ArchitectureView } from "../api/types";
import { ORTHOGONAL_ROUTING_OPTIONS } from "./routes";

/**
 * elkjs 0.11.1 的 forceNodeModelOrder / considerModelOrder 会在
 * INCLUDE_CHILDREN 的特定嵌套复合节点上读取未定义对象。核心输出已确定性排序，
 * 这里不开启这两个选项，避免布局 Worker 整体失败。
 */
export function archLayoutOptions(direction: "DOWN" | "RIGHT"): Record<string, string> {
  return {
    "elk.algorithm": "elk.layered",
    "elk.direction": direction,
    "elk.hierarchyHandling": "INCLUDE_CHILDREN",
    "elk.layered.cycleBreaking.strategy": "BFS",
    "elk.layered.crossingMinimization.strategy": "LAYER_SWEEP",
    "elk.layered.nodePlacement.strategy": "NETWORK_SIMPLEX",
    "elk.spacing.nodeNode": "52",
    "elk.layered.spacing.nodeNodeBetweenLayers": "72",
    ...ORTHOGONAL_ROUTING_OPTIONS,
  };
}

export const ARCH_LAYOUT_OPTIONS: Record<string, string> = archLayoutOptions("DOWN");

export function architectureLayoutGraph(
  data: Pick<ArchitectureView, "nodes" | "edges">,
): ElkNode {
  const byParent = new Map<string | undefined, ArchNode[]>();
  const byId = new Map(data.nodes.map((node) => [node.id, node]));
  const containers = new Map<string, ElkNode>();
  for (const node of data.nodes) {
    const siblings = byParent.get(node.parent) ?? [];
    siblings.push(node);
    byParent.set(node.parent, siblings);
  }
  const build = (node: ArchNode): ElkNode => {
    const children = (byParent.get(node.id) ?? []).map(build);
    const nested = children.length > 0;
    const elkNode: ElkNode = {
      id: node.id,
      ...(nested ? {} : { width: node.kind === "file" ? 238 : 250, height: 112 }),
      children,
      ...(nested ? {
        layoutOptions: {
          "elk.padding": "[top=94,left=20,bottom=20,right=20]",
          "elk.spacing.nodeNode": "28",
        },
      } : {}),
    };
    containers.set(node.id, elkNode);
    return elkNode;
  };
  const root: ElkNode = {
    id: "root",
    children: (byParent.get(undefined) ?? []).map(build),
  };
  containers.set(root.id, root);

  const commonContainer = (source: string, target: string): string => {
    const ancestors = new Set<string>();
    let current: string | undefined = source;
    while (current) {
      ancestors.add(current);
      current = byId.get(current)?.parent;
    }
    current = target;
    while (current && !ancestors.has(current)) current = byId.get(current)?.parent;
    return current ?? "root";
  };

  data.edges.forEach((edge, index) => {
    const container = containers.get(commonContainer(edge.src, edge.dst)) ?? root;
    const elkEdge = {
      id: `e${index}`,
      sources: [edge.src],
      targets: [edge.dst],
    };
    container.edges = [...(container.edges ?? []), elkEdge];
  });
  return root;
}

/** 跨边界关系：边只要由这些关系构成，就代表运行时契约/数据耦合而非源码直连。 */
export const BOUNDARY_RELATION_KEYS = [
  "calls_endpoint",
  "handled_by",
  "reads_table",
  "writes_table",
  "foreign_key",
] as const;

export interface ArchEdgeVisual {
  /** 边标签（循环回边带 ↺，跨边界关系带协议/表前缀）。 */
  label: string;
  stroke: string;
  strokeDasharray?: string;
  className: string;
  /** 标签自身的语义 class：标签渲染在独立层，祖先选择器匹配不到它。 */
  labelClass: string;
  /** 是否只有跨边界关系（true 时没有源码直连证据）。 */
  pureBoundary: boolean;
}

/**
 * 架构边的视觉口径：循环回边 > 跨边界（HTTP / 数据表）> 普通源码依赖。
 *
 * HTTP 契约与表读写不是 AST 直连，画成同一种实线会让人误以为是 import；
 * 因此统一用虚线 + 前缀标注，颜色沿用契约/数据的语义色。
 */
export function archEdgeVisual(edge: {
  is_feedback_cycle: boolean;
  ref_count: number;
  relation_counts: Record<string, number>;
}): ArchEdgeVisual {
  const boundary = BOUNDARY_RELATION_KEYS.filter((key) => (edge.relation_counts[key] ?? 0) > 0);
  const sourceRelations = Object.entries(edge.relation_counts)
    .filter(([key, count]) => count > 0 && !(BOUNDARY_RELATION_KEYS as readonly string[]).includes(key));
  const pureBoundary = boundary.length > 0 && sourceRelations.length === 0;
  const tableOnly = boundary.length > 0
    && boundary.every((key) => key === "reads_table" || key === "writes_table" || key === "foreign_key");
  const prefix = boundary.length === 0
    ? ""
    : tableOnly
      ? "表 "
      : "HTTP ";
  const label = `${edge.is_feedback_cycle ? "↺ " : ""}${prefix}×${edge.ref_count}`;
  if (edge.is_feedback_cycle) {
    return {
      label,
      stroke: "var(--sem-risk)",
      strokeDasharray: "7 5",
      className: "feedback-edge boundary-edge",
      labelClass: boundary.length > 0 ? (tableOnly ? "edge-table" : "edge-http") : "",
      pureBoundary,
    };
  }
  if (boundary.length > 0) {
    return {
      label,
      stroke: tableOnly ? "var(--data-fk)" : "var(--accent)",
      strokeDasharray: "6 4",
      className: "boundary-edge",
      labelClass: tableOnly ? "edge-table" : "edge-http",
      pureBoundary,
    };
  }
  return {
    label,
    stroke: "var(--edge-default)",
    className: "",
    labelClass: "",
    pureBoundary,
  };
}
