import { describe, expect, it } from "vitest";
import ELK from "elkjs/lib/elk.bundled.js";
import type { DomainModelView, FlowStep } from "../api/types";
import { extractElkLayout } from "./routes";
import { aggregateFlowSteps, BUSINESS_LAYOUT_OPTIONS, domainLayoutGraph, flowLayoutGraph } from "./businessGraph";

function domainNode(id: string, container_id: string): DomainModelView["nodes"][number] {
  return {
    id, label: id, kind: "struct", role: "entity", container_id,
    file: `${id}.rs`, line: 1, end_line: 2, group: container_id,
    method_count: 0, sample_methods: [], field_out_count: 0, impl_count: 0,
    in_degree: 0, out_degree: 0, is_external_to_scope: false,
  };
}

function step(step_index: number, src: string, dst: string): FlowStep {
  return {
    step_index, call_order: String(step_index), depth: 1, src, dst,
    src_lane: "group:a", dst_lane: "group:b", cross_lane: true,
    edge_kind: "call", confidence: "EXTRACTED", file: "src/a.rs", line: step_index,
  };
}

describe("业务视图 ELK 图", () => {
  it("领域内部边挂在共同容器，跨域边挂 root 且保留真实 sections", async () => {
    const graph = domainLayoutGraph({
      scope: "a",
      containers: [
        { id: "container:a", label: "a", path: "a", type_count: 2 },
        { id: "container:b", label: "b", path: "b", type_count: 1 },
      ],
      nodes: [
        domainNode("a.rs::Order", "container:a"),
        domainNode("a.rs::Item", "container:a"),
        domainNode("b.rs::User", "container:b"),
      ],
      edges: [
        { src: "a.rs::Order", dst: "a.rs::Item", kind: "has_field", count: 1, confidence: "EXTRACTED", sample_locations: [] },
        { src: "a.rs::Order", dst: "b.rs::User", kind: "has_field", count: 1, confidence: "EXTRACTED", sample_locations: [] },
      ],
    });
    expect(graph.children?.[0]?.edges?.map((edge) => edge.id)).toEqual(["e0"]);
    expect(graph.edges?.map((edge) => edge.id)).toEqual(["e1"]);
    const laidOut = await new ELK().layout(graph, { layoutOptions: BUSINESS_LAYOUT_OPTIONS });
    const extracted = extractElkLayout(laidOut);
    expect(extracted.edges.e0?.points.length).toBeGreaterThanOrEqual(2);
    expect(extracted.edges.e1?.points.length).toBeGreaterThanOrEqual(2);
  });

  it("拓扑调用边聚合重复步骤，并按泳道挂载", () => {
    const steps = [step(5, "b", "c"), step(1, "a", "b"), step(3, "a", "b")];
    const aggregated = aggregateFlowSteps(steps);
    expect(aggregated.map((edge) => [edge.src, edge.dst])).toEqual([["a", "b"], ["b", "c"]]);
    expect(aggregated[0]?.steps.map((step) => step.step_index)).toEqual([1, 3]);
    const graph = flowLayoutGraph({
      lanes: [
        { id: "group:a", label: "a", path: "a", file_count: 1, step_count: 1 },
        { id: "group:b", label: "b", path: "b", file_count: 1, step_count: 1 },
      ],
      nodes: [],
      steps,
    });
    expect(graph.edges?.map((edge) => edge.id)).toEqual(["e0", "e1"]);
  });
});
