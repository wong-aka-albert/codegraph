/**
 * 视图 11 的工具栏:汇总计数 + 选中消费方时的「展开执行流 →」+ 重置。
 *
 * 本文件包含:
 * - [`EventsToolbar`] —三态健康汇总、拓扑提示、重置筛选/布局与截断提示。
 *
 * 职责边界:协议家族/健康态/作用域/topic 前缀/通道上限全部在 `LeftSidebar`,
 * 工具栏只保留视图身份、跨视图动作与全局重置(与 ContractsToolbar 同一分工)。
 */

import type { EventPartyNode, EventsView } from "../api/types";
import type { ViewRecipe } from "../state/recipe";
import { EventToFlowAction } from "./viewActions";
import { hasEventFilters } from "./eventsShared";

export interface EventsToolbarProps {
  recipe: ViewRecipe;
  data: EventsView;
  /** 当前选中的消费方;非空且是函数/方法时显示「展开执行流 →」。 */
  consumer: EventPartyNode | null;
  onRecipe(recipe: ViewRecipe): void;
  onResetLayout(): void;
  canResetLayout: boolean;
}

export function EventsToolbar({
  recipe,
  data,
  consumer,
  onRecipe,
  onResetLayout,
  canResetLayout,
}: EventsToolbarProps) {
  return (
    <div className="business-toolbar events-toolbar">
      <div className="business-focus">
        <span>EVENTS</span>
        <strong>异步事件流</strong>
      </div>
      <EventToFlowAction recipe={recipe} consumer={consumer} onRecipe={onRecipe} />
      <div className="contract-summary tabular" title="过滤后、预算截断前口径">
        <span className="connected">✓ {data.summary.connected_count}</span>
        <span className="unconsumed">⚠ {data.summary.unconsumed_count}</span>
        <span className="orphan">○ {data.summary.orphan_consumer_count}</span>
        <span className="muted">共 {data.summary.total_channels} 通道</span>
      </div>
      <button
        type="button"
        className="summary-pill"
        disabled={!hasEventFilters(recipe)}
        onClick={() => onRecipe({
          ...recipe,
          eventsBrokers: [],
          eventsHealth: [],
          eventsScope: null,
          eventsTopicPrefix: null,
          eventsLimit: 100,
          eventsHideTests: true,
        })}
      >重置筛选</button>
      <button className="layout-reset" disabled={!canResetLayout} onClick={onResetLayout}>重置布局</button>
      {data.truncated && (
        <span className="warning" title="通道按协议/topic 稳定排序后截断">
          显示 {data.channels.length}/{data.total_count} 通道
        </span>
      )}
    </div>
  );
}