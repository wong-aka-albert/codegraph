# codegraph 第一阶段业务视角架构图扩展设计计划

> 状态：待实施（设计已对齐当前代码基线）
> 范围：新增 **视图 6：业务入口执行流/时序图（`EntryFlow`）** 与 **视图 7：全局领域类型与关系图（`DomainModel`）**
> 架构主线：最小化扩展 `codegraph-core` 图关系与纯计算投影视图 → 补全 Rust 与多语言字段组合抽取 → 打通 Bridge / WASM / Web 工作台 / MCP 工具统一出口

---

## 进度总览

| 阶段 | 步骤 | 核心内容 | 状态 |
|---|---|---|---|
| 模型与抽取 | Step 1 | `codegraph-core` 新增 `Relation::HasField`、链接/审计适配与 `ViewKind`/`ViewRecipe` 扩展 | 待实施 |
| 模型与抽取 | Step 2 | `codegraph-rust` 与 `codegraph-langs` 补齐多语言字段组合抽取与泛型容器解包 | 待实施 |
| 核心视图引擎 | Step 3 | `codegraph-core/src/view/flow.rs`（`EntryFlow`）与 `domain.rs`（`DomainModel`）纯计算投影 | 待实施 |
| 传输与绑核 | Step 4 | `codegraph-viz-server` HTTP API 与 `codegraph-viz-web` WASM 接口暴露 | 待实施 |
| Web 工作台 | Step 5 | 7 视图导航、`FlowView`（泳道时序 SVG + 垂直切片 ELK）与 `DomainView`（复合容器类图） | 待实施 |
| MCP 与验收 | Step 6 | `codegraph-mcp` 新增 `entry_flow`/`domain_model`、文档同步与全量自举验收 | 待实施 |

---

## 1. 目标定位与实码基线对账

### 1.1 为什么现有五视图仍不足以分析代码业务

仓库当前已具备 **5 视图 + 2 叠加层**（`Architecture` / `Butterfly` / `Path` / `DSM` / `Treemap` + `Audit` / `Impact`）及 12 个 MCP 工具，但这些视图全部属于**物理文件与符号邻域的拓扑投影**，直接用于理解代码业务逻辑时仍存在两个关键断点：

1. **有向单点流转不清**：`Butterfly` 只展示单一焦点前后 1–3 跳的对称邻域，`Path` 必须事先知道起终点；两者都无法从“业务入口”出发，自动切出一条**按代码调用顺序自顶向下展开的端到端业务主流程（C4 Dynamic / arc42 §6 场景执行流）**。
2. **领域数据结构全景缺失**：`Architecture` 按目录容器聚合文件依赖，隐藏了核心业务实体（`Struct`/`Enum`/`Trait`）；`Butterfly` 的 `type_model_only` 仅限局部单点邻域，且当前 AST 把结构体字段组合与普通函数参数类型混同为 `Relation::References`，无法从全局或子系统视角看清**“谁聚合/拥有谁（Has-A）、谁实现哪组业务端口（Implements）、状态枚举如何演化”**。

第一阶段的工程目标，是在**不引入外部重型解析依赖、保持毫秒级离线索引**的前提下，依托现有高精度 AST 图长出这两类直接服务业务分析的新架构图。

### 1.2 实码基线对账

| 维度 | 当前仓库实码现状 | 缺口与本阶段改造策略 |
|---|---|---|
| **1. 字段组合关系（Has-A）** | [codegraph-rust/walk.rs](../crates/codegraph-rust/src/walk.rs) 的 `add_field_type_refs` 直接复用 `add_type_refs`，产出 `Relation::References`；[codegraph-langs/walk.rs](../crates/codegraph-langs/src/walk.rs) 尚未抽取类/接口/Go `struct` 字段类型引用 | 核心枚举新增 `Relation::HasField`；Rust 改为仅发 `HasField`（不双写）；`codegraph-langs` 补齐 TS/JS/Go/Java/C++/Python 字段类型抽取与内建容器过滤 |
| **2. 边关系、版本与过滤** | [graph.rs](../crates/codegraph-core/src/graph.rs) 的 `Relation` 含 8 种关系（无 `HasField`）；[manifest.rs](../crates/codegraph-core/src/manifest.rs) 当前 `EXTRACTOR_VERSION = 6`；[store.rs](../crates/codegraph-core/src/store.rs) `SCHEMA_VERSION = 1` | 新增 `Relation::HasField`；保持 `SCHEMA_VERSION = 1`（向后兼容旧 `graph.json`），将 `EXTRACTOR_VERSION` 升至 `7` 触发增量重建；纳入 `FilterOptions` 与 `DEFAULT_IMPACT_RELATIONS` |
| **3. 链接与精度审计** | [link.rs](../crates/codegraph-core/src/link.rs) `accepts()` 末尾使用 `_ => true`；[audit.rs](../crates/codegraph-core/src/audit.rs) 默认审计 4 种关系，其中 `evidence()` 需按候选桶验证唯一性 | `link::accepts()` 显式收紧 `HasField` 目标为类型节点（禁止连到函数/文件）；`AuditOptions::default().relations` 纳入 `HasField` 并归入 `types` 计数桶 |
| **4. 业务入口识别** | `Node::is_entry_point_heuristic` 仅识别 `main.rs`/`lib.rs` 与 `fn main` | 在视图投影层实现三级确定性入口发现 `discover_entry_points`（二进制入口、Handler/路由/MCP Tool/UI 根模式、零生产入度公共 API 根），不改动底层图 schema |
| **5. 视图与前端通道** | [view/mod.rs](../crates/codegraph-core/src/view/mod.rs)、[api.rs](../crates/codegraph-viz-server/src/api.rs)、[viz-web/lib.rs](../crates/codegraph-viz-web/src/lib.rs)、[recipe.ts](../web/src/state/recipe.ts)、[TopBar.tsx](../web/src/components/TopBar.tsx) 固定为 5 视图 | `ViewKind` 扩展为 7 视图（新增 `flow`、`domain`），双轨服务端与 WASM 同步加接口，Web 新增 `FlowView`（双模式渲染）与 `DomainView` |
| **6. Rust 跨文件 `impl` 归属** | `codegraph-rust/walk.rs::visit_impl` 仅在目标类型定义于本文件（`defined_here`）时将方法挂在类型下，跨文件 `impl` 的方法挂在文件节点下 | `DomainModel` 计算类型的 `method_count` 时以作用域前缀 `<file>::<Type>::*` 与 `Contains` 联合统计，跨文件 `impl` 不通过猜测强行并入，保证确定性与零错归 |
| **7. MCP 工具面** | [tools.rs](../crates/codegraph-mcp/src/tools.rs) 当前暴露 12 个只读工具，已采用紧凑 JSON 与预算化截断 | 新增 `entry_flow` 与 `domain_model`（总数 `12 → 14`），同步 [protocol.md](../docs/protocol.md)、[design.md](../docs/design.md) 与 [README.md](../README.md) |

---

## 2. 详细设计

### 2.1 图模型与多语言抽取最小扩展（`Relation::HasField`）

#### 2.1.1 核心枚举与管道扩展

1. **`Relation` 扩展**（[graph.rs](../crates/codegraph-core/src/graph.rs)）：
   - 新增变体 `HasField`，`as_str()` 返回 `"has_field"`（`#[serde(rename_all = "snake_case")]`）。
   - `Relation::from_token` 兼容 `"has_field" | "field" | "aggregates"`。
2. **默认过滤器与影响面**：
   - `FilterOptions::default().relations`（[view/mod.rs](../crates/codegraph-core/src/view/mod.rs)）加入 `Relation::HasField`。
   - `DEFAULT_IMPACT_RELATIONS`（[query.rs](../crates/codegraph-core/src/query.rs)）加入 `Relation::HasField`——当一个业务实体结构体字段或枚举变体修改时，包含它的上层聚合体也会纳入 `impact` 影响面。
3. **链接阶段安全收紧**（[link.rs](../crates/codegraph-core/src/link.rs)）：
   - 在 `accepts(relation, kind, qualified)` 中为 `Relation::HasField` 显式匹配与 `Relation::References` 一致的类型目标集合（`Struct | Enum | Trait | TypeAlias`），禁止依赖兜底分支 `_ => true` 误连到函数或方法。
   - 在 `link.rs` 的 `Linker` 及 `file_module_matches` 相关逻辑中复用类型引用收窄路径，确保跨文件字段类型解析与 `References` 同等严格（唯一命中或经由 `qualifier` / `imports` 唯一收窄才落 `INFERRED` 边，多义一律丢弃）。
4. **精度审计同步**（[audit.rs](../crates/codegraph-core/src/audit.rs)）：
   - `AuditOptions::default().relations` 加入 `Relation::HasField`。
   - `evidence()` 中 `Relation::HasField` 与 `Relation::References` 共享 `types` 分桶计数和 `Qualified`/`Imported`/`UniqueName` 判定逻辑，`codegraph verify` 将单独汇报 `has_field` 的位置精度与身份可解释率。
5. **版本与向后兼容**：
   - `SCHEMA_VERSION` 保持 `1` 不变，旧版 `graph.json` 无需迁移即可正常反序列化；
   - [manifest.rs](../crates/codegraph-core/src/manifest.rs) 将 `EXTRACTOR_VERSION` 从 `6` 递增为 `7`，触发已有工作区的增量索引缓存自动全量重抽。

#### 2.1.2 Rust 与多语言字段类型抽取规则

为避免同位置同时产出 `HasField` 与 `References` 两条边导致计数翻倍与重复审计：

- **Rust（[codegraph-rust/walk.rs](../crates/codegraph-rust/src/walk.rs)）**：
  - 将 `add_type_refs(&mut self, owner: &NodeId, node: TsNode<'tree>)` 重构为 `add_type_refs_with_relation(..., relation: Relation)`。
  - 函数参数/返回类型、类型别名、常量/静态变量继续传入 `Relation::References`；
  - `visit_type_item` 在 `NodeKind::Struct | NodeKind::Enum` 下调用 `add_field_type_refs` 时传入 `Relation::HasField`（覆盖具名字段 `field_declaration`、元组结构体 `ordered_field_declaration_list`、枚举变体字段），**不再重复发出 `References`**。
  - 泛型容器解包：沿用递归向下进入 `type_arguments` / `generic_type` 的能力，`is_builtin_type`（[paths.rs](../crates/codegraph-rust/src/paths.rs)）过滤 `Vec`、`Option`、`Result`、`Box`、`Arc`、`Rc`、`Mutex`、`RwLock`、`HashMap`、`BTreeMap`、`HashSet`、`BTreeSet`、`Cow`、`PhantomData` 等标准库包装类型，使 `struct Order { items: Vec<OrderItem>, owner: Option<Arc<User>> }` 直接产出 `Order --[has_field]--> OrderItem` 与 `Order --[has_field]--> User`。
- **多语言通用引擎（[codegraph-langs/walk.rs](../crates/codegraph-langs/src/walk.rs) 与 [specs.rs](../crates/codegraph-langs/src/specs.rs)）**：
  - 在 `visit_scope` / `visit_type` 中按语言抽取字段类型引用，统一调用带 `Relation::HasField` 的递归类型抽取器：
    - **TypeScript / JavaScript（`TSX`/`TS` 接口与类）**：扫描类体 `class_body` 与接口体 `interface_body` / `object_type` 下的 `property_signature`、`public_field_definition`（及构造函数参数属性 `required_parameter` / `optional_parameter` 带可访问性修饰符时）；
    - **Go**：扫描 `struct_type` 内的 `field_declaration`（含嵌入式字段类型的类型节点，过滤基础类型与切片/map 容器符号）；
    - **Java**：扫描 `class_body` / `record_declaration` 下的 `field_declaration` / `formal_parameter`（record 组件）；
    - **C++**：扫描 `field_declaration_list` 下的 `field_declaration`；
    - **Python**：扫描类体顶层带类型注解的赋值 `assignment` / `type` 注解节点，以及 `__init__` 内 `self.<attr>: <Type>` 或显式类型注解；
  - 对标准库容器与工具类型（如 TS `Array`、`ReadonlyArray`、`Promise`、`Map`、`Set`、`Record`、`Partial`、`Required`、`Pick`、`Omit`；Python `List`、`Dict`、`Set`、`Tuple`、`Optional`、`Union`；Java `List`、`Map`、`Set`、`Optional`）只递归提取其泛型实参内部的用户定义类型，绝不为容器名本身发出 `UnresolvedRef`。

---

### 2.2 视图 6：业务入口执行流与泳道时序图（`codegraph-core/src/view/flow.rs`）

#### 2.2.1 核心数据结构与序列化契约

```rust
/// 自动发现的业务入口类别（确定性启发式分级）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// Tier 1：进程/应用显式入口（main / lib 等）。
    BinaryMain,
    /// Tier 2：请求/命令/工具/UI 路由处理器模式。
    HandlerPattern,
    /// Tier 3：无生产调用方的公共 API 根节点。
    PublicApiRoot,
}

/// 入口候选条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryCandidate {
    pub id: NodeId,
    pub label: String,
    pub kind: NodeKind,
    pub entry_kind: EntryKind,
    pub file: String,
    pub line: u32,
    pub group: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    /// 该入口在默认预算内可触达的顶层分组数。
    pub reachable_groups: usize,
    /// 直接出向 calls 度数。
    pub out_degree: usize,
}

/// 泳道聚合粒度。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowLaneGranularity {
    /// 按顶层分组（如 crate / 子目录）分泳道，默认，适合跨模块流程。
    #[default]
    Group,
    /// 按文件分泳道，适合单模块内部下钻分析。
    File,
}

/// 调用步骤的图论分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowEdgeKind {
    /// 正常前向调用。
    Call,
    /// 调用仍在当前递归调用栈中的祖先节点（仅连边、不再展开）。
    BackEdge,
    /// 调用已在本切片中展开过的节点（钻石汇聚，仅连边引用，不再重复展开）。
    Revisit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FlowOptions {
    /// 共用过滤器；默认 hide_tests = true，relations = [Calls]。
    pub filters: FilterOptions,
    /// 泳道粒度（Group / File）。
    pub lane_granularity: FlowLaneGranularity,
    /// 最大调用深度（1..=8，默认 5）。
    pub max_depth: usize,
    /// 最大步骤数（10..=400，默认 120）。
    pub max_steps: usize,
    /// 最大节点数（10..=200，默认 80）。
    pub max_nodes: usize,
    /// 遍历防爆上限（100..=20_000，默认 5_000）。
    pub max_visited: usize,
    /// 折叠同泳道内部的连续纯内部私有辅助调用，只保留跨泳道与关键节点（默认 false）。
    pub collapse_same_lane: bool,
    /// 生产入度 >= 该阈值的节点视作公共工具叶子，连边展示但不再向下展开（默认 25，0 表示关闭）。
    pub collapse_fanout_over: usize,
}
```

输出视图 `EntryFlowView` 包含：

- `entry: Option<EntryCandidate>`：当前选定入口；若未传 `entry` 则为 `None`；
- `candidates: Vec<EntryCandidate>`：无焦点时返回最多 15 个按业务代表性排序的入口候选（有焦点时可为空，减少负载）；
- `lanes: Vec<FlowLane>`：按首次被访问顺序（或入口所在泳道居最左，其余按拓扑首次触达顺序）排列的泳道 `{ id, label, path, file_count, step_count }`；
- `nodes: Vec<FlowNode>`：参与执行流的符号 `{ id, label, kind, lane_id, file, line, end_line, signature, depth, is_test, is_utility, expanded_children }`；
- `steps: Vec<FlowStep>`：按确定性执行顺序编号的有序步骤：
  - `step_index: usize`（1 基单调递增）；
  - `call_order: String`（如 `"1"`, `"1.2"`, `"1.2.1"`，清晰表达调用树嵌套层序）；
  - `depth: usize`（`1..=max_depth`）；
  - `src: NodeId`、`dst: NodeId`；
  - `src_lane: String`、`dst_lane: String`、`cross_lane: bool`；
  - `edge_kind: FlowEdgeKind`；
  - `confidence: Confidence`、`file: String`、`line: u32`；
- `truncated: bool` 与 `truncate_reason: Option<String>`（例如 `"max_steps"`, `"max_nodes"`, `"max_depth"`）。

#### 2.2.2 确定性入口发现算法（`discover_entry_points`）

为解决仅识别 `main` 对库、服务端路由、MCP Server 与前端应用几乎无效的问题，入口发现按三级优先级规则进行确定性打分（**全程不读取外部配置或 AI 推测**）：

| 优先级 | `EntryKind` | 确定性判定条件（按源码位置/标签/路径） |
|---|---|---|
| **Tier 1** | `BinaryMain` | `kind == Function` 且 `label == "main"`，或 `main.rs`/`main.go`/`main.py`/`__main__.py`/`index.ts`/`main.tsx` 中有出向 `calls` 的顶层入口函数 |
| **Tier 2** | `HandlerPattern` | 非测试函数/方法且 `calls` 出度 `>= 1`，命中以下命名或路径模式之一：`handle*`、`*_handler`、`serve*`、`*_tool`、`cmd_*`、`run_*`、`on_*`，或位于 `/routes/`、`/handlers/`、`/controllers/`、`/commands/`、`/api/`、`/views/`、`App.tsx` |
| **Tier 3** | `PublicApiRoot` | 非测试函数/方法，生产环境反向 `calls` 入度为 `0`，出向 `calls` 度数 `>= 2`，且 `visibility_heuristic() != "private"` 或为 JS/TS/Py 顶层导出/模块函数 |

排序规则（完全确定性，不依赖 `HashMap` 顺序）：
1. 排除测试节点（当 `hide_tests == true`）；
2. 对每个候选执行轻量前向 3 跳计数得到 `reachable_groups` 与 `out_degree`（过滤没有任何出向 `calls` 的空壳函数）；
3. 按 `(tier 升序, reachable_groups 降序, out_degree 降序, id 升序)` 排序，取前 `limit` 个返回。

同时，`entry_flow_view` 允许传入**任意通过 `resolve_target` 解析到的函数/方法（甚至是一个特定组件或用例函数）**作为入口，实现“从任意业务起点拉出下游执行流”。

#### 2.2.3 有界有序遍历与防爆规则

1. **按源码行号恢复同函数内顺序**：
   - 对任一节点 `u`，收集所有通过 `filters` 的出向 `calls` 边，按 `(edge.line 升序, edge.dst 升序, edge.confidence 升序)` 稳定排序（注意：同一行存在链式调用 `a(b())` 时，按目标 ID 固定次序，避免漂移）。
2. **线性防爆机制（严格拒绝指数级简单路径枚举）**：
   - 维护 `active_stack: HashSet<NodeId>`（当前 DFS 递归路径上的节点集合）与 `expanded: HashSet<NodeId>`（整张执行流图中已展开过子调用的节点集合）。
   - 访问边 `u -> v` 时：
     - **记录步骤**：始终记录 `FlowStep`（受 `max_steps` 保护）；
     - **环回判定**：若 `v ∈ active_stack`，标记 `edge_kind = BackEdge`，**停止下钻**；
     - **钻石汇聚判定**：若 `v ∈ expanded`，标记 `edge_kind = Revisit`，**停止下钻**（UI 标注“见步 #K”，避免同一个共享 Service 被展开几十遍）；
     - **公共工具停展**：若 `collapse_fanout_over > 0` 且 `v` 的全图非测试入度 `>= collapse_fanout_over`，标记 `v.is_utility = true`，记录本次调用步骤但**不再展开 `v` 内部**，防止 `serde`/`format`/`tracing`/基础 getter 等工具函数污染主流程；
     - **同泳道折叠（可选）**：开启 `collapse_same_lane` 时，若 `u` 与 `v` 属于同一泳道且 `v` 自身及子树没有任何跨泳道调用，则折叠为统计计数或跳过展示（有跨泳道后代的同泳道包装函数必须保留，以免断链）。
   - 上述策略保证每次调用节点至多展开 1 次，最坏遍历复杂度严格控制在 $O(V + E)$ 且受 `max_steps / max_nodes / max_depth / max_visited` 四重预算硬截断。

#### 2.2.4 前端渲染策略：双视觉模式

- **模式 A：泳道时序模式（默认，专用轻量 SVG/HTML 渲染器，不走 ELK）**
  - 顶部吸顶泳道头展示各模块/文件名称与步骤统计；
  - 垂直虚线生命线贯穿全高；
  - 每一行对应一个有序 `FlowStep`（严格自上而下按 `step_index` 等距排布）：
    - 跨泳道边渲染为实线水平箭头并高亮，标注 `[#step_index] callee() :line`；
    - 同泳道调用渲染为紧凑向右折返弧线；
    - `BackEdge` 渲染为虚线回环标识（`↺ 递归/环回`），`Revisit` 渲染为灰色复用标识（`↗ 已于 #k 展开`）；
    - `INFERRED` 边用细虚线/徽章与 `EXTRACTED` 实线区分；
  - 点击任意步骤或生命线节点：右侧 Inspector 直接定位至调用点 `step.file:step.line` 或目标定义源码。
- **模式 B：垂直切片调用图（切换选项，复用 React Flow + `elkjs` Web Worker）**
  - 以 `FlowLane` 作为 ELK 复合父容器，合并同一对 `(src, dst)` 的重复调用为带 `[#1, #5]` 步序徽章的有向边，供需要从拓扑空间结构（而非严格时间线）审视切面的场景使用。

---

### 2.3 视图 7：全局领域类型与关系图（`codegraph-core/src/view/domain.rs`）

#### 2.3.1 核心数据结构与序列化契约

```rust
/// 领域角色分类（确定性启发式推导，非编译期语义事实）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DomainRole {
    /// 抽象端口/契约（NodeKind::Trait / interface）。
    Port,
    /// 实现至少一个 Port 或继承父类的适配器/具体实现。
    Adapter,
    /// 状态机或领域事件枚举（NodeKind::Enum）。
    StateEnum,
    /// 类型别名（NodeKind::TypeAlias）。
    Alias,
    /// 核心数据载体/结构体/类（NodeKind::Struct）。
    Entity,
}

/// 领域模型边关系子集。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DomainEdgeKind {
    /// 字段拥有/组合。
    HasField,
    /// Trait/接口实现。
    Implements,
    /// 类型继承/Trait 约束扩展。
    Inherits,
    /// 签名/一般类型引用（按需开启，或旧图降级兜底）。
    References,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DomainOptions {
    /// 共用过滤器（默认 hide_tests = true）。
    pub filters: FilterOptions,
    /// 作用域过滤：空 = 全仓核心 Top-N；传组名（如 crates/codegraph-core）或路径前缀 = 仅看该域（并保留跨边界直接相连的外部端口/实体）。
    pub scope: Option<String>,
    /// 最大展示类型节点数（10..=200，默认 80）。
    pub limit: usize,
    /// 隐藏与其他领域类型无任何关系的孤立类型（默认 true）。
    pub hide_isolated: bool,
    /// 隐藏脚手架/DTO/Error 噪声后缀类型（默认 true）。
    pub hide_scaffolding: bool,
    /// 是否叠加签名级 References 边（默认 false，优先突出结构性的 HasField/Implements/Inherits）。
    pub include_signature_refs: bool,
}
```

输出视图 `DomainModelView` 包含：

- `scope: Option<String>`：当前作用域；
- `containers: Vec<DomainContainer>`：复合分组容器（全仓视图按顶层 `group` 聚容器；指定单一 `scope` 时按 `file` 聚容器，支持直接沿用 ELK 复合布局）；
- `nodes: Vec<DomainTypeNode>`：类型卡片节点 `{ id, label, kind, role, container_id, file, line, end_line, signature, group, method_count, sample_methods, field_out_count, impl_count, in_degree, out_degree, is_external_to_scope }`；
  - `sample_methods`：最多展示 5 个该类型下非测试核心方法签名/短名（严格按 `(visibility_rank, line, id)` 排序）；
- `edges: Vec<DomainEdge>`：聚合后的类型间关系边（按 `(src, dst, kind)` 聚合，保留 `count`、`confidence`（只要有一条 `EXTRACTED` 则整体标记优先事实，`INFERRED` 降为推断）、`sample_locations: Vec<PathEdge>` 最多 5 条）；
- `isolated_types: Vec<AuditSymbol>`：被 `hide_isolated` 隐去的孤立类型索引列表（方便在侧边栏按需检索点开，不挤占主画布）；
- `truncated: bool`、`total_type_count: usize`；
- `fallback_from_references: bool`：当底层图完全不含 `Relation::HasField` 边（兼容旧索引产物）时自动降级并置为 `true`，提示重新索引以获得精确字段组合边。

#### 2.3.2 作用域聚焦、降噪与旧图兼容规则

1. **确定性脚手架过滤器（`hide_scaffolding`）**：
   - 仅当类型节点没有 `Implements` / `Inherits` 关系且 `label` 命中常见非业务骨架后缀时折叠（可通过 UI/参数一键关闭恢复显示）：
     - `*Error`、`*Options`、`*Params`、`*Props`、`*Args`、`*Builder`、`*Config`、`*Response`、`*Request`（注：仅当作叶子、且不参与 `Implements`/`Inherits` 核心契约链时过滤，防止误伤核心领域请求模型或契约接口）。
2. **领域中心度排名与作用域边界**：
   - 若指定 `scope`：
     - 选出路径落在 `scope` 内的全部符合过滤条件的 `Struct | Enum | Trait | TypeAlias` 作为**核心域节点**；
     - 凡与核心域节点存在直接 `HasField | Implements | Inherits`（或开启时 `References`）相连的域外类型（例如跨 crate 实现的 `Extractor` Trait），**一并保留进视图并标 `is_external_to_scope = true`**，放入各自所属域容器，避免断链。
   - 若未指定 `scope`（全仓全景）：
     - 按中心度分数 `(implements_count + inherits_count) * 4 + has_field_degree * 2 + method_count + total_degree`（相同分按 `id` 升序）取 Top `limit` 个类型，同时尽量保证每个有领域类型的顶层 `group` 至少有代表性核心节点不被彻底饿死。
3. **跨文件 `impl` 与成员方法统计（[codegraph-rust/walk.rs](../crates/codegraph-rust/src/walk.rs) 基线对齐）**：
   - 收集类型成员方法 `method_count` / `sample_methods` 时，同时检查 `Contains(Type -> Method)` 边以及同文件中以 `<file>::<TypeLabel>::` 为 ID 前缀的 `Method` 节点；**绝不对同名不同文件类型作启发式跨文件归并**，保证 `100%` 确定性。
4. **旧 `graph.json` 兼容降级**：
   - 若全图没有任何 `Relation::HasField` 边，自动把类型节点之间的 `Relation::References`（起点、终点均在类型集合内，去除自环）投影为 `DomainEdgeKind::References`，置 `fallback_from_references = true`，UI 顶部与 MCP `hints` 给出友好提示“当前索引未包含 has_field，建议重建索引以区分字段组合与签名引用”。
5. **前端渲染策略**：
   - 直接复用成熟的 React Flow + `elkjs` Web Worker 复合容器管线（容器 ID 为 `container:<id>`，节点卡片显示 `DomainRole` 徽章、类型名、核心方法列表与字段/实现统计），严格遵循 `AGENTS.md` §3 约束（保留 ELK `sections` 并加容器原点偏移计算正交折线）；
   - 四类边视觉编码清晰区分：
     - `HasField`：深蓝实线 + 菱形/实心端点（组合语义）；
     - `Implements`：紫色虚线 + 空心三角箭头；
     - `Inherits`：靛青实线 + 空心三角箭头；
     - `References`：浅灰细点线。

---

### 2.4 双轨传输、Web 工作台与 MCP 工具统一出口

| 出口通道 | 新增接口 / 能力 | 关键约束 |
|---|---|---|
| **HTTP Bridge**（[codegraph-viz-server](../crates/codegraph-viz-server/src/api.rs)） | `GET /api/view/flow?entry=...&granularity=group\|file&max_depth=5&max_steps=120&max_nodes=80&collapse_same_lane=false&collapse_fanout_over=25&hide_tests=1&extracted_only=0`<br>`GET /api/view/domain?scope=...&limit=80&hide_tests=1&extracted_only=0&hide_isolated=1&hide_scaffolding=1&include_signature_refs=0` | 只读、仅回环监听、所有图计算留在 `codegraph-core`，参数缺失或超界由统一校验/clamp 处理 |
| **WASM**（[codegraph-viz-web](../crates/codegraph-viz-web/src/lib.rs)） | `VizEngine::flow(entry: Option<String>, options_json: &str) -> Result<String, JsValue>`<br>`VizEngine::domain(options_json: &str) -> Result<String, JsValue>` | 零 `fs`、零系统时钟、零网络；若 `entry` 非空，复用 `resolve_target` 解析（歧义返回明确列表） |
| **Web 工作台**（[web/src/](../web/src/App.tsx)） | `ViewKind` 扩展为 `architecture \| flow \| domain \| butterfly \| path \| dsm \| treemap`；`ViewRecipe` 新增可选参数并同步 URL Hash 编解码（完全向后兼容既有 5 视图链接）；新增 `FlowView.tsx` 与 `DomainView.tsx` | **严禁改变既有 5 视图交互**；`LeftSidebar` 仅在激活对应视图时呈现专属轻量参数区（如泳道粒度/入口筛选，或作用域/脚手架过滤），避免顶部与底部跳动 |
| **MCP 工具**（[codegraph-mcp/tools.rs](../crates/codegraph-mcp/src/tools.rs)） | 工具 `13`：`entry_flow`<br>工具 `14`：`domain_model` | **不返回全图**；默认紧凑 JSON；每条节点与步骤均带 `file:line`；未传 `entry` 的 `entry_flow` 直接返回 `candidates` 引导模型自选入口，绝不随机挑一个凑数 |

#### MCP 新工具详细契约草案（将同步写入 `docs/protocol.md`）

1. **`entry_flow`**
   - **输入**：`{ entry?: string, lane_granularity?: "group"|"file", max_depth?: 1..8 (default 4), max_steps?: 10..200 (default 60), hide_tests?: bool (default true), collapse_same_lane?: bool (default false), collapse_fanout_over?: integer (default 25) }`
   - **行为**：
     - 未传 `entry` 时：返回 `{ candidates: [...], hints }`（最多 15 个可进入的业务入口）；
     - 传入 `entry` 时：经 `resolve()`（支持 `NOT_FOUND` 同文件符号候选提示 / `AMBIGUOUS` 候选表）解析后调用 `entry_flow_view`，返回紧凑 JSON：`{ entry, lanes, steps, utility_stops, truncated, truncate_reason, hints }`（其中 `steps` 仅保留必要字段 `i`/`depth`/`src`/`dst`/`kind`/`conf`/`file`/`line`，避免冗余字段浪费上下文 token）。
2. **`domain_model`**
   - **输入**：`{ scope?: string, limit?: 10..150 (default 50), hide_tests?: bool (default true), hide_isolated?: bool (default true), hide_scaffolding?: bool (default true), include_signature_refs?: bool (default false) }`
   - **行为**：调用 `domain_model_view`，返回紧凑 `{ scope, total_type_count, truncated, fallback_from_references, nodes, edges, isolated_count, hints }`；每条边含 `{ src, dst, kind, count, confidence, sample_file, sample_line }`，所有结果均可直接跳回源码核实。

---

## 3. 具体实现路径（Step 1 → Step 6）

### Step 1：`codegraph-core` 图模型与基础管道扩展
- 修改 [crates/codegraph-core/src/graph.rs](../crates/codegraph-core/src/graph.rs)：在 `Relation` 枚举加入 `HasField`（`as_str`、序列化测试、`from_token`）。
- 修改 [crates/codegraph-core/src/manifest.rs](../crates/codegraph-core/src/manifest.rs)：`EXTRACTOR_VERSION` 递增为 `7`。
- 修改 [crates/codegraph-core/src/link.rs](../crates/codegraph-core/src/link.rs)：在 `accepts()` 为 `Relation::HasField` 显式匹配类型节点集合；补充跨文件 `HasField` 唯一解析与多义丢弃单测。
- 修改 [crates/codegraph-core/src/audit.rs](../crates/codegraph-core/src/audit.rs)：`AuditOptions::default().relations` 加入 `Relation::HasField`，`evidence()` 将 `HasField` 归入 `type_labels` 计数桶；补充 `HasField` 审计单测。
- 修改 [crates/codegraph-core/src/query.rs](../crates/codegraph-core/src/query.rs)：`DEFAULT_IMPACT_RELATIONS` 加入 `Relation::HasField`；补单测验证修改类型定义能沿 `HasField` 反向影响上层聚合结构体。
- 修改 [crates/codegraph-core/src/view/mod.rs](../crates/codegraph-core/src/view/mod.rs)：`FilterOptions::default().relations` 加入 `HasField`；`ViewKind` 增加 `Flow`、`Domain`；`ViewRecipe` 增加 `flow_granularity`、`flow_depth`、`collapse_same_lane`、`domain_scope`、`hide_scaffolding`（均带 `#[serde(default)]` 兼容旧配方）。

### Step 2：Rust 与多语言解析器字段组合抽取
- 修改 [crates/codegraph-rust/src/walk.rs](../crates/codegraph-rust/src/walk.rs)：提取 `add_type_refs_with_relation`，让 `add_field_type_refs` 仅发射 `Relation::HasField`；核对 `is_builtin_type` 是否需要补足常见标准库容器类型（如 `RwLock`、`RefCell`、`Pin`、`BinaryHeap`、`LinkedList`）。
- 更新 `codegraph-rust` 现有单测及差分基准图夹具（检查结构体字段引用预期变为 `has_field`），补充跨模块字段泛型解包测试（如 `Vec<Arc<Item>>`）。
- 修改 [crates/codegraph-langs/src/walk.rs](../crates/codegraph-langs/src/walk.rs) 与 [crates/codegraph-langs/src/specs.rs](../crates/codegraph-langs/src/specs.rs)：为 JS/TS、Go、Java、C++、Python 实现类/接口/结构体字段类型抽取（发射 `Relation::HasField`），补充多语言容器过滤列表与单测（尤其验证 TypeScript `interface`/`class` 字段组合、Go `struct` 嵌入/字段类型）。

### Step 3：`codegraph-core` 纯计算视图投影（`flow.rs` + `domain.rs`）
- 新增 [crates/codegraph-core/src/view/flow.rs](../crates/codegraph-core/src/view/flow.rs)：实现 `discover_entry_points` 与 `entry_flow_view`，导出全部类型和函数至 `view/mod.rs` 和 `lib.rs`。
  - 单元测试覆盖：三级入口发现排序稳定性、源码行号调用顺序保真、直接/间接环路 `BackEdge` 停展、钻石汇聚 `Revisit` 停展、高频工具函数 `collapse_fanout_over` 停展、预算截断（`max_steps`/`max_nodes`/`max_depth`）确定性。
- 新增 [crates/codegraph-core/src/view/domain.rs](../crates/codegraph-core/src/view/domain.rs)：实现 `domain_model_view`（作用域聚焦 + 外部边界保留 + 脚手架降噪 + `Role` 标注 + 跨文件 `impl` 保守 method 统计 + 旧图 `References` 降级）并导出至 `view/mod.rs` 和 `lib.rs`。
  - 单元测试覆盖：`has_field` 组合聚合、`implements`/`inherits` 展示、`hide_scaffolding` 开关对照、域内边拉入域外关联 Trait、`method_count` 跨文件不误归、无 `HasField` 旧图自动降级 `fallback_from_references = true`。

### Step 4：HTTP Bridge 与 WASM 接口暴露
- 修改 [crates/codegraph-viz-server/src/api.rs](../crates/codegraph-viz-server/src/api.rs)：新增 `/api/view/flow` 与 `/api/view/domain` 路由及参数解析，补充 API 集成测试。
- 修改 [crates/codegraph-viz-web/src/lib.rs](../crates/codegraph-viz-web/src/lib.rs)：在 `VizEngine` 上新增 `flow` 与 `domain` 方法，补充 WASM 引擎单测并确保无磁盘/时钟依赖，确认 WASM release 产物体积仍在预算内。

### Step 5：Web 工作台新增视图（`FlowView` & `DomainView`）
- 更新 [web/src/api/types.ts](../web/src/api/types.ts)、[web/src/api/client.ts](../web/src/api/client.ts)、[web/src/api/params.ts](../web/src/api/params.ts)（Bridge 与 WASM 客户端均实现 `flow()` / `domain()`）。
- 更新 [web/src/state/recipe.ts](../web/src/state/recipe.ts) 与 [web/src/state/recipeUrl.ts](../web/src/state/recipeUrl.ts)（新增字段编码与旧 URL 向后兼容单测）。
- 更新 [web/src/components/TopBar.tsx](../web/src/components/TopBar.tsx)（在视图切换栏加入「执行流」「领域模型」按钮，对齐现有简洁样式）、[web/src/components/LeftSidebar.tsx](../web/src/components/LeftSidebar.tsx)（仅在对应视图下显示轻量上下文控制项，保持底部固定布局不跳动）、[web/src/hooks/useData.ts](../web/src/hooks/useData.ts) 与 [web/src/App.tsx](../web/src/App.tsx)。
- 新增 [web/src/views/FlowView.tsx](../web/src/views/FlowView.tsx)：
  - 无选定入口时展示清晰的入口候选列表（分 `Binary` / `Handler` / `Public API` 分组，可一键进入执行流，也可通过顶部 SearchPalette 跳转任意函数入图）；
  - 有入口时默认渲染确定性 **泳道时序 SVG 时间轴**（顶部吸顶泳道、跨泳道高亮、`BackEdge`/`Revisit`/`Utility` 徽章、悬停对比联动），支持一键切换「垂直切片拓扑（ELK）」；
  - 点击任意步骤直达右侧源码面板对应调用行，或切换焦点跳转到该符号。
- 新增 [web/src/views/DomainView.tsx](../web/src/views/DomainView.tsx)：
  - 基于现有 `elk.worker.ts` 复合容器布局管线绘制领域类型卡片与 4 类语义连线，展示作用域下拉切换（全仓核心 / 按顶层目录聚焦）、`隐藏脚手架类型`、`展示签名引用` 与 `fallback_from_references` 提示条；
  - 对照活跃节点软上限 `250` 提供超限拦截提示，引导缩小 `scope` 或保持降噪。

### Step 6：MCP 工具、文档同步与全量自举验收
- 修改 [crates/codegraph-mcp/src/tools.rs](../crates/codegraph-mcp/src/tools.rs)：注册 `entry_flow` 与 `domain_model`，保持紧凑 JSON、局部盲区与 uncovered 语言提示对齐，补充完整单元测试（无焦点返回候选、指定入口返回有序步骤、`domain_model` 作用域聚焦与旧图降级）。
- 同步更新 [docs/protocol.md](../docs/protocol.md)（新增 §4.13 `entry_flow` 与 §4.14 `domain_model`，更新 `impact` 关系说明）、[docs/design.md](../docs/design.md)（登记 `Relation::HasField` 与两类新视图）以及 [README.md](../README.md)（更新视图数 `5 → 7` 与工具数 `12 → 14`）。
- 执行全量格式化、静态检查、单元/端到端测试与本仓库自举实测。

---

## 4. 硬约束与编码规范

严格对齐 [AGENTS.md](../AGENTS.md) 与 [design.md](../docs/design.md) 纪律，任何步骤违背以下红线均不得合入：

1. **依赖方向严格向下**：
   - `codegraph-core` **禁止**引入 `tokio`/异步运行时、HTTP、MCP、`tree-sitter` 语法解析或任何宿主产品类型；
   - `codegraph-rust` / `codegraph-langs` **禁止**实现图算法、落盘或查询，只产出 `FileFragment`；
   - `codegraph-viz-web` **禁止**启用 `fs` 特性、文件遍历或系统时钟；
   - `codegraph-viz-server` 仅做只读回环 HTTP 与安全源码读取，不实现图算法；
   - `codegraph-mcp` / `codegraph-cli` 不实现图算法与源码解析。
2. **代码安全与错误处理**：
   - 全部 Rust crate 保持 `#![forbid(unsafe_code)]`；
   - `codegraph-core`、`codegraph-mcp`、`codegraph-viz-server`、`codegraph-viz-web` 非测试代码**禁止**使用 `unwrap()` / `expect()`；核心库禁止 `println!` / `eprintln!`；
   - 所有失败路径返回结构化 `Result` 或 MCP `ToolError`，不 panic、不静默吞数据。
3. **数据确定性与保守解析**：
   - 严禁依赖 `HashMap` / `HashSet` 迭代顺序；所有节点、边、入口候选、步骤、泳道、采样方法都必须有显式稳定的全序排序；
   - `HasField` 跨文件解析保持“唯一或导入收窄才落边，多义直接丢弃并计入 `ambiguous`”，`codegraph verify` 的身份可解释率必须保持 `100%`；
   - `EntryKind` 与 `DomainRole` 仅作确定性启发式标签展示，绝不写回或污染持久化 `graph.json` schema。
4. **预算化与防爆**：
   - `EntryFlow` 强制受 `max_depth (<= 8)`、`max_steps (<= 400)`、`max_nodes (<= 200)`、`max_visited (<= 20_000)` 约束；
   - `DomainModel` 默认受 `limit (<= 200)` 与 `250` 活跃节点前端渲染软上限保护；
   - MCP 工具均输出紧凑单行 JSON，绝不返回整张图，所有结果条目必须带 `file:line`。
5. **Web / ELK 渲染约束**：
   - ELK 布局只能运行在 Web Worker（`elk.worker.ts`），严禁阻塞主线程；
   - 复合边放置在最低共同祖先，**必须保留 `sections` 并按容器原点换算绝对坐标**，严禁退回默认贝塞尔直连；
   - 时序泳道模式使用纯前端确定性布局（线性纵轴 + 横向泳道），保持与现有组件统一的字体、色彩和只读安全跳转交互。
6. **公开仓库卫生规范**：
   - 所有源码注释、文档、提交说明与测试夹具均使用中文或中性工程术语，**严禁**出现私有参考仓库名/路径、本机绝对路径、用户隐私或对话过程叙事。

---

## 5. 核心避坑点清单

| 编号 | 常见陷阱 / 隐患 | 影响后果 | 规避方案 |
|---|---|---|---|
| **1** | **`link.rs::accepts()` 末尾 `_ => true` 放行漏网** | 若忘了为 `HasField` 加分支，`HasField` 会落入 `_ => true`，导致字段名偶然与某函数/文件名同名时**跨文件错连到函数或文件节点**，`verify` 报错 | 在 `accepts()` 中把 `Relation::HasField` 显式归并与 `References` 相同的类型目标白名单（`Struct \| Enum \| Trait \| TypeAlias`） |
| **2** | **`audit.rs` 漏加关系或分桶错位** | 不加进 `AuditOptions::default().relations` 会导致新边绕过精度审计；加进去但 `evidence()` 未归入 `type_labels` 桶则全部被误判为 `Unexplained` | 在 `AuditOptions` 与 `audit.rs::evidence()` 同步接入 `HasField`，使其与 `References` 共享类型名称唯一性口径 |
| **3** | **Rust 同位置双写 `HasField` + `References`** | 同一个结构体字段同时发两条边，导致 `ArchEdge.ref_count` 翻倍、`impact` 重复计数、图体量膨胀 | 重构 `add_type_refs_with_relation`，在 `add_field_type_refs` 路径中**用 `HasField` 替换 `References`**，不双发 |
| **4** | **旧 `graph.json` 缓存与兼容断裂** | 若贸然提升 `SCHEMA_VERSION`，用户已有索引会被直接拒载；若不升 `EXTRACTOR_VERSION`，增量索引不会重解析已有 `.rs`/`.ts` 文件 | 保持 `SCHEMA_VERSION = 1`，仅把 `EXTRACTOR_VERSION` 从 `6` 升为 `7`；同时 `domain_model_view` 在全图无 `HasField` 时自动降级使用 `References` 并标注 `fallback_from_references = true` |
| **5** | **Rust 跨文件 `impl` 与差分测试夹具破坏** | 把 `Struct` 字段的边从 `References` 改为 `HasField` 会让 `codegraph-rust` 已有差分/单测断言失败；若盲目跨文件合并同名类型 `method_count` 会引入错误归属 | Step 2 同步审计并更新 `codegraph-rust` 差分夹具期望值；统计 `method_count` 只认同文件确定性归属，不按短名跨文件猜测 |
| **6** | **执行流路径枚举引发指数爆炸与死循环** | 真实业务代码普遍存在互递归、状态机环回与共享工具扇出；若按“枚举所有调用路径”实现，在百行级别函数图上也会组合爆炸或死循环 | 严格限定用 `active_stack` 识别 `BackEdge` 停展 + 全局 `expanded` 识别 `Revisit` 停展 + `collapse_fanout_over` 停展公共工具叶子，保证 $O(V + E)$ 复杂度 |
| **7** | **误用 ELK 强行排布泳道时序图** | ELK 分层布局会为了减少交叉重排节点纵横位置，彻底破坏“自上而下时间先后顺序”和固定列泳道对齐，导致时序图完全不可读 | 时序视图分离为两条渲染路径：**泳道时序模式走确定性 SVG/HTML 网格时间轴**，**垂直切片结构模式才进 `elk.worker.ts`** |
| **8** | **泛型容器未解包或内建类型污染未解析表** | 把 `Vec<OrderItem>` 的整段类型当成 `Vec` 会丢掉 `Order → OrderItem` 核心业务边；或者把 `Promise`/`Partial`/`Optional` 记成 `UnresolvedRef` 导致 `Audit` 噪音暴增 | 递归遍历泛型参数子树，同时在 Rust 与 `codegraph-langs` 的内建过滤表中覆盖主流容器与工具类型别名，只对内层用户类型发射 `HasField` |

---

## 6. 检出条件（Definition of Done）

### 6.1 分步完成标准

- [ ] **Step 1**：`Relation::HasField` 落入 `codegraph-core`，`EXTRACTOR_VERSION = 7`，`link` / `audit` / `impact` / `FilterOptions` / `ViewRecipe` 全部就位且单测通过。
- [ ] **Step 2**：Rust 与 JS/TS/Go/Java/C++/Python 均能精确抽取字段 `HasField`（含泛型容器解包），同位置不重复发 `References`，且不引入内建容器噪音。
- [ ] **Step 3**：`flow.rs` 与 `domain.rs` 纯计算投影落地，包含全部入口发现、有序调用、环回/汇聚停展、作用域聚焦、脚手架降噪与旧图降级单元测试。
- [ ] **Step 4**：`codegraph-viz-server` 新路由与 `codegraph-viz-web` 新 WASM 方法可用；WASM 产物编译正常且无 `fs`/时钟依赖。
- [ ] **Step 5**：Web 工作台 7 视图可用，`FlowView` 泳道时序清晰可读、可切垂直切片，`DomainView` 类型卡片/四类边样式清晰、复合容器连线保留 `sections` 正交路径；既有 5 视图功能与样式无回归。
- [ ] **Step 6**：MCP 新增 `entry_flow` 与 `domain_model` 工具并写入 `docs/protocol.md`、`docs/design.md`、`README.md`。

### 6.2 自动化门禁（全部必须通过，零警告）

1. `cargo fmt --all -- --check` 退出码 `0`；
2. `cargo clippy --workspace --all-targets -- -D warnings` 退出码 `0`；
3. `cargo test --workspace` 退出码 `0`（零跳过/放宽断言）；
4. `codegraph-viz-web` WASM 目标构建（`cargo check --target wasm32-unknown-unknown -p codegraph-viz-web` 或既定构建脚本）通过；
5. Web 前端门禁（在 `web/` 下）：`npm test` 与 `npm run build` 均退出码 `0`（含独立单文件微视图产物）。

### 6.3 本仓库自举实测检出条件

对 `codegraph` 自身工作区重新执行完整索引（校验 `EXTRACTOR_VERSION = 7` 自动触发重建）并核验以下硬指标：

1. **精度零退化**：运行 `codegraph verify`：
   - 位置精度 = **`100.0%`**；
   - 身份可解释率 = **`100.0%`**；
   - 报告中的 `by_relation` 明确存在 `has_field` 审计计数（`checked > 0`），且位置精度与身份可解释率均为 `100.0%`。
2. **`entry_flow` 自举效果**：
   - 通过 MCP 调用 `entry_flow`（不传 `entry`）：返回候选中能清晰识别 `codegraph-cli::main`、`Bridge::handle`、`tools::call`、`App` 等代表性业务入口（无测试函数混入）；
   - 通过 MCP 与 Web `FlowView` 以 `crates/codegraph-mcp/src/tools.rs::call` 或 `crates/codegraph-viz-server/src/api.rs::Bridge::handle` 为入口：
     - 步骤严格按源码调用行号自顶向下排序（每步可点击跳回精确 `file:line`）；
     - 跨 crate 泳道边界清晰可见（如 `codegraph-mcp` → `codegraph-core` / `codegraph-viz-server` → `codegraph-core`）；
     - 存在递归/公共工具扇出时能正常触发 `BackEdge`/`Revisit`/`is_utility` 停展，无卡顿或无限循环。
3. **`domain_model` 自举效果**：
   - 聚焦 `crates/codegraph-core`：能直观看出 `Graph`、`Node`、`Edge`、`ArchitectureView`、`ArchNode`、`ArchEdge`、`Extractor`（`Port`）等核心领域类型的 `has_field` 组合关系；
   - 对比 `hide_scaffolding = true/false`：开启时能有效隐藏非核心 `*Options` / `*Error` 噪声，关闭时可完整召回；
   - 模拟加载无 `has_field` 的旧图快照：`domain_model` 正常返回且置 `fallback_from_references = true`，不报错、不 panic。
4. **Web 工作台交互与性能**：
   - 浏览器实测 7 个视图 Tab 切换、URL Recipe 拷贝与刷新恢复均正常且向后兼容旧 5 视图 URL；
   - `FlowView` 渲染 400 步泳道图首帧布局 `< 50 ms`；`DomainView` 活跃节点数超过 `250` 时触发预算保护提示；点击任意步骤或类型节点，右侧源码面板精准定位对应源码行。
