/**
 * 跨视图上下文快捷动作的纯 recipe 变换。
 *
 * 本文件包含:
 * - [`pathFromEntry`] —执行流已选入口 → 路径追踪，并携带 `from = entry`;
 * - [`flowFromHandler`] —接口契约选中的真实服务端 Handler → 执行流，并携带 `focus = handler id`;
 * - [`isFlowEntryHandler`] 的再导出，供各视图工具栏判断上下文动作是否可用。
 *
 * 这里只做语义 recipe 变换，不读数据、不写 URL；导航历史仍由 `NavHistory` 负责。
 * 动作入口渲染在各自视图已有工具栏里（见 `views/viewActions.tsx`），不占全局布局行。
 */

import type { ContractPartyNode } from "../api/types";
import type { ViewRecipe } from "./recipe";
import { isFlowEntryHandler } from "../views/contractsShared";

/**
 * 执行流 → 路径追踪。
 *
 * 只设置起点，保留用户已有的终点（若有）；未选入口时返回 `null`，
 * 视图工具栏不显示该快捷动作，旧 Flow 默认交互不变。
 */
export function pathFromEntry(recipe: ViewRecipe, entry = recipe.focus): ViewRecipe | null {
  const from = entry?.trim();
  if (!from) return null;
  return { ...recipe, view: "path", from };
}

/**
 * 接口契约 → 执行流。
 *
 * 仅接受服务端函数/方法 Handler；客户端参与方、文件级 Handler 与空选择都返回 `null`。
 */
export function flowFromHandler(
  recipe: ViewRecipe,
  handler: ContractPartyNode | null,
): ViewRecipe | null {
  if (!handler || !isFlowEntryHandler(handler)) return null;
  return { ...recipe, view: "flow", focus: handler.id };
}

export { isFlowEntryHandler };