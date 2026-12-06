import { describe, expect, it } from "vitest";
import type { AuditOverlay, ImpactOverlay } from "../api/types";
import { auditFlag, impactClass, impactDepth, initialImpactTargets } from "./overlayStyle";

const impact: ImpactOverlay = {
  targets: ["a"],
  nodes: [
    { id: "a", label: "a", kind: "function", file: "crates/core/src/a.rs", line: 1, depth: 0 },
    { id: "b", label: "b", kind: "function", file: "crates/cli/src/main.rs", line: 2, depth: 1 },
    { id: "c", label: "c", kind: "function", file: "plugins/p/a.rs", line: 3, depth: 2 },
    { id: "d", label: "d", kind: "function", file: "src/lib.rs", line: 4, depth: 3 },
  ],
  files: [],
  truncated: false,
};

const audit: AuditOverlay = {
  coverage: {},
  unresolved: [{ src: "a", relation: "calls", name: "missing", file: "crates/core/src/a.rs", line: 5 }],
  isolated_symbols: [{ id: "b", label: "b", kind: "function", file: "crates/cli/src/main.rs", line: 2 }],
  warnings: [],
  source_available: true,
  audit: { checked: 0, located: 0, explained: 0, issues: [], unreadable: [] },
};

describe("跨视图叠加语义", () => {
  it("文件、目录与分组获得最小 d=0/1/2/3 深度", () => {
    expect(impactDepth(impact, "a", "crates/core/src/a.rs", "crates/core/src/a.rs")).toBe(0);
    expect(impactDepth(impact, "group", null, "crates/core")).toBe(0);
    expect(impactDepth(impact, "dir", null, "crates/cli/src")).toBe(1);
    expect(impactClass(2)).toBe("impact-2");
    expect(impactClass(9)).toBe("impact-3");
  });

  it("Audit 问题可上卷到目录与分组", () => {
    expect(auditFlag(audit, "group", null, "crates/core")).toBe(true);
    expect(auditFlag(audit, "group", null, "crates/cli")).toBe(true);
    expect(auditFlag(audit, "group", null, "plugins/p")).toBe(false);
  });

  it("震源优先选中节点，其次 diff，最后焦点", () => {
    expect(initialImpactTargets("a", "f", { files: ["x.rs"], available: true })).toEqual(["a"]);
    expect(initialImpactTargets(null, "f", { files: ["x.rs"], available: true })).toEqual(["file:x.rs"]);
    expect(initialImpactTargets(null, "f", { files: [], available: true })).toEqual(["f"]);
    expect(initialImpactTargets(null, null, { files: [], available: false })).toEqual([]);
  });
});
