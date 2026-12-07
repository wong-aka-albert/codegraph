# codegraph 第三阶段业务升维设计计划

> 状态：待实施（架构、分批节奏与 3B 事件提取 4 项边界决策已锁定）
> 范围：新增 **视图 10：业务域聚类与逻辑反射图（`Reflexion`）**、**视图 11：异步事件流图（`Events`）**、**D2 / Mermaid / LikeC4 导出器与 Markdown 围栏同步**，同步扩展 CLI（`arch check`/`arch init`/`export`）、HTTP Bridge、WASM 与 MCP 工具 #17–#19
> 实施节奏：拆分为 **Phase 3A（业务域聚类 + 逻辑反射治理）**、**Phase 3B（异步事件流图）**、**Phase 3C（三格式导出 + 文档同步闭环）** 三批独立落地与验收；「DSM 万级文件后端协议瘦身与层级可展开」列为独立并行专项，不阻塞 3A–3C 主线

---

## 进度总览

| 阶段 | 步骤 | 核心内容 | 状态 |
|---|---|---|---|
| Phase 3A | Step 1 | `crates/codegraph-core/src/view/cluster.rs`：纯 Rust 无依赖确定性加权 Leiden 算法、内聚/耦合度量与目录错位诊断 | 待实施 |
| Phase 3A | Step 2 | `crates/codegraph-core/src/view/reflexion.rs`：`ArchSpec` 纯数据模型、无依赖确定性路径 glob 匹配、`Convergent`/`Divergent`/`Absent`/`Unmapped` 四态反射与 `arch init` 草案生成 | 待实施 |
| Phase 3A | Step 3 | 宿主接入：Bridge `/api/view/cluster` & `/api/view/reflexion`（读取工作区 `codegraph.arch.toml`）、WASM `cluster()`/`reflexion()`、MCP #17 `query_architecture_check`、CLI `codegraph arch check` / `arch init` | 待实施 |
| Phase 3A | Step 4 | Web 视图 10 `ReflexionView.tsx`（聚类 / 反射双模式 + 一键导出 `codegraph.arch.toml` 草案 + 右栏违规 `file:line` 跳转）及 **3A 阶段验收**（含本仓自举 `codegraph.arch.toml` 守护 crate 边界） | 待实施 |
| Phase 3B | Step 5 | `codegraph-core` 模型扩展：`NodeKind::EventChannel`、`Relation::PublishesEvent`/`SubscribesEvent`、`EXTRACTOR_VERSION` 9 → 10、跨语言 `event:` 规范链接与占位物化、`audit.rs` 核对口径 | 待实施 |
| Phase 3B | Step 6 | `crates/codegraph-artifacts` 新增 `EventExtractor`：AsyncAPI JSON、Kafka/RabbitMQ/NATS/Redis、Spring/显式 `*bus` 事件总线及同文件顶层字面量常量 1 跳折叠 | 待实施 |
| Phase 3B | Step 7 | 核心 `events.rs`（`Connected`/`Unconsumed`/`OrphanConsumer`）+ Bridge `/api/view/events` + WASM `events()` + MCP #18 `query_events` + Web 视图 11 `EventsView.tsx` 与 **3B 阶段验收** | 待实施 |
| Phase 3C | Step 8 | `crates/codegraph-core/src/export/`（`mermaid.rs` / `d2.rs` / `likec4.rs`）：纯 Rust 无依赖覆盖全部 11 视图核心投影，含统一 ID 映射与 DSL 转义 | 待实施 |
| Phase 3C | Step 9 | CLI `codegraph export` & `--sync <doc.md> [--check]`、Bridge `/api/export`、WASM `export_diagram()`、MCP #19 `export_diagram`、Web 工具栏「导出 ▾」 | 待实施 |
| Phase 3C | Step 10 | 同步 [docs/design.md](design.md) / [docs/protocol.md](protocol.md) / [README.md](../README.md)、全仓黄金快照与端到端回归及 **3C 终验收** | 待实施 |

---

## 1. 目标定位、依赖拓扑与实码基线对账

### 1.1 解决的业务升维痛点

前两阶段已跑通 9 个视图（函数/类型/HTTP-RPC-MCP 契约/数据库表），但在中大型工程的**架构治理、异步通信与文档联动**上仍缺三块核心能力：

1. **物理目录 ≠ 逻辑业务域，且缺乏自动化架构红线**：[arch.rs](../crates/codegraph-core/src/view/arch.rs) 只能按物理目录/crate 聚合，既无法客观识别“哪些文件在代码耦合上真正构成一个内聚业务域”、“哪些文件放错了物理目录”，也无法把团队定义的分层与跨边界规则写进仓库并接入 CI 守护（Divergent 越界即拦截）。
2. **异步消息与具名事件总线断链**：Kafka / RabbitMQ / NATS / Redis Pub-Sub 与业务事件总线在 AST 上完全断开，修改事件体或消费逻辑时，[query.rs](../crates/codegraph-core/src/query.rs) 的 `impact` 与 `trace_paths` 无法穿透消息通道看到下游消费者。
3. **图表成果与工程文档割裂**：工作台里的九视图结论无法一键输出为可入库、可 `git diff` 的 Mermaid / D2 / LikeC4 架构代码，也无法在代码演进后自动同步或校验 `README.md` / `docs/*.md` 中的内嵌架构图是否过期。

### 1.2 Crate 依赖拓扑与零增重约束

严格遵守 [AGENTS.md](../AGENTS.md) §3 向下依赖纪律：

```text
                codegraph-cli ──────────────────────────┐
                      │                                 ▼
                codegraph-mcp ──► codegraph-core ◄── codegraph-artifacts
                      ▲           (cluster / reflexion    (contracts + data
                      │            / events / export)      + 新增 events)
                      │                 ▲
                      │                 ├── codegraph-rust / codegraph-langs
                      │                 ├── codegraph-viz-server (读 codegraph.arch.toml)
                      └─────────────────┴── codegraph-viz-web (default-features = false，
                                                               零 fs / 零 toml / 零 sqlparser)
```

- **`codegraph-core` 保持纯计算、无重依赖**：Leiden 聚类、四态反射、异步事件视图与 Mermaid/D2/LikeC4 导出器**全部用纯 Rust 标准库实现**，不引入 `petgraph`、`globset`、`regex` 或模板引擎；
- **TOML 解析隔离在 `fs` 特性与宿主 crate**：`reflexion.rs` 对外只接收纯结构体 `ArchSpec`（支持 `serde::Deserialize`）。解析 `codegraph.arch.toml` 所需的 `toml` crate（MIT/Apache-2.0）仅在 `fs` 特性或 `codegraph-cli`/`codegraph-mcp`/`codegraph-viz-server` 中引入，**严禁进入 `codegraph-viz-web` 依赖树**（TOML 只属于宿主层；包体大小只观测、不设门禁）；
- **`EventExtractor` 归入 `codegraph-artifacts`**：与 `ContractExtractor`/`DataExtractor` 共用 `mask::mask`、字面量扫描工具与 `ArtifactRegistry`，通过统一的 `codegraph_artifacts::registry()` 暴露给 CLI/MCP；
- **与 DSM 万级文件专项解耦**：DSM 后端协议瘦身（去内联 `sample_callsites` + 点击走 `/api/view/contributing` 懒加载 + 放开 `2,000` 截断上限）及层级可展开不参与 3A–3C 主线；其中层级展开还可直接复用 3A 产出的逻辑业务域分组。

### 1.3 实码基线对账

| 维度 | 第二阶段结束后实码基线 | 第三阶段改造要点 |
|---|---|---|
| **1. 节点与关系枚举** | [graph.rs](../crates/codegraph-core/src/graph.rs) 含 15 种 `NodeKind`（含 `ApiEndpoint`/`DbTable`）、14 种 `Relation`（含 5 种跨边界关系） | 新增 `NodeKind::EventChannel` 与 2 种事件关系 `PublishesEvent` / `SubscribesEvent`；均纳入 `FilterOptions::default()` 与 `DEFAULT_IMPACT_RELATIONS` |
| **2. 增量与版本口径** | [manifest.rs](../crates/codegraph-core/src/manifest.rs) 当前 `EXTRACTOR_VERSION = 9`；[extract.rs](../crates/codegraph-core/src/extract.rs) 含 `ArtifactFileKind`（`Sql`/`Proto`/`OpenApiJson`/`Prisma`） | `EXTRACTOR_VERSION` 升至 `10`；`ArtifactFileKind` 新增 `AsyncApiJson`；`EventExtractor` 注册进 `codegraph_artifacts::registry()` 触发旧缓存全量重建 |
| **3. 链接与位置审计** | [link.rs](../crates/codegraph-core/src/link.rs) 支持 `endpoint:`/`table:` 跨语言链接与确定性占位物化；[audit.rs](../crates/codegraph-core/src/audit.rs) 支持契约/表位置核对 | 链接阶段扩展识别 `event:` 规范 ID（跳过语言隔离限制并物化缺省 `EventChannel`）；`audit.rs::locate()` 增加事件 topic 字面量核对，保持 `verify` 100.0% |
| **4. 视图与导航承载** | `ViewKind` 含 9 个视图；[navCategories.ts](../web/src/state/navCategories.ts) 为 3 大类 Split 按钮 + 锚定浮层（44px 顶栏零折行） | `ViewKind` 扩至 11 视图：`Reflexion` 归入 `模块结构` 浮层，`Events` 归入 `调用流转` 浮层；**顶栏高度保持 44px 不变**，旧 `#v=...` URL 100% 兼容 |
| **5. 宿主能力与体积** | Bridge 16 类 API、MCP 16 工具；[crates/codegraph-viz-web/Cargo.toml](../crates/codegraph-viz-web/Cargo.toml) 以 `default-features = false` 编出 ~425 KB WASM | Bridge 增至 21 个只读路由；MCP 扩至 19 工具（`#17 query_architecture_check`、`#18 query_events`、`#19 export_diagram`）；WASM 补齐 `cluster()`/`events()`/`export_diagram()`，体积只观测 |

---

## 2. Phase 3A 详细设计：业务域聚类与逻辑反射图（视图 10 `reflexion`）

### 2.1 确定性加权 Leiden 聚类（`crates/codegraph-core/src/view/cluster.rs`）

违背硬约束 #4（确定性）的随机社区算法一律不采用。选择在 `codegraph-core` 中以约 250 行纯 Rust 实现**确定性加权 Leiden**：

1. **图投影与防偏权重**：
   - 以通过 `FilterOptions` 的文件节点（`NodeKind::File`）为点集，复用 [arch.rs](../crates/codegraph-core/src/view/arch.rs) 的 `dependency_links(graph, filters)` 折叠为无向加权边（聚合双向依赖与跨边界契约/表共写边）；
   - 边权公式：$w(u, v) = \sum_{d \in \{u\to v, v\to u\}} (1 + \ln(1 + \text{ref\_count}(d)))$，防止单个 `mod.rs` 或生成文件的海量 `import` 吞并相邻领域；
   - 分辨率参数 `resolution`（$\gamma \in [0.4, 2.5]$，默认 `1.0`）直接可调，用于控制发现粗粒度大域还是细粒度子域。
2. **三步确定性执行流水线**：
   - **Local Moving**：节点始终按 `NodeId` 字典序遍历；计算将节点移入邻接社区的模块度增量 $\Delta Q(\gamma)$，**平局（$|\Delta Q_a - \Delta Q_b| < 10^{-12}$）严格按目标社区最小字典序成员 ID 裁决**；
   - **Refinement（Leiden 核心）**：仅在同一粗社区内部重新做连通性检验与局部细分合并，保证产出的每个聚类在依赖图上连通，消除 Louvain 经典的“不连通伪社区”；
   - **Aggregation & 预算护栏**：折叠超节点并迭代至收敛或达到上限 `max_iterations = 20`，零权重/孤立文件收敛为单独候选集并由 `hide_isolated` 控制显隐。
3. **可解释输出与「物理目录错位」诊断（绝不用 LLM 编造名字）**：
   - **`auto_label`**：统计聚类内部出现频次最高的业务目录段（跳过 `src`/`lib`/`crates` 等泛化段）+ 度中心性最高的文件短名（如 `crates/codegraph-artifacts · sql/routes`），完全可预测、可复现；
   - **`cohesion` 与 `coupling`**：内部权重占比与跨聚类边数；
   - **`dominant_group`**：占聚类内文件数最多的 `group_of(file)`；
   - **`misplaced_files`**：若文件满足「物理分组 `group_of(f) != dominant_group` 且连向当前聚类的边权严格大于连向自身物理分组其他文件的边权」，即标记为错位候选，并附带真实外部调用位置（`file:line`）供人工核实重构。

### 2.2 `codegraph.arch.toml` 规范与无依赖路径匹配

支持在工作区根目录可选配置 `codegraph.arch.toml`（单文件只读解析；无配置时视图自动停留在「业务域聚类」模式，不报错、不造假规则）：

```toml
version = 1
# allowlist: 仅允许 [[allow]] 声明过的跨模块依赖（默认推荐，适合严格架构守护）
# denylist: 默认放行，仅命中 [[forbid]] 时判违规
mode = "allowlist"

[[modules]]
id = "core"
label = "核心图引擎"
include = ["crates/codegraph-core/**"]
exclude = ["**/tests/**", "**/tests.rs"]

[[modules]]
id = "artifacts"
label = "非 AST 制品提取"
include = ["crates/codegraph-artifacts/**"]

[[modules]]
id = "viz_server"
label = "只读 HTTP Bridge"
include = ["crates/codegraph-viz-server/**"]

[[modules]]
id = "web"
label = "React 工作台"
include = ["web/src/**"]

[[allow]]
from = "web"
to = "viz_server"
# relations 省略代表允许该方向全部关系；填写时只放行指定关系（含 calls_endpoint / writes_table 等）
relations = ["calls_endpoint"]

[[allow]]
from = "viz_server"
to = "core"

[[forbid]]
from = "core"
to = "*"
reason = "codegraph-core 不得依赖任何宿主、语言解析器或制品提取器"
```

- **核心层无依赖 Glob 匹配器**：在 `reflexion.rs` 内置约 60 行纯 Rust 段级路径匹配器（支持 `**` 跨零或多级目录、`*` 单段通配、`?` 单字符），不引入 `globset` 或 `regex`；
- **模块归属确定性规则**：按 `[[modules]]` 声明顺序（先精确后通用，或最先匹配原则并标注重叠警告 `overlapping_modules`）将工作区文件映射到逻辑模块；先检查 `exclude` 再检查 `include`。

### 2.3 四态反射引擎（`crates/codegraph-core/src/view/reflexion.rs`）

复用 `dependency_links(graph, filters)`（包含源码直连与跨边界 HTTP/事件/表边），把每条跨逻辑模块依赖对照 `ArchSpec` 归入经典四态：

| 状态 | 含义 | 判定逻辑与证据 |
|---|---|---|
| **`Convergent`（一致，绿）** | 设计意图与实际代码一致 | 未命中 `[[forbid]]`，且（处于 `denylist` 或匹配至少一条满足关系过滤的 `[[allow]]` 边） |
| **`Divergent`（违规越界，红）** | 存在架构违规（重点告警） | 命中 `[[forbid]]`（含特定 `relations`，例如禁止某业务模块直接 `writes_table` 写外部核心表），或在 `allowlist` 模式下存在未声明的真实依赖；**每条附带聚合计数与真实源码 `file:line` 调用证据** |
| **`Absent`（缺失/文档过期，灰虚线）** | 规则允许了但代码里并不存在 | `[[allow]]` 中的 `(from, to)` 在当前图过滤口径下没有任何真实边 |
| **`Unmapped`（未归档，黄）** | 新代码逃逸架构治理范围 | 通过过滤但未命中任何 `[[modules]]` 的文件列表（含 `file_count` 与样例文件） |

- **`codegraph arch init`**：读取当前图并基于 Leiden 聚类自动生成一份带注释的 `codegraph.arch.toml` 草案（包含 `[[modules]]` 与基于当前已有健康跨组边推导的初始 `[[allow]]`），让团队 1 分钟完成冷启动。

### 2.4 Web 视图 10 与多端暴露

- **Web 视图 10（`ReflexionView.tsx`）**：
  - 双模式切换（与 `DataModelView` 一致放置于画布工具栏；参数/过滤全收归左栏 `LeftSidebar`）：
    1. **`业务域聚类`（默认开箱即用）**：展示 Leiden 自动聚合出的逻辑域复合容器、`cohesion` 内聚度与「⚠ 目录错位文件」角标，支持调节分辨率 `γ` 与最小域文件数，工具栏提供「生成 `codegraph.arch.toml` 草案」按钮；
    2. **`逻辑反射`（需工作区存在 `codegraph.arch.toml`）**：若无配置展示诚实空态并提示执行 `codegraph arch init`；有配置时展示逻辑模块分层图及四态连线（红实线=违规越界、绿=一致、灰虚线=文档过期），底部/侧栏展示 `Unmapped` 未归档文件数，点击任意红边直接进入 `RightInspector` 定位越界调用的精确 `file:line`。
- **CLI**：
  - `codegraph arch check [--config codegraph.arch.toml] [--fail-on-unmapped] [--json]`：存在 `Divergent`（或开启 `--fail-on-unmapped` 且存在 `Unmapped`）时返回非 0 退出码，可直接作为 CI 红线；
  - `codegraph arch init [--out codegraph.arch.toml] [--resolution 1.0]`：导出推荐规则草案。
- **Bridge / WASM / MCP**：
  - Bridge：`GET /api/view/cluster?resolution=1.0&hide_isolated=1`、`GET /api/view/reflexion`（由 `codegraph-viz-server` 在工作区根读取 `codegraph.arch.toml` 传入 core，只读且若无文件返回明确状态而非 500）；
  - WASM：`VizEngine::cluster(options_json)`、`VizEngine::reflexion(spec_json, options_json)`（WASM 无磁盘访问，由宿主 `codegraph arch spec --out archspec.json` 提供 JSON，或前端粘贴 `codegraph.arch.toml` 文本后由 TS 侧子集解析转成 JSON）；
  - MCP **#17 `query_architecture_check`**：支持 `mode: "cluster" | "reflexion"`、`resolution`、`violations_only`、`limit`，返回汇总统计、违规边明细（含 `file:line`、`reason`）及错位文件清单。

---

## 3. Phase 3B 详细设计：异步事件流图（视图 11 `events`）

### 3.1 共享规范中间节点与四项已锁定边界决策

1. **新增 `NodeKind::EventChannel`（`"event_channel"`）**：语言无关（`language: None`），ID 协议严格遵循 **`event:<broker>:<canonical_topic>`**。
2. **新增 2 种单向贯通 `Relation`**：
   - **`PublishesEvent`**（`"publishes_event"`）：`ProducerFn/File --[publishes_event]--> EventChannel`（携带 `file:line`）；
   - **`SubscribesEvent`**（`"subscribes_event"`）：`EventChannel --[subscribes_event]--> ConsumerFn/File`（携带 `file:line`）；
   - 两条边方向串联为 `Producer -> EventChannel -> Consumer`，全部纳入 `FilterOptions::default().relations` 与 `DEFAULT_IMPACT_RELATIONS`，确保 `trace_paths`、`impact`、`architecture_view`、`reflexion` 与 `dsm` 自动打通异步消息链路。
3. **四项已锁定的事件提取边界规则**：
   - **决策 1（首批覆盖范围 — 第一梯队）**：
     - 独立制品：**AsyncAPI JSON**（严格白名单 `asyncapi*.json` / `*.asyncapi.json`，读取 `channels.<topic>.publish/subscribe` 产出权威 `EventChannel`）；
     - 跨进程队列：**Kafka**（Rust `rdkafka` `FutureRecord::to` / `subscribe`、JS/TS `kafkajs` `producer.send` / `consumer.subscribe`、Python `confluent_kafka` / `aiokafka`、Go `sarama` / `kafka-go`、Java Spring `KafkaTemplate.send` / `@KafkaListener`）、**RabbitMQ (AMQP)** / **NATS** / **Redis Pub-Sub**（显式 `publish`/`subscribe`/`queue_bind`/`@RabbitListener`）；AWS SQS/SNS、Pulsar、RocketMQ 暂留扩展点。
   - **决策 2（进程内事件总线 — 保守纳入、严防 UI 噪声）**：
     - 只识别**强语义业务事件锚点**：Java Spring `@EventListener` / `ApplicationEventPublisher.publishEvent`、以及接收者名称显式包含 `bus` / `eventBus` / `event_bus` / `broker` / `pubsub`（不区分大小写）的 `.emit` / `.publish` / `.on` / `.subscribe` 调用；
     - 硬性排除裸 `.on(...)`/`.emit(...)` 以及常见 DOM / Node 流 / 前端 UI 保留事件名黑名单（`click`、`change`、`input`、`submit`、`focus`、`blur`、`keydown`、`keyup`、`resize`、`scroll`、`load`、`unload`、`data`、`end`、`error`、`close`、`open`、`message`、`drain`、`finish`、`pipe` 等），**宁可漏边、绝不误报 UI 回调**。
   - **决策 3（协议家族归一，禁止带入 SDK 名）**：
     - `<broker>` 段只允许归一到协议家族 **`kafka` | `amqp` | `nats` | `redis` | `bus`**；
     - `<canonical_topic>` 去引号空白并转小写，允许字母数字与 `.` / `_` / `-` / `:`（如 Rust `rdkafka` 与 TS `kafkajs` 同时操作 `"order.created"`，两边精确汇合到同一个 `event:kafka:order.created`）；AMQP exchange+routing key 与 Redis channel 同理规范化，通配模式（如 `*`/`#`）仅在静态字面量存在时按原字面串归一或标注模式特征，含 `${...}`/`format!` 等动态拼接一律丢弃。
   - **决策 4（同文件顶层字面量常量 1 跳折叠）**：
     - 单文件内提取形如 `const ORDER_TOPIC: &str = "order.created";`、`export const ORDER_TOPIC = "order.created"`、`ORDER_TOPIC = "order.created"`、`final String ORDER_TOPIC = "order.created"` 的**纯字符串字面量顶层/类级常量表**；当 `.send(ORDER_TOPIC)` / `.subscribe(ORDER_TOPIC)` 参数为同文件已登记的常量标识符时自动折叠为字面量值（带行号为调用处行号）；
     - 跨文件常量、函数参数传入、环境变量 `env::var`、成员属性表达式、字符串拼接一律保守跳过，绝不猜测。

### 3.2 增量物化、链接与精度审计口径

- **权威定义与占位物化（[link.rs](../crates/codegraph-core/src/link.rs)）**：
  - 只有 `asyncapi*.json` / `*.asyncapi.json` 在单文件抽取阶段直接产出权威 `EventChannel` 节点；
  - 源码中的发布方/消费方一律发出 `UnresolvedRef { src, relation: PublishesEvent | SubscribesEvent, name: "event:...", file, line }`；
  - 链接阶段扫描跨语言 `event:` 引用，若图内已有权威节点则直接连 `Inferred` 边；若不存在则确定性物化占位 `EventChannel` 节点（优先锚定字典序首个发布方 `file:line`，无发布方才锚定首个消费方，避免未改动文件的增量复用互相覆盖）。
- **位置审计（[audit.rs](../crates/codegraph-core/src/audit.rs)）**：
  - `EXTRACTOR_VERSION` 从 `9` 升至 `10`；
  - `audit.rs::locate()` 对 `PublishesEvent`/`SubscribesEvent` 支持在 `edge.file:line` 周围 1–2 行逻辑调用范围内核对 topic 字符串或**该行引用的同文件常量名**，确保常量 1 跳折叠后的边同样通过 `codegraph verify` 100.0% 身份与位置审计。

### 3.3 核心投影 `events.rs`、Web 视图 11 与三端暴露

- **健康态枚举（`EventChannelHealth`，与 `ContractsView` 完全同构）**：
  - `Connected`：至少 1 个发布方且至少 1 个消费方；
  - `Unconsumed`：只有发布方、无消费方（潜在废弃事件/缺订阅者）；
  - `OrphanConsumer`：只有消费方、无发布方（外部上游事件或遗留死订阅）。
- **核心投影（`crates/codegraph-core/src/view/events.rs`）**：
  - 支持按 `brokers`（`kafka`/`amqp`/`nats`/`redis`/`bus`）、`health`、`scope`、`topic_prefix`、`limit`（10..=200，默认 100）过滤；先汇总后截断并输出 `summary`、`publishers`、`channels`、`consumers`、`edges`（附 `hints` 说明）。
- **Web 视图 11（`EventsView.tsx`）**：
  - 三段式 ELK 水平流：左列「发布方模块容器」→ 中列「事件通道总线（显示协议标签、topic 名、发布/消费计数与健康态角标）」→ 右列「消费方模块容器」；
  - 无异步事件的工作区呈现诚实空态（列出支持的 AsyncAPI / Kafka / AMQP / NATS / Redis / 显式事件总线来源，不渲染空画布）；
  - 上下文联动：选中通道可点击「Blast Radius」对事件节点跑真实 `impact`（直击所有消费函数与下游链路）；选中右侧消费方函数可点击「展开执行流 →」跳转 `FlowView`。
- **Bridge / WASM / MCP**：
  - Bridge：`GET /api/view/events?brokers=...&health=...&scope=...&topic_prefix=...&limit=100`；
  - WASM：`VizEngine::events(options_json)`；
  - MCP **#18 `query_events`**：按 `broker`/`health`/`topic_prefix`/`scope`/`limit` 查询，返回生产-通道-消费完整邻域与精确 `file:line`。

---

## 4. Phase 3C 详细设计：D2 / Mermaid / LikeC4 导出器与文档同步闭环

### 4.1 架构设计：`crates/codegraph-core/src/export/`

导出器位于 `codegraph-core`，**直接消费各视图已有纯计算投影输出**（不重复实现任何图过滤/排序/SCC/折叠逻辑），以零新增依赖的确定性文本格式化产出 3 种主流工程图 DSL：

| 模块 | 职责 |
|---|---|
| `export/mod.rs` | `ExportFormat`（`Mermaid`/`D2`/`Likec4`）、`ExportScope`/`ExportRequest`、确定性安全 ID 分配器（`n_0`.. 或去特殊字符+碰撞序号）、DSL 标签转义、预算保护与头部元数据注释 |
| `export/mermaid.rs` | 覆盖全部视图：`ArchitectureView` / `ReflexionView` → `flowchart TB/LR` + `subgraph`；`EntryFlowView` → `sequenceDiagram`（含 `participant`/`alt` 分支与跨泳道调用注释）；`DomainModelView` → `classDiagram`；`ContractsView`/`EventsView` → 3 列 `subgraph` 水平流；`DataModelView`（ERD）→ `erDiagram` |
| `export/d2.rs` | 全视图嵌套容器、`style.stroke-dash` 虚线跨边界样式、RED 告警边框（`Divergent` / `SharedWrite` / `DanglingClient` / `Unconsumed`）、`shape: sequence_diagram` / `shape: class` / `shape: sql_table` |
| `export/likec4.rs` | 输出合法 `.c4` `specification { ... } model { ... } views { ... }`（定义 `module`/`service`/`api`/`database`/`event` 元素类型与分层关系，适合团队 C4 文档站点直接渲染） |

**确定性与安全规则**：
- **字面量完全确定性**：所有遍历顺序复用核心视图的有序 Vec，保证同一图两次导出结果**逐字节一致**；
- **防语法破坏转义**：统一处理路径斜杠、Rust 泛型 `Vec<T>`、HTTP `/api/{param}`、`"`、`;`、`#` 等字符；严禁把未转义用户输入拼入 DSL 结构边界；
- **出口预算**：支持 `max_nodes`（默认随视图预算，导出上限不超过 `300` 节点 / `800` 边），超限在文件首行注释标明 `TRUNCATED: showing N/M`，避免生成上万行渲染崩溃的巨型图。

### 4.2 Markdown 围栏同步与三端入口

1. **CLI 导出与文档同步闭环**：
   - `codegraph export --view <kind> --format mermaid|d2|likec4 [--graph ...] [--out <file>] [视图参数如 --scope / --focus / --mode / --reduce]`；
   - `codegraph export --sync <doc.md> [--check]`：扫描 Markdown 中的声明式注释围栏：
     ```markdown
     <!-- codegraph:start view=architecture format=mermaid reduce=true -->
     ```mermaid
     flowchart TB
       ...
     ```
     <!-- codegraph:end -->
     ```
     - **默认写模式**：从当前图重新计算对应视图并原子替换 `start` 与 `end` 之间的代码块（带格式围栏，如 ```` ```mermaid ```` / ```` ```d2 ```` / ```` ```likec4 ````，其余手工正文原样保留）；若遇到未闭合/嵌套错乱或含 `..` 路径逃逸参数立即报错退出，绝不静默改坏文档；
     - **`--check` 校验模式**：不写文件，比对生成块与原块是否完全一致；存在任一过期围栏即输出差异文件及围栏位置并返回 **非 0 退出码**（直接作为 CI 文档防过期门禁）。
2. **HTTP Bridge & WASM**：
   - Bridge：`GET /api/export?view=...&format=mermaid|d2|likec4&...`（只读返回 `{ content, format, view, truncated, hints }`，不写磁盘）；
   - WASM：`VizEngine::export_diagram(request_json)`（纯内存直接可用，兼容前端离线/单文件模式）。
3. **MCP 工具 #19 `export_diagram`**：
   - 供 coding agent 在写设计文档/PR 总结时一键拉取最新架构图文本，受预算限制，返回 `{ format, view, dsl, truncated, hints }`。
4. **Web 工作台**：
   - 在顶部工具栏右侧或视图工具栏新增轻量「导出 ▾」（选择 `Mermaid` / `D2` / `LikeC4` 复制到剪贴板或下载 `.mmd`/`.d2`/`.c4`），只读零弹窗干扰；并支持直接复制含参数注释的 Markdown 同步围栏。

---

## 5. 顶栏整合与分步实施路径

### 5.1 顶栏导航整合（Zero-Chrome-Growth）

复用第二阶段已落地的 3 大类 Split 按钮与 `CategoryMenu` 锚定浮层（[navCategories.ts](../web/src/state/navCategories.ts)），**顶栏仍维持 44px 单行**：

| 大类 | 子视图列表（扩展后共 11 个视图） | 说明 |
|---|---|---|
| **模块结构** | `分层架构` / `DSM` / `Treemap` / **`域聚类与反射`** (`reflexion`) | 聚类发现真实业务域 + TOML 规则四态校验 |
| **调用流转** | `执行流` / `蝴蝶流` / `路径追踪` / **`事件流`** (`events`) | 异步消息与事件总线的生产-消费调用链 |
| **领域与契约** | `领域模型` / `接口契约` / `数据模型` | 维持第二阶段完整交付结构不变 |

### 5.2 分步实施清单（3A → 3B → 3C）

- **Phase 3A（Step 1 → Step 4）**：
  1. `crates/codegraph-core/src/view/cluster.rs`（确定性 Leiden、内聚/耦合度量、错位文件诊断与单测）；
  2. `crates/codegraph-core/src/view/reflexion.rs`（`ArchSpec`、无依赖 glob 匹配、四态反射、`arch init` 草案生成、测试覆盖 `Convergent`/`Divergent`/`Absent`/`Unmapped` 及跨边界 table/endpoint 违规）；
  3. 接入 [view/mod.rs](../crates/codegraph-core/src/view/mod.rs)（`ViewKind::Reflexion`）、`codegraph-cli`（接入 `toml` crate 实现 `arch check`/`arch init`）、`codegraph-viz-server`（`/api/view/cluster` & `/api/view/reflexion`）、`codegraph-viz-web`（`cluster()`/`reflexion()`）、`codegraph-mcp`（#17 `query_architecture_check`）；
  4. 新增 `web/src/views/ReflexionView.tsx` 与导航登记，**为本仓库根目录编写 `codegraph.arch.toml` 自举守护 [AGENTS.md](../AGENTS.md) §3 依赖边界**，执行 3A 验收。
- **Phase 3B（Step 5 → Step 7）**：
  5. 扩展 [graph.rs](../crates/codegraph-core/src/graph.rs)（`NodeKind::EventChannel`、`Relation::PublishesEvent`/`SubscribesEvent`）、[manifest.rs](../crates/codegraph-core/src/manifest.rs)（`EXTRACTOR_VERSION = 10`）、[extract.rs](../crates/codegraph-core/src/extract.rs)（`ArtifactFileKind::AsyncApiJson`、`event_channel_id`/`event_label_from_id`）、[link.rs](../crates/codegraph-core/src/link.rs)、[query.rs](../crates/codegraph-core/src/query.rs) 与 [audit.rs](../crates/codegraph-core/src/audit.rs)；
  6. `crates/codegraph-artifacts/src/events.rs` + `asyncapi.rs`（实现锁定 4 项规则的保守事件提取，附带 DOM 事件噪声排除与同文件常量 1 跳测试夹具），注册入 `codegraph_artifacts::registry()`；
  7. `crates/codegraph-core/src/view/events.rs` + Bridge `/api/view/events` + WASM `events()` + MCP #18 `query_events` + Web `EventsView.tsx`（含「展开执行流 →」与「Blast Radius」联动），执行 3B 验收。
- **Phase 3C（Step 8 → Step 10）**：
  8. `crates/codegraph-core/src/export/{mod,mermaid,d2,likec4}.rs` 与全视图黄金快照单测；
  9. `codegraph-cli`（`export` 与 `--sync` / `--check`）、Bridge `/api/export`、WASM `export_diagram`、MCP #19 `export_diagram`、Web 工具栏「导出 ▾」；
  10. 更新 [docs/design.md](design.md)、[docs/protocol.md](protocol.md)、[README.md](../README.md)，运行全量门禁与 3C 终验收。

---

## 6. 硬约束规范与核心避坑点清单

### 6.1 硬约束红线
1. **依赖隔离与 WASM 体积**：`toml` 严禁进入 `codegraph-viz-web`；`sqlparser` 继续只允许出现在 `codegraph-artifacts`；`codegraph-viz-web` 仍保持 `default-features = false`、零 `fs`/时钟；包体只观测不设门禁。
2. **源码安全**：全仓 `#![forbid(unsafe_code)]`，库层零 `unwrap()`/`expect()`，核心与制品层零打印；所有视图与导出排序完全确定性。
3. **不越权修改工作区**：Web/MCP/Bridge 全程只读，即使导出与 `arch init` 也只在显式 CLI 命令写用户指定文件，且统一使用临时文件原子写入（防 `..`/符号链接逃逸）。
4. **公开仓库卫生规范**：严禁在源码、注释、文档、测试夹具与提交日志出现任何私有参考仓库名/路径或本机绝对路径（[AGENTS.md](../AGENTS.md) §7）。

### 6.2 核心避坑清单

| 编号 | 陷阱 | 后果 | 规避策略 |
|---|---|---|---|
| **1** | **Leiden 扫描/破平依赖 `HashMap`** | 同一份代码两次聚类模块边界、自动名称跳变，CI 与导出 `git diff` 抖动 | 节点遍历与邻接表一律使用 `OrderedMap`/`BTreeMap`；模块度平局严格按最小目标 `NodeId` 破平 |
| **2** | **无 `codegraph.arch.toml` 时反射视图报错空白** | 大多数首次试用仓库没有配置文件，直接打开视图 10 会看到死屏 | 未检测到 `codegraph.arch.toml` 时自动进入零配置「业务域聚类」视图，并提供一键 `arch init` 草案 |
| **3** | **误抓 `.on("click")` / `.emit("input")` 等 UI 事件** | 前端代码生成海量假 `EventChannel`，污染 `EventsView` 与 `impact` | 只认显式 `bus`/`eventBus`/`broker`/`pubsub` 接收者或 `@EventListener`，叠加保留 UI/流事件黑名单，动态拼接全弃 |
| **4** | **同文件 topic 常量漏抓或过度跨文件猜测** | 只认字面量会让真实 Kafka 代码大量漏检；跨文件猜同名常量又制造假边 | 严格限定**单文件顶层字面量常量 1 跳折叠**；`audit.rs::locate()` 兼容在调用行附近核对常量标识符 |
| **5** | **DSL 特殊字符未转义或无预算导出** | 路径 `/api/{id}`、泛型 `Result<T, E>` 破坏 Mermaid/D2 语法；大仓库导出卡死浏览器 | `export/mod.rs` 统一分配安全 ID + 标签转义 + 严格节点/边预算截断提示 |
| **6** | **Markdown `--sync` 意外覆写人工文档** | 未闭合围栏或正则贪婪匹配误删正文 | 状态机严格成对匹配 `<!-- codegraph:start ... -->` / `<!-- codegraph:end -->`，解析异常直接失败退出不写盘 |

---

## 7. 分阶段检出条件（验收标准）

### 7.1 Phase 3A 检出条件
1. `cargo fmt`、`clippy -D warnings`、`cargo test --workspace`、`wasm32` 检查、`web/` `npm test` & 双构建全部通过；`cargo tree -p codegraph-viz-web` 确认无 `toml` / `sqlparser` / `codegraph-artifacts`。
2. **聚类确定性与自举规则守护**：
   - 对同一份图连续两次运行 `cluster` 与 `arch init`，JSON/TOML 输出逐字节相同；
   - 在本仓放置自举 `codegraph.arch.toml`（映射 `AGENTS.md` §3 的 crate 依赖方向）跑 `codegraph arch check` 返回 exit 0（0 误报）；人为临时加一条违禁引用或跨组写入，立即精确检出 `Divergent` + `file:line` 并返回非 0；
   - 浏览器 1440×900 打开 `ReflexionView`（亮/暗双主题）：零配置聚合与四态反射视图交互流畅，0 console error、0 failed request；44px 顶栏零折行。

### 7.2 Phase 3B 检出条件
1. **跨语言异步事件夹具端到端**：构造含 AsyncAPI JSON、Rust `rdkafka`、TS `kafkajs`（含同文件常量 `const TOPIC = "..."` 与干扰项 `button.on("click")`）、Python/Go/Spring 事件及显式 `EventBus` 的集成夹具；
2. `codegraph verify` 对夹具的位置精度与身份可解释率保持 **`100.0%`**，**0 条 DOM/UI 假事件混入**；
3. `impact` / `trace_paths` 能够从发布函数穿透 `EventChannel` 精确命中跨语言消费函数；`EventsView` 与 MCP `query_events` 准确区分 `Connected`/`Unconsumed`/`OrphanConsumer`。

### 7.3 Phase 3C 检出条件
1. 全部 11 个视图核心投影（含 `Architecture`、`EntryFlow` 时序、`DomainModel` 类图、`Contracts`、`DataModel` ERD & 所有权、`Reflexion`、`Events`）均有 `Mermaid` / `D2` / `LikeC4` 确定性快照测试，且特殊字符（泛型/路径参数/中文）均安全转义；
2. `codegraph export --sync <doc.md>` 能原位原子更新围栏且不碰正文，再跑 `codegraph export --sync <doc.md> --check` 返回 exit 0，篡改代码块后 `--check` 返回非 0；
3. MCP #17–#19 与 Web 一键导出在浏览器/CLI/离线 WASM 实测可用（`reflexion` 导出需宿主 TOML），全仓门禁全绿。
