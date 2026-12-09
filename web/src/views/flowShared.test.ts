import { describe, expect, it } from "vitest";
import type { DomainModelView, FlowStep } from "../api/types";
import { DOMAIN_NODE_BUDGET, domainActiveNodeCount, domainBudgetAssessment } from "./DomainView";
import { HARD_NODE_BUDGET } from "./expansion";
import {
  SEQUENCE_ROW_HEIGHT,
  SEQUENCE_SELF_LOOP_HEIGHT,
  firstExpansionSteps,
  flowStepLink,
  formatStepMainLabel,
  sequenceLaneX,
  sequenceRowY,
  sequenceSelfSourceY,
  sequenceWidth,
} from "./flowShared";

function step(step_index: number, edge_kind: FlowStep["edge_kind"] = "call"): FlowStep {
  return {
    step_index, call_order: String(step_index), depth: 1,
    src: "src/a.rs::a", dst: "src/b.rs::b", src_lane: "group:a", dst_lane: "group:b",
    cross_lane: true, edge_kind, confidence: "INFERRED", file: "src/a.rs", line: 17,
  };
}

describe("执行流确定性布局与源码证据", () => {
  it("步序严格映射到等距行，泳道位置不依赖 ELK", () => {
    expect(sequenceRowY(0)).toBe(28);
    expect(sequenceRowY(399) - sequenceRowY(398)).toBe(SEQUENCE_ROW_HEIGHT);
    expect(sequenceLaneX(1)).toBeGreaterThan(sequenceLaneX(0));
    expect(sequenceWidth(20)).toBeGreaterThan(sequenceWidth(1));
  });

  it("同泳道回环、源码信息和下一条标题各占独立空间", () => {
    const loopBottom = sequenceRowY(0) + SEQUENCE_SELF_LOOP_HEIGHT;
    const sourceBaseline = sequenceSelfSourceY(0);
    const nextLabelBaseline = sequenceRowY(1) - 10;
    expect(sourceBaseline - loopBottom).toBeGreaterThanOrEqual(20);
    expect(nextLabelBaseline - sourceBaseline).toBeGreaterThanOrEqual(24);
  });

  it("Revisit 指向首次展开步骤，点击证据保留真实调用位置", () => {
    const steps = [step(1), step(2, "revisit")];
    expect(firstExpansionSteps(steps).get("src/b.rs::b")).toBe(1);
    expect(flowStepLink(steps[1]!)).toMatchObject({
      relation: "calls", confidence: "INFERRED", file: "src/a.rs", line: 17,
    });
  });

  it("超长方法名只截中间，末尾的行号后缀永远完整", () => {
    const longName = "resolve_contributing_links_for_endpoints_and_rebuild_architecture_projection";
    const label = formatStepMainLabel(7, longName, 312, 30);
    expect(label.startsWith("#7 · ")).toBe(true);
    expect(label.endsWith("() :312")).toBe(true);
    expect(label).toContain("…");
    expect(label.length).toBeLessThanOrEqual(30);

    // 名字本来就不长时不做任何截断。
    expect(formatStepMainLabel(1, "run", 41, 30)).toBe("#1 · run() :41");
    // 极窄预算也不会把行号挤掉。
    expect(formatStepMainLabel(12, "x".repeat(80), 9, 12).endsWith("() :9")).toBe(true);
  });

  it("领域护栏同时计算类型卡片与复合容器", () => {
    const data: Pick<DomainModelView, "nodes" | "containers"> = {
      nodes: Array.from({ length: 200 }, (_, index) => ({ id: String(index) })) as DomainModelView["nodes"],
      containers: Array.from({ length: 51 }, (_, index) => ({ id: String(index) })) as DomainModelView["containers"],
    };
    expect(domainActiveNodeCount(data)).toBe(251);
  });

  it("领域预算两档：软 250 给确认、硬 1,200 才拒绝布局", () => {
    const build = (count: number): Pick<DomainModelView, "nodes" | "containers"> => ({
      nodes: Array.from({ length: count }, (_, index) => ({ id: String(index) })) as DomainModelView["nodes"],
      containers: [],
    });
    expect(domainBudgetAssessment(build(DOMAIN_NODE_BUDGET)).status).toBe("allow");
    const warned = domainBudgetAssessment(build(DOMAIN_NODE_BUDGET + 1));
    expect(warned.status).toBe("warn");
    expect(warned.message).toContain(`建议上限 ${DOMAIN_NODE_BUDGET}`);
    const blocked = domainBudgetAssessment(build(HARD_NODE_BUDGET + 1));
    expect(blocked.status).toBe("block");
    expect(blocked.message).toContain(`硬护栏 ${HARD_NODE_BUDGET}`);
  });
});
