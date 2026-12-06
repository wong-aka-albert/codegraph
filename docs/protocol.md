# codegraph MCP 协议

> 状态：v0.1（stdio）。本文是工具契约的唯一事实源；实现改动必须同步这里。

## 1. 传输与编码

- **stdio**：NDJSON，一行一个 JSON-RPC 2.0 消息；
- stdout 只写协议帧；日志/诊断走 stderr；
- 单行请求上限 8 MiB；
- P2 增加 Streamable HTTP，工具定义不变。

## 2. 生命周期

```
client → initialize
server → {protocolVersion, capabilities:{tools:{},resources:{},extensions:{"io.modelcontextprotocol/ui":{}}}, serverInfo, instructions}
client → notifications/initialized
client → resources/list                 # MCP Apps 客户端可选
server → {resources:[{uri:"ui://codegraph/micro-view",mimeType:"text/html;profile=mcp-app"}]}
client → tools/list
server → {tools:[...]}
client → tools/call {name, arguments}
server → {content:[{type:"text",text:"..."}], isError:false}
```

- 通知（无 `id`）不响应；
- 未知方法 → JSON-RPC `error`（`-32601`）；
- JSON 解析失败 → `-32700`；
- 工具执行失败 → `result.isError=true`，文本带稳定错误码。

## 3. 公共约定

- 所有查询参数都有上限；服务端会收紧越界值；
- 所有结果带 `file:line`（1 基）；0 表示未知；
- 结果排序稳定：分数/深度 → 文件 → 行 → 名字；
- 歧义符号返回候选列表，不猜；
- `root`（P2 多 workspace）：由宿主注入，必须是 canonical 路径；v0.1 单图，
  传入不一致的 root 会报 `INVALID_ARGUMENT`；
- 错误码：`INVALID_ARGUMENT`、`NOT_FOUND`、`AMBIGUOUS`、`INTERNAL`。

### 3.1 MCP Apps（SEP-1865，加法能力）

- `resources/read {uri:"ui://codegraph/micro-view"}` 返回单个 `contents` 项：
  `{uri,mimeType:"text/html;profile=mcp-app",text:"<!doctype html>..."}`。未知 URI 返回
  JSON-RPC `-32602`；资源完全内嵌，不读取磁盘；
- `code_map`、`callers`、`callees`、`impact`、`trace_path` 的 `tools/list` 定义增加
  `_meta:{"ui":{"resourceUri":"ui://codegraph/micro-view"}}`，其它工具没有此字段；
- 这五个工具的成功结果增加 `structuredContent`：
  `{version:1,kind,title,budget:{maxNodes:20,maxEdges:40},truncated,nodes,edges,recipe}`。
  节点只含 `id/label/kind/file/line/depth/side`，边保留关系、置信度与 `file:line`；
- **兼容保证**：`content[0].text`、`isError` 及原有文本 JSON 字段不变；微视图是额外投影，
  不返回整图。不支持 MCP Apps 的客户端可完全忽略 `structuredContent` 与 `_meta`；
- 微视图 HTML 由 `cd web && npm run build:mcp` 重建。它只通过 postMessage 接收
  `ui/notifications/tool-result`，按钮发送 `ui/open-link` 并携带 ViewRecipe；CSP 禁止联网。

## 4. 工具

### 4.1 `find_symbol`

按符号名/ID/路径查找定义。知道符号名时优先于 `grep`；找任意文本/注释用 `grep`。

请求：

```json
{
  "name": "find_symbol",
  "arguments": { "query": "run", "kind": "function", "limit": 10 }
}
```

响应（`content[0].text` 是 JSON）：

```json
{
  "hits": [
    {
      "id": "crates/foo/src/lib.rs::run",
      "label": "run",
      "kind": "function",
      "file": "crates/foo/src/lib.rs",
      "line": 3,
      "end_line": 8,
      "signature": "fn run() -> Result<()>",
      "score": 1000
    }
  ]
}
```

- `query` 必填，非空；
- `kind` 可选：`function/method/struct/enum/trait/module/file/...`；
- `limit` 默认 20，上限 100；
- 无命中返回 `{"hits":[]}`。

### 4.2 `callers`

列出一个符号的调用者（反向 `calls`）。

请求：

```json
{
  "name": "callers",
  "arguments": { "symbol": "run", "depth": 2, "limit": 30 }
}
```

响应：

```json
{
  "target": "crates/foo/src/lib.rs::run",
  "sites": [
    {
      "id": "crates/foo/src/main.rs::main",
      "label": "main",
      "kind": "function",
      "node_file": "crates/foo/src/main.rs",
      "node_line": 1,
      "call_file": "crates/foo/src/main.rs",
      "call_line": 5,
      "relation": "calls",
      "confidence": "EXTRACTED",
      "depth": 1
    }
  ]
}
```

- `symbol` 必填；解析不到唯一目标 → `isError=true` + `NOT_FOUND`/`AMBIGUOUS`；
- `depth` 默认 1，上限 4；
- `limit` 默认 30，上限 200。

### 4.3 `callees`

正向 `calls`，参数/响应同 `callers`（`sites` 是被调用者）。

### 4.4 `trace_path`

追踪两个已消歧目标之间的有向简单路径。使用迭代 BFS，最短路径优先；路径内不重复节点，
因此有环图不会死循环。`limit` 限制路径数，内部访问状态上限为 5,000；达到预算时
`truncated=true`。不可达不是错误，而是 `reachable=false` 与空 `paths`。

请求：

```json
{
  "name": "trace_path",
  "arguments": {
    "from": "src/main.rs::main",
    "to": "save_atomic",
    "depth": 4,
    "limit": 20,
    "relations": ["calls", "references"]
  }
}
```

响应（`content[0].text` 是 JSON）：

```json
{
  "from": "src/main.rs::main",
  "to": "src/store.rs::save_atomic",
  "reachable": true,
  "paths": [["src/main.rs::main", "src/store.rs::save_atomic"]],
  "nodes": [
    {
      "id": "src/main.rs::main",
      "label": "main",
      "kind": "function",
      "file": "src/main.rs",
      "line": 1,
      "end_line": 4,
      "language": "rust"
    },
    {
      "id": "src/store.rs::save_atomic",
      "label": "save_atomic",
      "kind": "function",
      "file": "src/store.rs",
      "line": 8,
      "end_line": 12,
      "language": "rust"
    }
  ],
  "edges": [
    {
      "src": "src/main.rs::main",
      "dst": "src/store.rs::save_atomic",
      "relation": "calls",
      "confidence": "INFERRED",
      "file": "src/main.rs",
      "line": 3
    }
  ],
  "truncated": false
}
```

- `from`、`to` 必填，分别经 `resolve_target` 解析；任一端多义都返回原有 `AMBIGUOUS`
  候选列表，绝不按同名猜目标；
- `depth` 默认 4，范围 1–4；`limit` 默认 50，范围 1–200；
- `relations` 缺省为 `["calls"]`，可指定其它关系；空数组等价于缺省；
- `paths` 按跳数、完整节点 ID 序列稳定排序；`nodes` 按 ID 排序；`edges` 按端点、关系、
  位置稳定排序，并保留原始 `confidence` 与 `file:line`；
- `from == to` 时返回一条仅含该节点的零跳路径。

### 4.5 `impact`

评估改动一个或多个目标的波及面。

请求（单目标）：

```json
{
  "name": "impact",
  "arguments": {
    "target": "run",
    "depth": 2,
    "limit": 50,
    "relations": ["calls", "imports", "references", "implements"]
  }
}
```

请求（多目标，agent 改完几个文件后最常用的形态；两个字段可以同时给）：

```json
{
  "name": "impact",
  "arguments": {
    "targets": ["src/link.rs", "src/audit.rs"],
    "depth": 2
  }
}
```

`target` 与 `targets` 至少给一个，否则返回 `INVALID_ARGUMENT`。多目标按**并集**算：
同一条调用点只出现一次，文件计数按节点去重。响应的 `target` 是首个目标（兼容旧
客户端），`targets` 是全部目标。

响应：

```json
{
  "target": "crates/foo/src/lib.rs::run",
  "files": [
    { "file": "crates/foo/src/main.rs", "sites": 2 }
  ],
  "sites": [ /* 同 callers 的 CallSite */ ],
  "truncated": false
}
```

- `target` / `targets` 至少给一个；
- `depth` 默认 2，上限 4；
- `limit` 默认 50，上限 500；
- `relations` 可选；缺省走 `calls/imports/references/has_field/implements/inherits/uses`（不含 `contains`，避免单符号沿文件节点误波及无关导入；当目标本身是 `file:` 节点时会自动纳入文件内定义符号作为起点）；
- `hide_tests` 可选（默认 `false`）：过滤结果中的测试代码与测试文件；
- 返回顺序优先排列生产代码，其次再排测试代码；若目标所在文件存在未解析/多义引用，附带 `unresolved_in_targets` 计数；
- `truncated=true` 表示预算截断，建议缩小范围。

### 4.6 `code_map`

紧凑仓库地图（文本，不是 JSON）。

请求：

```json
{ "name": "code_map", "arguments": { "budget": 1200 } }
```

响应文本示例：

```
# Code map (42 files, 310 symbols)

crates/foo — 12 files, 88 symbols
  - run (function) crates/foo/src/lib.rs:120 · degree 14
  - Agent (struct) crates/foo/src/agent.rs:20 · degree 9

src — 5 files, 30 symbols
  - main (function) src/main.rs:1 · degree 3
```

- `budget` 默认 1200，范围 200–8000；
- 分组上限 4–40；每组最多 3 个符号；
- 末尾可能提示“还有更多分组”。

### 4.7 `graph_stats`

请求：`{ "name": "graph_stats", "arguments": {} }`

响应 JSON：

```json
{
  "nodes": 310,
  "edges": 820,
  "files": 42,
  "by_kind": { "file": 42, "function": 180, "struct": 40 },
  "by_relation": { "contains": 260, "calls": 420, "imports": 140 },
  "by_confidence": { "EXTRACTED": 760, "INFERRED": 60 }
}
```

### 4.8 `import_cycles`

检测文件级循环导入（强连通分量）。

请求：`{ "name": "import_cycles", "arguments": { "max": 20 } }`

响应：

```json
{
  "cycles": [
    {
      "node_ids": ["file:src/a.rs", "file:src/b.rs"],
      "files": ["src/a.rs", "src/b.rs"]
    }
  ]
}
```

- `max` 默认 20，上限 200；
- 单节点自环也会返回。

### 4.9 `status`

请求：`{ "name": "status", "arguments": {} }`

响应：

```json
{
  "state": "ready",
  "root": "/abs/path",
  "files": 42,
  "nodes": 310,
  "edges": 820,
  "generated_at_ms": 1795922285082,
  "extractor": "rust",
  "link": {"resolved": 296, "ambiguous": 72, "missing": 307, "pruned_edges": 230},
  "stats": {"files": 19, "parsed": 2, "reused": 17, "removed": 0, "failed": 0},
  "graph_path": ".codegraph/graph.json",
  "warnings": []
}
```

- `state`：`ready` / `missing` / `failed`；
- `coverage`：按语言的抽取覆盖度（`files` / `extracted`）；两者不等的语言表示"有文件
  但没接解析器"，此时空查询结果是**未分析**而不是不存在。没有解析器的语言也会计数
  （按扩展名标 `php`/`csharp`/`ruby`/`sql`/`shell`…，只产文件节点），所以
  "媒体维基有 3188 个 PHP 文件"这件事在 `status` 里看得见；
- 包级语言（Java/Go）会多出 `module` 种类的节点：`dir:pkg/util` 代表一个包，
  `imports` 边指向它，它再用 `contains` 指向包内文件。`impact` / `import_cycles`
  会按需展开回文件；
- `restored_files`：被隐藏项或 `.gitignore` 跳过、但因为被 git 跟踪而救回来的文件数（其余
  排除痕迹见下一条）；
- `pruned_dirs` / `kept_dirs` / `excluded_files`：文件发现的排除痕迹。`pruned_dirs` 是
  按规则整目录剪掉的目录（`build`/`dist`/`vendor` 三个名字会先看产物标记与 git
  跟踪状态再决定），`kept_dirs` 是按证据保留下来的目录，`excluded_files` 是被
  `--exclude`/`.codegraphignore` 模式忽略的单个文件数。查询结果偏少时先看这三项：
  它区分"代码里没有"和"根本没扫"；
- `stale`：`{ "changed": N, "removed": M, "sample": [...] }`——索引之后源码变了多少
  （只比 size+mtime）。`changed > 0` 时应重跑 `codegraph index`，或在启动时加
  `--auto-index` / `--watch <秒>`；
- 图文件缺失时 server 仍可启动，`state=missing`，查询返回 `NOT_FOUND`；
- 图文件损坏（JSON 坏、悬空边、schema 不兼容）同样启动：`state=failed`，原因在
  `warnings`，查询返回 `[INTERNAL] 图数据非法: ...`（带具体原因，提示重建索引）。

### 空结果的口径提示

`find_symbol` / `callers` / `callees` / `impact` 结果为空时，可能附带：

```json
{ "hits": [], "note": "索引已过期:3 个文件在索引后被修改/新增、0 个已删除;请重跑 `codegraph index`" }
```

多条时用 `notes` 数组。内容只有两种：索引过期、有语言未接解析器。目的是不把
"未分析"伪装成"不存在"。

`find_symbol` 只按**文件名**命中（结果里全是 `kind: "file"`）时也会带上未接解析器的提示：
命中文件名不等于找到了那个类/函数。

`impact` 的 `limit` 只限制**明细条数**（`sites`）。`files` 仍然是完整聚合——核心类型
动辄上千条入边，按截断后的明细聚合会把影响面低估一两个数量级（实测 bevy 的
`Entity`：24 个文件 vs 实际 467 个）。

`callers` / `callees` / `impact` 的结果被 `limit` 截断时同样带提示：

```json
{ "sites": [ ... ], "note": "结果已到上限 50 条，可能还有更多；加大 limit 再看" }
```

不提示的话，"只有 30 个调用点"就是假结论。

### 参数校验

工具调用按 `inputSchema` 严格校验参数名：传了 schema 里没有的键（例如给 `code_map`
传 `path`）会返回 `[INVALID_ARGUMENT] 未知参数 path；code_map 接受: budget`，
而不是静默忽略、返回一份没过滤的结果。
- `link`：链接阶段计数。`resolved` = 落成 `INFERRED` 的引用数；`ambiguous` = 多义被
  丢弃的引用数（想减少就写完整路径或缩小 root）；`missing` = 目标不在图里的引用数
  （标准库/第三方调用居多，正常）；`pruned_edges` = 候选文件不存在而丢弃的边。
- `stats`：上次 `codegraph index` 的增量统计。`parsed` 高说明改得多，`reused` 高
  说明增量生效；`failed` > 0 表示有文件读取/解析失败（见 `warnings`），这些文件
  保留了旧分片且没有写入新戳，下次 index 会重试。

### 4.10 `refresh`

从磁盘重新加载图文件（重新 `codegraph index` 后调用）。

请求：`{ "name": "refresh", "arguments": {} }`

响应：同 `status`。

### 4.11 `symbol_context`

单次调用获取目标符号的定义坐标、签名、作用域、双向多关系上下文（`calls`/`references`/`has_field`/`implements`/`inherits` 等）以及所在文件的未解析/多义引用盲区提示，减少串行检索轮次。

请求：

```json
{
  "name": "symbol_context",
  "arguments": {
    "symbol": "crates/codegraph-mcp/src/tools.rs::call",
    "hops_in": 1,
    "hops_out": 1,
    "relations": ["calls", "references", "implements", "inherits"],
    "hide_tests": false,
    "limit": 40
  }
}
```

响应（紧凑 JSON）：

```json
{
  "target": {
    "id": "crates/codegraph-mcp/src/tools.rs::call",
    "label": "call",
    "kind": "function",
    "file": "crates/codegraph-mcp/src/tools.rs",
    "line": 201,
    "end_line": 217,
    "signature": "pub fn call(service: &GraphService, name: &str, args: &Value) -> Result<Value, ToolError>",
    "in_degree": 3,
    "out_degree": 15
  },
  "inbound": [
    {
      "id": "crates/codegraph-mcp/src/server.rs::handle",
      "label": "handle",
      "kind": "function",
      "file": "crates/codegraph-mcp/src/server.rs",
      "line": 80,
      "depth": 1,
      "relation": "calls",
      "confidence": "EXTRACTED",
      "call_file": "crates/codegraph-mcp/src/server.rs",
      "call_line": 92
    }
  ],
  "outbound": [],
  "unresolved_in_file": {
    "count": 2,
    "sample": [{ "name": "parse", "relation": "calls", "line": 42 }]
  },
  "truncated": false
}
```

### 4.12 `architecture`

返回模块/crate 级分层拓扑（`topo_layer`、跨组聚合边、循环反馈边与孤立组）；同时传入 `src` 与 `dst` 时下钻两个模块或文件之间的精确引用证据（`contributing_links`）。

请求（总览模式）：

```json
{
  "name": "architecture",
  "arguments": {
    "expanded": [],
    "hide_tests": true,
    "reduce": false,
    "limit": 50
  }
}
```

请求（模块耦合下钻模式）：

```json
{
  "name": "architecture",
  "arguments": {
    "src": "crates/codegraph-mcp",
    "dst": "crates/codegraph-core",
    "limit": 50
  }
}
```

### 4.13 `entry_flow`

按真实 `calls` 边恢复入口执行顺序。顺序是**源码调用行顺序 DFS**（多调用点按行、目标与位置稳定排序），
不是拓扑层。入口先经与 `trace_path` 相同的 `resolve_target` 消歧；类型不能作为入口。

无 `entry` 时不随机选根，只返回最多 15 个候选：

```json
{
  "candidates": [{
    "id": "src/main.rs::main", "label": "main", "kind": "function",
    "entry_kind": "binary_main", "file": "src/main.rs", "line": 1,
    "group": "src", "reachable_groups": 3, "out_degree": 4
  }],
  "hints": ["传入 candidates[].id 作为 entry 可展开执行流；也可用任意函数/方法 ID。"]
}
```

指定入口：

```json
{
  "entry": { "id": "src/main.rs::main", "label": "main", "file": "src/main.rs", "line": 1 },
  "lanes": [{ "id": "lane:group:src", "label": "src", "path": "src", "file_count": 2, "step_count": 1 }],
  "steps": [{
    "i": 1, "depth": 1, "src": "src/main.rs::main", "dst": "src/run.rs::run",
    "kind": "call", "conf": "EXTRACTED", "file": "src/main.rs", "line": 3
  }],
  "utility_stops": [{ "id": "src/log.rs::log", "label": "log", "file": "src/log.rs", "line": 9 }],
  "truncated": false,
  "truncate_reason": null,
  "hints": []
}
```

- 参数：`lane_granularity=group|file`（默认 `group`）、`max_depth=4`（1–8）、
  `max_steps=60`（10–200）、`hide_tests=true`、`collapse_same_lane=false`、
  `collapse_fanout_over=25`（0 关闭公共工具停展）。MCP 固定 `max_nodes=80`、`max_visited=5000`；
- `steps.i` 从 1 连续编号；`kind` 为 `call/back_edge/revisit`。环回由活动栈判断，重复展开由全局
  expanded 集判断；`utility_stops` 是达到高入度阈值的停展节点；
- 截断时 `truncate_reason` 为 `max_depth/max_steps/max_nodes/max_visited`；不返回整图；
- `content[0].text` 为单行紧凑 JSON。新工具不增加 MCP Apps `structuredContent`，旧客户端字段不变。

### 4.14 `domain_model`

返回字段组合与类型契约投影，而非底层符号全图。`has_field` 是拥有方到字段/变体类型；
`implements`/`inherits` 保留原关系；`include_signature_refs=true` 才展示普通 `references`。
同位置字段不会同时写 `has_field` 和 `references`。

```json
{
  "scope": "crates/core",
  "total_type_count": 42,
  "truncated": true,
  "fallback": false,
  "nodes": [{
    "id": "crates/core/src/order.rs::Order", "label": "Order", "kind": "struct", "role": "entity",
    "file": "crates/core/src/order.rs", "line": 10, "end_line": 30,
    "group": "crates/core", "method_count": 2, "methods": ["validate"],
    "field_out_count": 1, "impl_count": 0, "in_degree": 2, "out_degree": 1,
    "is_external_to_scope": false
  }],
  "edges": [{
    "src": "crates/core/src/order.rs::Order", "dst": "crates/core/src/item.rs::Item",
    "kind": "has_field", "count": 1, "confidence": "INFERRED",
    "sample_file": "crates/core/src/order.rs", "sample_line": 12
  }],
  "isolated_count": 3,
  "hints": []
}
```

- `scope` 是顶层分组路径；未传表示全仓核心类型。`limit=50`，范围 10–150；
- 默认 `hide_tests/hide_isolated/hide_scaffolding=true`，`include_signature_refs=false`；
- 角色 `entity/port/adapter/state_enum/alias` 只是视图启发式，不写回图；
- 旧图完全没有 `has_field` 时自动用类型间 `references` 降级，`fallback=true` 并在 `hints` 提示重索引；
- 聚合边的 `sample_file/sample_line` 指向一条真实证据；所有节点带定义 `file:line`。

## 5. 错误示例

工具错误（`result.isError=true`）：

```json
{
  "content": [
    {
      "type": "text",
      "text": "[AMBIGUOUS] 符号 run 有 2 个候选:\n- run (function) src/a.rs:3\n- run (function) src/b.rs:7"
    }
  ],
  "isError": true
}
```

协议错误：

```json
{
  "jsonrpc": "2.0",
  "id": 7,
  "error": { "code": -32601, "message": "未知方法: nope" }
}
```

## 6. 版本与兼容

- MCP 协议版本在 `initialize` 中声明；v0.1 为 `2025-06-18`；
- 工具名稳定；新增参数只做可选；
- 删除/改语义 = major 变更，并在本文记录迁移；
- 图文件 `schema` 与协议版本独立；图不兼容时 `status` 报 `failed`/加载错误，
  不返回半份结果。