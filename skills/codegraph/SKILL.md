---
name: codegraph
description: Use deterministic codegraph queries (find_symbol, symbol_context, impact, trace_path, query_contracts, query_tables, query_architecture_check) for multi-hop call/dependency tracing, refactoring blast radius, HTTP/RPC/SQL/table lineage, and pre-edit architecture boundary checks. Do not use for literal string/config/comment searches where grep/rg is faster.
allowed-tools: mcp__codegraph__find_symbol mcp__codegraph__symbol_context mcp__codegraph__impact mcp__codegraph__trace_path mcp__codegraph__code_map mcp__codegraph__query_contracts mcp__codegraph__query_tables mcp__codegraph__query_architecture_check mcp__codegraph__status
---

# codegraph

确定性的代码图查询：符号、调用链、影响面、跨边界契约与表读写、架构红线。
所有结果都带 `file:line`，改代码前先回源码核对。

## 1. 什么时候用 / 什么时候别用

| 场景 | 用 |
|---|---|
| 找定义、谁调用它、改它会波及谁、A 到 B 怎么连通 | `find_symbol` / `symbol_context` / `impact` / `trace_path` |
| HTTP/RPC 契约两端、SQL 表读写所有权、事件发布订阅 | `query_contracts` / `query_tables` / `query_events` |
| 动笔前判断"这个 import 会不会违规/成环" | `query_architecture_check`（`mode="proposed"`） |
| 字面量字符串、配置键、注释、未接入解析器的语言 | `grep` / `rg` / LSP，别用 codegraph |

## 2. 固定四步

1. **定位**：`find_symbol`（短名、`file::scope::name` 或路径片段）。多义时它会返回候选，别猜。
2. **看上下文**：`symbol_context` 一次拿到签名、定义范围与双向关系；要评估改动面用 `impact`，
   改过多个文件时把路径一次性放进 `targets`。
3. **动笔前预检**：`query_architecture_check` 传 `mode="proposed"`、`from`、`to`（模块 ID 或文件路径），
   看 `verdict` 与 `suggested_bridges`；`creates_module_cycle=true` 时换一条链路。
4. **改完终检**：终端跑 `codegraph arch check --changed --hook-exit`；退出码 `2` 表示有违规，
   按它给出的 `模块 → 模块 [原因] file:line` 改代码或（经人确认后）改规则。

## 3. 诚实度与盲区自检

- `freshness.state == "stale"`：索引比源码旧。要么在终端 `codegraph index .`，
  要么在结论里写明"基于 N 个变更前的索引"，别当成最新事实。
- `blindspot_warning`（零调用方）：**不等于可以安全删除**。动态分发、宏展开、反射、
  字符串拼出的调用或未覆盖语言都可能藏在静态图之外，删前用 `grep` 核验。
- `unresolved_in_file` / `unresolved_refs`：该文件里有解析不了的引用，
  空结果不代表代码里没有，按提示用 `grep`/`read` 补一遍。
- `freshness.state == "missing"`：还没建索引。先 `codegraph index .`；
  当下可以退回 `grep`/`read` 继续，不要因此放弃整轮任务。
- `format="detailed"`：需要行范围、语言或文件内未解析引用清单时再加，默认 `concise` 省上下文。

## 4. 安装

一个命令接齐 MCP 与 Hook（`--dry-run` 先看计划）：

```bash
codegraph install --target all --with-hooks
codegraph uninstall --target all
```