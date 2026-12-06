/**
 * 接口契约视图的工具栏：只放「视图身份 + 状态摘要 + 上下文主 CTA + 全局重置」。
 *
 * 本文件包含:
 * - [`ContractsToolbar`] —健康汇总计数、选中服务端 Handler 时的「展开执行流 →」、
 *   重置筛选/重置布局与预算截断提示。
 *
 * 职责边界:筛选（健康态/协议/scope/path 前缀/端点上限）全部在 `LeftSidebar`，
 * 这里不再重复摆放。工具栏自身允许换行——右侧检视器把画布压到 ~820px 时，
 * 换行比"把按钮推出视口、连滚动条都不给"更诚实。
 */

import type {
  ContractPartyNode,
  ContractsView as ContractsViewModel,
} from "../api/types";
import type { ViewRecipe } from "../state/recipe";
import { hasContractFilters } from "./contractsShared";
import { ContractToFlowAction } from "./viewActions";

export interface ContractsToolbarProps {
  recipe: ViewRecipe;
  data: ContractsViewModel;
  /** 当前选中的服务端 Handler；非空且为函数/方法时显示「展开执行流 →」。 */
  handler: ContractPartyNode | null;
  onRecipe(recipe: ViewRecipe): void;
  onResetLayout(): void;
  canResetLayout: boolean;
}

export function ContractsToolbar({
  recipe,
  data,
  handler,
  onRecipe,
  onResetLayout,
  canResetLayout,
}: ContractsToolbarProps) {
  const filterActive = hasContractFilters(recipe);
  return (
    <div className="business-toolbar contracts-toolbar">
      <div className="business-focus">
        <span>CONTRACTS</span>
        <strong>接口契约与跨端通信</strong>
      </div>
      <ContractToFlowAction recipe={recipe} handler={handler} onRecipe={onRecipe} />
      <div className="contract-summary tabular" title="过滤后、预算截断前口径">
        <span className="connected">✓ {data.summary.connected_count}</span>
        <span className="dangling_client">⚠ {data.summary.dangling_client_count}</span>
        <span className="orphan_server">○ {data.summary.orphan_server_count}</span>
        <span className="muted">共 {data.summary.total_endpoints}</span>
      </div>
      <button
        type="button"
        className="summary-pill"
        disabled={!filterActive && recipe.contractLimit === 100}
        onClick={() => onRecipe({
          ...recipe,
          contractProtocols: [],
          contractHealth: [],
          contractScope: null,
          contractPathPrefix: null,
          contractLimit: 100,
        })}
      >重置筛选</button>
      <button className="layout-reset" disabled={!canResetLayout} onClick={onResetLayout}>重置布局</button>
      {data.truncated && (
        <span className="warning" title="端点按协议/路径稳定排序后截断">
          显示 {data.endpoints.length}/{data.total_count} 端点
        </span>
      )}
    </div>
  );
}