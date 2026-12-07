# CodeGraph 第二批：MCP 工具人体工学、写入期架构护栏与工程交付实施方案（详细执行蓝图）

> **状态**：已实施并通过复核整改（基线 `main` @ `c36f81a`；Step 1–8 全部落地，复核提出的 P1×5 与 P2 四组已修复并复验，命令见 §9 终验收门槛）  
> **适用对象**：本方案面向所有实现者（包括较轻量级的编码模型）。所有文件目录、Rust 类型与函数签名、JSON 契约、Hook 与 CI 模板、边界防呆条件、必写单测与验收命令已全部写定。  
> **执行纪律**：严格按 **Step 1 → Step 8** 顺序串行实施。**禁止跳步、禁止越界改依赖、禁止破坏现有工具名与测试契约、禁止静默删除或弱化已有测试。**

---

## 0. 硬红线（任何一步都不得违背）

1. **依赖边界与零越界（见 [AGENTS.md](../AGENTS.md) §3 & §8）**：
   - `crates/codegraph-core` **不得**新增任何外部 crate 依赖。拟议依赖预检、只减不增基线棘轮、SARIF 2.1.0 序列化全部基于现有 `serde` / `serde_json` 与纯 Rust 确定性逻辑实现；`codegraph-core --no-default-features` 与 `codegraph-viz-web` 依赖树必须继续保持零 `toml` / `sqlparser` / `ignore` / `notify` / `codegraph-artifacts`。
   - `crates/codegraph-mcp` **不得**实现图算法、**不得**直接读取工作区源码文件（Step 3 的 `format: "detailed"` 只读取图内 `Node` 已存字段及 `GraphService` 持有的 `UnresolvedRef`，**绝不读磁盘源码**）。
   - `crates/codegraph-cli` **不得**实现图算法、基线比较或 SARIF 转换逻辑（这些算法留在 `codegraph-core`；CLI 只做参数解析、`git diff` 文件列表采集、格式化与进程退出码）。
   - 本批次仅允许在 **Step 4** 于 `crates/codegraph-cli`（**仅 CLI crate**）引入 1 个新依赖 `notify = "8"`（CC0-1.0 / Artistic-2.0，非 copyleft），且必须同步登记到 [docs/design.md](design.md) 附录依赖表；OS 文件监听初始化失败时必须打印一条 `stderr` 警告并自动退回轮询看守，绝不阻断 `codegraph mcp` 启动。
2. **协议与 CLI 向后兼容**：
   - 保留现有全部 **19 个** MCP 工具名称不变，**禁止**破坏性更名或删减工具。
   - `codegraph_mcp::tools::definitions()` 无参签名与返回全部 **19 个**工具的行为保持不变（仅补充标准 `annotations` 与允许新增的可选参数）。
   - `--toolset core` 只收敛 `tools/list` 首轮向宿主暴露的工具列表；`tools/call` 无论 `core` 还是 `full` 模式下均允许正常调度全部 19 个工具，保护旧 Prompt 与 MCP Apps 微视图内部调用。
   - `codegraph arch check --json` 保留为 `--format json` 的向后兼容别名；`codegraph mcp --watch 5` 保留旧式传秒数用法。
3. **代码卫生与写入安全**：
   - 全仓维持 `#![forbid(unsafe_code)]`，非测试库代码零 `unwrap` / `expect`，核心/制品/MCP 层零 `println!` / `eprintln!`（MCP/CLI 状态或进程诊断日志一律写 `stderr`，`stdout` 在 `mcp` 模式下只写 JSON-RPC 帧）。
   - 全部输出 `Vec` / `Map` 使用 `BTreeMap` / `BTreeSet` 或显式稳定排序，不依赖 `HashMap` 迭代顺序。
   - 所有持久化写入（基线文件、安装器生成的宿主 JSON 配置）一律先写 `.tmp` 临时文件再原子 `rename`；`codegraph install` 修改已存在的宿主配置必须先解析 JSON 做结构化无损合并，**绝对禁止**整文件覆盖用户原有的其他 MCP server 或 Hook 条目。
   - 公开仓库规范（[AGENTS.md](../AGENTS.md) §7）：任何代码、注释、文档、测试或提交信息中**禁止出现本机绝对路径、私有参考仓库名或无关第三方产品引用**。
4. **每步验收闭环**：
   - Windows PowerShell 5.1 中**禁止使用 `&&` 或 `||`**，统一用 `;` 分隔并检查 `$LASTEXITCODE`。
   - 每完成一个 Step，立即跑完该 Step 指定的验证命令且全部 `exit 0`，才可进入下一 Step。

---

## 1. 进度总览

| 步骤 | 主题 | 关键改动文件 | 每步验收重点 |
|---|---|---|---|
| **Step 1** | 拆分 146.8 KB `tools.rs`（纯重构） | `codegraph-mcp/src/tools.rs`、`tools/query.rs`、`tools/views.rs`、`tools/tests.rs` | 保留 `tools.rs` 契约入口，`contracts_registration.rs` + 全 MCP 测试通过 |
| **Step 2** | `--toolset core\|full`、`annotations` 与非致命零 `isError` | `tools.rs`、`server.rs`、`protocol.rs`、`lib.rs`、`cli/main.rs` | `core` 仅暴露 9 工具（全带 `readOnlyHint: true`）；`NOT_FOUND`/`AMBIGUOUS`/`GRAPH_MISSING` 返回 `isError: false` |
| **Step 3** | 响应“充分性”与诚实度信封 | `tools.rs`、`tools/query.rs`、`tools/views.rs`、`tools/tests.rs` | `format=concise\|detailed`（无磁盘 I/O）、`freshness`、`blindspot_warning`、非测试优先排序 |
| **Step 4** | 原生 OS 文件监听与查询节流脏检 | `Cargo.toml`、`cli/Cargo.toml`、`cli/src/watch.rs`(新)、`mcp/src/service.rs`、`docs/design.md` | `notify = "8"` 2s 防抖热重载；`cargo tree -p codegraph-viz-web` 不含 `notify` |
| **Step 5** | 核心护栏升级：预检 + 基线棘轮 + SARIF 2.1.0 | `core/src/view/reflexion.rs`、`arch_baseline.rs`(新)、`arch_sarif.rs`(新)、`view/mod.rs`、`core/src/lib.rs` | 零新依赖完成 `check_proposed_dependency`、`shrink-only` 棘轮与 SARIF 2.1.0；`wasm32` 编译通过 |
| **Step 6** | CLI `arch check` 增强 + MCP 拟议预检 | `cli/src/arch_cmd.rs`(新)、`cli/src/main.rs`、`mcp/src/tools.rs`、`tools/views.rs` | `--changed` / `--format sarif` / `--baseline` / `--hook-exit`（退出码 2）+ `mode="proposed"` |
| **Step 7** | 零摩擦接入生态（`install`/`uninstall` + Hook 模板 + `SKILL.md`） | `skills/codegraph/SKILL.md`(新)、`templates/hooks/*`(新)、`cli/src/install_cmd.rs`(新) | 无损 JSON 合并、三端 `Stop` Hook 防绕过模板、`--dry-run` 不写盘 |
| **Step 8** | GitHub Actions CI、文档同步与全仓终验收 | `.github/workflows/ci.yml`(新)、`docs/protocol.md`、`docs/design.md`、`docs/agent-guardrails-plan.md` | 全仓 Rust/WASM/Web/自举门禁、`cargo tree` 隔离校验、围栏与 SARIF 检验全绿 |

---

## 2. Step 1 — 拆分 146.8 KB `crates/codegraph-mcp/src/tools.rs`（纯重构，零行为变化）

### 动手前必须知道的防呆约束（极关键）

在当前仓库中存在以下契约联动，**直接决定拆分方式，不可违背**：
1. [crates/codegraph-mcp/tests/contracts_registration.rs](../crates/codegraph-mcp/tests/contracts_registration.rs) 第 19 行硬编码了 `include_str!("../src/tools.rs")`，并用 `RustExtractor` + `ContractExtractor` 解析单份 `tools.rs`，断言 `tools::definitions()` 注册的工具名与该文件中 `handled_by` 指向的 `fn *_tool` 处理函数名一一对应（如 `handled.dst.ends_with("::trace_path_tool")`）。
2. [crates/codegraph-artifacts/src/mcp.rs](../crates/codegraph-artifacts/src/mcp.rs) 第 24–65 行的 MCP 契约提取器按**单文件交集**识别工具端点：同一 `.rs` 文件必须同时包含 `inputSchema`、`"name": "<tool>"` 注册列表、以及 `"<tool>" => <ident>(...)` 分发臂，且右侧只识别裸函数名 `<ident>(`（不能写成 `query::trace_path_tool(...)`，否则会在 `::` 处截断）。

因此，**绝对禁止删除 `tools.rs` 换成 `tools/mod.rs`**！正确拆法是：**保留 `crates/codegraph-mcp/src/tools.rs` 作为唯一契约/分发入口文件（精简至 ~550 行），重实现与单元测试移入 Rust 2024 标准子目录 `crates/codegraph-mcp/src/tools/`**。

### 精确修改清单

1. **保留并精简 `crates/codegraph-mcp/src/tools.rs`**：
   - 在文件顶部声明子模块：
     ```rust
     mod query;
     mod views;

     #[cfg(test)]
     mod tests;
     ```
   - 保留以下内容在 `tools.rs` 原文件内：
     - `pub struct ToolError` 与全部构造函数；
     - `pub fn definitions() -> Value`（19 个工具的 schema 与 `_meta` 注入）；
     - `pub fn call(...)` 与 `check_arguments(...)`、`check_root(...)`；
     - 全部 **18 个薄入口函数**，函数名保持与原文件完全一致，内部仅做一行委托：
       - `fn find_symbol(service: &GraphService, args: &Value) -> Result<Value, ToolError> { query::find_symbol(service, args) }`
       - `fn walk_tool(service: &GraphService, args: &Value, direction: WalkDirection) -> Result<Value, ToolError> { query::walk(service, args, direction) }`
       - `fn trace_path_tool(...)` → `query::trace_path(...)`
       - `fn impact_tool(...)` → `query::impact(...)`
       - `fn symbol_context_tool(...)` → `query::symbol_context(...)`
       - `fn code_map_tool(...)` → `query::code_map(...)`
       - `fn graph_stats_tool(...)` → `query::graph_stats(...)`
       - `fn import_cycles_tool(...)` → `query::import_cycles(...)`
       - `fn status_tool(...)` → `query::status(...)`
       - `fn refresh_tool(...)` → `query::refresh(...)`
       - `fn architecture_tool(...)` → `views::architecture(...)`
       - `fn entry_flow_tool(...)` → `views::entry_flow(...)`
       - `fn domain_model_tool(...)` → `views::domain_model(...)`
       - `fn query_contracts_tool(...)` → `views::query_contracts(...)`
       - `fn query_tables_tool(...)` → `views::query_tables(...)`
       - `fn query_architecture_check_tool(...)` → `views::query_architecture_check(...)`
       - `fn query_events_tool(...)` → `views::query_events(...)`
       - `fn export_diagram_tool(...)` → `views::export_diagram(...)`
     - 将共享基础设施函数标为 `pub(super)` 供 `query` 与 `views` 调用：`WalkDirection`、`graph`、`resolve`、`hints`、`add_notes`、`json_text`、`ui_json_text`、`required_str`、`optional_usize`、`optional_text`、`strict_text_argument`、`argument_tokens`、`split_tokens`、`normalize_path`。
     - **文件顶部注释**同步按 [AGENTS.md](../AGENTS.md) §5 列出本文件与子模块分工。

2. **新建 `crates/codegraph-mcp/src/tools/query.rs`**：
   - 迁入上述 10 个查询/状态工具的完整实现（从 `tools.rs` 中剪切，不改任何逻辑与返回值）；顶部补中文清单注释。

3. **新建 `crates/codegraph-mcp/src/tools/views.rs`**：
   - 迁入上述 8 个视图/治理/导出工具的完整实现及各自私有辅助函数（如 `parties_by_id`、`table_parties`、`table_foreign_keys`、`push_contract_party`、`contract_protocols`、`contract_health`、`event_brokers`、`event_health`、`arch_mode_token` 等）；顶部补中文清单注释。

4. **新建 `crates/codegraph-mcp/src/tools/tests.rs`**：
   - 将原 `tools.rs` 底部全部 `#[cfg(test)] mod tests` 单元测试原样迁入（注意：`#[cfg(test)] mod tests;` 在 `tools.rs` 上已声明，因此 `tools/tests.rs` 内部无需再套一层 `mod tests { ... }`，直接放 `use super::*;` 和测试函数，或保持内部清晰组织）；所有现有断言**一行不删**。

### Step 1 验收命令（PowerShell 5.1）
```powershell
cargo clippy -p codegraph-mcp --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test -p codegraph-mcp; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```
确认 `tests/contracts_registration.rs` 全部通过（尤其是 `mcp_definitions_match_discovered_tool_contracts`）。

---

## 3. Step 2 — MCP 工具面分级（`--toolset core|full`）、标准 `annotations` 与非致命零 `isError` 引导

### 目标
- 默认给编码代理提供紧凑、低歧义、总 Schema 更小的一级工具面（`--toolset core`，9 个核心正交工具），同时完整保留 `--toolset full`（19 个工具）与后端内部全工具调度兼容性；
- 为全部工具补齐 MCP 2025/2026 标准只读 `annotations`，减少宿主工具权限弹窗摩擦；
- 贯彻“非致命场景零 `isError`”原则：未找到符号（`NOT_FOUND`）、符号多义（`AMBIGUOUS`）与未建索引（`GRAPH_MISSING`）返回 `isError: false` + 清晰下一步动作，阻止 Agent 因连续 `isError: true` 放弃代码图工具。

### 精确修改清单

1. **`crates/codegraph-mcp/src/tools.rs`**：
   - 新增公开枚举与核心清单：
     ```rust
     /// MCP `tools/list` 暴露的工具档位。
     #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
     pub enum Toolset {
         /// 首轮精简核心面（9 个高正交工具，控 Schema token 预算）。
         Core,
         /// 全量 19 个工具（默认库行为，兼容历史客户端）。
         #[default]
         Full,
     }

     /// `core` 档位暴露的 9 个核心正交工具名。
     pub const CORE_TOOLS: [&str; 9] = [
         "find_symbol",
         "symbol_context",
         "impact",
         "trace_path",
         "code_map",
         "query_contracts",
         "query_tables",
         "query_architecture_check",
         "status",
     ];
     ```
   - **补齐标准 `annotations`**：在 `definitions()` 结尾（紧跟 `_meta` 循环处）为全部 19 个工具插入：
     ```rust
     if let Some(object) = tool.as_object_mut() {
         object.insert(
             "annotations".into(),
             json!({
                 "readOnlyHint": true,
                 "idempotentHint": true,
                 "destructiveHint": false,
                 "openWorldHint": false
             }),
         );
     }
     ```
     （核验：现有全部 19 个工具均不写工作区源码、`refresh` 只重载磁盘图文件到内存，全部标注只读且幂等无误。）
   - 新增 `pub fn definitions_for(toolset: Toolset) -> Value`：
     - `Toolset::Full` → 直接返回 `definitions()`；
     - `Toolset::Core` → 过滤 `definitions()` 数组，仅保留 `tool["name"]` 属于 `CORE_TOOLS` 的 9 项，顺序保持原定义顺序。
   - **非致命零 `isError` 引导**：
     - 给 `ToolError` 新增构造函数与判定方法：
       ```rust
       fn graph_missing(message: impl Into<String>) -> Self {
           Self {
               code: "GRAPH_MISSING".into(),
               message: message.into(),
           }
       }

       /// 业务层可恢复状态（未建索引 / 未命中 / 符号歧义）不应以 `isError: true` 触发宿主弃用。
       pub fn is_recoverable(&self) -> bool {
           matches!(self.code.as_str(), "NOT_FOUND" | "AMBIGUOUS" | "GRAPH_MISSING")
       }
       ```
     - 修改 `graph(service: &GraphService)`：
       ```rust
       pub(super) fn graph(service: &GraphService) -> Result<Arc<Graph>, ToolError> {
           service.graph().map_err(|error| match error {
               codegraph_core::CodeGraphError::NotFound(_) => {
                   ToolError::graph_missing(error.to_string())
               }
               other => ToolError::internal(other),
           })
       }
       ```
     - 新增 `pub fn call_response(service: &GraphService, name: &str, args: &Value) -> Value`：
       ```rust
       /// 给 `tools/call` 用的统一响应包装：可恢复状态转 `isError: false` 引导文本。
       pub fn call_response(service: &GraphService, name: &str, args: &Value) -> Value {
           match call(service, name, args) {
               Ok(value) => value,
               Err(error) if error.is_recoverable() => {
                   let (status, next_step) = match error.code.as_str() {
                       "NOT_FOUND" => (
                           "not_found",
                           "先调用 find_symbol 按短名/文件片段搜索；若目标属于字符串配置或未覆盖语言，请改用 grep/rg。",
                       ),
                       "AMBIGUOUS" => (
                           "ambiguous",
                           "从 message 列出的候选中复制完整节点 ID（`<file>::<scope>::<name>`），重新调用本工具。",
                       ),
                       _ => (
                           "graph_missing",
                           "工作区尚未生成图索引：在终端执行 `codegraph index .` 后重试（当前可先用 grep/read 继续）。",
                       ),
                   };
                   let payload = json!({
                       "status": status,
                       "code": error.code,
                       "message": error.message,
                       "next_step": next_step,
                   });
                   let text = serde_json::to_string(&payload).unwrap_or_else(|_| error.to_string());
                   protocol::text_result(text, false)
               }
               Err(error) => protocol::text_result(error.to_string(), true),
           }
       }
       ```
     - **保留** `pub fn call(...) -> Result<Value, ToolError>` 原签名与错误返回不变，保证现有调用 `call()` 的库/单测零破坏。

2. **`crates/codegraph-mcp/src/lib.rs`**：
   - 新增重导出 `pub use tools::Toolset;`。

3. **`crates/codegraph-mcp/src/protocol.rs`**：
   - 更新 `initialize_result()` 的 `"instructions"` 字段（英文单行）：
     `"Prefer find_symbol, symbol_context, impact, query_contracts, query_tables, and query_architecture_check over blind grep for symbol lookups, dependency tracing, cross-boundary contracts/tables, and architecture checks. Use grep/ripgrep for literal strings, config keys, comments, or uncovered languages. Every result cites file:line; verify before editing."`
   - 确保 `protocol::tests` 仍然通过。

4. **`crates/codegraph-mcp/src/server.rs`**：
   - `McpServer` 新增 `toolset: Toolset` 字段：
     - `McpServer::new(service)` 保持默认 `Toolset::Full`（不破坏现有直接实例化 `McpServer::new` 的单测）；
     - 新增 `pub fn with_toolset(service: Arc<GraphService>, toolset: Toolset) -> Self`；
   - `handle_value`：
     - `"tools/list"` → `json!({ "tools": tools::definitions_for(self.toolset) })`；
     - `"tools/call"` → 调用 `tools::call_response(&self.service, name, &arguments)`（替换原 `match tools::call(...)`）；
   - 注意同步检查 `server::tests` 中的 `calls_tool_and_wraps_errors`（传 `{}` 给 `find_symbol` 返回 `INVALID_ARGUMENT`，`isError` 仍为 `true`）并新增 `server` 级可恢复错误测试。

5. **`crates/codegraph-cli/src/main.rs`**：
   - 新增：
     ```rust
     #[derive(Debug, Clone, Copy, clap::ValueEnum)]
     enum McpToolset {
         /// 9 个高频正交工具（推荐默认，压缩首轮 Schema 上下文）。
         Core,
         /// 全量 19 个工具。
         Full,
     }
     ```
   - 在 `Command::Mcp` 中增加参数：
     ```rust
     /// 向模型暴露的工具档位：`core`（默认 9 工具）或 `full`（全量 19 工具）。
     #[arg(long, value_enum, default_value_t = McpToolset::Core)]
     toolset: McpToolset,
     ```
   - `mcp(...)` 函数末尾改用 `McpServer::with_toolset(service, ...).run_stdio()?;`（并在 stderr 启动日志中打印 `toolset={:?}`）。

### 必须新增与同步的测试（写入 `crates/codegraph-mcp/src/tools/tests.rs` 与 `server.rs`）
- `core_toolset_exposes_9_tools_within_budget`：验证 `definitions_for(Toolset::Core)` 精确返回 `CORE_TOOLS` 9 个工具，每一项都包含 `annotations.readOnlyHint == true` / `idempotentHint == true`，且序列化 JSON 长度 `< 16_000` 字节；
- `full_toolset_exposes_19_tools_with_annotations`：验证 `definitions_for(Toolset::Full)` 保留全量 19 个工具并全部带齐 `annotations`；
- `recoverable_errors_return_is_error_false_guidance`（在 `server.rs` tests）：通过 `McpServer::handle_value` 验证 `find_symbol`/未建索引（`GRAPH_MISSING`）、`callers` 未命中（`NOT_FOUND`）、`callers` 重名（`AMBIGUOUS`）三类场景返回 `result.isError == false` 且 `text` JSON 含 `status` / `code` / `next_step`；
- `invalid_argument_keeps_is_error_true`：验证传未知参数或必填缺失仍返回 `result.isError == true`；
- `core_toolset_still_dispatches_full_tools_on_call`：验证 `with_toolset(service, Toolset::Core)` 下调用 `architecture` / `graph_stats` 仍成功执行。

### Step 2 验收命令（PowerShell 5.1）
```powershell
cargo test -p codegraph-mcp -p codegraph-cli; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo clippy --workspace --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

---

## 4. Step 3 — MCP 响应“充分性”与诚实度信封（`format` 分级 + `freshness` + 静态盲区警示）

### 目标
- 让 Agent 通过 `format: "concise" | "detailed"` 一次拿到结构化定义摘要（行范围、语言、文件内未解析引用清单，**绝不读取磁盘源码**），并在高扇入符号时优先返回生产代码调用方；
- 在每个 JSON 工具响应中附带稳定的 `freshness` 新鲜度对象与静态盲区提示（零调用方时显式警告“静态未找到调用方不构成可安全删除的充分证明”）。

### 精确修改清单

1. **`crates/codegraph-mcp/src/tools.rs`**：
   - 新增响应粒度枚举与解析器：
     ```rust
     #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
     pub(super) enum ResponseFormat {
         #[default]
         Concise,
         Detailed,
     }

     pub(super) fn parse_format(args: &Value) -> Result<ResponseFormat, ToolError> {
         match strict_text_argument(args, "format")?.as_deref() {
             None | Some("concise") => Ok(ResponseFormat::Concise),
             Some("detailed") => Ok(ResponseFormat::Detailed),
             Some(other) => Err(ToolError::invalid(format!(
                 "format 仅支持 concise 或 detailed；收到 {other}"
             ))),
         }
     }
     ```
   - 新增诚实度信封结构体与注入函数：
     ```rust
     pub(super) struct EnvelopeContext<'a> {
         pub zero_callers: bool,
         pub target_file: Option<&'a str>,
         pub target_lang: Option<&'a str>,
     }

     pub(super) fn attach_envelope(
         service: &GraphService,
         result: &mut Value,
         ctx: EnvelopeContext<'_>,
     ) {
         let status = service.status();
         let stale = status.index.stale.as_ref();
         let stale_changed = stale.map_or(0, |s| s.changed);
         let stale_removed = stale.map_or(0, |s| s.removed);
         let state = if stale.is_some_and(|s| s.is_stale()) {
             "stale"
         } else {
             match status.index.state {
                 codegraph_core::IndexState::Ready => "ready",
                 codegraph_core::IndexState::Missing => "missing",
                 codegraph_core::IndexState::Failed => "failed",
             }
         };
         if let Some(object) = result.as_object_mut() {
             object.insert(
                 "freshness".into(),
                 json!({
                     "state": state,
                     "stale_changed": stale_changed,
                     "stale_removed": stale_removed,
                 }),
             );
             if ctx.zero_callers {
                 object.insert(
                     "blindspot_warning".into(),
                     Value::String(
                         "静态分析未找到调用方，但不构成可安全删除的充分证明；动态分发、宏展开、反射、字符串调用或未覆盖语言请辅以 grep 核验。"
                             .into(),
                     ),
                 );
             }
             if let Some(file) = ctx.target_file {
                 let unresolved_count = service.unresolved_in_file(file).len();
                 if unresolved_count > 0 {
                     object.insert("unresolved_in_file".into(), json!(unresolved_count));
                 }
             }
         }
         // 避免覆盖已有 note/notes：仅追加缺失提示。
         let extra_notes = hints(service, false, ctx.target_lang);
         if !extra_notes.is_empty() {
             append_notes(result, &extra_notes);
         }
     }
     ```
   - 新增 `append_notes(result: &mut Value, extra: &[String])`：合并已有 `"note"` / `"notes"` 并按原文顺序去重，保证不会把原有业务提示覆盖掉。
   - 修改 `definitions()` Schema：为 `callers`、`callees`、`impact`、`symbol_context` 4 个工具的 `inputSchema.properties` 追加：
     ```json
     "format": {
       "type": "string",
       "enum": ["concise", "detailed"],
       "default": "concise",
       "description": "输出粒度：concise 为紧凑摘要（默认），detailed 额外附带节点 end_line、language 及文件内未解析引用（最多 10 条）"
     }
     ```
     （注意：`check_arguments` 直接读取 `definitions()` 的 `properties`，所以加上后参数白名单校验自动放行。）

2. **`crates/codegraph-mcp/src/tools/query.rs`**：
   - 在 `walk`、`impact`、`symbol_context` 中调用 `super::parse_format(args)?`；
   - **生产代码优先排序**：对 `callers` / `callees` / `impact` 返回的 `sites` 列表与 `symbol_context` 的 `inbound` / `outbound` 列表，先按 `is_test_file(&site.node_file)`（或 `node.is_test_heuristic()` 口径，升序使非测试 `false < true` 排在前面）分桶，桶内保留原有的深度 / 文件 / 行 / 名字稳定排序；
   - **`ResponseFormat::Detailed` 充分性增强（仅读图内与 `GraphService` 内存事实，零磁盘读）**：
     - 在 `symbol_context`、`walk`、`impact` 的目标/命中条目中补充 `end_line` 与 `language`（从 `graph.node(id)` 读取）；
     - 若目标文件存在且为 `Detailed` 模式，从 `service.unresolved_in_file(file)` 取最多 10 条附进 `"unresolved_refs"` 数组；
   - **接入 `attach_envelope`**：
     - `find_symbol`、`walk`、`trace_path`、`impact`、`symbol_context`、`graph_stats`、`import_cycles`、`status`、`refresh` 全部在序列化为 `json_text`（或 `ui_json_text`）前调用 `super::attach_envelope(...)`；
     - 注意：`walk`（当 `Callers` 且 `sites.is_empty()`）、`impact`（当 `files.is_empty()`）、`symbol_context`（当 `inbound` 为空）设置 `zero_callers: true`；
     - **`code_map` 保持纯文本**不变；`ui_json_text` 传给 `micro::attach_text` 的 `content[0].text` 包含新信封字段，而 `structuredContent` 结构与 20 节点/40 边预算保持不变。

3. **`crates/codegraph-mcp/src/tools/views.rs`**：
   - 为 `architecture`、`entry_flow`、`domain_model`、`query_contracts`、`query_tables`、`query_architecture_check`、`query_events`、`export_diagram` 在 `json_text(...)` 前接入 `attach_envelope(service, &mut payload, EnvelopeContext { zero_callers: false, target_file: None, target_lang: None })`。

### 必须新增与同步的测试（写入 `crates/codegraph-mcp/src/tools/tests.rs`）
- `envelope_reports_freshness_and_stale_counts`：验证调用工具返回的 JSON 中均含 `freshness.state` / `stale_changed` / `stale_removed`，且源码变化后 `freshness.state == "stale"`；
- `zero_callers_emits_blindspot_warning`：对无调用方的函数调 `callers` 与 `symbol_context`，验证返回 `blindspot_warning` 文本与 `isError == false`；
- `detailed_format_includes_end_line_and_unresolved_refs`：传入 `"format": "detailed"` 时返回 `end_line`、`language` 及目标文件的 `unresolved_refs`，而 `"concise"` 默认不膨胀，并拒绝 `"format": "xml"`（`INVALID_ARGUMENT`）；
- `callers_prioritizes_production_over_tests`：构造测试文件调用行号小于生产文件调用行号的图，验证生产代码调用方稳定排在测试代码之前；
- 验证所有既有 `tools/tests.rs` 测试全通过。

### Step 3 验收命令（PowerShell 5.1）
```powershell
cargo test -p codegraph-mcp; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo clippy --workspace --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

---

## 5. Step 4 — 热刷新升级：原生 OS 文件监听（2s 防抖）+ 查询入口节流脏检

### 目标
- 将 `codegraph mcp --watch` 从“定时全仓库扫文件时间戳”升级为基于原生 OS 文件事件（`ReadDirectoryChangesW` / `inotify` / `FSEvents`）+ 2 秒静默防抖的自动增量重建；
- 查询入口增加节流轻量脏检（每 3 秒最多检查一次），确保哪怕不用 `--watch`，`freshness` 信封也能反映外部编辑后的最新状态；
- 严格把 `notify` 隔离在 `codegraph-cli`，绝不污染 `codegraph-core` / `codegraph-mcp` / `codegraph-viz-web`。

### 精确修改清单

1. **依赖配置（仅 `codegraph-cli`）**：
   - **`Cargo.toml`**（根 Workspace）：在 `[workspace.dependencies]` 追加：
     ```toml
     # 原生 OS 文件监听（CC0-1.0 / Artistic-2.0）；只允许出现在 codegraph-cli，
     # 严禁进入 codegraph-core / codegraph-mcp / codegraph-viz-web 依赖树。
     notify = "8"
     ```
   - **`crates/codegraph-cli/Cargo.toml`**：在 `[dependencies]` 追加 `notify = { workspace = true }`。
   - **`docs/design.md`**：在末尾 `## 附录：依赖表` 新增一行登记 `notify` 8 的用途与“仅 `codegraph-cli`”约束。

2. **`crates/codegraph-mcp/src/service.rs`**：
   - `GraphService` 新增字段：`last_stale_check: RwLock<Option<std::time::Instant>>`（`open` / `from_graph` 初始化为 `Some(Instant::now())` / `None`）；
   - 新增方法：
     ```rust
     /// 按最小间隔节流刷新 stale 状态：纯内存图不检查；距上次检查不足 `min_interval` 直接返回。
     pub fn refresh_stale_if_older_than(&self, min_interval: std::time::Duration) {
         if self.graph_path.is_none() {
             return;
         }
         let due = self
             .last_stale_check
             .read()
             .map(|guard| guard.is_none_or(|last| last.elapsed() >= min_interval))
             .unwrap_or(true);
         if !due {
             return;
         }
         self.refresh_stale();
         if let Ok(mut guard) = self.last_stale_check.write() {
             *guard = Some(std::time::Instant::now());
         }
     }
     ```
   - 在 `crates/codegraph-mcp/src/tools.rs` 的 `call()` 调度前（`refresh` 工具除外，因为它自身会重载）调用：`service.refresh_stale_if_older_than(std::time::Duration::from_secs(3));`。

3. **新建 `crates/codegraph-cli/src/watch.rs`**（从 `main.rs` 抽出原 `spawn_watcher` 并升级）：
   - 顶部中文注释清单；
   - 声明 `pub(crate) fn is_ignored_watch_path(root: &Path, path: &Path) -> bool`：
     - 统一转 `/` 比较，忽略 `.git`、`.codegraph`、`target`、`node_modules`、`dist`、`build` 目录组件，以及以 `.tmp` / `~` 结尾的临时文件（防止索引原子写 `.codegraph/graph.json.tmp` 触发死循环）；
   - 导出 `pub fn spawn_watcher(root: PathBuf, graph_path: PathBuf, debounce_secs: u64, service: Arc<GraphService>, options: IndexOptions)`：
     - 通过 `std::sync::mpsc::channel()` + `notify::recommended_watcher` 监听 `root`（`RecursiveMode::Recursive`）；
     - 防抖循环：
       1. 阻塞 `rx.recv()` 等待事件；若全是 `is_ignored_watch_path` 则继续；
       2. 收到有效变更事件后，进入防抖窗口 `deadline = Instant::now() + Duration::from_secs(debounce_secs.max(1))`；用 `rx.recv_timeout(...)` 持续吞掉窗口内的后续事件并按需延后截止时刻（上限可封顶比如 10s 防持续输出饥饿）；
       3. 窗口到期后做一次 `detect_stale(&root, &options, &manifest)` 确认真的有改动（若外部写入又撤销则跳过重建）；
       4. 确实过期时调用 `crate::run_index(&root, &graph_path, &options, false)` 并 `service.reload()`，全部日志写 `eprintln!("codegraph-mcp: ...")`；
     - **优雅降级**：若 `recommended_watcher` 创建或 `.watch(&root, ...)` 失败（如部分受限容器无 inotify 配额），向 `stderr` 打印降级警告并自动转入原固定间隔轮询循环，**绝不 panic 或退出进程**。

4. **`crates/codegraph-cli/src/main.rs`**：
   - 顶部增加 `mod watch;`；把 `run_index` 改为 `pub(crate) fn run_index(...)`；删除 `main.rs` 原有 `spawn_watcher`，改为调用 `watch::spawn_watcher(...)`；
   - `Command::Mcp` 的 `--watch` 升级为允许无值默认 2 秒：
     ```rust
     /// 监听源码变化并防抖自动增量重建热换图（默认防抖 2 秒；兼容 `--watch 5`）。
     #[arg(long, value_name = "SECS", num_args = 0..=1, default_missing_value = "2")]
     watch: Option<u64>,
     ```

### 必须新增的测试
- `crates/codegraph-cli/src/watch.rs` 单测：
  - `ignored_watch_paths_skip_git_codegraph_and_target`：验证 `.git/index`、`.codegraph/graph.json.tmp`、`target/debug/foo` 返回 `true`，而 `src/lib.rs` 返回 `false`；
  - `watcher_debounce_rebuilds_and_reloads_on_source_edit`：在 `tempfile::tempdir()` 中索引初版 `src/lib.rs`、启动 `spawn_watcher(..., 1, ...)`，追加一个新函数 `fn newly_watched() {}`，轮询等待 ≤ 8 秒验证 `service.graph()` 已自动热重载并包含 `newly_watched`；
- `crates/codegraph-mcp/src/service.rs` 单测：
  - `refresh_stale_if_older_than_throttles_checks`：验证长间隔（如 `Duration::from_secs(60)`）节流不重算、`Duration::ZERO` 触发刷新。

### Step 4 验收命令（PowerShell 5.1）
```powershell
cargo test -p codegraph-mcp -p codegraph-cli; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo tree -p codegraph-viz-web | Select-String 'notify|toml|sqlparser|ignore'; if ($LASTEXITCODE -eq 0) { Write-Error "WASM 依赖树泄漏"; exit 1 }
cargo check -p codegraph-viz-web --target wasm32-unknown-unknown; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```
（注：`Select-String` 未匹配时 `$LASTEXITCODE` 为 1、匹配到禁用依赖时为 0 并失败退出。）

---

## 6. Step 5 — 核心架构护栏引擎升级（拟议依赖预检 + 只减不增基线棘轮 + SARIF 2.1.0 序列化）

### 目标
在零新依赖的前提下，赋予 `codegraph-core` 三项写入期护栏原语（WASM 无 `fs` 下同样可复用纯计算部分）：
1. Agent 写代码前的“拟议依赖预检”与合法替代端口推荐；
2. 老项目可第一天启用的“只减不增基线棘轮（shrink-only）”与过期白名单预警；
3. 标准 OASIS SARIF 2.1.0 导出结构（支持抗行号漂移的稳定指纹）。

### 精确修改清单

1. **`crates/codegraph-core/src/view/reflexion.rs`**（新增拟议依赖预检）：
   - 在顶部注释清单中补齐新增类型与函数说明，并实现以下全部公开类型与函数：
     ```rust
     /// 拟议依赖预检输入：Agent 准备引入的模块或文件路径依赖。
     #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
     pub struct ProposedCheckRequest {
         /// 起点：模块 ID（如 `"web"`）或工作区相对文件路径（如 `"web/src/App.tsx"`）。
         pub from: String,
         /// 终点：模块 ID（如 `"core"`）或工作区相对文件路径（如 `"crates/codegraph-core/src/lib.rs"`）。
         pub to: String,
         /// 可选拟议关系；缺省视为架构层通用依赖（如 `"imports"` / `"calls"`）。
         pub relation: Option<Relation>,
     }

     /// 拟议依赖判定结论。
     #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
     #[serde(rename_all = "snake_case")]
     pub enum ProposedVerdict {
         Allowed,
         DeniedByForbid,
         DeniedByAllowlist,
         SameModule,
         UnmappedEndpoint,
     }

     /// 拟议依赖预检结果。
     #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
     pub struct ProposedCheckResult {
         pub verdict: ProposedVerdict,
         pub from_module: Option<String>,
         pub to_module: Option<String>,
         pub relation: Option<String>,
         /// 若允许这段跨模块边，是否会在模块级图上形成有向环（含自环外的跨模块环）。
         pub creates_module_cycle: bool,
         pub reason: String,
         /// 起点模块当前允许依赖的全部合法目标模块 ID（确定性升序）。
         pub allowed_targets: Vec<String>,
         /// 若本次拟议被拒，给出最多 2 跳可达终点的合法中转模块路径（如 `["viz_server"]`）。
         pub suggested_bridges: Vec<String>,
     }
     ```
   - 新增辅助函数 `fn resolve_module_endpoint(spec: &ArchSpec, input: &str) -> Option<String>`：
     1. 修剪空白并将 `\\` 归一化为 `/`；
     2. 先精确匹配 `spec.modules` 中某个 `module.id == normalized`；
     3. 否则按 `spec.modules` 声明顺序找到第一个 `module.matches(&normalized)` 的 `module.id`。
   - 实现 `pub fn check_proposed_dependency(graph: &Graph, spec: &ArchSpec, request: &ProposedCheckRequest) -> ProposedCheckResult`：
     1. 分别解析 `from_module` 与 `to_module`；任一为 `None` 时返回 `ProposedVerdict::UnmappedEndpoint`，`reason` 写明哪个入参未命中任何 `[[modules]]`；
     2. 若 `from_module == to_module`，返回 `ProposedVerdict::SameModule`（同模块内部依赖默认放行，`creates_module_cycle: false`）；
     3. 计算 `allowed_targets`：
        - `Allowlist`：收集 `spec.allow` 中 `rule.from == from && request.relation.is_none_or(|rel| rule.accepts(rel))` 且未被 `spec.forbid` 拦截的所有 `rule.to`（按 `BTreeSet` 排序去重）；
        - `Denylist`：收集所有 `m.id != from` 且未被 `spec.forbid` 拦截的模块 ID（按 `BTreeSet` 排序）。
     4. 计算基于当前图现有跨模块边（调用 `super::arch::dependency_links(graph, &FilterOptions::default())` + 模块归属映射）的模块级有向邻接表；检查从 `to_module` 是否存在有向路径可达 `from_module`（BFS，使用 `VecDeque` + `BTreeSet`），以此确定 `creates_module_cycle`；
     5. 校验 `spec.forbid`（`from`/`to` 或 `*` + `request.relation.is_none_or(|rel| rule.accepts(rel))`）：若命中则判定 `DeniedByForbid`，给出 `rule.reason`（无 reason 则写默认描述），并计算 2 跳 `suggested_bridges`（找出所有 `mid` 满足 `from -> mid` 允许且 `mid -> to` 允许，排序去重）；
     6. 否则在 `ArchMode::Allowlist` 下检查是否存在匹配的 `spec.allow`（`rule.from == from && rule.to == to && request.relation.is_none_or(|rel| rule.accepts(rel))`）：未命中则判定 `DeniedByAllowlist` 并填 `suggested_bridges`；命中或 `Denylist` 模式则判定 `Allowed`（若 `creates_module_cycle == true` 则在 `reason` 中明确告警“虽未违背规则，但会在模块级形成循环依赖”）。

2. **新建 `crates/codegraph-core/src/view/arch_baseline.rs`**（只减不增基线棘轮）：
   - 顶部中文清单注释；
   - 定义与导出常量和结构体：
     ```rust
     pub const ARCH_BASELINE_SCHEMA: u32 = 1;
     pub const ARCH_BASELINE_FILE: &str = ".codegraph/arch-baseline.json";

     #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
     pub struct BaselineEntry {
         pub from: String,
         pub to: String,
         /// 已豁免的关系名集合（升序去重）。
         pub relations: Vec<String>,
         /// 该跨模块违规边允许的最大引用数上限（只减不增）。
         pub max_refs: usize,
     }

     #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
     pub struct ArchBaseline {
         pub schema: u32,
         pub entries: Vec<BaselineEntry>,
     }

     #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
     pub struct BaselineDiff {
         /// 新增或超出基线引用上限的违规边（必须拦截）。
         pub new_violations: Vec<ReflexionEdge>,
         /// 仍在基线额度内的存量债务。
         pub existing_violations: Vec<ReflexionEdge>,
         /// 代码里已不存在或已合规的过期基线条目（应清理）。
         pub stale_entries: Vec<BaselineEntry>,
     }
     ```
   - 纯函数实现：
     - `impl ArchBaseline`:
       - `pub fn from_reflexion(view: &ReflexionView) -> Self`：提取所有 `edge.state == ReflexionState::Divergent` 的边，构造按 `(from, to)` 升序排列、每项 `relations` 取 `edge.relation_counts.keys()` 升序集、`max_refs = edge.ref_count`；
       - `pub fn shrink(current: &ReflexionView, previous: &ArchBaseline) -> Self`：只减不增收敛：对 `previous.entries` 中每条记录，在 `current` 的 `Divergent` 边里找同 `(from, to)`：
         - 若当前已无该违规边 → **直接删除**（债务已清偿）；
         - 若当前仍有该违规边 → 取 `max_refs = prev.max_refs.min(cur.ref_count)`，取 `relations` 为旧集合与当前关系集的交集；若交集为空则删除，否则保留收缩后条目。**绝不把不在 `previous` 里的新违规吸收进基线**；
     - `pub fn compare_baseline(view: &ReflexionView, baseline: &ArchBaseline) -> BaselineDiff`：
       - 遍历 `view.edges` 中所有 `Divergent` 边：若在 `baseline.entries` 找到匹配 `(edge.src, edge.dst)` 且所有 `edge.relation_counts` 的 key 都包含于 `entry.relations` 且 `edge.ref_count <= entry.max_refs`，归入 `existing_violations`，否则归入 `new_violations`；
       - 遍历 `baseline.entries`：若在当前 `Divergent` 边中找不到同 `(entry.from, entry.to)`，归入 `stale_entries`；
   - 文件 I/O（放在 `#[cfg(feature = "fs")]` 下，绝不进入 WASM 依赖）：
     - `pub fn load_arch_baseline(path: &Path) -> Result<ArchBaseline>`：读取 JSON；若 `baseline.schema > ARCH_BASELINE_SCHEMA` 返回 `Err(CodeGraphError::InvalidGraph("不支持的 arch-baseline schema 版本 ..."))`（符合 [AGENTS.md](../AGENTS.md) §4.6）；
     - `pub fn save_arch_baseline_atomic(path: &Path, baseline: &ArchBaseline) -> Result<()>`：先创建父目录，写入同目录 `.tmp` 后 `rename` 原子替换（复用或对齐 `store.rs` 原子写策略）。

3. **新建 `crates/codegraph-core/src/view/arch_sarif.rs`**（OASIS SARIF 2.1.0 纯函数序列化）：
   - 顶部中文清单注释；
   - 实现 `pub fn reflexion_to_sarif(view: &ReflexionView, violations: &[&ReflexionEdge], tool_version: &str) -> serde_json::Value`：
     - 输出合法 SARIF 2.1.0 JSON 对象：
       - `"$schema": "https://json.schemastore.org/sarif-2.1.0.json"`
       - `"version": "2.1.0"`
       - `"runs": [{ "tool": { "driver": { "name": "codegraph", "version": tool_version, "rules": [...] } }, "results": [...] }]`
     - `rules` 固定包含 3 条规则：
       - `CG-ARCH-001`（`forbid` 命中跨模块违规）
       - `CG-ARCH-002`（`allowlist` 未授权跨模块依赖）
       - `CG-ARCH-003`（保留给基线超限或未归档扩展）
     - `results` 对 `violations` 中每条边（稳定顺序）处理：
       - 判定 `rule_id`：若 `edge.reason.as_deref().is_some_and(|r| !r.contains("allowlist"))` 用 `"CG-ARCH-001"`，否则用 `"CG-ARCH-002"`；
       - 若 `edge.sample_callsites` 非空，为前每条 sample（`sample_callsites` 已有稳定排序）生成一条 `result`：
         - `ruleId`、`level: "error"`；
         - `message.text`: `format!("{} → {} [{}] ({} -> {})", edge.src, edge.dst, edge.reason.as_deref().unwrap_or("架构违规"), sample.src, sample.dst)`；
         - `locations`: 若 `sample.file` 有值，输出 `[{ "physicalLocation": { "artifactLocation": { "uri": normalize_uri(file), "uriBaseId": "%SRCROOT%" }, "region": { "startLine": sample.line.max(1) } } }]`；
         - `partialFingerprints`: `{ "primaryLocationLineHash": stable_fingerprint(&format!("{}|{}|{}|{}|{}|{}", edge.src, edge.dst, sample.relation.as_str(), sample.file.as_deref().unwrap_or(""), sample.src, sample.dst)) }`（使用核心内置确定性 64 位 FNV-1a 格式化为 16 位十六进制，不依赖行号，抗上下插入代码导致的行号漂移）；
       - 若 `edge.sample_callsites` 为空，生成一条无 `locations` 的兜底 `result`（同样带 `partialFingerprints`）；
     - 同时把 `view.summary.convergent_count` 等元信息挂进 `runs[0].properties` 方便工具诊断消费。

4. **`crates/codegraph-core/src/view/mod.rs` & `crates/codegraph-core/src/lib.rs`**：
   - 在 `view/mod.rs` 声明 `mod arch_baseline;` 与 `mod arch_sarif;`；
   - 重导出：`ProposedCheckRequest`、`ProposedCheckResult`、`ProposedVerdict`、`check_proposed_dependency`、`ARCH_BASELINE_FILE`、`ARCH_BASELINE_SCHEMA`、`ArchBaseline`、`BaselineDiff`、`BaselineEntry`、`compare_baseline`、`reflexion_to_sarif`，以及 `#[cfg(feature = "fs")]` 下的 `load_arch_baseline`、`save_arch_baseline_atomic`；
   - 在 `crates/codegraph-core/src/lib.rs` 顶层导出上述全部符号。

### 必须新增的单测
- `reflexion.rs`：`proposed_dependency_detects_forbid_allowlist_cycle_and_bridges`（验证文件路径输入与模块 ID 输入、命中 `forbid`、`allowlist` 拒绝+推荐合法桥接模块、允许但检测成环、未归档拦截、`SameModule` 放行）；
- `arch_baseline.rs`：`baseline_ratchet_blocks_new_or_grown_violations_and_flags_stale`（验证存量额度放行、引用计数增长 `max_refs + 1` 被拦截、新增未登记违规被拦截、`shrink()` 只降上限且删除已消除项、不吸收新违规）与 `baseline_rejects_future_schema`；
- `arch_sarif.rs`：`sarif_output_conforms_to_2_1_0_with_stable_fingerprints`（验证 `version == "2.1.0"`、`rules` 完整性、`artifactLocation.uri` `/` 分隔、`startLine >= 1`、相同调用边改行号前后指纹不变）。

### Step 5 验收命令（PowerShell 5.1）
```powershell
cargo test -p codegraph-core; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo check -p codegraph-viz-web --target wasm32-unknown-unknown; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

---

## 7. Step 6 — CLI `arch check` 护栏闭环 + MCP `query_architecture_check` 拟议预检

### 目标
- 让 `codegraph arch check` 同时胜任开发期 Hook（`--changed --hook-exit` 亚秒级增量拦截 + `exit 2`）、老仓渐进治理（`--baseline` / `--update-baseline` / `--fail-on-stale-baseline`）和 GitHub Code Scanning（`--format sarif`）；
- 让 MCP `query_architecture_check` 支持 `mode = "proposed"`，Agent 动笔前 1 次调用就能得到合规判定与合法替代桥接路径。

### 精确修改清单

1. **新建 `crates/codegraph-cli/src/arch_cmd.rs`**（从 `main.rs` 迁出 `ArchCommand`、`arch`、`arch_check`、`arch_init`、`arch_spec`）：
   - 扩展 `ArchCommand::Check` 参数：
     ```rust
     #[derive(Debug, Clone, Copy, clap::ValueEnum)]
     pub enum ArchCheckFormat {
         Text,
         Json,
         Sarif,
     }
     ```
     为 `Check` 增加以下参数（同时保留旧 `--json` 作为向后兼容开关）：
     - `#[arg(long, value_enum, default_value_t = ArchCheckFormat::Text)] format: ArchCheckFormat`
     - `#[arg(long)] changed: bool`（仅检验当前 Git 变更与未跟踪文件波及的模块及其出/入跨模块边）
     - `#[arg(long, value_name = "FILE")] baseline: Option<PathBuf>`
     - `#[arg(long, value_name = "FILE")] update_baseline: Option<PathBuf>`
     - `#[arg(long)] force_baseline: bool`（配合 `--update-baseline` 显式放宽/重置基线；默认使用 `ArchBaseline::shrink` 只减不增）
     - `#[arg(long)] fail_on_stale_baseline: bool`
     - `#[arg(long)] hook_exit: bool`（发生阻断错误时进程返回退出码 `2` 并把简洁摘要打到 `stderr`，对齐三端编码代理 Hook 的阻断退出码契约；不传时保持退出码 `1`）
   - `--changed` 增量口径（纯确定性）：
     1. 通过 `git -C <root> diff --name-only -z HEAD` 与 `git -C <root> ls-files --others --exclude-standard -z` 收集工作区变更相对路径（归一化 `/` 并去重）；若当前工作区不在 Git 仓库中则返回明确错误；
     2. 计算涉及的模块集合 `touched_modules`: 对每个变更文件先跑 `spec.matching_modules(&file).first()`，同时把 `codegraph.arch.toml` 自身变更视为“规则变化、全模块受影响”；
     3. 若变更文件与规则均未改动，直接汇报无波及变化并返回 `Ok(())`；
     4. 否则用已算出的 `ReflexionView` 过滤出所有 `src` 或 `dst` 落在 `touched_modules` 内的 `Divergent` 边作为本轮审计结果（避免漏抓“新加一条指向核心模块的越界依赖”）。
   - 基线与输出行为：
     - `--update-baseline <path>`：若文件不存在则用 `ArchBaseline::from_reflexion(&view)` 新建；若已存在且未传 `--force-baseline` 则执行 `ArchBaseline::shrink(&view, &prev)`（只减不增），原子写入并打印增减摘要；
     - `--baseline <path>`：加载基线并调用 `compare_baseline`；**只有 `diff.new_violations` 触发阻断**（存量 `existing_violations` 仅作提示）；若同时传 `--fail-on-stale-baseline` 且 `diff.stale_entries` 非空，则也触发失败提示用户清理基线；
     - 未传 `--baseline` 时，所有当前有效 `Divergent` 边均触发阻断；
     - 输出格式：`--json` 优先级等同 `--format json`；`--format sarif` 调用 `reflexion_to_sarif(&view, &active_violations, env!("CARGO_PKG_VERSION"))` 打印 JSON 到 `stdout`（注意：**即使存在架构违规，`--format sarif` 也要先完整写出合法 SARIF JSON 到 `stdout` 再返回非零退出码**，保证 GitHub Actions 随后能在 `if: always()` 步骤上传 `codegraph-arch.sarif`！）。

2. **`crates/codegraph-cli/src/main.rs`**：
   - 新增 `mod arch_cmd;`；把 `Arch(ArchCommand)` 改接 `#[command(subcommand)] Arch(arch_cmd::ArchCommand)`；
   - 定义可控退出码错误：
     ```rust
     #[derive(Debug)]
     pub(crate) struct CliExitError {
         pub code: u8,
         pub message: String,
     }
     ```
     在 `main()` 中通过 `error.downcast_ref::<CliExitError>()` 读取 `code` 并返回 `ExitCode::from(exit.code)`（`eprintln!("codegraph: {}", exit.message)`），其他错误继续返回 `ExitCode::FAILURE`。

3. **`crates/codegraph-mcp/src/tools.rs` & `crates/codegraph-mcp/src/tools/views.rs`**：
   - 修改 `tools.rs` 中 `query_architecture_check` 的 Schema：
     - `"mode"` 的 enum 扩为 `["cluster", "reflexion", "proposed"]`，更新 description；
     - 新增可选属性：
       - `"from"`: `{ "type": "string", "description": "mode=proposed 必填：起点模块 ID 或工作区相对路径" }`
       - `"to"`: `{ "type": "string", "description": "mode=proposed 必填：终点模块 ID 或工作区相对路径" }`
       - `"relation"`: `{ "type": "string", "description": "mode=proposed 可选：拟议关系（imports/calls/calls_endpoint/writes_table 等）" }`
   - 在 `tools/views.rs` 的 `query_architecture_check` 中实现 `mode == "proposed"` 分支：
     - 校验 `from` 与 `to` 非空（缺失报 `INVALID_ARGUMENT`）；
     - 解析可选 `relation`（使用 `codegraph_core::relation_token`，未知值报 `INVALID_ARGUMENT`）；
     - 查找工作区 `codegraph.arch.toml`：若未配置，返回 `isError: false` 的 JSON（`configured: false`，提示先执行 `codegraph arch init` 或改用 `mode="cluster"`）；
     - 若已配置，加载 `ArchSpec` 并调用 `check_proposed_dependency(&graph, &spec, &request)`，序列化结果后挂上 `attach_envelope` 信封并返回 `json_text(payload)`。

### 必须新增的测试
- `crates/codegraph-cli/src/arch_cmd.rs` 测试：
  - `sarif_output_still_prints_json_before_returning_failure`（确认有违规时先产出有效 SARIF 2.1.0 再返回失败，便于 CI 上传）；
  - `baseline_ratchet_cli_allows_existing_and_blocks_new`；
  - `hook_exit_returns_exit_code_2_on_violation`；
  - `changed_module_filter_scopes_divergences_to_touched_modules`；
- `crates/codegraph-mcp/src/tools/tests.rs` 测试：
  - `query_architecture_check_proposed_reports_verdict_and_bridges`（验证合法、禁止、循环告警与未配置 TOML 时返回 `isError: false` 引导）。

### Step 6 验收命令（PowerShell 5.1）
```powershell
cargo test -p codegraph-cli -p codegraph-mcp; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo run -p codegraph-cli -- arch check --format sarif | Out-Null; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

---

## 8. Step 7 — 零摩擦接入生态（`codegraph install`/`uninstall` + 跨宿主 Hook 模板 + 标准化 `SKILL.md`）

### 目标
让外部仓库接入 `codegraph` 时无需手抄 JSON、无需手写 500 行路由说明：三条命令或一个模板即配齐 `MCP (--toolset core --auto-index --watch)` + `Stop 回合终检 Hook` + `SKILL.md`。

### 精确修改清单

1. **新建标准化技能包 `skills/codegraph/SKILL.md`**：
   - 使用标准 YAML frontmatter：
     ```yaml
     ---
     name: codegraph
     description: Use deterministic codegraph queries (find_symbol, symbol_context, impact, trace_path, query_contracts, query_tables, query_architecture_check) for multi-hop call/dependency tracing, refactoring blast radius, HTTP/RPC/SQL/table lineage, and pre-edit architecture boundary checks. Do not use for literal string/config/comment searches where grep/rg is faster.
     allowed-tools: mcp__codegraph__find_symbol mcp__codegraph__symbol_context mcp__codegraph__impact mcp__codegraph__trace_path mcp__codegraph__code_map mcp__codegraph__query_contracts mcp__codegraph__query_tables mcp__codegraph__query_architecture_check mcp__codegraph__status
     ---
     ```
   - 正文严格控制在 **≤ 70 行**中文说明，包含 3 节：
     1. 「何时用 codegraph / 何时用 grep 或 LSP」（3 行对比表）；
     2. 「写代码前与改代码后固定四步」（`find_symbol` → `symbol_context` / `impact` → `query_architecture_check(mode="proposed")` → `codegraph arch check --changed`）；
     3. 「诚实度与盲区自检规则」（见到 `freshness.state == "stale"` 或 `blindspot_warning` 时如何处理，绝不把零调用方直接等同可安全删除）。

2. **新建三端 Hook 参考模板目录 `templates/hooks/`**：
   - `templates/hooks/claude-settings.json`：配置项目级 `.claude/settings.json` 结构，包含 `Stop` Hook（执行 `codegraph arch check --changed --hook-exit`；利用 `exit 2` + `stderr` 阻断逃逸）及 `PostToolUse`（`matcher: "Edit|Write"`）；
   - `templates/hooks/cursor-hooks.json`：必填 `"version": 1`，配置项目级 `stop` 钩子（执行 `codegraph arch check --changed --hook-exit`，设 `"failClosed": true` 与 `"loop_limit": 3`）；
   - `templates/hooks/codex-hooks.json`：配置 `Stop` 回合终检钩子（执行 `codegraph arch check --changed --hook-exit`）；
   - `templates/hooks/README.md`：简明说明三端差异与实测避坑（均以 `Stop` 回合终检为防 Bash/shell 编辑绕过底线、不要在项目级与用户级同时重复挂载同类 Hook、修改脚本后按宿主提示刷新权限）。

3. **新建 `crates/codegraph-cli/src/install_cmd.rs`**（并在 `main.rs` 挂载 `Command::Install` 与 `Command::Uninstall`）：
   - CLI 参数定义：
     ```rust
     #[derive(Debug, Clone, Copy, clap::ValueEnum)]
     pub enum InstallTarget {
         Claude,
         Cursor,
         Codex,
         All,
     }
     ```
     - `Command::Install`：
       - `--target <claude|cursor|codex|all>`（默认 `all`）
       - `--workspace <DIR>`（默认 `.`）
       - `--graph <FILE>`（可选；缺省 `<workspace>/.codegraph/graph.json` 转归一化绝对路径或基于当前工作区拼接）
       - `--toolset <core|full>`（默认 `core`）
       - `--with-hooks`（同时向宿主项目级 Hook 配置合入 `Stop` 架构终检）
       - `--dry-run`（仅打印计划写入的文件路径与合并后 JSON，绝不写磁盘）
     - `Command::Uninstall`：
       - `--target <claude|cursor|codex|all>`（默认 `all`）
       - `--workspace <DIR>`（默认 `.`）
       - `--dry-run`
   - 目标文件路径（项目级确定性路径，跨 OS 一致）：
     - `Claude`：MCP `<workspace>/.mcp.json`；Hook `<workspace>/.claude/settings.json`；
     - `Cursor`：MCP `<workspace>/.cursor/mcp.json`；Hook `<workspace>/.cursor/hooks.json`；
     - `Codex`：MCP `<workspace>/.codex/mcp.json`；Hook `<workspace>/.codex/hooks.json`。
   - 结构化无损合并规则（必须写进纯函数，便于单测）：
     - 读取已有 JSON（文件不存在视为空对象 `{}`；若 JSON 损坏则报明确错误不覆盖）；
     - 写入 `mcpServers.codegraph`：`{ "command": "codegraph", "args": ["mcp", "--graph", graph_path, "--auto-index", "--watch", "--toolset", toolset_token] }`，**保留 `mcpServers` 下的所有其他条目与顶层其他键**；
     - 启用 `--with-hooks` 时：仅增补或按命令标识（命令包含 `"codegraph arch check"`）更新对应数组里的 `codegraph` hook 条目，不重复插入也不删除用户的其他 hook；
     - `uninstall`：仅移除 `mcpServers.codegraph` 与包含 `"codegraph arch check"` 的 hook 条目，保留其他全部配置；
     - 非 `--dry-run` 时一律通过先写 `.tmp` 再 `rename` 原子落盘（绝不写入无效半截配置）。

### 必须新增的测试（`crates/codegraph-cli/src/install_cmd.rs`）
- `install_merges_without_clobbering_existing_servers`（已有 `other_mcp` 与自定义顶层键在 `install` 后完好无损）；
- `install_with_hooks_generates_valid_stop_hook`（重复执行两次 `install --with-hooks` 幂等、不重复插两条 hook，且 Cursor 配置含 `"version": 1`）；
- `uninstall_removes_only_codegraph_entries`；
- `install_dry_run_touches_no_files`。

### Step 7 验收命令（PowerShell 5.1）
```powershell
cargo test -p codegraph-cli; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo run -p codegraph-cli -- install --target all --with-hooks --dry-run; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

---

## 9. Step 8 — GitHub Actions CI（`.github/workflows/ci.yml`）、文档同步与全仓终验收

### 目标
建立仓库自动化门禁，同步协议与设计文档，用全套门禁命令完成第二批闭环验收。

### 精确修改清单

1. **新建 `.github/workflows/ci.yml`**：
   - 触发：`push`（`branches: [main]`）与 `pull_request`；
   - Job 1 `rust-and-wasm`（`runs-on: ubuntu-latest`）：
     - 装 Rust stable + `clippy` + `rustfmt` + `wasm32-unknown-unknown` target；
     - 执行：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo check -p codegraph-viz-web --target wasm32-unknown-unknown`；
     - 执行依赖隔离守护检查：确认 `cargo tree -p codegraph-viz-web` 不含 `toml`/`sqlparser`/`codegraph-artifacts`/`notify`，`cargo tree -p codegraph-core --no-default-features` 不含 `toml`/`sqlparser`/`ignore`/`notify`。
   - Job 2 `web-workbench`（`runs-on: ubuntu-latest`，`defaults.run.working-directory: web`）：
     - Setup Node 22 + `npm ci` + `npm test` + `npm run build`。
   - Job 3 `self-host-arch-gate`（`runs-on: ubuntu-latest`，`permissions: { contents: read, security-events: write }`）：
     - 执行 `cargo build --release -p codegraph-cli`；
     - 运行 `./target/release/codegraph index .`；
     - 运行 `./target/release/codegraph verify --min-precision 0.99`；
     - 运行 `./target/release/codegraph arch check --format sarif > codegraph-arch.sarif`；
     - 运行 `./target/release/codegraph export --sync docs/design.md --check`；
     - `github/codeql-action/upload-sarif@v3`（`if: always()`, `continue-on-error: true`, `with: { sarif_file: codegraph-arch.sarif }`）。

2. **同步文档**：
   - **[docs/protocol.md](protocol.md)**：
     - 更新 `tools/list` 分档说明（`--toolset core` 9 工具 vs `--toolset full` 19 工具，均附带 `annotations` 只读标记）；
     - 在 §3 公共约定补充「非致命零 `isError` 引导（`NOT_FOUND` / `AMBIGUOUS` / `GRAPH_MISSING` 返回 `isError: false` 与 `status`/`code`/`next_step`）」及通用响应信封字段（`freshness`、`blindspot_warning`、`unresolved_in_file`）；
     - 为 `callers`、`callees`、`impact`、`symbol_context` 补充可选参数 `format`（`"concise" | "detailed"`）说明；
     - 为 `query_architecture_check` 补充 `mode: "proposed"` 参数与响应示例。
   - **[docs/design.md](design.md)**：
     - 确认附录依赖表已登记 `notify` 8（仅 `codegraph-cli`）；
     - 若依赖/架构关系有变化，运行 `cargo run -p codegraph-cli -- index .` 与 `cargo run -p codegraph-cli -- export --sync docs/design.md`，确保自举架构图围栏与代码一致。
   - **[docs/agent-guardrails-plan.md](agent-guardrails-plan.md)**（本文件）：
     - 全部完成后将顶部 `> **状态**：待实施...` 更新为 `> **状态**：已实施并验收`。

### 终验收门槛（PowerShell 5.1，全部 `exit 0` 才算完成）

```powershell
cargo fmt --all -- --check; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo clippy --workspace --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test --workspace; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo check -p codegraph-viz-web --target wasm32-unknown-unknown; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo tree -p codegraph-viz-web | Select-String 'notify|toml|sqlparser|codegraph-artifacts'; if ($LASTEXITCODE -eq 0) { exit 1 }
cargo tree -p codegraph-core --no-default-features | Select-String 'notify|toml|sqlparser|ignore'; if ($LASTEXITCODE -eq 0) { exit 1 }

Push-Location web
npm test; $w1 = $LASTEXITCODE
if ($w1 -eq 0) { npm run build; $w2 = $LASTEXITCODE } else { $w2 = $w1 }
Pop-Location
if ($w2 -ne 0) { exit $w2 }

cargo run -p codegraph-cli -- index .; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo run -p codegraph-cli -- verify --min-precision 0.99; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo run -p codegraph-cli -- arch check --format sarif | Out-Null; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo run -p codegraph-cli -- export --sync docs/design.md --check; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo run -p codegraph-cli -- install --target all --with-hooks --dry-run | Out-Null; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

---

## 10. 明确不纳入本批次的远期项（防范围蔓延）

以下内容属于后续演进储备（P3），本批次实施过程中**不要修改**：
- Git 历史共变耦合、代码热点与作者权重（`gix` / `git log`）；
- 可选 SCIP 离线深化融合通道（`index.scip` 导入）；
- 容器/部署拓扑提取（`Dockerfile`、`docker-compose.yml`、Kubernetes YAML）；
- OpenTelemetry（OTLP）动静混合运行时 Trace/Span 对照；
- MCP Streamable HTTP 传输层与单进程多 workspace `root` 分桶路由；
- 面向第三方宿主商店的完整插件包发布流水线。
