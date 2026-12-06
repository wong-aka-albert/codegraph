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
