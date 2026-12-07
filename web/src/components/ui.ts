import type { PathEdge } from "../api/types";

export interface InspectorNode {
  id: string;
  label: string;
  kind: string;
  file: string | null;
  line: number;
  end_line: number;
  signature?: string;
  parent_scope?: string;
  in_degree?: number;
  out_degree?: number;
}

export type InspectorValue =
  | { type: "node"; node: InspectorNode }
  | { type: "edge"; title: string; links: PathEdge[] };

export interface SourceRequest {
  file: string;
  line: number;
}

export function shortPath(path: string, maxLen = 28): string {
  if (path.length <= maxLen) return path;
  const parts = path.split("/").filter(Boolean);
  if (parts.length <= 2) {
    const keep = Math.max(4, Math.floor((maxLen - 1) / 2));
    return `${path.slice(0, keep)}…${path.slice(-keep)}`;
  }
  const anchor = (parts[0] === "crates" || parts[0] === "plugins") && parts.length >= 3
    ? parts[1]!
    : parts[0]!;
  const tail = parts.at(-1)!;
  const candidate = `${anchor}/…/${tail}`;
  if (candidate.length <= maxLen) return candidate;
  const budget = Math.max(4, maxLen - tail.length - 3);
  return `${anchor.slice(0, budget)}…/${tail}`;
}

export type SemanticCategory = "struct" | "trait" | "fn" | "mod" | "external";

export function semanticCategory(kind: string): SemanticCategory {
  switch (kind) {
    case "struct":
    case "enum":
    case "type_alias":
    case "class":
    case "record":
    case "type":
      return "struct";
    case "trait":
    case "interface":
      return "trait";
    case "function":
    case "method":
    case "macro":
      return "fn";
    case "module":
    case "group":
    case "directory":
    case "file":
    case "impl":
      return "mod";
    default:
      return "external";
  }
}

export type VisibilityKind = "pub" | "crate" | "private";

export function visibilityOf(signature?: string): VisibilityKind {
  if (!signature) return "private";
  const trimmed = signature.trimStart();
  if (/^pub\s*\((?:crate|super|in\b)/.test(trimmed)) return "crate";
  if (/^pub\b/.test(trimmed) || /^export\b/.test(trimmed) || /^public\b/.test(trimmed)) {
    return "pub";
  }
  return "private";
}

export type CodeTokenKind = "plain" | "keyword" | "string" | "comment" | "type" | "number";

export interface CodeToken {
  text: string;
  token: CodeTokenKind;
}

const KEYWORDS = new Set([
  "pub", "fn", "struct", "enum", "trait", "impl", "type", "const", "static", "let", "mut",
  "ref", "use", "mod", "crate", "super", "self", "Self", "if", "else", "match", "for", "while",
  "loop", "in", "return", "break", "continue", "async", "await", "where", "as", "dyn", "unsafe",
  "export", "import", "from", "function", "class", "interface", "extends", "implements", "def",
  "return", "true", "false", "None", "Some", "Ok", "Err", "null", "undefined",
]);

const TOKEN_RE = /(\/\/.*$|#.*$|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\b\d+(?:_\d+)*(?:\.\d+)?\b|\b[A-Za-z_][A-Za-z0-9_]*\b)/gm;

export function highlightCodeLine(line: string): CodeToken[] {
  if (!line) return [{ text: " ", token: "plain" }];
  const tokens: CodeToken[] = [];
  let cursor = 0;
  TOKEN_RE.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = TOKEN_RE.exec(line)) !== null) {
    if (match.index > cursor) {
      tokens.push({ text: line.slice(cursor, match.index), token: "plain" });
    }
    const value = match[0];
    let token: CodeTokenKind = "plain";
    if (value.startsWith("//") || value.startsWith("#")) {
      token = "comment";
    } else if (value.startsWith("\"") || value.startsWith("'")) {
      token = "string";
    } else if (/^\d/.test(value)) {
      token = "number";
    } else if (KEYWORDS.has(value)) {
      token = "keyword";
    } else if (/^[A-Z][A-Za-z0-9_]*$/.test(value)) {
      token = "type";
    }
    tokens.push({ text: value, token });
    cursor = match.index + value.length;
  }
  if (cursor < line.length) {
    tokens.push({ text: line.slice(cursor), token: "plain" });
  }
  return tokens;
}

export interface EndpointPresentation {
  name: string;
  file: string | null;
}

/** 把内部节点 ID 还原成可读端点，保留完整文件路径用于消歧。 */
export function endpointPresentation(id: string): EndpointPresentation {
  // 跨端规范中间节点：展示可读的协议口径，而不是内部 ID 前缀。
  if (id.startsWith("endpoint:")) {
    const rest = id.slice("endpoint:".length);
    const schemeEnd = rest.indexOf(":");
    if (schemeEnd < 0) return { name: rest, file: null };
    const scheme = rest.slice(0, schemeEnd);
    const tail = rest.slice(schemeEnd + 1);
    if (scheme === "http") {
      const methodEnd = tail.indexOf(":");
      if (methodEnd > 0) {
        return { name: `${tail.slice(0, methodEnd)} ${tail.slice(methodEnd + 1)}`, file: null };
      }
    }
    return { name: tail, file: null };
  }
  if (id.startsWith("table:")) {
    return { name: id.slice("table:".length), file: null };
  }
  if (/^(file|dir|group):/.test(id)) {
    return { name: id.replace(/^(file|dir|group):/, ""), file: null };
  }
  const separator = id.indexOf("::");
  if (separator < 0) return { name: id, file: null };
  return {
    file: id.slice(0, separator),
    name: id.slice(separator + 2),
  };
}

export function relationPresentation(relation: PathEdge["relation"]): {
  action: string;
  sourceRole: string;
  targetRole: string;
} {
  switch (relation) {
    case "calls": return { action: "调用", sourceRole: "调用方", targetRole: "被调用方" };
    case "imports": return { action: "导入", sourceRole: "导入方", targetRole: "被导入模块" };
    case "references": return { action: "引用", sourceRole: "引用方", targetRole: "被引用符号" };
    case "has_field": return { action: "字段组合", sourceRole: "拥有方", targetRole: "字段类型" };
    case "implements": return { action: "实现", sourceRole: "实现方", targetRole: "被实现接口" };
    case "inherits": return { action: "继承", sourceRole: "继承方", targetRole: "被继承类型" };
    case "contains": return { action: "包含", sourceRole: "容器", targetRole: "包含项" };
    case "defines": return { action: "定义", sourceRole: "定义方", targetRole: "定义项" };
    case "uses": return { action: "使用", sourceRole: "使用方", targetRole: "被使用符号" };
    case "calls_endpoint": return { action: "跨端调用", sourceRole: "调用方", targetRole: "接口端点" };
    case "handled_by": return { action: "路由绑定", sourceRole: "接口端点", targetRole: "处理方" };
    case "reads_table": return { action: "读取", sourceRole: "读取方", targetRole: "数据表" };
    case "writes_table": return { action: "写入", sourceRole: "写入方", targetRole: "数据表" };
    case "foreign_key": return { action: "外键引用", sourceRole: "子表", targetRole: "父表" };
    case "publishes_event": return { action: "发布事件", sourceRole: "生产者", targetRole: "事件通道" };
    case "subscribes_event": return { action: "订阅事件", sourceRole: "事件通道", targetRole: "消费者" };
  }
}

export function kindIcon(kind: string): string {
  switch (kind) {
    case "struct":
    case "enum":
      return "◇";
    case "trait":
      return "◈";
    case "method":
      return "ƒ·m";
    case "function":
      return "ƒ";
    case "file":
      return "▤";
    case "api_endpoint":
      return "⇄";
    case "db_table":
      return "▥";
    case "module":
    case "group":
      return "▦";
    default:
      return "•";
  }
}

export type SourceViewMode = "evidence" | "snippet" | "full";

export const SOURCE_FULL_WINDOW = 2000;

/** 根据节点类型与定位行号计算右侧代码框的初始拉取窗口。 */
export function initialSourceWindow(params: {
  kind: string | null;
  line: number;
  endLine: number;
  evidenceMode: boolean;
  expandedFull: boolean;
}): { start: number; end: number; mode: SourceViewMode } {
  const { kind, line, endLine, evidenceMode, expandedFull } = params;
  if (evidenceMode && !expandedFull) {
    return {
      mode: "evidence",
      start: Math.max(1, line - 4),
      end: Math.max(1, line) + 4,
    };
  }
  if (!evidenceMode && !expandedFull && kind !== "file" && line > 0) {
    const symbolEnd = Math.max(line, endLine || line);
    const start = Math.max(1, line - 3);
    return {
      mode: "snippet",
      start,
      end: Math.min(symbolEnd + 3, start + SOURCE_FULL_WINDOW - 1),
    };
  }
  const start = line <= SOURCE_FULL_WINDOW - 200 ? 1 : Math.max(1, line - 200);
  return {
    mode: "full",
    start,
    end: start + SOURCE_FULL_WINDOW - 1,
  };
}
