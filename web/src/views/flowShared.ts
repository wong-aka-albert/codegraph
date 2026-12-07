import type { EntryKind, FlowNode, FlowStep, PathEdge } from "../api/types";
import type { InspectorNode } from "../components/ui";

export function inspectorFromFlow(node: FlowNode): InspectorNode {
  return {
    id: node.id,
    label: node.label,
    kind: node.kind,
    file: node.file,
    line: node.line,
    end_line: node.end_line,
    ...(node.signature ? { signature: node.signature } : {}),
  };
}

export function flowStepLink(step: FlowStep): PathEdge {
  return {
    src: step.src,
    dst: step.dst,
    relation: "calls",
    confidence: step.confidence,
    file: step.file,
    line: step.line,
  };
}

export function firstExpansionSteps(steps: FlowStep[]): ReadonlyMap<string, number> {
  const first = new Map<string, number>();
  for (const step of steps) {
    if (step.edge_kind === "call" && !first.has(step.dst)) first.set(step.dst, step.step_index);
  }
  return first;
}

export function entryKindLabel(kind: EntryKind): string {
  switch (kind) {
    case "binary_main": return "主程序入口";
    case "handler_pattern": return "路由 / 事件处理";
    case "public_api_root": return "公开接口入口";
  }
}

/**
 * 泳道步骤主标签：`#序号 · 目标() :行号`。
 *
 * 行号后缀永远完整保留——它是回到源码的唯一凭据，只能截中间的函数名。
 */
export function formatStepMainLabel(
  stepIndex: number,
  target: string,
  line: number,
  maxChars = 34,
): string {
  const prefix = `#${stepIndex} · `;
  const suffix = `() :${line}`;
  const budget = Math.max(8, maxChars - prefix.length - suffix.length);
  const cleanTarget = target.length > budget
    ? `${target.slice(0, budget - 1)}…`
    : target;
  return `${prefix}${cleanTarget}${suffix}`;
}

export const SEQUENCE_ROW_HEIGHT = 78;
export const SEQUENCE_SELF_LOOP_HEIGHT = 22;
export const SEQUENCE_SELF_SOURCE_OFFSET = 44;
export const SEQUENCE_LANE_WIDTH = 248;
export const SEQUENCE_LANE_GAP = 16;
export const SEQUENCE_PADDING = 14;
export const SEQUENCE_TRAILING_PADDING = 110;

export function sequenceLaneX(index: number): number {
  return SEQUENCE_PADDING + SEQUENCE_LANE_WIDTH / 2 + index * (SEQUENCE_LANE_WIDTH + SEQUENCE_LANE_GAP);
}

export function sequenceRowY(index: number): number {
  return 28 + index * SEQUENCE_ROW_HEIGHT;
}

export function sequenceSelfSourceY(index: number): number {
  return sequenceRowY(index) + SEQUENCE_SELF_SOURCE_OFFSET;
}

export function sequenceWidth(laneCount: number): number {
  return Math.max(
    650,
    SEQUENCE_PADDING + laneCount * SEQUENCE_LANE_WIDTH
      + Math.max(0, laneCount - 1) * SEQUENCE_LANE_GAP
      + SEQUENCE_TRAILING_PADDING,
  );
}
