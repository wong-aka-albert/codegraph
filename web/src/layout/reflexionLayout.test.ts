import { describe, expect, it } from "vitest";
import type { ClusterView, ReflexionView } from "../api/types";
import {
  CLUSTER_FILE_ROWS,
  CLUSTER_FILE_ROW_HEIGHT,
  CLUSTER_NODE_SIZE,
  MODULE_NODE_SIZE,
  UNMAPPED_FILE_ROWS,
  UNMAPPED_FILE_ROW_HEIGHT,
  UNMAPPED_NODE_SIZE,
  clusterNodeSize,
  unmappedNodeSize,
  clusterLayoutGraph,
  clusterLinks,
  reflexionLayoutGraph,
  reflexionLinks,
} from "./reflexionLayout";

/** `cluster.files` 里的一项（只用到 file/weight，其余字段给足）。 */
function fileRef(index: number) {
  return {
    file: `crates/a/src/orders/f${index}.rs`,
    group: "crates/a",
    weight: 1,
    loc: 10,
  };
}

const clusterView: ClusterView = {
  clusters: [
    {
      id: "cluster:0",
      label: "orders",
      file_count: 3,
      files_shown: 0,
      files: [],
      groups: [],
      cohesion: 0.9,
      coupling: 1,
      dominant_group: "crates/a",
      dominant_ratio: 1,
      heterogeneous: false,
      misplaced_count: 0,
      misplaced_files: [],
      top_file: "crates/a/src/orders/api.rs",
      loc: 10,
      symbol_count: 2,
    },
    {
      id: "cluster:1",
      label: "billing",
      file_count: 2,
      files_shown: 0,
      files: [],
      groups: [],
      cohesion: 0.8,
      coupling: 1,
      dominant_group: "crates/b",
      dominant_ratio: 1,
      heterogeneous: false,
      misplaced_count: 0,
      misplaced_files: [],
      top_file: "crates/b/src/billing/mod.rs",
      loc: 8,
      symbol_count: 1,
    },
  ],
  edges: [
    {
      src: "cluster:0",
      dst: "cluster:1",
      ref_count: 4,
      relation_counts: { imports: 4 },
      sample_callsites: [],
    },
    {
      src: "cluster:0",
      dst: "cluster:ghost",
      ref_count: 1,
      relation_counts: {},
      sample_callsites: [],
    },
  ],
  isolated_files: [],
  omitted_files: [],
  summary: {
    file_count: 5,
    edge_count: 1,
    cluster_count: 2,
    modularity: 0.4,
    isolated_count: 0,
    omitted_cluster_count: 0,
    omitted_file_count: 0,
    resolution: 1,
    iterations: 2,
  },
  hints: [],
};

const ruleView: ReflexionView = {
  modules: [
    {
      id: "core",
      label: "核心",
      file_count: 2,
      symbol_count: 4,
      loc: 40,
      files: [],
      include: ["crates/core/**"],
    },
    {
      id: "web",
      label: "工作台",
      file_count: 1,
      symbol_count: 2,
      loc: 20,
      files: [],
      include: ["web/src/**"],
    },
    {
      id: "unused",
      label: "未使用",
      file_count: 1,
      symbol_count: 1,
      loc: 10,
      files: [],
      include: ["unused/**"],
    },
  ],
  edges: [
    {
      src: "web",
      dst: "core",
      state: "convergent",
      ref_count: 3,
      relation_counts: { imports: 3 },
      sample_callsites: [],
    },
    {
      src: "core",
      dst: "web",
      state: "divergent",
      ref_count: 1,
      relation_counts: { calls: 1 },
      sample_callsites: [],
      reason: "core 不得依赖宿主",
    },
    {
      src: "core",
      dst: "ghost",
      state: "divergent",
      ref_count: 1,
      relation_counts: {},
      sample_callsites: [],
    },
  ],
  absent_rules: [
    { from: "unused", to: "core", relations: [] },
    { from: "core", to: "ghost", relations: [] },
  ],
  unmapped_files: [{ file: "docs/tool.rs", group: "docs", link_count: 1 }],
  summary: {
    module_count: 3,
    file_count: 4,
    mapped_files: 3,
    unmapped_files: 1,
    convergent_count: 1,
    divergent_count: 2,
    forbidden_count: 1,
    absent_count: 2,
    allow_rules: 2,
    forbid_rules: 1,
  },
  warnings: [],
  truncated: false,
};

describe("视图 10 布局输入", () => {
  it("聚类边只保留两端都存在的域，悬空端点不画线", () => {
    const links = clusterLinks(clusterView);
    expect(links).toHaveLength(1);
    expect(links[0]!.kind).toBe("cluster");
    expect(links[0]!.source).toBe("cluster:0");
    expect(links[0]!.target).toBe("cluster:1");
  });

  it("聚类根图给出卡片尺寸与真实边", () => {
    const graph = clusterLayoutGraph(clusterView);
    expect(graph.children).toHaveLength(2);
    expect(graph.children?.[0]).toMatchObject({
      id: "cluster:0",
      width: CLUSTER_NODE_SIZE.width,
      height: clusterNodeSize(clusterView.clusters[0]!).height,
    });
    expect(graph.edges).toHaveLength(1);
  });

  it("聚类卡片高度跟着文件行数走，最后一行不会被裁掉", () => {
    const empty = clusterNodeSize({ files: [] });
    const one = clusterNodeSize({ files: [fileRef(0)] });
    const full = clusterNodeSize({ files: [0, 1, 2, 3].map(fileRef) });
    const overflow = clusterNodeSize({ files: [0, 1, 2, 3, 4, 5].map(fileRef) });
    expect(empty.height).toBe(CLUSTER_NODE_SIZE.height);
    expect(one.height).toBe(CLUSTER_NODE_SIZE.height + CLUSTER_FILE_ROW_HEIGHT);
    expect(full.height).toBe(
      CLUSTER_NODE_SIZE.height + CLUSTER_FILE_ROWS * CLUSTER_FILE_ROW_HEIGHT,
    );
    // 最多按 4 行算，超出部分 core 已经截断，不再继续长高。
    expect(overflow.height).toBe(full.height);
    expect(full.height).toBeGreaterThan(156);
  });

  it("未归档卡片同样按行数给高度", () => {
    expect(unmappedNodeSize(0).height).toBe(UNMAPPED_NODE_SIZE.height);
    expect(unmappedNodeSize(3).height).toBe(
      UNMAPPED_NODE_SIZE.height + UNMAPPED_FILE_ROWS * UNMAPPED_FILE_ROW_HEIGHT,
    );
    expect(unmappedNodeSize(9).height).toBe(unmappedNodeSize(3).height);
    expect(unmappedNodeSize(3).height).toBeGreaterThan(96);
  });

  it("反射边区分一致/违规，缺失规则画灰虚线且不伪造证据", () => {
    const links = reflexionLinks(ruleView);
    expect(links.map((link) => link.kind)).toEqual(["convergent", "divergent", "absent"]);
    const absent = links.find((link) => link.kind === "absent");
    expect(absent?.edge).toBeNull();
    expect(absent?.source).toBe("module:unused");
    expect(absent?.target).toBe("module:core");
    const divergent = links.find((link) => link.kind === "divergent");
    expect(divergent?.refs).toBe(1);
  });

  it("反射根图包含未归档汇总节点，并保持模块卡片尺寸", () => {
    const graph = reflexionLayoutGraph(ruleView);
    expect(graph.children).toHaveLength(4);
    expect(graph.children?.[0]).toMatchObject({
      id: "module:core",
      width: MODULE_NODE_SIZE.width,
      height: MODULE_NODE_SIZE.height,
    });
    expect(graph.children?.at(-1)).toMatchObject({
      id: "reflexion:unmapped",
      width: UNMAPPED_NODE_SIZE.width,
    });
    expect(graph.edges).toHaveLength(3);
  });
});