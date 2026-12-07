/**
 * `codegraph.arch.toml` → `ArchSpec` JSON 的最小 TOML 子集解析。
 *
 * 本文件包含:
 * - [`parseArchSpec`] —只认 `version`/`mode`、`[[modules]]`、`[[allow]]`、`[[forbid]]` 的键值；
 * - [`ArchSpecJson`]/[`ArchModuleJson`]/[`ArchRuleJson`] —与 core `ArchSpec` 的 serde 字段同名。
 *
 * 为什么在 TS 里解析:TOML 解析在 Rust 侧只属于宿主层（`fs` 特性），`codegraph-viz-web`
 * 的依赖树里不许出现 `toml`（AGENTS.md §3 / 计划 §6.1）。离线工作台于是用这份**极小子集**
 * 把用户粘贴的 `codegraph.arch.toml` 转成 ArchSpec JSON，再交给 `VizEngine::reflexion(spec, options)`。
 *
 * 支持的语法（够覆盖 `codegraph arch init` 生成的全部形状）:
 * `#` 注释、`key = "字符串"`、`key = 整数`、`key = ["a", "b"]`（可跨行）、
 * `[[modules]]`/`[[allow]]`/`[[forbid]]` 表头；其它键忽略，未知表头报错（避免静默丢规则）。
 */

/** 一条 allow/forbid 规则。 */
export interface ArchRuleJson {
  from: string;
  to: string;
  relations: string[];
  reason?: string | null;
}

/** 一个逻辑模块。 */
export interface ArchModuleJson {
  id: string;
  label: string;
  include: string[];
  exclude: string[];
}

/** 与 core `ArchSpec` 的 JSON 形状一致。 */
export interface ArchSpecJson {
  version: number;
  mode: "allowlist" | "denylist";
  modules: ArchModuleJson[];
  allow: ArchRuleJson[];
  forbid: ArchRuleJson[];
}

type Table = "modules" | "allow" | "forbid";

/** 解析 `codegraph.arch.toml`；格式不对时抛错并带行号。 */
export function parseArchSpec(text: string): ArchSpecJson {
  const spec: ArchSpecJson = { version: 1, mode: "allowlist", modules: [], allow: [], forbid: [] };
  let table: Table | null = null;
  const lines = text.split(/\r?\n/);
  for (let index = 0; index < lines.length; index += 1) {
    const line = stripComment(lines[index]!).trim();
    if (line === "") continue;
    if (line.startsWith("[[")) {
      if (!line.endsWith("]]")) {
        throw new Error(`第 ${index + 1} 行:表头必须是 [[name]] 形式`);
      }
      const name = line.slice(2, -2).trim();
      if (name !== "modules" && name !== "allow" && name !== "forbid") {
        throw new Error(`第 ${index + 1} 行:未知表 [[${name}]],只支持 modules/allow/forbid`);
      }
      table = name;
      if (name === "modules") spec.modules.push({ id: "", label: "", include: [], exclude: [] });
      if (name === "allow") spec.allow.push({ from: "", to: "", relations: [] });
      if (name === "forbid") spec.forbid.push({ from: "", to: "", relations: [] });
      continue;
    }
    if (line.startsWith("[")) {
      throw new Error(`第 ${index + 1} 行:只支持 [[modules]]/[[allow]]/[[forbid]],不支持单表头`);
    }
    const eq = indexOfUnquoted(line, "=");
    if (eq < 0) throw new Error(`第 ${index + 1} 行:期望 key = value,拿到 ${line}`);
    const key = line.slice(0, eq).trim();
    let raw = line.slice(eq + 1).trim();
    // 跨行数组:方括号没闭合就继续吃下一行。
    while (needsMore(raw) && index + 1 < lines.length) {
      index += 1;
      raw += ` ${stripComment(lines[index]!).trim()}`;
    }
    if (needsMore(raw)) throw new Error(`第 ${index + 1} 行:数组没有闭合`);
    apply(spec, table, key, raw, index + 1);
  }
  return spec;
}

function apply(
  spec: ArchSpecJson,
  table: Table | null,
  key: string,
  raw: string,
  line: number,
) {
  if (table === null) {
    if (key === "version") {
      spec.version = parseIntValue(raw, line);
      return;
    }
    if (key === "mode") {
      const mode = parseString(raw, line);
      if (mode !== "allowlist" && mode !== "denylist") {
        throw new Error(`第 ${line} 行:mode 只支持 allowlist/denylist,拿到 ${mode}`);
      }
      spec.mode = mode;
      return;
    }
    return;
  }
  if (table === "modules") {
    const module = spec.modules[spec.modules.length - 1]!;
    switch (key) {
      case "id":
        module.id = parseString(raw, line);
        return;
      case "label":
        module.label = parseString(raw, line);
        return;
      case "include":
        module.include = parseStringArray(raw, line);
        return;
      case "exclude":
        module.exclude = parseStringArray(raw, line);
        return;
      default:
        return;
    }
  }
  const rules = table === "allow" ? spec.allow : spec.forbid;
  const rule = rules[rules.length - 1]!;
  switch (key) {
    case "from":
      rule.from = parseString(raw, line);
      return;
    case "to":
      rule.to = parseString(raw, line);
      return;
    case "relations":
      rule.relations = parseStringArray(raw, line);
      return;
    case "reason":
      rule.reason = parseString(raw, line);
      return;
    default:
      return;
  }
}

/** 去掉字符串外的 `#` 注释。 */
function stripComment(line: string): string {
  let quoted = false;
  for (let index = 0; index < line.length; index += 1) {
    const ch = line[index];
    if (ch === "\\") {
      index += 1;
      continue;
    }
    if (ch === "\"") quoted = !quoted;
    if (ch === "#" && !quoted) return line.slice(0, index);
  }
  return line;
}

function indexOfUnquoted(line: string, needle: string): number {
  let quoted = false;
  for (let index = 0; index < line.length; index += 1) {
    const ch = line[index];
    if (ch === "\\") {
      index += 1;
      continue;
    }
    if (ch === "\"") quoted = !quoted;
    if (ch === needle && !quoted) return index;
  }
  return -1;
}

function needsMore(raw: string): boolean {
  let depth = 0;
  let quoted = false;
  for (let index = 0; index < raw.length; index += 1) {
    const ch = raw[index];
    if (ch === "\\") {
      index += 1;
      continue;
    }
    if (ch === "\"") quoted = !quoted;
    if (quoted) continue;
    if (ch === "[") depth += 1;
    if (ch === "]") depth -= 1;
  }
  return depth > 0;
}

function parseString(raw: string, line: number): string {
  if (!raw.startsWith("\"") || !raw.endsWith("\"") || raw.length < 2) {
    throw new Error(`第 ${line} 行:期望双引号字符串,拿到 ${raw}`);
  }
  const inner = raw.slice(1, -1);
  let out = "";
  for (let index = 0; index < inner.length; index += 1) {
    const ch = inner[index]!;
    if (ch !== "\\") {
      out += ch;
      continue;
    }
    index += 1;
    const escaped = inner[index];
    if (escaped === "n") out += "\n";
    else if (escaped === "t") out += "\t";
    else if (escaped === "\"") out += "\"";
    else if (escaped === "\\") out += "\\";
    else out += escaped ?? "";
  }
  return out;
}

function parseIntValue(raw: string, line: number): number {
  const value = Number(raw);
  if (!Number.isInteger(value)) throw new Error(`第 ${line} 行:期望整数,拿到 ${raw}`);
  return value;
}

function parseStringArray(raw: string, line: number): string[] {
  if (!raw.startsWith("[") || !raw.endsWith("]")) {
    throw new Error(`第 ${line} 行:期望字符串数组,拿到 ${raw}`);
  }
  const inner = raw.slice(1, -1).trim();
  if (inner === "") return [];
  const values: string[] = [];
  let current = "";
  let quoted = false;
  for (let index = 0; index < inner.length; index += 1) {
    const ch = inner[index]!;
    if (ch === "\\") {
      current += ch;
      if (index + 1 < inner.length) {
        current += inner[index + 1];
        index += 1;
      }
      continue;
    }
    if (ch === "\"") {
      quoted = !quoted;
      current += ch;
      continue;
    }
    if (ch === "," && !quoted) {
      values.push(parseString(current.trim(), line));
      current = "";
      continue;
    }
    current += ch;
  }
  if (current.trim() !== "") values.push(parseString(current.trim(), line));
  return values;
}