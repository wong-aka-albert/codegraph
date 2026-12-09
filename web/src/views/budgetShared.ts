/**
 * 业务图视图共用的预算评估口径。
 *
 * 数据模型与契约视图原先用一道 400 节点的硬护栏直接拒绝布局；现在与架构画布
 * （`SOFT_NODE_BUDGET` / `HARD_NODE_BUDGET`，见 ./expansion.ts）同款分两档：
 * 软护栏只拦下首次渲染并给「仍然渲染」的柔性确认，只有硬护栏才拒绝出图。
 *
 * 边是例外：core 侧已在 `MAX_DATA_EDGES` / `MAX_CONTRACT_EDGES`（均 4,000）封顶，
 * 视图侧的 2,000 只做柔性提示，不设硬档——所以 edge 评估的 status 恒不为 block。
 */

/** 评估结论：allow 直接渲染；warn 柔性确认后可强制渲染；block 拒绝布局。 */
export type BudgetStatus = "allow" | "warn" | "block";

export interface BudgetAssessment {
  status: BudgetStatus;
  /** warn/block 时的原因说明；allow 恒为 null。 */
  message: string | null;
}

/** 单一维度的档位判定：软护栏以上 warn，硬护栏以上 block（边界语义沿用旧硬护栏的 `>`）。 */
export function budgetStatusOf(count: number, soft: number, hard: number): BudgetStatus {
  if (count > hard) return "block";
  if (count > soft) return "warn";
  return "allow";
}

/** 节点与边各自评估后取更严的一档；同档时节点优先（沿用旧护栏先节点后边的顺序）。 */
export function combineBudget(
  node: BudgetAssessment,
  edge: BudgetAssessment,
): BudgetAssessment {
  if (node.status === "block" || edge.status === "block") {
    return { status: "block", message: node.status === "block" ? node.message : edge.message };
  }
  if (node.status !== "allow") return node;
  if (edge.status !== "allow") return edge;
  return { status: "allow", message: null };
}
