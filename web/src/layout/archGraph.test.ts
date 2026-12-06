import { describe, expect, it } from "vitest";
import ELK from "elkjs/lib/elk.bundled.js";
import type { ElkNode } from "elkjs/lib/elk-api";
import type { ArchNode } from "../api/types";
import { ARCH_LAYOUT_OPTIONS, architectureLayoutGraph } from "./archGraph";

function node(
  id: string,
  kind: ArchNode["kind"],
  parent?: string,
): ArchNode {
  return {
    id,
    label: id.split("/").pop() ?? id,
    path: id.replace(/^(file|dir|group):/, ""),
    kind,
    ...(parent ? { parent } : {}),
    expanded: kind !== "file",
    file_count: kind === "file" ? 1 : 0,
    directory_count: 0,
    symbol_count: 0,
    loc: 0,
    scc_id: null,
    topo_layer: 0,
    has_cycle: false,
    in_degree: 0,
    out_degree: 0,
    is_test: false,
  };
}

function flatten(graph: ElkNode): ElkNode[] {
  return [graph, ...(graph.children ?? []).flatMap(flatten)];
}

describe("architectureLayoutGraph", () => {
  it("嵌套空目录与文件叶节点可完成真实 ELK 布局", async () => {
    // 从 codegraph-core 展开崩溃缩小得到：旧 forceNodeModelOrder 配置必失败。
    const graph = architectureLayoutGraph({
      nodes: [
        node("file:crates/codegraph-core/src/lib.rs", "file", "dir:crates/codegraph-core/src"),
        node("group:crates/codegraph-core", "group"),
        node("dir:crates/codegraph-core/src", "directory", "group:crates/codegraph-core"),
        node("dir:crates/codegraph-core/src/view", "directory", "dir:crates/codegraph-core/src"),
      ],
      edges: [],
    });

    const layout = await new ELK().layout(graph, { layoutOptions: ARCH_LAYOUT_OPTIONS });
    const laidOut = flatten(layout);
    expect(laidOut.map((entry) => entry.id).sort()).toEqual([
      "dir:crates/codegraph-core/src",
      "dir:crates/codegraph-core/src/view",
      "file:crates/codegraph-core/src/lib.rs",
      "group:crates/codegraph-core",
      "root",
    ]);
    for (const entry of laidOut) {
      expect(Number.isFinite(entry.x)).toBe(true);
      expect(Number.isFinite(entry.y)).toBe(true);
      expect(entry.width).toBeGreaterThan(0);
      expect(entry.height).toBeGreaterThan(0);
    }
  });

  it("内部边挂在最低共同祖先，跨分组边留在 root", () => {
    const link = (src: string, dst: string) => ({
      src, dst, ref_count: 1, relation_counts: {}, sample_callsites: [],
      is_feedback_cycle: false, is_transitive_redundant: false,
    });
    const graph = architectureLayoutGraph({
      nodes: [
        node("group:crates/core", "group"),
        node("dir:crates/core/src", "directory", "group:crates/core"),
        node("file:crates/core/src/a.rs", "file", "dir:crates/core/src"),
        node("file:crates/core/src/b.rs", "file", "dir:crates/core/src"),
        node("group:crates/other", "group"),
      ],
      edges: [
        link("file:crates/core/src/a.rs", "file:crates/core/src/b.rs"),
        link("file:crates/core/src/a.rs", "group:crates/other"),
      ],
    });
    const core = graph.children?.find((entry) => entry.id === "group:crates/core");
    const src = core?.children?.find((entry) => entry.id === "dir:crates/core/src");
    expect(src?.edges?.map((edge) => edge.id)).toEqual(["e0"]);
    expect(graph.edges?.map((edge) => edge.id)).toEqual(["e1"]);
  });
});
