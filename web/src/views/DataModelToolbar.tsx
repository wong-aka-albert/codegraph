/**
 * 数据模型视图的工具栏：只放「视图身份 + 模式切换 + 状态摘要 + 上下文主 CTA + 全局重置」。
 *
 * 本文件包含:
 * - [`DataModelToolbar`] —Ownership/ERD 模式切换、表读写汇总、选中表的 Blast Radius、
 *   重置筛选/重置布局与预算截断提示;
 * - [`MODE_PILLS`]/[`DATA_DEFAULTS`] —模式按钮与「重置筛选」基准值的纯数据。
 *
 * 职责边界:焦点表/scope/外键跳数/共写过滤/表上限全部在 `LeftSidebar`，
 * 这里不再重复摆放（以前两处各一套，既挤爆工具栏又互相打架）。
 */

import type { DataModelView, DataTableNode } from "../api/types";
import type { ViewRecipe } from "../state/recipe";
import { hasDataFilters } from "./dataModelShared";

const MODE_PILLS: Array<{ mode: "ownership" | "erd"; label: string; title: string }> = [
  { mode: "ownership", label: "所有权", title: "业务模块 ↔ 数据表的读/写所有权与多域共写风险" },
  { mode: "erd", label: "局部 ERD", title: "围绕焦点表展开 1–2 跳外键的局部聚合 ERD" },
];

/** 「重置筛选」的基准值；与 recipe 默认值保持一致。 */
export const DATA_DEFAULTS = {
  dataMode: "ownership",
  dataFocusTable: null,
  dataScope: null,
  dataSharedWritesOnly: false,
  dataErdHops: 1,
  dataLimit: 80,
  dataHideTests: true,
} as const;

export interface DataModelToolbarProps {
  recipe: ViewRecipe;
  data: DataModelView;
  /** 当前选中的表（卡片点击后由视图上抛）；只有选中表才提供 Blast Radius。 */
  table: DataTableNode | null;
  onRecipe(recipe: ViewRecipe): void;
  onResetLayout(): void;
  canResetLayout: boolean;
  /** 选中表的一键 Blast Radius：设置真实 impact target。 */
  onImpact(tableId: string): void;
}

export function DataModelToolbar({
  recipe,
  data,
  table,
  onRecipe,
  onResetLayout,
  canResetLayout,
  onImpact,
}: DataModelToolbarProps) {
  const erd = recipe.dataMode === "erd";
  const resetDisabled = !hasDataFilters(recipe)
    && recipe.dataMode === DATA_DEFAULTS.dataMode
    && recipe.dataErdHops === DATA_DEFAULTS.dataErdHops
    && recipe.dataLimit === DATA_DEFAULTS.dataLimit
    && recipe.dataHideTests === DATA_DEFAULTS.dataHideTests;
  return (
    <div className="business-toolbar data-model-toolbar">
      <div className="business-focus">
        <span>DATA MODEL</span>
        <strong>{erd ? "局部聚合 ERD" : "表读写所有权"}</strong>
        {data.focus_table && (
          // 左栏收起时这里是唯一的焦点表痕迹：必须自带清除入口，否则用户被钉在
          // 「只显示 1 张表」的状态里找不到出口（ERD 展开后切回所有权就是这样）。
          <span className="focus-chip" title={`焦点表 ${data.focus_table}`}>
            <small>{data.focus_table}</small>
            <button
              type="button"
              className="field-clear chip-clear"
              aria-label="清除焦点表"
              title="清除焦点表，回到自动选择"
              onClick={() => onRecipe({ ...recipe, dataFocusTable: null })}
            >×</button>
          </span>
        )}
      </div>
      <div className="segmented-control" aria-label="数据模型模式">
        {MODE_PILLS.map((pill) => (
          <button
            key={pill.mode}
            type="button"
            className={recipe.dataMode === pill.mode ? "active" : ""}
            title={pill.title}
            onClick={() => onRecipe({ ...recipe, dataMode: pill.mode })}
          >{pill.label}</button>
        ))}
      </div>
      <div className="data-summary tabular" title="过滤后、预算截断前口径">
        <span className="muted">共 {data.summary.total_tables}</span>
        <span className="shared">⚠ {data.summary.shared_write_count} 共写</span>
        <span className="implicit">隐式 {data.summary.implicit_count}</span>
        <span className="single">单域 {data.summary.single_owner_count}</span>
        <span className="readonly">只读 {data.summary.read_only_count}</span>
        <span className="fk">FK {data.summary.foreign_key_count}</span>
      </div>
      {table && (
        <button
          type="button"
          className="view-action"
          title={`以 ${table.id} 为目标运行真实 impact 查询（不使用伪造结果）`}
          onClick={() => onImpact(table.id)}
        >Blast Radius · {table.label}</button>
      )}
      <button
        type="button"
        className="summary-pill"
        disabled={resetDisabled}
        onClick={() => onRecipe({ ...recipe, ...DATA_DEFAULTS })}
      >重置筛选</button>
      <button className="layout-reset" disabled={!canResetLayout} onClick={onResetLayout}>重置布局</button>
      {data.truncated && (
        <span className="warning" title="表按风险/中心度稳定排序后截断">
          显示 {data.tables.length}/{data.total_count} 表
        </span>
      )}
    </div>
  );
}