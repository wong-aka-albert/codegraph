import { describe, expect, it, vi } from "vitest";
import type { ArchNode } from "../api/types";
import { expansionDecision, projectedExpandedCount } from "./expansion";

const group: ArchNode = {
  id: "group:crates/large",
  label: "large",
  path: "crates/large",
  kind: "group",
  expanded: false,
  file_count: 20,
  directory_count: 10,
  direct_child_count: 12,
  symbol_count: 200,
  loc: 2_000,
  scc_id: null,
  topo_layer: 0,
  has_cycle: false,
  in_degree: 0,
  out_degree: 0,
  is_test: false,
};

describe("复合容器展开护栏", () => {
  it("使用文件与唯一目录计算精确活跃节点数", () => {
    expect(projectedExpandedCount(100, group)).toBe(130);
    expect(expansionDecision(219, group, () => false)).toBe("allow");
    expect(expansionDecision(220, group, () => false)).toBe("collapse");
    expect(expansionDecision(220, group, () => true)).toBe("switch-dsm");
  });

  it("触达 250 即拦截，并提供 DSM 或折叠选择", () => {
    const confirm = vi.fn().mockReturnValue(false);
    expect(expansionDecision(250, { ...group, file_count: 0, directory_count: 0 }, confirm)).toBe("collapse");
    expect(confirm).toHaveBeenCalledWith(250);
    const below = vi.fn();
    expect(expansionDecision(100, group, below)).toBe("allow");
    expect(below).not.toHaveBeenCalled();
  });
});
