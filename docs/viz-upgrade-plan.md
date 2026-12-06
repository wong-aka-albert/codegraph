# codegraph 可视化与工作台升级实施计划（方案 A）

> 状态：Step 1 → Step 10 已全部实施并通过检查点（Rust/Web 门禁、真实 MCP/WASM、自举仓与 60 crate/1260 文件大仓验收）
> 架构定位：计算下沉 `codegraph-core` + 本地只读 Bridge / 纯计算瘦身 WASM 双轨 + Web 四区工作台（5 核心视图 + 2 诊断叠加层）+ MCP Apps（SEP-1865）
> 读者：本仓开发者、AI 执行代理、代码评审者

---

## 进度总览

| 阶段 | 步骤 | 核心内容 | 状态 |
|---|---|---|---|
| Phase 0 | Step 1 | 文件真实 LOC 持久化（含增量保真）与节点降噪派生 | 已完成并验证 |
| Phase 0 | Step 2 | 核心图查询补齐：`trace_paths`、`symbol_context` 与 MCP `trace_path` | 已完成并验证 |
| Phase 0 | Step 3 | 纯计算视图投影引擎 `codegraph-core/src/view/`（5 视图 + 2 叠加层） | 已完成并验证 |
| Phase 1 | Step 4 | 本地只读 HTTP Bridge（`codegraph-viz-server`）+ 瘦身纯计算 WASM（`codegraph-viz-web`） | 已完成并验证 |
| Phase 1 | Step 5 | Web 四区工作台骨架 + `elkjs` Worker + 视图 1（分层架构图）+ 视图 2（焦点蝴蝶流图） | 已完成并验证 |
| Phase 2 | Step 6 | 视图 1 升级复合嵌套容器（`INCLUDE_CHILDREN`）+ Contributing Links 明细 | 已完成并验证 |
| Phase 2 | Step 7 | 上线视图 3（路径追踪器 A → B）与视图 5（Canvas 2D 指标 Treemap） | 已完成并验证 |
| Phase 2 | Step 8 | 激活两大跨视图诊断叠加层（Audit Lens + Blast Radius） | 已完成并验证 |
| Phase 3 | Step 9 | 上线视图 4（虚拟化 DSM 矩阵）+ Type/Trait 镜头 + View Recipe 持久化 | 已完成并验证 |
| Phase 3 | Step 10 | 打通 `codegraph-mcp` + MCP Apps（SEP-1865）+ 移除 Bevy 遗留依赖 | 已完成并验证 |

---

## 1. 架构总览与实码基线对账

### 1.1 目标架构图

严格遵守 [AGENTS.md](../AGENTS.md) §3 的向下依赖纪律（`codegraph-core` 保持纯同步、无 HTTP/MCP/图形依赖；`codegraph-cli` 与 `codegraph-mcp` 不写图算法）：

```text
                ┌───────────────────────────────────────────────────────┐
                │  共享前端组件（TypeScript + React + elkjs Worker）     │
                │  ① 完整四区工作台（React Flow + DSM Grid + Treemap）   │
                │  ② 轻量微视图 Bundle（供 MCP Apps ui:// iframe）       │
                └──────────┬───────────────────────────┬────────────────┘
                           │ 本地高频：HTTP/JSON        │ 零安装 Demo：纯计算 WASM
                           │ （源码可读 + git diff）     │ （< 500 KB，无 Bevy）
                ┌──────────▼──────────┐     ┌──────────▼──────────┐
                │ codegraph viz       │     │ codegraph-viz-web   │
                │ (本地只读 Bridge)    │     │ (core WASM 绑定)    │
                └──────────┬──────────┘     └──────────┬──────────┘
                           │                           │
                ┌──────────▼───────────────────────────▼──────────┐
                │ codegraph-core                                  │
                │  graph / query(+trace_paths) / audit / view/    │
                │  (Architecture / Butterfly / Path / DSM /       │
                │   Treemap / AuditOverlay / ImpactOverlay)       │
                └──────────────────────────▲──────────────────────┘
                                           │ 同一套图与查询
                ┌──────────────────────────┴──────────────────────┐
                │ codegraph-mcp (+ MCP Apps _meta.ui.resourceUri) │
                └─────────────────────────────────────────────────┘
```

### 1.2 实码基线对账（6 项 ViewModel 数据现状）

对照当前仓库真实代码，核心图底座与 ViewModel 所需数据的差距如下：

| 数据维度 | 仓库实际代码现状 | 缺口与改造策略 |
|---|---|---|
| **1. 严格层级归属链**（`crate → dir → file → type → symbol`） | [graph.rs](../crates/codegraph-core/src/graph.rs) 中 `Node.id` 已含作用域（如 `crates/foo/src/lib.rs::Agent::run`），边表已有 `Relation::Contains`；[codegraph-viz/src/lib.rs](../crates/codegraph-viz/src/lib.rs) 中 `crate_of()` 已实现顶层目录分组。 | **数据已有 80%，原 viz 层丢弃了**：投影层在 `view/` 中统一保留 `Contains` 与作用域路径，无需改 schema 即可重建归属树。 |
| **2. 默认降噪标志**（`visibility`、`is_test`、`is_generated`、`is_entry_point`） | `Node` 当前仅含 `id / label / kind / file / line / end_line / signature / language`。 | **短期确定性派生**：先基于 `file` 路径（`tests/`、`*_test.*`、`main.rs`/`lib.rs`）与 `signature`（`pub ` 前缀）做启发式派生；后续如需精确字段再在解析器补 `#[serde(default)]`。 |
| **3. 聚合边权重与拓扑属性**（`ref_count`、`relation_counts`、`sample_callsites`、`is_feedback_cycle`、`is_transitive_redundant`） | [graph.rs](../crates/codegraph-core/src/graph.rs) 的 `Edge` **已有** `confidence`、`file`、`line`；[query.rs](../crates/codegraph-core/src/query.rs) **已有** `import_cycles`（内部 `strongly_connected` 实现 Tarjan SCC）。原 `codegraph-viz` 定义了阉割版 `RawEdge` 丢掉了这些字段。 | **原始数据已齐，缺聚合投影层**：在 `codegraph-core/src/view/` 汇总 `relation_counts`、`sample_callsites`，并基于 Tarjan SCC 标记回边与传递冗余边。 |
| **4. 节点度量与拓扑序**（度数、`scc_id`、`topo_layer`、`loc`、枢纽排序） | `Node` 已有 `line` 与 `end_line`；[query.rs](../crates/codegraph-core/src/query.rs) 的 `code_map` 已有按度数排名的 Top 枢纽推荐；但 `Node::file` 目前写死 `end_line: 1`。 | **Step 1 补文件真实行数**（含增量复用保真）；其余度数、SCC、拓扑序均在投影层实时派生。 |
| **5. 双向源码定位与覆盖率透明** | [store.rs](../crates/codegraph-core/src/store.rs) 的 `GraphFile` **已有** `unresolved` 和 `warnings`；[index.rs](../crates/codegraph-core/src/index.rs) 的 `IndexManifest` **已有** `coverage`（含 [extract.rs](../crates/codegraph-core/src/extract.rs) 对未支持语言的 `extracted: 0` 透明标记）；[audit.rs](../crates/codegraph-core/src/audit.rs) 已有完整边精度审计。 | **后端已完备**：只需在 `view/overlay.rs` 直接消费 `unresolved`、`coverage` 与 `audit::audit`，并在 UI 审计镜头中完整暴露。 |
| **6. 两点路径追踪与 View Recipe** | [query.rs](../crates/codegraph-core/src/query.rs) 已有 `search`、`callers`、`callees`、`impact_many`、`code_map`、`import_cycles`，**缺少 `trace_paths`** 与 `symbol_context` 及 View Recipe 序列化。 | **Step 2 补齐 `trace_paths` 与 `symbol_context`**，同步注册 MCP `trace_path` 工具；Step 9 落 `ViewRecipe`。 |

### 1.3 载体体量上限与渲染分工

方案 A 将“仓库总规模（后端图谱）”与“单屏活跃渲染规模（前端视图）”彻底解耦：

| 环节 / 视图 | 底层技术 | 丝滑舒适区 | 可用上限 | 护栏策略 |
|---|---|---|---|---|
| **后端图引擎（本地 Bridge）** | `codegraph-core` 原生内存图 + 按需切片 | ≤ 5,000 文件 / ≤ 15 万符号 | **~20,000 文件 / ~50 万符号**（对齐 [index.rs](../crates/codegraph-core/src/index.rs) `max_files = 20_000`） | 仅绑定 `127.0.0.1`、单次源码/查询均受预算限制 |
| **后端图引擎（纯 WASM Demo）** | 纯计算 `codegraph-core` WASM（目标 `< 500 KB`） | ≤ 2,000 文件 / `graph.json` ≤ 30 MB | **~5,000 文件 / `graph.json` ≤ 80–100 MB** | 超大仓引导使用本地 Bridge 模式 |
| **视图 1–3（架构/复合/蝴蝶流/路径）** | **React Flow (DOM/SVG) + `elkjs` (Web Worker)** | **单屏活跃 20–200 节点**、50–500 边 | **单屏活跃 300–600 节点**、1,000–1,500 边 | 按需展开 + 传递约简 + 活跃节点软上限 `250` 拦截护栏 |
| **视图 4（DSM 依赖结构矩阵）** | **虚拟化 HTML Grid / Canvas 2D** | ≤ 300×300 模块/文件 | **1,000×1,000 – 2,000×2,000**（60 FPS） | 仅渲染视口内单元格，避免大量 DOM |
| **视图 5（代码库指标 Treemap）** | **Canvas 2D（Squarified Treemap）** | ≤ 5,000 文件 | **20,000+ 文件全库一屏鸟瞰** | 线性布局 `< 50ms`，按 `devicePixelRatio` 清晰绘制 |

---

## 2. 全局不可妥协红线（触碰任一条直接打回）

1. **架构分层红线**（见 [AGENTS.md](../AGENTS.md) §3）：
   - [codegraph-core](../crates/codegraph-core/Cargo.toml) **禁止**引入任何异步运行时（`tokio` 等）、HTTP、MCP 或图形依赖；
   - [codegraph-cli](../crates/codegraph-cli/Cargo.toml) 与 [codegraph-mcp](../crates/codegraph-mcp/Cargo.toml) **禁止**写图算法；
   - 全部 Rust crate 保持 `#![forbid(unsafe_code)]`，非测试代码**禁止** `unwrap()`/`expect()`、`println!`/`eprintln!`（仅 CLI/MCP stderr 允许打印）。
2. **数据与安全红线**：
   - 保持 `SCHEMA_VERSION = 1` 向后兼容（新增字段全部 `#[serde(default)]`）；
   - 所有 ViewModel 输出**必须确定性排序**，严禁 `HashMap` 迭代顺序泄露到 JSON；
   - 本地 HTTP 服务仅绑定 `127.0.0.1`，所有源码读取接口必须校验规范路径（拒绝 `..` 与符号链接逃逸）；
   - 不执行被索引仓库代码；新增依赖必须 MIT/Apache-2.0 兼容并登记到 [docs/design.md](./design.md) 依赖表；严禁在文档/代码/注释中引用任何私有参考仓（[AGENTS.md](../AGENTS.md) §7）。
3. **每步必跑门禁**：
   - Rust 步骤结束必跑：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`；
   - 含前端步骤额外必跑：`npm run typecheck`、`npm run test`、`npm run build`。

---

## 3. 分阶段实施计划与检查点

### Phase 0：纯 Rust 核心底座补齐（`codegraph-core` + `codegraph-mcp`）

#### Step 1：文件真实 LOC 持久化（含增量保真）与节点降噪派生

- **目标与涉及文件**：
  - [crates/codegraph-core/src/graph.rs](../crates/codegraph-core/src/graph.rs)：新增 `Node::file_with_meta(rel_path, lines, language)`，并为 `Node` 增加确定性派生方法 `is_test_heuristic()`、`visibility_heuristic()`、`is_entry_point_heuristic()`；
  - [crates/codegraph-core/src/index.rs](../crates/codegraph-core/src/index.rs)：在 `FileStamp` 新增 `#[serde(default)] pub lines: u32`；在 `build_index_cached` 构造 `NodeKind::File` 时写入真实行数 `end_line = lines.max(1)` 与 `language`；
  - [crates/codegraph-core/src/lib.rs](../crates/codegraph-core/src/lib.rs)：导出新增公共类型/方法。
- **严禁偷懒清单**：
  - 禁止只在冷索引时写 `end_line`、而在增量复用（`reused.contains(relative)`）时退回 `Node::file(relative)` 导致 `end_line` 掉回 `1`；
  - 禁止修改 `SCHEMA_VERSION` 导致旧版 `graph.json` / `manifest.json` 拒载；
  - 禁止用 `fs::read_to_string` 重复二次读盘算行数（必须在已有 `read_source` 读完源码后直接统计 `text.lines().count()`）。
- **检查点（Checkpoint 1）**：
  - [x] 单测 `file_loc_survives_incremental_rebuild`：冷索引 2 个多行文件 → 断言两个 `File` 节点 `end_line` 等于真实行数 → 修改其中 1 个文件并增量重索引 → 断言**未修改文件**和**已修改文件**的 `end_line` 均保持真实行数；
  - [x] 单测 `old_manifest_without_lines_deserializes`：缺 `lines` 字段的旧版 `manifest.json` 正常加载不报错；
  - [x] 单测覆盖 `is_test_heuristic`（识别 `tests/`、`*_test.*`、`tests.rs`）与 `visibility_heuristic`（从 `signature` 识别 `pub`/`pub(crate)`）；
  - [x] 全仓门禁通过：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`。

#### Step 2：补齐核心图查询 — `trace_paths`、`symbol_context` 与 MCP `trace_path` 工具

- **目标与涉及文件**：
  - [crates/codegraph-core/src/query.rs](../crates/codegraph-core/src/query.rs)：
    - 将已有 `strongly_connected` 提升为 `pub(crate)` 供后续视图模块复用；
    - 新增 `PathSubgraph` / `PathEdge` 与 `pub fn trace_paths(graph: &Graph, from: &NodeId, to: &NodeId, relations: &[Relation], options: &QueryOptions) -> PathSubgraph`；
    - 新增 `SymbolContext` / `ContextNode` 与 `pub fn symbol_context(graph: &Graph, target: &NodeId, hops_in: usize, hops_out: usize, options: &QueryOptions) -> SymbolContext`（必须沿 `Contains` 边与 `id` 解析出 `parent_scope`、`file`、`in_degree`、`out_degree`）；
  - [crates/codegraph-mcp/src/tools.rs](../crates/codegraph-mcp/src/tools.rs) & [docs/protocol.md](./protocol.md)：新增 `trace_path` MCP 工具（参数 `from`、`to`、`depth`、`limit`、`relations`）。
- **严禁偷懒清单**：
  - 禁止写无界递归 DFS（必须使用迭代 BFS / 预算受限遍历，严格执行 `depth`、`limit`、`max_visited` 上限并返回 `truncated: bool`）；
  - 禁止在 `trace_paths` / `symbol_context` 中丢弃边的 `confidence` 与 `file:line`；
  - 禁止对同名符号猜目标——MCP 侧必须走 `resolve_target`，多义时原样返回 `AMBIGUOUS` 候选列表；
  - 禁止把所有节点的路径结果塞成无序集合（必须按跳数、节点 ID 稳定排序）。
- **检查点（Checkpoint 2）**：
  - [x] 单测 `trace_paths_handles_cycles_and_budget`：有环图不死循环；存在多条路径时最短路径优先且顺序确定；超预算时 `truncated == true`；不可达时返回空路径集合而非错误；
  - [x] 单测 `symbol_context_disambiguates_same_label`：两个不同 struct/file 下的 `new` 方法均带有各自准确的 `parent_scope` 与 `file`；
  - [x] `codegraph-mcp` 单测：`tools/list` 包含 `trace_path`、`tools/call` 正常返回带 `file:line` 的路径、传未知参数返回 `INVALID_ARGUMENT`；
  - [x] [docs/protocol.md](./protocol.md) 已同步 `trace_path` 的 schema 与示例；全仓门禁通过。

#### Step 3：纯计算视图投影引擎 `crates/codegraph-core/src/view/`（5 视图 + 2 叠加层）

- **目标与涉及文件**：
  - 新建模块目录 `crates/codegraph-core/src/view/`（**禁止把全部代码堆进单个巨型文件**）：
    - `mod.rs`：共享分组器 `group_of(file)`（兼容 `crates/<name>`、`plugins/<name>`、顶层目录、`(root)`）、`FilterOptions { hide_tests, extracted_only, relations }`、`ViewRecipe` 结构与重导出；
    - `arch.rs`：`architecture_view(graph, &ArchOptions)` 与 `contributing_links(graph, src_group, dst_group, limit)`；
    - `butterfly.rs`：`butterfly_view(graph, target: Option<&NodeId>, &ButterflyOptions)`；
    - `dsm.rs`：`dsm_view(graph, &DsmOptions)`；
    - `treemap.rs`：`treemap_view(graph, &GraphFile, &TreemapOptions)`；
    - `overlay.rs`：`audit_overlay(graph, graph_file, manifest)` 与 `impact_overlay(graph, targets, depth, limit)`。
  - 精确算法规格：
    1. **`arch.rs`**：必须展开 Java/Go 的 `dir:<path>` 包导入边（复用 `import_cycles` 逻辑）；先用 `strongly_connected` 缩点识别循环边并标记 `is_feedback_cycle = true`，再在**缩点后的 DAG** 上计算 `topo_layer` 与 `is_transitive_redundant`；零跨组连边的外围目录（如 `web/`、`deploy/`、`scripts/`）分离进 `isolated_groups`；每条聚合边携带 `ref_count`、`relation_counts` 与最多 10 条 `sample_callsites`（`file:line`）；支持传入 `expanded_containers: Vec<String>` 按需展开指定分组的内部子目录/文件节点与边；
    2. **`butterfly.rs`**：`target == None` 时返回按 `code_map` 生成的 Top 10 枢纽推荐列表（**绝不返回全量符号**）；`target == Some(id)` 时返回三栏节点与带 `confidence`/`file:line` 的有向边；支持 `type_model_only: bool` 镜头（只留 `struct/enum/trait/impl` 与 `implements/inherits/references`）；
    3. **`dsm.rs`**：按 SCC 块三角化排序（无环依赖全落左下三角），输出有序 `items`、稀疏 `cells`（含 `count`、`is_cycle`、`in_upper_triangle`）与 `cycle_blocks`；
    4. **`treemap.rs`**：按文件路径建树并压缩单子目录，叶子文件统计 `loc`、`symbol_count`、`cross_coupling`、`unresolved_count`、`isolated_symbol_count`；
    5. **`overlay.rs`**：`audit_overlay` 必须完整输出 `coverage`（含 `extracted == 0` 语言）、`unresolved` 列表与**可点击的孤立符号列表**（带 `id/label/kind/file/line`）；`impact_overlay` 复用 `impact_many` 输出 `d=1/2/3` 分级波及节点与受影响文件汇总。
- **严禁偷懒清单**：
  - 禁止跳过 `dir:<path>` 展开导致 Go/Java 仓库视图无边；
  - 禁止直接在含环原图上跑传递约简（必须先 SCC 缩点）；
  - 禁止把 `isolated_groups` 混进主分层节点表里；
  - 禁止用 `HashMap` 顺序直接构造输出 `Vec`（所有 Vec 必须显式稳定排序）；
  - 禁止把 5 个视图拆成空壳占位函数（每个视图必须实现完整计算逻辑）。
- **检查点（Checkpoint 3）**：
  - [x] 构造综合夹具图（含循环依赖 + 传递冗余 `A→B→C` 与 `A→C` + `dir:` 包导入 + 孤立外围目录 + 同名符号 + 未解析引用），单测逐一断言：
    - `is_feedback_cycle` 精准覆盖环边；
    - 移除 `is_transitive_redundant` 边后，缩点 DAG 的可达闭包矩阵与原缩点 DAG **完全等价**；
    - `isolated_groups` 精确收录零连边外围目录；
    - 打乱输入节点/边顺序两次调用，序列化 JSON **逐字节完全一致**；
  - [x] 集成测试：加载本仓 `.codegraph/graph.json`，跑通 5 个视图 + 2 个叠加层，断言无报错、无空数据且单次投影耗时 `< 100ms`（release）；
  - [x] 全仓门禁通过。

---

### Phase 1（P0）：双轨后端接入 + Web 四区工作台骨架

#### Step 4：本地只读 HTTP Bridge（`codegraph-viz-server`）+ 瘦身纯计算 WASM（`codegraph-viz-web`）

- **目标与涉及文件**：
  - 新建 `crates/codegraph-viz-server/`（采用纯同步轻量 HTTP 库如 `tiny_http`，MIT/Apache-2.0，不引入 `tokio`；登记进 [docs/design.md](./design.md) 依赖表）：
    - 仅绑定 `127.0.0.1:<port>`（默认自动选空闲端口或 `--port`），支持只读静态前端资源托管与 `--dev-ui <dir>`；
    - 完整实现 12 个 JSON/只读端点：
      1. `GET /api/status`（索引状态、`manifest.coverage`、`stale`）
      2. `GET /api/search?q=&kind=&limit=`
      3. `GET /api/view/arch?expanded=&reduce=&hide_tests=&extracted_only=`
      4. `GET /api/view/contributing?src=&dst=&limit=`
      5. `GET /api/view/butterfly?target=&hops_in=&hops_out=&hide_tests=&extracted_only=&type_only=`
      6. `GET /api/view/path?from=&to=&depth=&limit=`
      7. `GET /api/view/dsm?hide_tests=`
      8. `GET /api/view/treemap`
      9. `GET /api/overlay/audit`
      10. `POST /api/overlay/impact`（JSON `{ targets, depth, limit }`）
      11. `GET /api/git-diff`（只读 `git diff --name-only`，非 git 仓优雅返回 `{ files: [], available: false }`）
      12. `GET /api/source?file=&start=&end=`（规范化校验在 `root` 内，单次上限 200 行）
  - 修改 [crates/codegraph-cli/src/main.rs](../crates/codegraph-cli/src/main.rs)：`codegraph viz` 接入本地 Bridge（新增 `--port`、`--no-open`、`--dev-ui`，自动打开浏览器；过渡期可保留 `--legacy-bevy` 直到 Step 10 验证通过后移除）；
  - 重构 [crates/codegraph-viz-web](../crates/codegraph-viz-web/Cargo.toml)：**解除对 Bevy `codegraph-viz` 的依赖**，改为直接依赖 `codegraph-core`（在 `codegraph-core/Cargo.toml` 增加 `default = ["fs"]` 特性使 `wasm32` 不编译 `ignore` 与磁盘 I/O，纯内存图 + `query` + `view` 零条件编译警告），导出 `VizEngine` WASM 接口覆盖上述核心查询/视图方法。
- **严禁偷懒清单**：
  - 禁止监听 `0.0.0.0` 或跳过 `/api/source` 的 `canonicalize` + `starts_with(root)` 逃逸校验；
  - 禁止在 `codegraph-viz-web` 中残留 Bevy 依赖或超过 1 MB 的 WASM 产物；
  - 禁止对非 git 仓库在 `/api/git-diff` 返回 HTTP 500。
- **检查点（Checkpoint 4）**：
  - [x] 安全单测：`/api/source?file=../../Windows/win.ini`、绝对路径、指向仓外的 symlink 均返回 `400/403`；超 200 行请求自动截断不崩溃；
  - [x] 集成测试：启动测试 Bridge 服务器，逐一请求全部 12 个端点，断言 HTTP 200 及核心 JSON 字段存在；
  - [x] 编译 WASM 产物，实测 `codegraph_viz_web_bg.wasm` 体积 **`< 1 MB`**（目标 `< 500 KB`）；
  - [x] 全仓门禁通过。

#### Step 5：Web 四区工作台骨架 + `elkjs` Worker + 视图 1（分层架构图）+ 视图 2（焦点蝴蝶流图）

- **目标与涉及文件**：
  - 新建 `web/`（TypeScript strict + Vite + React + `@xyflow/react` + `elkjs` + Vitest）：
    - `web/src/api/client.ts`：统一 `DataClient` 接口 + `HttpBridgeClient` + `WasmClient` 双实现（零 mock 数据）；
    - `web/src/layout/elk.worker.ts` & `useElkLayout.ts`：**必须在独立 Web Worker 运行 `elkjs`**，带递增 `requestId` 取消竞态；
    - `web/src/state/navHistory.ts`：浏览器式前进/后退导航史（记录 `ViewRecipe` 状态栈）；
    - 四区工作台 UI：
      - **顶栏**：`Cmd+K` 全局模糊搜索弹窗（键盘上下选择、显示 `kind` 徽章与文件短路径）、视图切换栏、面包屑、前进/后退按钮；
      - **左栏**：可折叠目录大纲树 + 降噪过滤开关（隐藏测试、仅 `EXTRACTED`、关系过滤、传递约简 `T` 快捷键）+ 底部「外围无连边目录」停靠列表；
      - **中栏视图 1（分层架构图）**：`elk.layered` 自上而下分层；节点为富卡片（名称、文件/符号数、循环警告标）；边宽按 `ref_count` 对数映射，边中点挂可点击 `×N` 计数徽章；`is_feedback_cycle` 边红色虚线高亮；开启传递约简时隐藏 `is_transitive_redundant` 边；同前缀模块（如 `plugin-*`）视觉成组；
      - **中栏视图 2（焦点蝴蝶流图）**：无焦点时展示 `code_map` Top 10 枢纽卡片供一键切入；有焦点时以 `elk.layered` 横向 `LR` 渲染左 callers / 中 focus / 右 callees，**富卡片必须展示：类型图标 + 符号名 + `parent_scope` + 文件短路径 + 出入度**，支持 1–3 跳深度滑块、点击锁定（Pin）与单节点展开；
      - **右栏**：只读源码片段与引用行检视器（点击节点显示定义源码、点击边展示 `sample_callsites` 与调用行、提供 `vscode://file/<abs>:<line>` 链接；WASM 模式下显示签名与位置卡片不报错）。
- **严禁偷懒清单**：
  - 禁止在主线程同步调用 `elk.layout()`；
  - 禁止用空心圆点敷衍富卡片，或省略卡片内的 `parent_scope` + 文件短路径；
  - 禁止在视图 2 无焦点时渲染全量几百个符号的力导向毛线球；
  - 禁止用硬编码假 JSON 冒充真实接口联调；
  - 禁止省略导航史（前进/后退）与外围孤立目录停靠区。
- **检查点（Checkpoint 5）**：
  - [x] `npm run typecheck`、`npm run test`、`npm run build` 全部零错误通过；
  - [x] Vitest 单测覆盖：Worker 竞态丢弃旧结果、`navHistory` 前进/后退/分叉截断、过滤器变更正确传参给 `DataClient`；
  - [x] 用 `codegraph` 自举仓实跑 `codegraph viz`：
    - 无浏览器 Console error；
    - 顶栏 `Cmd+K` 搜 `new` 可区分不同文件的 `new` 并进入蝴蝶流图；
    - 分层架构图严格自上而下且带边计数徽章，点击节点/边右侧加载真实源码行；
    - `WasmClient` 静态页面加载 `.codegraph/graph.json` 可正常浏览视图 1 与视图 2。

---

### Phase 2（P1）：复合容器深钻、路径追踪、Treemap 与诊断叠加层

#### Step 6：视图 1 升级复合嵌套容器（`INCLUDE_CHILDREN`）+ Contributing Links 明细

- **目标与涉及文件**：
  - `web/src/layout/elk.worker.ts`：启用 ELK `INCLUDE_CHILDREN` 嵌套容器与 `MODEL_ORDER` 空间稳定策略；
  - `web/src/views/ArchView.tsx`：双击分组卡片调用 `arch_view` 增量展开内部 `Dir → File` 子容器；容器标题栏带折叠按钮；
  - `web/src/components/ContributingDrawer.tsx`：点击跨容器聚合边或 `×N` 徽章，调用 `/api/view/contributing` 展示分类明细与 `file:line` 源码跳转；
  - 活跃节点硬护栏：当前画布活跃节点超过 `250` 时阻止继续盲目展开，弹窗引导“折叠其他容器”或“一键切换 DSM 矩阵”。
- **严禁偷懒清单**：
  - 禁止做无保护的“一键全部展开（Expand All）”；
  - 禁止双击聚合边只弹窗写一句“共 N 条引用”而不展示精确参与文件和行号；
  - 禁止每次展开一个容器就把整张未展开模块的相对顺序全部打乱（必须启用 `MODEL_ORDER`）。
- **检查点（Checkpoint 6）**：
  - [x] 在多 crate 仓库（如 `codegraph` 本仓 + 含 50+ crate 大仓）实测：双击单 crate 仅展开该容器，再次双击恢复折叠；
  - [x] 点击跨 crate 聚合边弹出 Contributing Links 清单，点击任意条目右侧源码栏精准高亮到对应调用行；
  - [x] 单测验证活跃节点触达 `250` 护栏时拦截展开并给出切换 DSM 入口；
  - [x] 前端 + Rust 门禁全部通过。

#### Step 7：上线视图 3（路径追踪器 A → B）与视图 5（Canvas 2D 指标 Treemap）

- **目标与涉及文件**：
  - `web/src/views/PathFlowView.tsx`：起点 A / 终点 B 搜索选择器 + 深度滑块（1–4），调用 `trace_paths`，横向流渲染可达子图，边标注关系类型与置信度，点击边直达调用源码；不可达时明确给出提示；
  - `web/src/views/TreemapView.tsx`：**必须使用 Canvas 2D** 实现 Squarified Treemap（支持 `devicePixelRatio` 清晰缩放），面积切换 `LOC / 符号数`，颜色一键切换「跨组耦合度 / 未解析引用密度 / 孤立符号数」，支持悬停详情与点击文件一键下钻到该文件的蝴蝶流图。
- **严禁偷懒清单**：
  - 禁止用数千个 DOM `<div>` 堆砌 Treemap（大仓必卡顿）；
  - 禁止 `PathFlowView` 在不可达或 `truncated: true` 时静默空白（必须显式提示不可达或“已按预算截断”）。
- **检查点（Checkpoint 7）**：
  - [x] Vitest 性能测试：5,000 个模拟文件的 Treemap 布局计算 + 命中检测 `< 30ms`；
  - [x] 在 `codegraph` 本仓实测 `PathFlowView` 追踪跨文件调用链（如 CLI 入口 → `save_atomic`），每步可点击看源码；
  - [x] 在 `TreemapView` 切换 3 种着色维度颜色正常变化，点击任意文件区块正确跳转；
  - [x] 前端 + Rust 门禁全部通过。

#### Step 8：激活两大跨视图诊断叠加层（Audit Lens + Blast Radius）

- **目标与涉及文件**：
  - `web/src/overlays/AuditPanel.tsx`：顶栏开关开启 **Audit Lens**，左栏呈现三张可点击清单——① **按语言覆盖率面板**（醒目警示 `extracted == 0` 的未支持语言）、② **未解析引用（`unresolved`）**、③ **孤立符号清单**（点击直接定位源码或聚焦）；画布中给含循环/高未解析模块加红框计数徽章；
  - `web/src/overlays/ImpactPanel.tsx`：顶栏开关开启 **Blast Radius**，支持“以当前选中符号为震源”或一键“加载当前 `git diff` 改动文件为震源”，调用 `impact_overlay`，在分层架构图与蝴蝶流图上用红（`d=1` 直接）/ 橙（`d=2` 间接）/ 黄（`d=3` 传递）三级高亮，并在侧栏列出受影响文件清单。
- **严禁偷懒清单**：
  - 禁止在 Audit Lens 中藏匿 `extracted == 0` 的语言（覆盖率盲区必须置顶可见）；
  - 禁止把孤立符号重新做成“底栏一句不可点击数字”；
  - 禁止 Blast Radius 只给节点上色而不展示受影响文件列表和 `d=1/2/3` 图例。
- **检查点（Checkpoint 8）**：
  - [x] 在测试仓放入未支持扩展名文件（如 `.rb`）与 1 个未调用符号，验证 Audit Lens 同时展示 `ruby: extracted 0` 与可点击定位的孤立符号；
  - [x] 在测试仓修改 1 个核心文件后点“加载 Git Diff”，验证 Blast Radius 高亮的受影响文件集合与 CLI 命令 `codegraph impact` 输出完全一致；
  - [x] 前端 + Rust 门禁全部通过。

---

### Phase 3（P2）：DSM 治理矩阵、View Recipe、MCP Apps 与遗留退场

#### Step 9：上线视图 4（虚拟化 DSM 矩阵）+ Type/Trait 镜头 + View Recipe 持久化

- **目标与涉及文件**：
  - `web/src/views/DsmView.tsx`：使用**虚拟化滚动网格或 Canvas 2D** 渲染三角化 $N \times N$ 矩阵（冻结行列头、左下正常蓝阶、主对角线 SCC 红块与右上违规红格、提供“跳到下一个循环”按钮）；点击任意有值单元格在右侧列出明细引用，并支持“在分层架构图中查看该子集”；
  - `web/src/views/ButterflyView.tsx`：增加一键切换的 **Type/Trait 模型镜头**（透传 `type_only=true`）；
  - `web/src/state/recipe.ts`：实现 `ViewRecipe` 与 URL hash 双向同步 + “复制/导入视图配方”按钮。
- **严禁偷懒清单**：
  - 禁止用非虚拟化 `<table>` 渲染全部 $N \times N$ 单元格（$N=500$ 即 25 万 DOM 节点必崩溃）；
  - 禁止在 `ViewRecipe` 中持久化硬编码屏幕坐标 `(x, y)`（必须存语义动作：视图类型、焦点 ID、展开容器路径、过滤与叠加层开关）。
- **检查点（Checkpoint 9）**：
  - [x] 500×500 模拟 DSM 压力测试：视口内渲染 DOM 节点数恒定 `< 1,500`，滚动无卡顿；
  - [x] 含循环依赖的测试图在 DSM 主对角线清晰呈现红色循环块，“下一个循环”按钮精准滚动定位；
  - [x] 复制含当前焦点/展开容器/过滤条件的 URL 在新标签页打开，视图状态 100% 还原；
  - [x] 前端 + Rust 门禁全部通过。

#### Step 10：打通 `codegraph-mcp` + MCP Apps（SEP-1865）+ 移除 Bevy 遗留依赖

- **目标与涉及文件**：
  - [crates/codegraph-mcp/src/protocol.rs](../crates/codegraph-mcp/src/protocol.rs) & [crates/codegraph-mcp/src/server.rs](../crates/codegraph-mcp/src/server.rs)：
    - 在 `initialize_result` 中声明 `resources` 能力与 `io.modelcontextprotocol/ui` 扩展能力；
    - 支持 `resources/list` 与 `resources/read`，返回前端单独构建并内嵌的轻量单文件微视图 `ui://codegraph/micro-view`；
  - [crates/codegraph-mcp/src/tools.rs](../crates/codegraph-mcp/src/tools.rs)：
    - 为 `code_map`、`callers`、`callees`、`impact`、`trace_path` 工具声明 `_meta.ui.resourceUri = "ui://codegraph/micro-view"`，在结果附带紧凑微视图 payload（严格受预算约束，8–20 节点级别），**同时保持原有 `content[0].text` 纯文本格式 100% 不变**；
  - `web/vite.mcp.config.ts`：打包零外部资源依赖的单文件微视图 HTML，支持 `postMessage` JSON-RPC 交互与“在完整工作台中打开（携带 ViewRecipe）”按钮；
  - **退场 Bevy 与同步文档**：
    - 确认新工作台与 WASM 全部验收通过后，从 [Cargo.toml](../Cargo.toml) 移除 Bevy 0.20 及 `wgsl-parse`/`wesl` profile workaround、恢复正常 `incremental` 编译配置；
    - 同步更新 [docs/design.md](./design.md)、[docs/protocol.md](./protocol.md)、[AGENTS.md](../AGENTS.md) 与 [README.md](../README.md)。
- **严禁偷懒清单**：
  - 禁止修改现有纯文本 MCP 返回格式导致不兼容 MCP Apps 的旧客户端（如普通 CLI/agent）解析失败；
  - 禁止把整张图数据塞进 MCP 返回体（严格遵守预算化纪律）；
  - 禁止微视图 HTML 依赖外部 CDN（必须在离线沙箱 iframe 独立运行）；
  - 禁止删掉 Bevy 后留下孤立死文件或过时的文档描述。
- **检查点（Checkpoint 10 · 最终整体验收）**：
  - [x] `codegraph-mcp` 原有测试全部不改断言直接通过 + 新增 `resources/list`、`resources/read`、`_meta.ui.resourceUri` 协议单测通过；
  - [x] 微视图 HTML 离线检查：不含任何 `http://` / `https://` 外部脚本或字体引用，总大小合理；
  - [x] 全仓门禁全绿：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`web/` `typecheck + test + build`；
  - [x] `Cargo.lock` 与 `Cargo.toml` 无 Bevy 残留；`codegraph_viz_web_bg.wasm` 体积 `< 500 KB`；
  - [x] 实仓回归验收：分别在 `codegraph` 自举仓与千级文件大仓实测全部 5 视图 + 2 叠加层，无毛线球、无卡死、所有 `file:line` 可核实。
