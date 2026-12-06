import type { ArchNode } from "../api/types";

export type ExpansionDecision = "allow" | "switch-dsm" | "collapse";

export function projectedExpandedCount(current: number, group: ArchNode): number {
  // 分组容器本身已经在 current 中；新增的是内部文件与唯一目录。
  return current + group.file_count + group.directory_count;
}

/** 触达 250 即阻止展开；确认表示切换 DSM，取消表示先折叠其它容器。 */
export function expansionDecision(
  current: number,
  group: ArchNode,
  switchToDsm: (count: number) => boolean,
): ExpansionDecision {
  const projected = Math.max(current, projectedExpandedCount(current, group));
  if (projected < 250) return "allow";
  return switchToDsm(projected) ? "switch-dsm" : "collapse";
}
