# codegraph 第二阶段跨边界业务视图与导航升级设计计划

> 状态：待实施（架构与三项关键决策已锁定）
> 范围：新增 **视图 8：接口契约与跨端通信图（`Contracts`）** 与 **视图 9：数据模型与表读写所有权图（`DataModel`）**，并将顶栏升级为 **3 大类 + 二级子视图条**
> 实施节奏：拆分为 **Phase 2A（接口契约图 + 顶栏导航升级）** 与 **Phase 2B（数据表读写所有权 / 局部 ERD）** 两批落地与验收

---

## 进度总览

| 阶段 | 步骤 | 核心内容 | 状态 |
|---|---|---|---|
| Phase 2A | Step 1 | `codegraph-core` 模型与链接/审计管道扩展（`ApiEndpoint`/`DbTable`、5 种新关系、`ArtifactExtractor`、增量占位物化、`ViewKind`） | 待实施 |
| Phase 2A | Step 2 | 新建 `crates/codegraph-artifacts` 并交付 2A 契约提取器（HTTP 路由/Client、MCP、`.proto`、OpenAPI JSON） | 待实施 |
| Phase 2A | Step 3 | `codegraph-core/src/view/contracts.rs` + Bridge `/api/view/contracts` + WASM `contracts()` + MCP `query_contracts` | 待实施 |
| Phase 2A | Step 4 | Web 顶栏 3 大类 + 32px 二级子视图条升级、`ContractsView.tsx`、`Flow → Path` 联动及 **2A 阶段验收** | 待实施 |
| Phase 2B | Step 5 | `codegraph-artifacts` 引入 Apache-2.0 `sqlparser`，落地 SQL DDL/迁移、Diesel/Prisma/SQLAlchemy 与嵌入式 SQL 提取 | 待实施 |
| Phase 2B | Step 6 | `codegraph-core/src/view/data_model.rs` + Bridge `/api/view/data` + WASM `data_model()` + MCP `query_tables` | 待实施 |
| Phase 2B | Step 7 | Web `DataModelView.tsx`（所有权多域共写视图 / 局部聚合 ERD 双模式 + 诚实空态） | 待实施 |
| Phase 2B | Step 8 | 同步 `design.md`/`protocol.md`/`README.md`、多语言 SQL/ORM 夹具全量回归与 **2B 阶段验收** | 待实施 |

---

## 1. 目标定位、依赖拓扑与实码基线对账

### 1.1 解决的核心业务分析痛点

第一阶段完成了进程内函数级 `EntryFlow` 与类型级 `DomainModel`，但在前后端分离和持久化重业务的代码库中，静态图谱仍会在两处硬边界断开：

1. **网络与协议契约断链**：前端（如 [client.ts](../web/src/api/client.ts)）发起 HTTP 请求或微服务调用 `.proto` RPC 时，AST 只看得到字符串路径或生成桩，无法连通后端 Router（如 [api.rs](../crates/codegraph-viz-server/src/api.rs)）。改接口字段或 URL 路径时，无法评估跨端影响面，也看不出孤立接口与悬空调用（契约漂移）。
2. **数据库表隐性耦合断链**：两个业务模块之间可能没有任何函数调用或 `import`，却同时读写同一张数据库表。只看源码导入图会遗漏“多域共写同一核心表”的强耦合与表结构变更波及范围。
3. **顶层视图扩展承载上限**：工作台已有 7 个平铺 Tab，继续直接追加视图 8、视图 9 会导致 1280–1440px 宽度顶栏拥挤折行，需同步收敛为正交分组导航。

### 1.2 更新后的 Crate 依赖拓扑

严格遵守 [AGENTS.md](../AGENTS.md) §3 向下依赖纪律，**新建独立 crate `crates/codegraph-artifacts`**，使 `sqlparser` 等制品解析依赖与 `codegraph-core` / `codegraph-viz-web` 完全隔离：

```text
                codegraph-cli ──────────────────────────┐
                      │                                 ▼
                codegraph-mcp ──► codegraph-core ◄── codegraph-artifacts
                      ▲                 ▲              (仅此 crate 依赖 sqlparser)
                      │                 ├────────── codegraph-rust
                      │                 ├────────── codegraph-langs
                      │                 ├────────── codegraph-viz-server
                      └─────────────────┴────────── codegraph-viz-web (纯内存 WASM，零 fs / 零 sqlparser)
```

- `codegraph-core` 保持纯同步、零语法解析库依赖；
- `codegraph-viz-web` 仍以 `default-features = false` 编译，体积预算保持不变；
- `codegraph-artifacts` 不得实现图遍历、查询或落盘，只负责从源码及工程制品产出 `FileFragment`（节点、边、`UnresolvedRef`）。

### 1.3 实码基线对账

| 维度 | 当前仓库实码现状 | 第二阶段改造要点 |
|---|---|---|
| **1. 节点与关系枚举** | [graph.rs](../crates/codegraph-core/src/graph.rs) 含 13 种 `NodeKind`、9 种 `Relation`；`SCHEMA_VERSION = 1`；`EXTRACTOR_VERSION = 7` | 新增 `NodeKind::ApiEndpoint` / `DbTable` 与 5 种跨边界关系；保持 `SCHEMA_VERSION = 1` 兼容旧图，`EXTRACTOR_VERSION` 升至 `8` |
| **2. 文件发现与扫描白名单** | [extract.rs](../crates/codegraph-core/src/extract.rs) 与 [index.rs](../crates/codegraph-core/src/index.rs) 按代码扩展名过滤；`sql` 在 `code_tag` 中但无解析器；不支持 `.prisma` 与 OpenAPI JSON | 扩展扫描允许注册的制品文件（`.sql`、`.proto`、`.prisma` 与白名单 OpenAPI/Swagger JSON）；支持源码文件先跑主语言 AST、再追加制品扫描 |
| **3. 跨文件/跨语言链接** | [link.rs](../crates/codegraph-core/src/link.rs) 通过 `UnresolvedRef` 解析跨文件引用，多义丢弃，找不到节点直接丢弃并计入 `missing` | 当 `UnresolvedRef` 目标为 `endpoint:` / `table:` 规范 ID 时，若图内已有定义则直接跨越 `language` 隔离连边；若无定义则由链接阶段确定性物化占位节点（防增量缓存与漂移漏检） |
| **4. 精度审计与影响面** | [audit.rs](../crates/codegraph-core/src/audit.rs) 逐条读源码核对行文本；[query.rs](../crates/codegraph-core/src/query.rs) `DEFAULT_IMPACT_RELATIONS` 走反向边 | 5 种新关系纳入 `DEFAULT_IMPACT_RELATIONS`；`audit.rs::locate()` 针对规范节点放宽匹配规则（允许匹配端点核心路径片段或表名，避免 URL/SQL 引号/大小写误报） |
| **5. 顶层导航与视图数** | [TopBar.tsx](../web/src/components/TopBar.tsx) 平铺 7 个按钮；[recipe.ts](../web/src/state/recipe.ts) 定义 `ViewKind` | `ViewKind` 扩至 9 视图；顶栏改为 3 大类（44px）+ 二级子视图条（32px）；所有旧 `#v=...` URL 100% 向后兼容 |

---

## 2. 核心图模型与抽取管道设计（2A & 2B 共享底座）

### 2.1 共享规范 ID 中间节点与有向边方向设计

跨前端 TypeScript、后端 Rust/Python/Go、IDL、SQL 之间的调用，**绝不直接按函数名猜测跨端连边**，而是统一通过**语言无关（`language: None`）的规范中间节点**精确汇合：

1. **新增 `NodeKind`（[graph.rs](../crates/codegraph-core/src/graph.rs)）**：
   - `ApiEndpoint`（序列化 `"api_endpoint"`，`from_token` 兼容 `"endpoint" | "api_endpoint" | "route"`）；
   - `DbTable`（序列化 `"db_table"`，`from_token` 兼容 `"table" | "db_table"`）。
2. **规范 ID 命名协议**：

| 中间实体 | `id` 格式 | `label` 展示名 | 规范化规则 |
|---|---|---|---|
| HTTP 端点 | `endpoint:http:<METHOD>:<canonical_path>` | `<METHOD> <canonical_path>` | `<METHOD>` 大写；路径参数 `:id` / `{userId}` / `<int:id>` / `${expr}` 统一归一化为 `{param}`；去除 `?query`、锚点与多余尾斜杠 |
| gRPC RPC | `endpoint:rpc:<Package.Service/Method>` | `<Service/Method>` | 来自 `.proto` 的 `package`、`service`、`rpc` |
| MCP 工具 | `endpoint:mcp:<tool_name>` | `<tool_name>` | 与 `tools/list` 注册名严格一致 |
| 数据库表 | `table:<normalized_name>` | `<normalized_name>` | 去除反引号/双引号/方括号并转小写；若含显式 schema 前缀按 `schema.table` 或统一表名规则归一（默认保留短名，无外键 schema 时同名归一） |

3. **新增 `Relation`（5 种）与统一流向语义**：
   为了让现有 `trace_paths(from, to)`、`impact(target)`、`architecture_view` 无需特殊分支即可**自动跨端穿透**，边方向必须沿调用/依赖流保持单向一致：

   - **`CallsEndpoint`**（`"calls_endpoint"`）：`ClientFn/File --[calls_endpoint]--> ApiEndpoint`（发起调用处为 `file:line`）；
   - **`HandledBy`**（`"handled_by"`）：`ApiEndpoint --[handled_by]--> ServerHandlerFn/File`（路由注册/处理器绑定处为 `file:line`）；
     > **关键流向效果**：前端函数 `HttpBridgeClient::arch` `--[calls_endpoint]-->` `endpoint:http:GET:/api/view/arch` `--[handled_by]-->` `Bridge::api`（或对应处理函数）。正向走 `trace_paths` 可直接从前端走到后端；反向走 `impact` 改后端接口可直接波及 `web/src/api/client.ts`；`architecture_view` 无需额外规则即自动连出 `web → codegraph-viz-server` 聚合跨组边！
   - **`ReadsTable`**（`"reads_table"`）：`Fn/File --[reads_table]--> DbTable`；
   - **`WritesTable`**（`"writes_table"`）：`Fn/File --[writes_table]--> DbTable`；
   - **`ForeignKey`**（`"foreign_key"`）：`ChildTable --[foreign_key]--> ParentTable`。

4. **纳入 `FilterOptions` 与 `DEFAULT_IMPACT_RELATIONS`**：
   - 5 种新关系全部加入 `FilterOptions::default().relations` 与 `DEFAULT_IMPACT_RELATIONS`；
   - `ArchOptions` 聚合文件间跨边界关系时，能自动将经由 `ApiEndpoint` 或共写 `DbTable` 连通的文件边计入跨模块依赖。

### 2.2 增量保真与占位节点物化机制

在 [index.rs](../crates/codegraph-core/src/index.rs) 的增量缓存模型中，未改动的文件会原样复用其旧分片。如果前端文件与后端路由文件各自往图里 `add_node(ApiEndpoint)`，不仅会产生多个定义归属文件，而且当其中一侧被删除/增量跳过时极易被覆盖或丢失元数据。因此强制采用**“定义归文件、引用走链接、缺省即占位”**两阶段协议：

1. **权威定义方（单文件抽取阶段）**：
   - 只有**路由定义 / MCP 工具注册 / `.proto` / OpenAPI JSON / SQL DDL / ORM Schema** 直接产出 `ApiEndpoint` 或 `DbTable` 节点，并同时产出 `HandledBy` / `ForeignKey`（其中 `ForeignKey` 可产出 `UnresolvedRef { relation: ForeignKey, name: "table:<parent>" }`）边，节点 `file:line` 锚定权威定义位置（若同时存在 OpenAPI/DDL 与框架路由，定义合并优先级确定性规定：**DDL/Schema/.proto > 框架路由 > OpenAPI 镜像**）。
2. **调用/读写方（单文件抽取阶段）**：
   - 前端 `fetch`/HTTP Client、源码嵌入式 SQL 读写**不直接构造** `ApiEndpoint`/`DbTable` 节点，而是产出一个规范引用：
     ```rust
     UnresolvedRef {
         src: owner_fn_or_file_id,
         relation: Relation::CallsEndpoint, // 或 ReadsTable / WritesTable
         name: "endpoint:http:GET:/api/view/arch".into(), // 完整规范 ID
         qualifier: String::new(),
         file: rel_path,
         line,
     }
     ```
3. **链接阶段解析与确定性占位物化（[link.rs](../crates/codegraph-core/src/link.rs)）**：
   - `link_into` 识别到 `relation` 为 `CallsEndpoint | ReadsTable | WritesTable | ForeignKey` 且 `reference.name` 以 `endpoint:` 或 `table:` 开头时：
     - **跳过语言隔离限制**（JS/TS 前端调 Rust 后端合法）；
     - 若 `graph.node(&reference.name)` 已存在（有真实定义方），直接落 `Confidence::Inferred` 边（若由 DDL/同文件直接定义则为 `Extracted`）；
     - 若图中尚无该规范节点（例如只有前端调用但无后端路由 = **契约漂移 `DanglingClient`**；或只有 ORM 遗留查询但仓库无对应迁移 DDL = **`ImplicitTable`**），链接阶段按确定性顺序自动物化一个占位节点（`file: reference.file, line: reference.line, signature: Some("unresolved_endpoint")` 或 `Some("implicit_table")`）再落边——既保证 `Graph::validate()` 零悬空边，又能让 `ContractsView` 与 `DataModelView` 精确标出契约缺失与隐式表。

### 2.3 独立插件 Crate `crates/codegraph-artifacts`

1. **扩展核心抽取抽象（[extract.rs](../crates/codegraph-core/src/extract.rs)）**：
   - 新增 `ArtifactFileKind`（`Proto` / `Sql` / `Prisma` / `OpenApiJson`）与 `ArtifactExtractor` Trait：
     ```rust
     pub trait ArtifactExtractor: Send + Sync {
         fn name(&self) -> &'static str;
         /// 识别独立非 AST 制品文件（.sql / .proto / .prisma / openapi*.json）。
         fn detect_artifact(&self, path: &str) -> Option<ArtifactFileKind>;
         /// 解析独立制品文件产出 FileFragment。
         fn extract_artifact(&self, path: &str, source: &str) -> Result<FileFragment>;
         /// 在已解析源码文件的既有 FileFragment 基础上，补充契约或表读写分片（只读源码与已有节点列表，不改 AST 既有节点）。
         fn enrich_source(
             &self,
             file: &SourceFile<'_>,
             existing: &FileFragment,
         ) -> Result<FileFragment>;
     }
     ```
   - 在 [index.rs](../crates/codegraph-core/src/index.rs) `process_files()` 中：
     - 独立制品文件直接交 `ArtifactExtractor::extract_artifact`，并像普通源码一样进入 `FileStamp` 增量复用；
     - 普通源码文件先跑 Rust / `codegraph-langs` AST 提取，再串行（同线程局部）跑 `ArtifactExtractor::enrich_source` 并把产出的边与 `UnresolvedRef` 追加合并进该文件的 `FileFragment`，增量复用逻辑零改造即可直接覆盖制品边！
2. **扫描安全与扩展白名单（`scan_files`）**：
   - `scan_files` 新增接纳 `.sql`、`.proto`、`.prisma`，以及文件名精确匹配白名单的 OpenAPI JSON（文件名小写为 `openapi.json`、`swagger.json` 或满足 `openapi.*.json` / `*.openapi.json`）——**严禁打开通用 `.json` 扫描**，彻底规避 `package-lock.json`、`tsconfig.json`、`graph.json` 污染。
3. **第三方依赖登记**：
   - 仅 `crates/codegraph-artifacts/Cargo.toml` 引入 `sqlparser`（Apache-2.0 许可证，开启最小必要特性 `serde` 关闭可选重型特性，Phase 2B 接入；Phase 2A 可仅含骨架零外部解析依赖）。

---

## 3. Phase 2A 详细设计：接口契约图（`ContractsView`）与顶栏导航升级

### 3.1 2A 契约提取覆盖范围与保守边界

| 协议与来源 | 静态提取匹配规则（宁漏不猜） | 产出的端点与边 |
|---|---|---|
| **Rust HTTP 路由** | Axum `Router::route("/path", get(handler).post(handler2))` / `.nest("/prefix", ...)`；Actix `#[get("/path")]`；**显式方法-路径分支匹配**（如 `("GET", "/api/status") => ...`，覆盖本仓 `codegraph-viz-server/src/api.rs`） | `NodeKind::ApiEndpoint`（归属路由文件对应行）+ `HandledBy` 指向对应 Handler 函数（若为内联 match arm，指向所在分发方法 `Bridge::api` 或处理函数） |
| **JS/TS / Python / Go / Java HTTP 路由** | Express/Fastify `app.get("/...", handler)`；FastAPI `@app.get("/...")`；Gin `r.GET("/...", handler)`；Spring `@RequestMapping` / `@GetMapping` | 同上 |
| **HTTP Client 调用** | 浏览器/TS `fetch("/api/...")`、`axios.get/post("/...")`、封装调用如 `this.request(\`/api/...\`)`；Rust `reqwest::Client::get/post("...")` | `UnresolvedRef { relation: CallsEndpoint, name: "endpoint:http:..." }`（从调用包裹函数中定位外层所属符号 `src`） |
| **MCP 工具契约** | 扫描 `tools/list` 注册列表与分发器（如 `"name": "entry_flow"` 配合 `"entry_flow" => ...`） | `NodeKind::ApiEndpoint`（`endpoint:mcp:<name>`）+ `HandledBy` 指向处理函数 |
| **Protobuf `.proto`** | 轻量词法级扫描 `package`、`service Name { rpc Method(...) returns (...); }` | `NodeKind::ApiEndpoint`（`endpoint:rpc:<Pkg.Service/Method>`，归属 `.proto` 定义行） |
| **OpenAPI JSON** | 解析 `openapi.*.json` / `swagger.json` 顶层 `paths` 对象的路由键与 HTTP Method 键 | `NodeKind::ApiEndpoint`（附带 `operationId` / `summary` 作为 `signature`） |

**保守边界**：
- 凡 URL 完全是未知变量（如 `fetch(url)` 无字面量前缀）或无法识别出以 `/` 开头的稳定路径字面量，一律跳过，绝不硬编空端点；
- 模板字符串如 `` `/api/view/arch?${queryString(...)}` `` 自动剥离 `?` 后查询串，仅保留路径 `` `/api/view/arch` ``；`` `/api/users/${id}` `` 归一化为 `/api/users/{param}`；
- 多层嵌套路由拼接超过 2 层动态拼接时保守丢弃或记录诊断 warning，不猜路径。

### 3.2 核心视图投影（`codegraph-core/src/view/contracts.rs`）

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractProtocol { Http, Rpc, Mcp }

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractHealth {
    /// 同时存在调用方与处理方（已联通）。
    Connected,
    /// 仅有调用方，缺少对应路由/定义（悬空调用 / 契约漂移）。
    DanglingClient,
    /// 仅有服务端暴露/契约定义，仓库内未发现直接调用方（可能是外部消费端或孤立接口）。
    OrphanServer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ContractOptions {
    pub filters: FilterOptions,
    /// 过滤协议；空数组表示全部。
    pub protocols: Vec<ContractProtocol>,
    /// 健康状态过滤；空数组表示全部。
    pub health: Vec<ContractHealth>,
    /// 作用域过滤（文件路径/分组前缀，匹配调用方或处理方之一）。
    pub scope: Option<String>,
    /// 路径或端点名前缀过滤（如 `/api/`）。
    pub path_prefix: Option<String>,
    /// 最多返回端点数（10..=200，默认 100）。
    pub limit: usize,
}
```

输出 `ContractsView`：
- `summary`: `{ total_endpoints, connected_count, dangling_client_count, orphan_server_count }`；
- `client_groups`: Vec<`ContractContainer`>（左栏调用方容器，按 `group_of(file)` 聚合）；
- `server_groups`: Vec<`ContractContainer`>（右栏处理方容器，按 `group_of(file)` 聚合）；
- `endpoints`: Vec<`ContractEndpointCard`>（含 `id`, `protocol`, `method`, `path`, `label`, `health`, `file`, `line`, `signature`, `caller_count`, `handler_count`）；
- `parties`: Vec<`ContractPartyNode`>（参与连线的去重调用方/处理方符号节点，含 `side: Client | Server`, `container_id`, `id`, `label`, `kind`, `file`, `line`）；
- `edges`: Vec<`ContractEdge`>（含 `src`, `dst`, `relation`, `confidence`, `file`, `line`）；
- `truncated: bool`、`total_count: usize`。

### 3.3 Web 工作台视图 8（`ContractsView`）与顶栏三类导航升级

#### 1. 三段式 ELK 水平契约图（`web/src/views/ContractsView.tsx`）
- 布局结构：`ELK layered (RIGHT)`：
  - **左栏**：调用方模块复合容器（如 `web`）与调用函数卡片（如 `HttpBridgeClient::arch`）；
  - **中栏**：契约总线卡片（展示协议徽章 `HTTP`/`MCP`/`RPC`、方法+路径、健康态：`✓ 已联通` 绿、`⚠ 悬空调用` 红、`○ 无站内调用方` 灰）；
  - **右栏**：服务端模块复合容器（如 `codegraph-viz-server` / `codegraph-mcp`）与路由/Handler 卡片；
- 交互能力：
  - 顶部工具栏展示健康汇总与一键筛选胶囊（`全部` / `仅已联通` / `仅漂移/孤立` + 协议筛选），严格 `nowrap`；
  - 点击任意契约连线或卡片：右侧 Inspector 直接定位至调用处 `fetch` / 路由定义行；点击任意端点支持一键切换 `Blast Radius` 展示跨端爆炸半径。

#### 2. 顶栏 3 大类 + 32px 二级子视图条升级（`TopBar.tsx` + `styles.css`）
- **主顶栏（高度保持 `44px`）**：
  - 将原 7 个 Tab 替换为 **3 个正交大类按钮**：
    1. **`模块结构`**：`architecture`（分层架构） / `dsm`（DSM） / `treemap`（Treemap）
    2. **`调用流转`**：`flow`（执行流） / `butterfly`（蝴蝶流） / `path`（路径追踪）
    3. **`领域与契约`**：`domain`（领域模型） / `contracts`（接口契约） / `data_model`（数据表，在 2B 启用或 2A 先显示「2B 规划中」占位直到 2B 上线）
  - 点击大类切换至该大类默认视图或最近访问子视图（`lastViewInCategory` 本地记忆），保留后退/前进、面包屑、`Audit`/`Blast`、`Ctrl K`、主题切换与左右栏折叠按钮。
- **二级子视图条（高度 `32px`，紧贴主顶栏下方）**：
  - 仅占 32px 紧凑行高，显示当前大类的 3 个子视图胶囊（一键 1-click 切换，零下拉菜单开销）；
  - **右对齐上下文跨视图快捷动作**：
    - 在 `执行流` 且已选中 `entry` 时，提供 **`在路径追踪中查下游 →`**（一键携带 `from = entry` 跳入 `路径追踪`）；
    - 在 `接口契约` 且选中某端点的服务端 Handler 时，提供 **`展开执行流 →`**（一键以该 Handler 为入口跳入 `执行流`）。
- **URL Recipe 向后兼容**：
  - `ViewKind` 保持扁平序列化值 `architecture | dsm | treemap | flow | butterfly | path | domain | contracts | data_model`；
  - 顶栏大类由 `categoryOfView(recipe.view)` 纯函数派生，**不改动 URL Schema 中的 `v=` 字段语义**，所有旧书签链接 `100%` 兼容。

#### 3. 2A 跨端暴露与 MCP 工具 #15
- HTTP Bridge：`GET /api/view/contracts?protocols=...&health=...&scope=...&path_prefix=...&limit=100`；
- WASM：`VizEngine::contracts(options_json: &str)`；
- MCP 工具 #15 `query_contracts`：支持按 `protocol`、`health`（`connected`/`dangling_client`/`orphan_server`）、`path_prefix`、`scope`、`limit`（默认 40）查询，返回紧凑 JSON `{ summary, endpoints: [{ id, protocol, label, health, file, line, callers: [...], handlers: [...] }], truncated, hints }`，所有端点及调用/处理位置带 `file:line`。

---

## 4. Phase 2B 详细设计：数据模型与表读写所有权图（`DataModelView`）

### 4.1 SQL 与 ORM 静态提取规则（`crates/codegraph-artifacts/src/data.rs`）

1. **SQL DDL 与迁移脚本（`.sql`）**：
   - 使用 Apache-2.0 的 `sqlparser`（遍历支持通用 `GenericDialect` 与 `PostgreSqlDialect`/`MySqlDialect`/`SQLiteDialect` 回退）解析 `.sql` 文件：
     - `CREATE TABLE <name> (...)`：产出 `NodeKind::DbTable`（`id = "table:<name>"`，`signature` 汇总前 8 列关键字段名与类型如 `id: bigint PK, user_id: bigint FK`），内部列级 `REFERENCES <parent>` 与表级 `FOREIGN KEY (...) REFERENCES <parent>` 产出 `UnresolvedRef(ForeignKey -> table:<parent>)`；
     - `ALTER TABLE <child> ADD CONSTRAINT ... FOREIGN KEY (...) REFERENCES <parent>`：产出 `ForeignKey`；
     - `INSERT` / `UPDATE` / `DELETE` / `MERGE` 迁移数据语句：按需抽出 `WritesTable`（归属该 `.sql` 文件节点）。
2. **ORM Schema 定义提取（源码 `enrich_source` 与独立 `.prisma`）**：
   - **Diesel（Rust `src/schema.rs`）**：识别 `diesel::table! { <name> (...) { ... } }` 产出 `DbTable` 节点与字段摘要，识别 `diesel::joinable!(<child> -> <parent> (...))` 产出 `ForeignKey`；
   - **Prisma（`*.prisma`）**：解析 `model <Name> { ... }`（优先读 `@@map("...")` 确定物理表名，否则小写/原名归一），从 `@relation(...)` 抽取 `ForeignKey`；
   - **SQLAlchemy（Python）**：识别含 `__tablename__ = "<name>"` 的类定义产出 `DbTable`，扫描字段 `ForeignKey("<target>.<col>")` 产出 `ForeignKey`。
3. **源码嵌入式 SQL 与 ORM 读写所有权提取（`enrich_source`）**：
   - **先预筛、再归一化、后 AST 校验（零误报关键）**：
     1. 利用 AST 或单文件字面量提取函数体内的字符串字面量，先检查是否包含 SQL 动词边界（`SELECT `、`INSERT INTO `、`UPDATE `、`DELETE FROM `、`FROM `、`JOIN `）；
     2. 将常见驱动占位符（`$1`、`$2`、`?`、`:name`、`%(name)s`、`%s`、`{}`）归一化为合法占位字面量 `0` 或 `'p'`；
     3. 交给 `sqlparser::Parser::parse_sql` 解析——**凡无法解析为合法 SQL AST 的普通提示文本/日志字符串一律丢弃**；
     4. 从 AST 递归提取表名（涵盖 CTE `WITH` 排除虚拟临时表别名、普通 `SELECT`/`JOIN` → `ReadsTable`，`INSERT`/`UPDATE`/`DELETE` → `WritesTable`），挂载到当前外层函数/方法节点上（找不到外层函数时挂文件节点）。
   - **常见 ORM 写/读模式补充**（精确字面量识别）：Diesel `.load`/`diesel::insert_into(<table>)`/`diesel::update(<table>)`/`diesel::delete(<table>)`（将 `table` 映射到已识别的 Diesel 表）。

### 4.2 核心视图投影（`codegraph-core/src/view/data_model.rs`）

```rust
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataViewMode {
    /// 表读写所有权视图：突出模块 ↔ 表的读/写关系与多域共写风险。
    #[default]
    Ownership,
    /// 局部聚合 ERD（Viewpoint）：围绕 focus_table 或 scope 展开 1-2 跳外键结构。
    Erd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TableOwnershipStatus {
    /// 仅由单个业务分组写入（健康边界）。
    SingleOwner,
    /// 仅有读取方（如只读配置表/视图）。
    ReadOnly,
    /// 被 2 个及以上顶层业务分组同时写入（高风险隐性耦合）。
    SharedWrite,
    /// 代码里有读写，但未扫描到 DDL/ORM 表定义（隐式表）。
    ImplicitOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DataModelOptions {
    pub filters: FilterOptions,
    pub mode: DataViewMode,
    /// Viewpoint 焦点表（如 `table:orders` 或 `orders`）；Erd 模式下默认若未指定则取最高共写/中心度表 1-2 跳切片。
    pub focus_table: Option<String>,
    /// 仅看与指定模块/分组有关的读写表与关联外键。
    pub scope: Option<String>,
    /// 仅展示存在多域共写（SharedWrite）的危险表。
    pub shared_writes_only: bool,
    /// Erd 模式下外键展开跳数（1..=2，默认 1）。
    pub erd_hops: usize,
    /// 最大表节点数（10..=200，默认 80）。
    pub limit: usize,
}
```

### 4.3 Web 视图 9（`DataModelView.tsx`）与 MCP 工具 #16（`query_tables`）

1. **Web 工作台 `DataModelView.tsx`**：
   - **所有权模式（默认）**：左侧/上游业务模块复合容器（含触发读写的函数/文件节点）↔ 右侧/核心数据表卡片；
     - `WritesTable` 使用醒目实线箭头，`ReadsTable` 使用青蓝虚线箭头；
     - 表卡片展示物理表名、列摘要、`读 N / 写 M`、写入分组数，存在跨分组共写时卡片边框标红并显示 **`⚠ 多域共写（N 域）`**；
   - **局部 ERD 模式（Viewpoint）**：借用 `tbls` 视角切片思想，避免全库几百张表变毛线球——通过点选某表卡片「展开 1–2 跳 ERD」或筛选 `scope`，仅渲染核心表群 + `ForeignKey` 外键连线 + `columns_summary`；
   - **诚实空态**：对不包含任何数据库表/SQL/ORM 的纯工具仓库（如当前本仓库），清晰提示“当前工作区未扫描到数据库 DDL、ORM Schema 或表读写操作（支持 `.sql` / Diesel / Prisma / SQLAlchemy / 嵌入式 SQL）”，并支持一键隐藏/切换至其他视图。
2. **HTTP Bridge / WASM / MCP**：
   - Bridge：`GET /api/view/data?mode=ownership|erd&focus_table=...&scope=...&shared_writes_only=0&erd_hops=1&limit=80`；
   - WASM：`VizEngine::data_model(options_json: &str)`；
   - MCP 工具 #16 `query_tables`：支持按 `table`（查单表读写所有权及外键邻域）、`scope`、`shared_writes_only`、`limit`（默认 40）查询，返回紧凑 JSON `{ summary: { total_tables, shared_write_count, implicit_count }, tables: [{ id, label, ownership_status, writer_groups, readers: [...], writers: [...], foreign_keys: [...], file, line }], truncated, hints }`。

---

## 5. 具体实现路径

### Phase 2A（Step 1 → Step 4，完成后即可独立验收）

- **Step 1：`codegraph-core` 模型与基础管道扩展**
  - 修改 [graph.rs](../crates/codegraph-core/src/graph.rs)：`NodeKind` 新增 `ApiEndpoint` / `DbTable`；`Relation` 新增 `CallsEndpoint` / `HandledBy` / `ReadsTable` / `WritesTable` / `ForeignKey`（更新 `is_symbol`/排序/别名解析）；
  - 修改 [manifest.rs](../crates/codegraph-core/src/manifest.rs)：`EXTRACTOR_VERSION` 递增为 `8`；
  - 修改 [extract.rs](../crates/codegraph-core/src/extract.rs)：新增 `ArtifactFileKind`、`ArtifactExtractor` 与规范 ID 辅助函数；
  - 修改 [link.rs](../crates/codegraph-core/src/link.rs) 与 [index.rs](../crates/codegraph-core/src/index.rs)：接入 `ArtifactExtractor` 列表与源码补充扫描 pass、扩展白名单制品发现；`link_into` 补齐跨语言 `endpoint:` / `table:` 链接与确定性占位节点物化；
  - 修改 [audit.rs](../crates/codegraph-core/src/audit.rs)：针对 5 种新关系接入默认审计与位置口径匹配；
  - 修改 [query.rs](../crates/codegraph-core/src/query.rs) & [view/mod.rs](../crates/codegraph-core/src/view/mod.rs)：更新 `DEFAULT_IMPACT_RELATIONS`、`FilterOptions`、`ViewKind`（新增 `Contracts` / `DataModel`）与 `ViewRecipe`。
- **Step 2：新建 `crates/codegraph-artifacts` 与 2A 契约提取**
  - 在工作区 `Cargo.toml` 注册 `crates/codegraph-artifacts`；
  - 实现 HTTP 服务端路由（Rust Axum/Actix/`match (method, path)` + JS/TS Express + Python FastAPI + Go Gin + Spring）、HTTP 客户端（`fetch`/`axios`/`reqwest` 及带 `/api/` 字面量的内部请求方法）、MCP 工具契约、`.proto` 与白名单 OpenAPI JSON 提取；
  - 在 `codegraph-cli` 与 `codegraph-mcp` 注册 `ArtifactExtractor`，补充本仓 `web/src/api/client.ts` ↔ `codegraph-viz-server/src/api.rs` 端到端链路测试。
- **Step 3：核心 `contracts.rs` + Bridge + WASM + MCP `query_contracts`**
  - 新增 `crates/codegraph-core/src/view/contracts.rs`（含契约健康度统计、三段容器投影与单测）；
  - `codegraph-viz-server` 新增 `/api/view/contracts`，`codegraph-viz-web` 新增 `VizEngine::contracts()`；
  - `codegraph-mcp/src/tools.rs` 新增工具 #15 `query_contracts` 及单测。
- **Step 4：Web 顶栏三类导航升级与 `ContractsView`（2A 阶段验收）**
  - `TopBar.tsx` 改造为 3 大类（`模块结构` / `调用流转` / `领域与契约`）+ 紧贴下方 32px 二级子视图条，保持全部旧 URL Hash 兼容；
  - 新增 `web/src/views/ContractsView.tsx`（三段式 ELK 水平流 + 协议/健康过滤 + 右侧源码面板跳转）；
  - 补齐 `FlowView` → `PathView` 上下文联动跳转；
  - **执行 2A 全量检查点验收**（见 §7.1）。

### Phase 2B（Step 5 → Step 8，基于 2A 底座独立交付验收）

- **Step 5：`sqlparser` 与 SQL/ORM 静态提取**
  - 在 `crates/codegraph-artifacts/Cargo.toml` 接入 Apache-2.0 `sqlparser`；
  - 实现 `.sql` DDL/迁移解析、Diesel `table!`/`joinable!`、Prisma `.prisma`、SQLAlchemy 模型解析，以及源码嵌入式 SQL 预筛 + 占位符归一化 + AST 校验读写提取，配多语言单元测试夹具。
- **Step 6：核心 `data_model.rs` + Bridge + WASM + MCP `query_tables`**
  - 新增 `crates/codegraph-core/src/view/data_model.rs`（`SingleOwner`/`ReadOnly`/`SharedWrite`/`ImplicitOnly` 诊断、Viewpoint 局部 1–2 跳 ERD 投影及单测）；
  - `codegraph-viz-server` 新增 `/api/view/data`，`codegraph-viz-web` 新增 `VizEngine::data_model()`；
  - `codegraph-mcp/src/tools.rs` 新增工具 #16 `query_tables` 及单测。
- **Step 7：Web `DataModelView` 实现**
  - 新增 `web/src/views/DataModelView.tsx`（所有权模式 / Viewpoint 局部 ERD 切换、`⚠ 多域共写` 高亮、表节点点击直达 DDL/ORM 与读写源码、无 DB 表工作区的诚实空态），接入 `Domain` 同大类的 `领域与契约` 二级条。
- **Step 8：文档同步与 2B 全量验收**
  - 同步更新 [docs/design.md](../docs/design.md)（依赖表中登记 `sqlparser` 用途与 Apache-2.0 许可证，补齐新节点/边/视图文档）、[docs/protocol.md](../docs/protocol.md)（新增 §4.15 `query_contracts` 与 §4.16 `query_tables`）与 [README.md](../README.md)（更新 9 视图与 16 工具）；
  - **执行 2B 全量门禁 + 多语言 SQL/ORM 夹具端到端 + 浏览器视觉验收**（见 §7.2）。

---

## 6. 硬约束规范与核心避坑点清单

### 6.1 硬约束规范

1. **依赖与 WASM 红线**：`sqlparser` **严禁**出现在 `codegraph-core` 或 `codegraph-viz-web` 的依赖树中；`codegraph-viz-web` 仍保持零磁盘 I/O 与 `< 500 KB` 尺寸预算。
2. **源码安全与代码质量**：全仓保持 `#![forbid(unsafe_code)]`，非测试代码禁止 `unwrap()`/`expect()` 与核心层打印；所有输出排序完全确定性，严禁依赖 `HashMap` 迭代顺序。
3. **保守抽取原则**：动态构造的 URL/SQL 一律不猜；所有视图与 MCP 结果受预算上限约束并带可核实的 `file:line`。
4. **布局与 UI 高度红线**：ELK 仅运行在 Web Worker 并保留 `sections` 转绝对坐标；`ReactFlow` 复合容器视图统一配置 `elevateNodesOnSelect={false}`；主顶栏（44px）+ 二级子视图条（32px）合计仅多占 `32px`，必须复验 900px 屏高下左侧栏不被裁切。
5. **公开仓库卫生规范**：所有代码、注释、文档与测试夹具禁止出现本机路径、隐私信息或私有参考仓名称/路径（[AGENTS.md](../AGENTS.md) §7）。

### 6.2 核心避坑点清单

| 编号 | 陷阱描述 | 隐患后果 | 规避方案 |
|---|---|---|---|
| **1** | **跨端有向边方向画反** | 若把后端路由设为 `Handler --[exposes]--> ApiEndpoint`，会造成 `Client → Endpoint ← Handler` 对撞死胡同，`trace_paths` 无法从前端穿到后端，`impact` 改后端也穿透不到前端 | 严格定义 **`ClientFn --[calls_endpoint]--> ApiEndpoint --[handled_by]--> HandlerFn`**，保证全链单向贯通 |
| **2** | **多端分片直建同名中间节点与增量覆盖** | 前端、后端、OpenAPI 若各自 `add_node(ApiEndpoint)`，增量更新未变文件时会互相覆盖元数据；删除后端后旧节点留在前端分片里掩盖漂移 | 仅定义方产出节点；调用/读写方发 `UnresolvedRef`，由链接阶段匹配或物化带 `unresolved_endpoint`/`implicit_table` 标记的占位节点 |
| **3** | **`audit.rs::locate()` 位置核对误报** | 归一化路径 `/api/users/{param}` 在源码里实际写的是 `/api/users/${userId}`，表节点规范名是 `table:users` 而源码写 `FROM "Users"`——若拿 `dst.label` 原串做 `contains` 匹配，`verify` 会误报未定位 | `audit.rs::locate()` 对 `CallsEndpoint`/`HandledBy` 按端点最后一段/静态路径前缀核对；对表关系按忽略大小写和引号的表短名核对 |
| **4** | **封装型 HTTP Client 漏检或动态 URL 误报** | 如本仓 `web/src/api/client.ts` 使用 `this.request("/api/...")` 而非裸 `fetch`；若只认 `fetch()` 会漏掉全仓自举链路，若过宽匹配任意字符串又会产生假阳性 | 匹配直接客户端 API（`fetch`/`axios`/`reqwest`）+ 显式方法调用且首个参数含 `/api/` 或 `/v\d+/` 字面量前缀的路由串；纯变量调用保守跳过 |
| **5** | **JSON 文件盲扫拖垮索引速度** | 把所有 `.json` 交给 OpenAPI 提取器会把大型前端仓的 `package-lock.json`、i18n JSON 全扫一遍 | `ArtifactExtractor::detect_artifact` 对 JSON 严格白名单（仅 `openapi*.json` / `swagger*.json` / `*.openapi.json`）且检查体积上限 |
| **6** | **源码嵌入式 SQL 假阳性** | 代码日志/提示语常含 `SELECT ... FROM ...`（如英文错误文案 `"select item from list"`），直接正则提取会生成大量幽灵表 | **三段门禁**：关键字粗筛 → 占位符替换为合法 SQL 字面量 → `sqlparser` AST 解析通过才产出 `ReadsTable`/`WritesTable` |
| **7** | **导航升级导致旧 URL 失效或屏高不足** | 更改 `ViewKind` 枚举值会让历史链接失效；过厚的二级菜单会压扁画布并让 900px 屏高左侧栏重现裁切 | `ViewKind` 保持扁平标识不变，大类仅做 UI 分组；二级条限制在 `32px` 高并与 `LeftSidebar` 实测联动 |
| **8** | **视图 9（DataModel）在无数据库仓库中表现不佳** | 纯前端/CLI 仓库（含本仓）没有 SQL/ORM 文件，若只渲染空白画布会被误判为崩溃 | 独立识别 `total_tables === 0` 状态，呈现明确的能力边界说明与可支持数据源列表 |

---

## 7. 检出条件（分阶段验收标准）

### 7.1 Phase 2A 检出条件

1. **自动化门禁**：
   - `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全绿；
   - `cargo check --target wasm32-unknown-unknown -p codegraph-viz-web` 通过且确认 `sqlparser` 未进入 `codegraph-core`/`codegraph-viz-web` 依赖树；
   - `web/` `npm test` 与 `npm run build` 通过。
2. **本仓自举实测**：
   - 对本仓库重跑 `codegraph index` 与 `codegraph verify`：位置精度与身份可解释率均保持 **`100.0%`**，且审计报告明确列出 `calls_endpoint` 与 `handled_by` 计数；
   - 打开 `ContractsView` 与调用 MCP `query_contracts`：能自动打通 [client.ts](../web/src/api/client.ts) ↔ [api.rs](../crates/codegraph-viz-server/src/api.rs) 全部 HTTP `/api/...` 端点（可准确识别是否联通或漂移），同时列出 `codegraph-mcp` 的 14–15 个 MCP 工具契约；
   - 对任意服务端接口 handler（或端点）运行 `impact` 与 `trace_paths`，验证能跨语言穿透命中前端调用处与触发入口；
   - 浏览器 1440×900 与 ~920px 实测：3 大类顶栏 + 32px 二级子视图条单行整洁、不遮挡左侧栏底部选项；旧 `#v=flow`/`#v=domain` URL 无损恢复；0 console error、0 failed request。

### 7.2 Phase 2B 检出条件

1. **自动化门禁与依赖审计**：
   - 四条 Rust 门禁 + `wasm32` 检查 + Web 构建全绿；确认 `sqlparser` 仅被 `crates/codegraph-artifacts` 依赖且许可证（Apache-2.0）已登记在 [design.md](../docs/design.md)。
2. **多语言 SQL/ORM 夹具端到端实测**：
   - 构造覆盖 `.sql` DDL 迁移（含 PK/FK）、Diesel `schema.rs`、`.prisma`、SQLAlchemy 模型及 Rust/TS/Python 嵌入式 SQL 的集成夹具；
   - `codegraph verify` 对夹具索引的位置精度与身份可解释率保持 **`100.0%`**（覆盖 `reads_table`/`writes_table`/`foreign_key`）；
   - `DataModelView` 与 MCP `query_tables` 能准确识别跨业务分组写同一表的 `SharedWrite`（多域共写）并能在 Viewpoint 局部 ERD 中展开 1–2 跳外键与精准源码行；
   - 本仓打开 `DataModelView` 显示诚实空态说明，浏览器 0 console error。
