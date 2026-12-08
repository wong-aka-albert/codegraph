/**
 * 视图 10（域聚类与逻辑反射）的纯函数口径。
 *
 * 本文件包含:
 * - [`cohesionPercent`]/[`clusterTitle`]/[`clusterEdgeTitle`] —聚类卡片与边的展示文本;
 * - [`moduleNodeId`]/[`reflexionModuleVerdict`]/[`reflexionStateLabel`] —模块与四态标签;
 * - [`inspectorFromCluster`]/[`inspectorFromClusterFile`]/[`inspectorFromReflexionModule`]/
 *   [`inspectorFromUnmapped`] —右侧检视器的节点映射;
 * - [`hasReflexionFilters`]/[`clusterBudgetError`] —筛选与预算护栏。
 *
 * 口径:这里只做格式化与映射，不重新计算聚类/反射（事实全部来自 core 投影），
 * 也不依赖 React 或 ELK，便于用单测锁定文案与数值口径。
 */

import type {
  ClusterEdge,
  ClusterNode,
  ClusterSummary,
  ClusterView,
  ReflexionEdge,
  ReflexionModule,
  ReflexionView,
  UnmappedFile,
} from "../api/types";
import type { InspectorNode } from "../components/ui";
import type { ViewRecipe } from "../state/recipe";

/** 模块节点的 React Flow/ELK ID 前缀（与聚类 ID 不冲突）。 */
export const MODULE_NODE_PREFIX = "module:";
/** 「未归档文件」汇总节点的 ID。 */
export const UNMAPPED_NODE_ID = "reflexion:unmapped";

export function moduleNodeId(id: string): string {
  return `${MODULE_NODE_PREFIX}${id}`;
}

export function cohesionPercent(cluster: Pick<ClusterNode, "cohesion">): string {
  return `${Math.round(cluster.cohesion * 100)}%`;
}

export function clusterTitle(cluster: ClusterNode): string {
  return `${cluster.label} · ${cluster.file_count} 文件`;
}

/** 错位角标：没有错位候选时给空串，调用方据此不渲染角标。 */
export function misplacedLabel(cluster: ClusterNode): string {
  if (cluster.misplaced_count === 0) return "";
  return `⚠ ${cluster.misplaced_count} 错位`;
}

/**
 * 复合域角标：占优物理分组不足 60% 时，这个域横跨多个 crate，
 * core 不做错位诊断（没有唯一物理归属），UI 也不显示「N 错位」。
 */
export function heterogeneousLabel(cluster: ClusterNode): string {
  return cluster.heterogeneous ? "跨组复合域" : "";
}

export function clusterEdgeTitle(edge: Pick<ClusterEdge, "src" | "dst" | "ref_count">): string {
  return `${edge.src} → ${edge.dst} · ${edge.ref_count} 条引用`;
}

export function reflexionEdgeTitle(edge: Pick<ReflexionEdge, "src" | "dst" | "state" | "ref_count">): string {
  const state = edge.state === "divergent" ? "违规" : "一致";
  return `${edge.src} → ${edge.dst} · ${state} · ${edge.ref_count} 条引用`;
}

export function reflexionStateLabel(state: ReflexionEdge["state"]): {
  text: string;
  className: string;
} {
  return state === "divergent"
    ? { text: "违规越界", className: "divergent" }
    : { text: "一致", className: "convergent" };
}

/**
 * 违规计数的样式类。
 *
 * 违规 0 只表示「没有越界」，是正常状态，不能继续用警示红——一排红字 0 会让整个
 * 画布看起来到处是问题；只有真的 > 0 才保留红色强调。
 */
export function divergentClass(divergent: number): string {
  return divergent > 0 ? "divergent" : "divergent is-zero";
}

/** 单个模块的违规/一致边计数（只统计以它为起点的跨模块边）。 */
export function reflexionModuleVerdict(
  moduleId: string,
  view: Pick<ReflexionView, "edges">,
): { divergent: number; convergent: number } {
  let divergent = 0;
  let convergent = 0;
  for (const edge of view.edges) {
    if (edge.src !== moduleId) continue;
    if (edge.state === "divergent") divergent += 1;
    else convergent += 1;
  }
  return { divergent, convergent };
}

/** 左栏是否处于「已加筛选」状态（用于重置按钮可用性）。 */
export function hasReflexionFilters(recipe: ViewRecipe): boolean {
  return recipe.reflexionScope !== null
    || recipe.reflexionViolationsOnly
    || recipe.clusterHideIsolated !== true
    || recipe.clusterMinSize !== 2
    || recipe.clusterResolution !== 1;
}

/** 聚类汇总的一行口径说明。 */
export function clusterSummaryLine(summary: ClusterSummary): string {
  return `${summary.cluster_count} 域 · ${summary.file_count} 文件 · 模块度 ${summary.modularity.toFixed(3)} · γ ${summary.resolution.toFixed(2)}`;
}

/** 聚类节点数量护栏：超过这个数就不再上画布，避免 ELK 被拖死。 */
export const CLUSTER_NODE_BUDGET = 160;

export function clusterBudgetError(view: Pick<ClusterView, "clusters">): string | null {
  if (view.clusters.length === 0) return null;
  if (view.clusters.length > CLUSTER_NODE_BUDGET) {
    return `当前有 ${view.clusters.length} 个业务域，超过画布预算 ${CLUSTER_NODE_BUDGET}；`
      + "请提高最小域文件数或上限，或改用矩阵/列表查看。";
  }
  return null;
}

export function inspectorFromCluster(cluster: ClusterNode): InspectorNode {
  return {
    id: cluster.id,
    label: cluster.label,
    kind: "domain",
    file: null,
    line: 0,
    end_line: cluster.loc,
    in_degree: cluster.coupling,
    out_degree: cluster.coupling,
  };
}

export function inspectorFromClusterFile(file: string): InspectorNode {
  return {
    id: `file:${file}`,
    label: file,
    kind: "file",
    file,
    line: 1,
    end_line: 1,
  };
}

export function inspectorFromReflexionModule(module: ReflexionModule): InspectorNode {
  return {
    id: moduleNodeId(module.id),
    label: module.label,
    kind: "module",
    file: null,
    line: 0,
    end_line: module.loc,
  };
}

export function inspectorFromUnmapped(file: UnmappedFile): InspectorNode {
  return {
    id: `file:${file.file}`,
    label: file.file,
    kind: "file",
    file: file.file,
    line: 1,
    end_line: 1,
  };
}