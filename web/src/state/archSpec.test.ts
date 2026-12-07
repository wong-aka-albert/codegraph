import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { parseArchSpec } from "./archSpec";

describe("arch.toml → ArchSpec JSON", () => {
  it("解析最小规则文件", () => {
    const spec = parseArchSpec(`
# 注释也要跳过
version = 1
mode = "allowlist"

[[modules]]
id = "core"
label = "核心引擎"   # 行尾注释
include = ["crates/core/**", "src/*.rs"]
exclude = ["**/tests/**"]

[[modules]]
id = "cli"
label = "入口"
include = ["crates/cli/**"]
exclude = []

[[allow]]
from = "cli"
to = "core"
relations = []

[[forbid]]
from = "core"
to = "cli"
relations = ["imports"]
reason = "core 不许依赖宿主"
`);
    expect(spec.version).toBe(1);
    expect(spec.mode).toBe("allowlist");
    expect(spec.modules).toHaveLength(2);
    expect(spec.modules[0]).toEqual({
      id: "core",
      label: "核心引擎",
      include: ["crates/core/**", "src/*.rs"],
      exclude: ["**/tests/**"],
    });
    expect(spec.modules[1]!.exclude).toEqual([]);
    expect(spec.allow).toEqual([{ from: "cli", to: "core", relations: [] }]);
    expect(spec.forbid[0]).toEqual({
      from: "core",
      to: "cli",
      relations: ["imports"],
      reason: "core 不许依赖宿主",
    });
  });

  it("支持跨行数组与转义", () => {
    const spec = parseArchSpec(`
[[modules]]
id = "a"
include = [
  "src/**",
  "lib/**",
]
exclude = []
`);
    expect(spec.modules[0]!.include).toEqual(["src/**", "lib/**"]);
  });

  it("denylist 模式透传", () => {
    expect(parseArchSpec('mode = "denylist"').mode).toBe("denylist");
  });

  it("未知表/坏值/未闭合数组都带行号报错", () => {
    expect(() => parseArchSpec("[[rules]]\nid = \"x\"")).toThrow(/第 1 行.*未知表/);
    expect(() => parseArchSpec('mode = "loose"')).toThrow(/mode 只支持/);
    expect(() => parseArchSpec('version = "one"')).toThrow(/期望整数/);
    expect(() => parseArchSpec('include = ["a", ')).toThrow(/数组没有闭合/);
    expect(() => parseArchSpec("[modules]")).toThrow(/只支持/);
    expect(() => parseArchSpec("id core")).toThrow(/期望 key = value/);
  });

  it("能解析本仓库的 codegraph.arch.toml", () => {
    const text = readFileSync(resolve(process.cwd(), "..", "codegraph.arch.toml"), "utf8");
    const spec = parseArchSpec(text);
    expect(spec.version).toBe(1);
    expect(spec.modules.length).toBeGreaterThanOrEqual(8);
    expect(spec.modules.every((module) => module.id !== "" && module.include.length > 0)).toBe(true);
    expect(spec.allow.length).toBeGreaterThan(0);
    expect(spec.forbid.length).toBeGreaterThan(0);
  });
});