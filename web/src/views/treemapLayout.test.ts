import { describe, expect, it } from "vitest";
import type { TreemapNode } from "../api/types";
import { findDirAncestors, hitTest, layoutTreemap, metricColor } from "./treemapLayout";

function file(path: string, loc: number): TreemapNode {
  return {
    id: `file:${path}`,
    label: path.split("/").pop() ?? path,
    path,
    kind: "file",
    children: [],
    loc,
    symbol_count: 0,
    cross_coupling: 0,
    unresolved_count: 0,
    isolated_symbol_count: 0,
    file: path,
  };
}

describe("Canvas Treemap squarify", () => {
  it("同层面积严格按 LOC 比例分配", () => {
    const nodes = [file("a.rs", 1), file("b.rs", 2), file("c.rs", 3), file("d.rs", 4)];
    const layout = layoutTreemap(nodes, { x: 0, y: 0, width: 1_000, height: 500 }, "loc");
    const totalArea = 1_000 * 500;
    for (const item of layout) {
      expect(item.width * item.height).toBeCloseTo(totalArea * item.node.loc / 10, 3);
    }
  });

  it("1000 节点无 NaN、无越界且无文件遗漏", () => {
    const nodes = Array.from({ length: 1_000 }, (_, index) => file(`src/f${index}.rs`, index + 1));
    const layout = layoutTreemap(nodes, { x: 0, y: 0, width: 1_280, height: 800 }, "loc");
    expect(layout).toHaveLength(1_000);
    for (const item of layout) {
      expect(Number.isFinite(item.x + item.y + item.width + item.height)).toBe(true);
      expect(item.width).toBeGreaterThanOrEqual(0);
      expect(item.height).toBeGreaterThanOrEqual(0);
      expect(item.x).toBeGreaterThanOrEqual(-0.001);
      expect(item.y).toBeGreaterThanOrEqual(-0.001);
      expect(item.x + item.width).toBeLessThanOrEqual(1_280.01);
      expect(item.y + item.height).toBeLessThanOrEqual(800.01);
    }
  });

  it("5000 文件布局与命中检测低于 30ms", () => {
    const nodes = Array.from({ length: 5_000 }, (_, index) => file(`src/f${index}.rs`, index + 1));
    const started = performance.now();
    const layout = layoutTreemap(nodes, { x: 0, y: 0, width: 1_280, height: 800 }, "loc");
    const hit = hitTest(layout, 640, 400);
    const elapsed = performance.now() - started;
    expect(layout).toHaveLength(5_000);
    expect(hit).not.toBeNull();
    expect(elapsed).toBeLessThan(30);
  });

  it("命中测试选择最深层文件，色阶为连续 RGB", () => {
    const child = file("src/a.rs", 4);
    const directory: TreemapNode = {
      id: "dir:src",
      label: "src",
      path: "src",
      kind: "directory",
      children: [child],
      loc: 4,
      symbol_count: 0,
      cross_coupling: 0,
      unresolved_count: 0,
      isolated_symbol_count: 0,
    };
    const layout = layoutTreemap([directory], { x: 0, y: 0, width: 200, height: 100 }, "loc");
    expect(hitTest(layout, 20, 50)?.node.id).toBe(child.id);
    expect(metricColor(1, 10)).toMatch(/^rgb\(/);
    expect(metricColor(1, 10)).not.toBe(metricColor(9, 10));
  });

  it("目录祖先链查询支持多层目录与折叠目录", () => {
    const leaf = file("crates/codegraph-mcp/src/tools.rs", 20);
    const collapsedSrc: TreemapNode = {
      id: "dir:crates/codegraph-mcp/src",
      label: "codegraph-mcp/src",
      path: "crates/codegraph-mcp/src",
      kind: "directory",
      children: [leaf],
      loc: 20,
      symbol_count: 2,
      cross_coupling: 0,
      unresolved_count: 0,
      isolated_symbol_count: 0,
    };
    const cratesDir: TreemapNode = {
      id: "dir:crates",
      label: "crates",
      path: "crates",
      kind: "directory",
      children: [collapsedSrc],
      loc: 20,
      symbol_count: 2,
      cross_coupling: 0,
      unresolved_count: 0,
      isolated_symbol_count: 0,
    };
    expect(findDirAncestors([cratesDir], "crates/codegraph-mcp/src").map((n) => n.path)).toEqual([
      "crates",
      "crates/codegraph-mcp/src",
    ]);
    expect(findDirAncestors([cratesDir], "crates").map((n) => n.path)).toEqual(["crates"]);
    expect(findDirAncestors([cratesDir], "missing/dir")).toEqual([]);
  });
});
