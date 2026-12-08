/**
 * 视图 10 的工具栏:模式切换 + 状态摘要 + 草案导出 + 全局重置。
 *
 * 本文件包含:
 * - [`ReflexionToolbar`] —「业务域聚类 / 逻辑反射」分段控件、汇总计数、
 *   `codegraph arch init` 草案按钮与布局重置。
 *
 * 职责边界:参数（分辨率/最小域/作用域/只返回违规）全部在 `LeftSidebar`,
 * 这里只保留视图身份与一次性动作，和 `ContractsToolbar` 的分工一致。
 */

import type { ClusterView, ReflexionResponse } from "../api/types";
import type { ViewRecipe } from "../state/recipe";
import { clusterSummaryLine, divergentClass, hasReflexionFilters } from "./reflexionShared";

export interface ReflexionToolbarProps {
  recipe: ViewRecipe;
  cluster: ClusterView | null;
  reflexion: ReflexionResponse | null;
  draftBusy: boolean;
  onRecipe(recipe: ViewRecipe): void;
  onDraft(): void;
  onResetFilters(): void;
  onResetLayout(): void;
  canResetLayout: boolean;
  /** 画布上真实渲染的节点/边数（不是 core 投影总数）。 */
  active: { nodes: number; edges: number };
}

export function ReflexionToolbar({
  recipe,
  cluster,
  reflexion,
  draftBusy,
  onRecipe,
  onDraft,
  onResetFilters,
  onResetLayout,
  canResetLayout,
  active,
}: ReflexionToolbarProps) {
  const mode = recipe.reflexionMode;
  const projection = reflexion?.view ?? null;
  return (
    <div className="business-toolbar reflexion-toolbar">
      <div className="business-focus">
        <span>REFLEXION</span>
        <strong>业务域聚类与逻辑反射</strong>
      </div>
      <div className="segmented-control" role="group" aria-label="视图模式">
        <button
          type="button"
          className={mode === "cluster" ? "active" : ""}
          aria-pressed={mode === "cluster"}
          onClick={() => onRecipe({ ...recipe, reflexionMode: "cluster" })}
        >业务域聚类</button>
        <button
          type="button"
          className={mode === "reflect" ? "active" : ""}
          aria-pressed={mode === "reflect"}
          onClick={() => onRecipe({ ...recipe, reflexionMode: "reflect" })}
        >逻辑反射</button>
      </div>
      {mode === "cluster" && cluster && (
        <div className="contract-summary tabular" title="core 确定性聚类口径">
          <span>{clusterSummaryLine(cluster.summary)}</span>
          {cluster.summary.isolated_count > 0 && (
            <span className="muted" title="没有任何依赖连边的文件">孤立 {cluster.summary.isolated_count}</span>
          )}
          {cluster.summary.omitted_cluster_count > 0 && (
            <span className="warning" title="小于最小域文件数或超出上限">
              未展示 {cluster.summary.omitted_cluster_count} 域
            </span>
          )}
          <span className="muted tabular" title="画布上真实渲染的节点 / 边">
            活跃 {active.nodes} 节点 / {active.edges} 边
          </span>
        </div>
      )}
      {mode === "reflect" && projection && (
        <div className="contract-summary tabular" title="四态反射汇总（过滤后、边截断前）">
          <span className="convergent">✓ {projection.summary.convergent_count}</span>
          <span className={divergentClass(projection.summary.divergent_count)}>⚠ {projection.summary.divergent_count}</span>
          <span className="absent">○ {projection.summary.absent_count}</span>
          <span className="muted">未归档 {projection.summary.unmapped_files}</span>
          <span className="muted tabular" title="画布上真实渲染的节点 / 边">
            活跃 {active.nodes} 节点 / {active.edges} 边
          </span>
        </div>
      )}
      <button
        type="button"
        className="summary-pill"
        title="用 core 的确定性聚类生成一份可提交的 codegraph.arch.toml 草案（只读，不写磁盘）"
        disabled={mode !== "cluster" || draftBusy}
        onClick={onDraft}
      >{draftBusy ? "生成中…" : "生成 arch.toml 草案"}</button>
      <button
        type="button"
        className="summary-pill"
        disabled={!hasReflexionFilters(recipe)}
        onClick={onResetFilters}
      >重置筛选</button>
      <button className="layout-reset" disabled={!canResetLayout} onClick={onResetLayout}>重置布局</button>
      {projection?.truncated && (
        <span className="warning" title="跨模块边按 src/dst 稳定排序后截断">
          显示 {projection.edges.length} 条边
        </span>
      )}
    </div>
  );
}