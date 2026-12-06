import { describe, expect, it } from "vitest";
import {
  endpointPresentation,
  highlightCodeLine,
  initialSourceWindow,
  relationPresentation,
  semanticCategory,
  shortPath,
  visibilityOf,
} from "./ui";

describe("关系端点展示", () => {
  it("符号端点保留限定名与完整文件路径", () => {
    expect(endpointPresentation(
      "crates/codegraph-viz-web/src/lib.rs::VizEngine::path",
    )).toEqual({
      name: "VizEngine::path",
      file: "crates/codegraph-viz-web/src/lib.rs",
    });
  });

  it("不同 crate 的同名文件不会再显示成同一个端点", () => {
    const source = endpointPresentation("file:crates/codegraph-viz-web/src/lib.rs");
    const target = endpointPresentation("file:crates/codegraph-core/src/lib.rs");
    expect(source.name).toBe("crates/codegraph-viz-web/src/lib.rs");
    expect(target.name).toBe("crates/codegraph-core/src/lib.rs");
    expect(source.name).not.toBe(target.name);
  });

  it("调用与导入使用用户角色而非内部字段名", () => {
    expect(relationPresentation("calls")).toEqual({
      action: "调用",
      sourceRole: "调用方",
      targetRole: "被调用方",
    });
    expect(relationPresentation("imports")).toEqual({
      action: "导入",
      sourceRole: "导入方",
      targetRole: "被导入模块",
    });
  });

  it("长路径执行中间截断并保留 crate 锚点", () => {
    expect(shortPath("src/lib.rs")).toBe("src/lib.rs");
    expect(shortPath("crates/codegraph-core/src/view/arch.rs")).toBe("codegraph-core/…/arch.rs");
    expect(shortPath("web/src/components/ElkOrthogonalEdge.tsx", 32)).toBe("web/…/ElkOrthogonalEdge.tsx");
  });

  it("实体大类归并严控在 5 类以内，可见性准确识别", () => {
    expect(semanticCategory("struct")).toBe("struct");
    expect(semanticCategory("enum")).toBe("struct");
    expect(semanticCategory("trait")).toBe("trait");
    expect(semanticCategory("function")).toBe("fn");
    expect(semanticCategory("method")).toBe("fn");
    expect(semanticCategory("group")).toBe("mod");
    expect(semanticCategory("unknown")).toBe("external");

    expect(visibilityOf("pub fn run()")).toBe("pub");
    expect(visibilityOf("pub(crate) fn helper()")).toBe("crate");
    expect(visibilityOf("fn private_fn()")).toBe("private");
  });

  it("轻量源码分词器识别关键字、类型、字符串与注释", () => {
    const tokens = highlightCodeLine("pub fn build(g: &Graph) -> \"ok\" // note");
    expect(tokens.some((item) => item.text === "pub" && item.token === "keyword")).toBe(true);
    expect(tokens.some((item) => item.text === "Graph" && item.token === "type")).toBe(true);
    expect(tokens.some((item) => item.text === "\"ok\"" && item.token === "string")).toBe(true);
    expect(tokens.some((item) => item.text === "// note" && item.token === "comment")).toBe(true);
  });

  it("选中具体符号时聚焦定义片段，点击文件或展开全文时再展示全文", () => {
    expect(initialSourceWindow({
      kind: "function",
      line: 263,
      endLine: 287,
      evidenceMode: false,
      expandedFull: false,
    })).toEqual({ mode: "snippet", start: 260, end: 290 });

    expect(initialSourceWindow({
      kind: "function",
      line: 263,
      endLine: 287,
      evidenceMode: true,
      expandedFull: false,
    })).toEqual({ mode: "evidence", start: 259, end: 267 });

    expect(initialSourceWindow({
      kind: "file",
      line: 1,
      endLine: 844,
      evidenceMode: false,
      expandedFull: false,
    })).toEqual({ mode: "full", start: 1, end: 2000 });

    expect(initialSourceWindow({
      kind: "function",
      line: 263,
      endLine: 287,
      evidenceMode: false,
      expandedFull: true,
    })).toEqual({ mode: "full", start: 1, end: 2000 });

    expect(initialSourceWindow({
      kind: "function",
      line: 2200,
      endLine: 2250,
      evidenceMode: false,
      expandedFull: true,
    })).toEqual({ mode: "full", start: 2000, end: 3999 });
  });
});
