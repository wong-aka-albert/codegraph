/**
 * 执行流详情视图的工具栏（单行、允许自身换行/滚动），不占全局布局行。
 *
 * 本文件包含:
 * - [`FlowToolbar`] —入口回溯、渲染模式切换、预算截断提示，以及
 *   「在路径追踪中查下游 →」上下文动作（[`FlowToPathAction`]）。
 */

import type { EntryCandidate } from "../api/types";
import type { ViewRecipe } from "../state/recipe";
import { shortPath } from "../components/ui";
import { entryKindLabel } from "./flowShared";
import { FlowToPathAction } from "./viewActions";

interface Props {
  entry: EntryCandidate;
  nodeCount: number;
  stepCount: number;
  laneCount: number;
  truncated: boolean;
  truncateReason: string | null;
  recipe: ViewRecipe;
  onRecipe(recipe: ViewRecipe): void;
}

export function FlowToolbar({
  entry,
  nodeCount,
  stepCount,
  laneCount,
  truncated,
  truncateReason,
  recipe,
  onRecipe,
}: Props) {
  return (
    <div className="business-toolbar">
      <button className="butterfly-back" onClick={() => onRecipe({ ...recipe, view: "flow", focus: null })}>← 入口候选</button>
      <div className="business-focus" title={entry.id}>
        <span>{entryKindLabel(entry.entry_kind)}</span>
        <strong>{entry.label}</strong>
        <small>{shortPath(entry.file, 42)}:{entry.line}</small>
      </div>
      <FlowToPathAction recipe={recipe} onRecipe={onRecipe} />
      <span className="tabular">{nodeCount} 节点 · {stepCount} 步 · {laneCount} 泳道</span>
      <div className="segmented-control" aria-label="执行流渲染模式">
        <button className={recipe.flowMode === "timeline" ? "active" : ""} onClick={() => onRecipe({ ...recipe, flowMode: "timeline" })}>泳道时序</button>
        <button className={recipe.flowMode === "topology" ? "active" : ""} onClick={() => onRecipe({ ...recipe, flowMode: "topology" })}>垂直切片</button>
      </div>
      <span className="direction-colors">实线=EXTRACTED · 虚线=INFERRED · ↺=环回 · ↗=复用</span>
      {truncated && <span className="warning">预算截断：{truncateReason ?? "unknown"}</span>}
    </div>
  );
}