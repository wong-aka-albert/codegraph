# CodeGraph 大仓库可视化升级：架构图逐级钻取、柔性护栏与 DSM 全量矩阵实施方案（详细执行蓝图）

> **状态**：已实施并验收（Step 1 → Step 6 全部完成；单根大目录口径见 §2「孤立节点口径」：只与自己内部有依赖的分组仍留在主图）  
> **适用对象**：本方案面向所有实现者（包括较轻量级的编码模型）。所有文件目录、Rust / TypeScript 类型与函数签名、算法步进、边界防呆规则、必写单测与验收命令已全部写定。  
> **执行纪律**：严格按 **Step 1 → Step 6** 顺序串行实施。**禁止跳步、禁止越界改依赖、统一采用新口径（不保留双轨兼容分支或死代码，涉及既有调用点与测试同步更新）、禁止在工作台里保留浏览器原生 `window.confirm` 弹窗。**

---

## 0. 硬红线与设计纪律

1. **零新增第三方依赖（见 [AGENTS.md](../AGENTS.md) §3 & §8）**：
   - 本批次 **不新增** 任何 Rust crate 或 npm 包依赖；
   - `codegraph-core` 与 `codegraph-viz-web` 依赖树必须继续保持零 `fs` / `toml` / `sqlparser` / `ignore` / `notify` / `codegraph-artifacts`；
   - `codegraph-viz-server` 保持只读、仅监听回环地址 `127.0.0.1`、不含图算法（图算法全留在 `codegraph-core`）。
2. **单一口径、不留历史包袱**：
   - **不引入 `ArchExpandMode` 双模式**：`architecture_view` 统一只做逐级一层展开；直接删除旧 `append_expanded_nodes` 与旧 `display_pair`；不加 `expand_mode` HTTP / WASM / URL 参数，前端工具栏不留「逐级 / 全展」切换按钮；
   - **`ArchNode.direct_child_count` 为必填字段**：Rust 定义 `pub direct_child_count: usize`，TypeScript 定义 `direct_child_count: number`（非可选）；`expansion.ts` 与 `archAutoExpand.ts` 直接读取 `node.direct_child_count`，不做 `typeof ... === "number"` 兜底；
   - **DSM 默认上限全栈统一为 `0`（全部不截断，受 `DSM_MAX_LIMIT = 20_000` 封顶）**：删除 `DSM_DEFAULT_LIMIT` 与 `1_000` / `200` 分裂默认值；`DsmOptions::default().limit = 0`、`api.rs` 默认 `0`、`defaultRecipe().dsmLimit = 0`；
   - **直接删除旧前端护栏 API**：彻底删除 [web/src/views/expansion.ts](../web/src/views/expansion.ts) 的 `ExpansionDecision` 与 `expansionDecision`，重写为 `assessExpansion` + `collapseWithDescendants` 并同步重写 [web/src/views/expansion.test.ts](../web/src/views/expansion.test.ts)；
   - **既有结构体字面量与测试夹具同步清单（改完结构体/类型必须同步更新，保证 `--workspace` 与 `npm test` 通过）**：
     - **Rust**：
       - [crates/codegraph-mcp/src/tools/views.rs](../crates/codegraph-mcp/src/tools/views.rs) 第 100 行附近（Step 1 给 `ArchOptions { ... }` 补 `scope: None`）；
       - [crates/codegraph-viz-server/src/api.rs](../crates/codegraph-viz-server/src/api.rs) 第 223 行（Step 1 先补 `scope: None`）与第 414 行（Step 2 先补 `scope: None`，Step 3 接入真实查询参数）；
       - [crates/codegraph-core/src/export/mod.rs](../crates/codegraph-core/src/export/mod.rs)、[crates/codegraph-core/src/export/tests.rs](../crates/codegraph-core/src/export/tests.rs)、[crates/codegraph-core/src/view/tests.rs](../crates/codegraph-core/src/view/tests.rs) 均已使用 `..Default::default()`，仅需核验测试断言是否匹配逐级一层展开与 `limit = 0` 新口径。
     - **TypeScript `ArchNode` 夹具（Step 3/4 补必填 `direct_child_count`）**：
       - [web/src/layout/archGraph.test.ts](../web/src/layout/archGraph.test.ts)
       - [web/src/views/archAutoExpand.test.ts](../web/src/views/archAutoExpand.test.ts)
       - [web/src/views/expansion.test.ts](../web/src/views/expansion.test.ts)
3. **代码卫生与 ELK 规范**：
   - 全仓维持 `#![forbid(unsafe_code)]`，非测试 Rust 库代码零 `unwrap` / `expect`，核心层零 `println!` / `eprintln!`，全部集合输出使用 `OrderedMap` / `OrderedSet` / `BTreeMap` / `BTreeSet` 或显式排序（严禁依赖 `HashMap` 迭代顺序）；
   - 前端 ELK 仅在 Worker 运行，复合边放在最低共同祖先且必须保留 `sections` 按容器原点转绝对坐标，不启用 `elk.layered.considerModelOrder` / `forceNodeModelOrder`；
   - 样式全部使用 [tokens.css](../web/src/styles/tokens.css) 的 CSS 变量，亮/暗双主题适配；
   - 彻底禁止在工作台里使用浏览器原生 `window.confirm` 作为架构展开护栏；
   - 公开仓库规范（[AGENTS.md](../AGENTS.md) §7）：任何代码、注释、文档、测试或提交信息中**禁止出现本机绝对路径或私有参考仓库引用**。
4. **每步验收闭环**：
   - Windows PowerShell 5.1 中**禁止使用 `&&` 或 `||`**，统一用 `;` 分隔并检查 `$LASTEXITCODE`；
   - `Select-String` 是 PowerShell cmdlet，不会重置原生命令 `$LASTEXITCODE`；检查命中与否必须用 `$hits = ...; if (@($hits).Count -gt 0)`；
   - 每完成一个 Step，跑通该 Step 全部验收命令且均 `exit 0` 后，才可进入下一步。

---

## 1. 进度总览

| 步骤 | 主题 | 关键改动文件 | 每步验收重点 |
|---|---|---|---|
| **Step 1** | 核心引擎 `arch.rs` 逐级展开 + 作用域 + `dir:` 证据 | `core/src/view/arch.rs`、`view/tests.rs`、`mcp/tools/views.rs`、`viz-server/src/api.rs` | 单一口径逐级一层展开；删旧全展分支；`scope` 聚焦目录；`contributing_links_for_endpoints` 支持 `dir:*` |
| **Step 2** | 核心引擎 `dsm.rs` 全量默认（`limit = 0`）+ `Directory` 粒度 + `scope` | `core/src/view/dsm.rs`、`view/mod.rs`、`lib.rs`、`view/tests.rs`、`viz-server/src/api.rs` | `DSM_MAX_LIMIT = 20_000`；默认 `limit = 0` 不截断；新增 `Directory` 粒度、`scope` 下钻与 Rust `ViewRecipe` 字段 |
| **Step 3** | 桥接与前端协议贯通（Bridge / WASM / Recipe / Client） | `viz-server/src/api.rs`、`viz-web/src/lib.rs`、`web/src/api/*`、`web/src/state/*` | HTTP/WASM/URL 配方双向透传 `archScope`/`dsmScope`/`dsmGranularity`/`dsmLimit=0`；`ArchNode.direct_child_count` 必填 |
| **Step 4** | 前端架构图：逐级展开、面包屑与柔性护栏横幅 | `web/src/views/expansion.ts`、`archAutoExpand.ts`、`ArchView.tsx`、`LeftSidebar.tsx`、`App.tsx`、`views-core.css` | 删 `expansionDecision` 与 `window.confirm`；首屏单根大项目自动展一层；卡片逐级 `+` 与「进入 ↘」下钻 |
| **Step 5** | 前端 DSM：全量矩阵、三档粒度、行头下钻与自适应缩放 | `web/src/views/DsmView.tsx`、`dsmCanvas.ts`、`App.tsx`、`views-core.css` + 单测 | 默认 `全部（不截断）`、分组/目录/文件三档、双击行头下钻、大矩阵 `1px` 最小格与自动缩放 |
| **Step 6** | 文档同步、大仓库实机验证与全仓终验收 | `docs/design.md`、`docs/large-repo-viz-plan.md` | 全仓 Rust/WASM/Web 门禁、`cargo tree` 隔离校验、大仓库浏览器实测全绿 |

---

## 2. Step 1 — 核心引擎 [arch.rs](../crates/codegraph-core/src/view/arch.rs)：逐级目录展开、作用域下钻与 `dir:` 边证据

### 目标
- 让大目录（例如包含 400+ 文件的 `src/`）在架构图中统一采用逐级一层展开，彻底取代一次吐出全部分级后代的旧算法（不保留全量展开分支）；
- 支持把任意目录路径设为根作用域（`ArchOptions::scope`），在其内部以子目录为顶层分组查看依赖；
- 让点击 `dir:* → dir:*` 或 `dir:* → file:*` 聚合边时的证据反查 `contributing_links_for_endpoints` 精确命中源码引用，不再返回空列表。

### 精确修改清单

1. **[crates/codegraph-core/src/view/arch.rs](../crates/codegraph-core/src/view/arch.rs)**：
   - **不新增 `ArchExpandMode` 枚举**；
   - `ArchNode` 新增必填字段（不标 `#[serde(default)]`）：
     ```rust
     /// 展开该容器一层时新增的直接子节点数（直接子目录数 + 直属文件数）；文件节点为 0。
     pub direct_child_count: usize,
     ```
   - `ArchOptions` 新增字段（`ArchOptions` 结构体已带 `#[serde(default)]`）：
     ```rust
     /// 可选作用域目录前缀（如 `"src"` 或 `"src/api"`）；给出时只投影该目录内部并以其下一级子目录为顶层节点。
     pub scope: Option<String>,
     ```
   - `ArchitectureView` 新增字段：
     ```rust
     /// 回显归一化后的作用域前缀（无作用域时省略）。
     #[serde(default, skip_serializing_if = "Option::is_none")]
     pub scope: Option<String>,
     ```
   - 新增作用域归一化与通用分桶工具函数（标记为 `pub(crate)`，Step 2 的 `dsm.rs` 直接复用，**不要重复写两份**）：
     ```rust
     /// 归一化目录作用域：修剪空白、`\\` 转 `/`、去掉首尾 `/`；空串或 `"."` 视为无作用域。
     pub(crate) fn normalize_scope(raw: Option<&str>) -> Option<String> {
         let raw = raw?.trim().replace('\\', "/");
         let trimmed = raw.trim_matches('/');
         if trimmed.is_empty() || trimmed == "." {
             None
         } else {
             Some(trimmed.to_string())
         }
     }

     /// 文件是否落在指定目录作用域内；`scope == None` 时全部命中。
     pub(crate) fn file_in_scope(file: &str, scope: Option<&str>) -> bool {
         match scope {
             None => true,
             Some(prefix) => {
                 file == prefix
                     || file
                         .strip_prefix(prefix)
                         .is_some_and(|rest| rest.starts_with('/'))
             }
         }
     }
     ```
   - **作用域下顶层分桶规则（消除歧义）**：
     定义 `root_bucket_for_file(file: &str, scope: Option<&str>) -> RootBucket` 辅助判断文件归属「顶层/子目录分组」还是「作用域直属文件」：
     - `scope == None`：固定归入分组 `group_of(file)`（原有顶层分组口径）；
     - `scope == Some(s)`：取 `rel = file.strip_prefix(s).and_then(|rest| rest.strip_prefix('/')).unwrap_or(file)`：
       - 若 `rel` 含 `'/'`（如 `file = "src/api/user.rs"`, `s = "src"`, `rel = "api/user.rs"`）：归入子目录分组 `format!("{s}/{}", first_seg)`（即 `"src/api"`）；
       - 若 `rel` 不含 `'/'`（即作用域直接文件，如 `file = "src/lib.rs"`）：不包进虚拟分组，直接在顶层产出 `ArchNodeKind::File` 节点（`parent: None`，ID `"file:src/lib.rs"`，`direct_child_count: 0`）。
     - **孤立节点口径**：作用域直属文件只要落在 `scope` 内，即使暂未连向子目录也保留在 `nodes` 中方便查看入口文件；子目录分组容器继续沿用「零外部连边归 `isolated_groups`」规则。
   - **单一逐级展开核心算法（直接删掉旧 `append_expanded_nodes` 与旧 `display_pair`）**：
     对每个顶层分组 `group_path`（无论有无 `scope`）：
     1. 为组内每个文件计算相对于该分组的逻辑目录段列表 `segments: Vec<&str>`：
        - 当 `scope == None` 时沿用 `projected_relative(group, &file.file)`（保留跳过重复 `src/` 段的既有一致口径）；
        - 当 `scope == Some(_)` 时直接用 `relative_in_group(group, &file.file)`（用户已钻进具体目录如 `src/api`，不再静默跳过路径段）；
        - 去掉文件名段后即目录段序列 `segs = [d_1, d_2, ..., d_k]`，逐级拼出节点路径 `p_1 = "{group}/{d_1}"`、`p_2 = "{group}/{d_1}/{d_2}"`……。
     2. 计算所有容器（`group_path` 及每个目录 `p_i`）的汇总统计与**直接子项数**：
        - `direct_child_count(container)` = 以 `container` 为**直接父级**的不重复子目录数 + 直接落在 `container` 下的文件数；
        - 顶层 `group` 与每个可见 `dir` 节点均必须准确填上 `direct_child_count`（即使处于折叠态也要填，前端护栏直接读取该字段）。
     3. 计算生效的展开集合 `expanded_set`：
        - 取 `options.expanded_containers` 中归一化后命中当前作用域任一合法容器（`group_path` 或任一存在文件的 `p_i`）的路径，去重排序存入 `expanded_set`；
        - 回传的 `ArchitectureView::expanded_containers` 保留 `expanded_set` 中真实存在且被访问到的容器路径。
     4. 从顶层分组往下按层级构建节点（递归函数 `emit_children(...)`）：
        - 若顶层 `group` 不在 `expanded_set` 中：仅产出该折叠 `ArchNodeKind::Group` 节点（`expanded: false`），**停止往下产出任何 `Directory` 或 `File`**；
        - 若顶层 `group` 在 `expanded_set` 中：产出该 `Group` 节点（`expanded: true`），并调用 `emit_children(container_path = group, parent_id = "group:{group}")`：
          - 产出直接属于 `container_path` 的文件节点（`kind: File`, `parent: Some(parent_id)`, `direct_child_count: 0`）；
          - 产出直接属于 `container_path` 的一级子目录节点 `D`（`kind: Directory`, `parent: Some(parent_id)`, `expanded: expanded_set.contains(&D.path)`, `direct_child_count: D.direct_child_count`, `file_count: D.file_count`, `directory_count: D.descendant_dir_count`, `symbol_count`, `loc`, `is_test`, `scc_id`/`topo_layer`/`has_cycle`）；
          - **只有当 `expanded_set.contains(&D.path)` 为真时**，才递归调用 `emit_children(container_path = D.path, parent_id = D.id)`；否则停止递归！
     5. **文件到当前可见显示端点的单一映射 `visible_endpoint_for_file(file, ...)`**：
        - 沿文件所属路径链 `[group_path, p_1, p_2, ...]` 从根往下检查：
          - 若顶层分组不在 `expanded_set` → 端点停在 `group:{group_path}`；
          - 否则逐级检查 `p_i`：遇到第一个不在 `expanded_set` 的 `p_i` → 端点停在 `dir:{p_i}`；
          - 全部祖先均已展开 → 端点就是 `file:{file}`；
          - 若文件本身是作用域直属顶层文件 → 端点直接是 `file:{file}`。
        - 对每条 `link`：若两端的顶层容器不同且 `!options.expand_cross_edges` 且未同时展开两端根容器，沿用原有收敛逻辑：停在各自顶层根 ID（分组停 `group:`，作用域直属文件保留 `file:`）；否则分别使用 `visible_endpoint_for_file(src)` 与 `visible_endpoint_for_file(dst)`；若两端相等则跳过。
        - **Topology 计算匹配**：若 `vis_src` 与 `vis_dst` 均为同一顶层分组下的展开文件（`file:`），使用组内文件拓扑 `expanded_topology`；其余情况（包含 `dir:` 到 `dir:` 或跨层聚合边）回退到组拓扑或基于可见边的环/冗余判定，保证节点与边上的 `topo_layer`/`has_cycle`/`is_feedback_cycle` 一致。
   - **升级 `contributing_links_for_endpoints`，简化 `contributing_links`**：
     删除重复的 `endpoint_filter` / `contributing_filtered` 拆分，在 `contributing_links_for_endpoints` 内直接解析三种端点前缀，并让 `contributing_links(graph, src_group, dst_group, limit)` 直接委托 `contributing_links_for_endpoints(graph, &format!("group:{src_group}"), &format!("group:{dst_group}"), limit)`：
     ```rust
     enum EndpointTarget<'a> {
         Group(&'a str),
         Dir(&'a str),
         File(&'a str),
     }

     fn parse_endpoint(endpoint: &str) -> EndpointTarget<'_> {
         if let Some(group) = endpoint.strip_prefix("group:") {
             EndpointTarget::Group(group)
         } else if let Some(dir) = endpoint.strip_prefix("dir:") {
             EndpointTarget::Dir(dir)
         } else if let Some(file) = endpoint.strip_prefix("file:") {
             EndpointTarget::File(file)
         } else {
             EndpointTarget::Group(endpoint)
         }
     }
     ```
     实现 `matches_endpoint(file_path: &str, target: EndpointTarget<'_>) -> bool`：
     - `Group(g)`：若 `group_of(file_path) == g` 或 `file_in_scope(file_path, Some(g))` 为真（同时覆盖 `scope` 下子目录变成 `group:{s}/{child}` 的场景），返回 `true`；
     - `Dir(d)`：若 `file_in_scope(file_path, Some(d))` 为真，或对 `group = group_of(file_path)` 算出逻辑路径 `proj = format!("{group}/{}", projected_relative(&group, file_path))` 满足 `file_in_scope(&proj, Some(d))`，返回 `true`；
     - `File(f)`：`file_path == f`。

2. **同步调用点与既有测试**：
   - [crates/codegraph-mcp/src/tools/views.rs](../crates/codegraph-mcp/src/tools/views.rs)（第 100 行附近）：`ArchOptions { ... }` 补 `scope: None`；
   - [crates/codegraph-viz-server/src/api.rs](../crates/codegraph-viz-server/src/api.rs)（第 223 行附近）：`ArchOptions { ... }` 先补 `scope: None`（Step 3 再接 URL `scope`），确保 Step 1 的全仓 `clippy` 一次通过；
   - [crates/codegraph-core/src/view/tests.rs](../crates/codegraph-core/src/view/tests.rs) & [crates/codegraph-core/src/export/tests.rs](../crates/codegraph-core/src/export/tests.rs)：核验已有展开容器测试；其中 `crates/dag_a` 展开后，`crates/dag_a/src/lib.rs` 因跳过 `src/` 段仍是直属 `File`，而 `crates/dag_a/tests/a_test.rs` 在未额外展开 `"crates/dag_a/tests"` 时会折叠为 `dir:crates/dag_a/tests`。如有断言假定未指定嵌套目录就自动放出深层子文件，直接同步成逐级展开新口径。

### 必须新增的单测（[crates/codegraph-core/src/view/tests.rs](../crates/codegraph-core/src/view/tests.rs)）
- `arch_expands_one_level_and_drills_progressively`：
  - 构造 `src/` 下 3 个子目录（`src/a/..`, `src/b/..`, `src/c/..`），每个子目录 2 个多层嵌套文件，再加 1 个直属文件 `src/root_entry.rs`（以及另一个分组 `deploy/run.sh` 让 `src` 成为联网分组）；
  - 验证 `expanded_containers: vec![]` 时，`group:src` 的 `direct_child_count == 4`（3 个直接子目录 + 1 个直属文件），而 `file_count == 7`；
  - 验证 `expanded_containers: vec!["src"]` 时，画布只产出 `group:src`、3 个折叠的 `dir:src/*`、`file:src/root_entry.rs` 和 `group:deploy`（绝不吐出深层叶子文件）；
  - 验证再追加 `"src/a"` 到 `expanded_containers` 后，`dir:src/a` 变成 `expanded: true` 并吐出其下文件，而 `dir:src/b` 保持折叠；
  - 验证 `contributing_links_for_endpoints(&graph, "dir:src/a", "dir:src/b", 50)` 精确返回 `src/a/* → src/b/*` 的跨目录调用证据。
- `arch_scope_focuses_into_subdirectory_as_root`：
  - 验证设置 `scope: Some("src".into())` 时，`deploy` 节点与跨到 `deploy` 的边不再出现；顶层节点变为 `src/a`、`src/b` 等一级子目录容器与 `file:src/root_entry.rs`，`view.scope.as_deref() == Some("src")`。

### Step 1 验收命令（PowerShell 5.1）
```powershell
cargo test -p codegraph-core -p codegraph-mcp; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo clippy --workspace --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

---

## 3. Step 2 — 核心引擎 [dsm.rs](../crates/codegraph-core/src/view/dsm.rs) 与 [view/mod.rs](../crates/codegraph-core/src/view/mod.rs)：默认全量矩阵、`Directory` 粒度与 `scope` 下钻

### 目标
- 取消 2,000 硬限，并将全栈默认 `limit` 统一改为 `0`（「全部 / 不截断」，内部封顶 `DSM_MAX_LIMIT = 20_000` 防极端内存爆表）；
- 新增 `DsmGranularity::Directory` 与 `DsmOptions::scope`，让几百上千文件的单根项目既能先按直接子目录看聚合矩阵，也能一层层钻进某一个目录查看文件级矩阵；
- 同步扩展核心 `ViewRecipe` 结构体，与前端 URL 配方保持字段同构。

### 精确修改清单

1. **[crates/codegraph-core/src/view/dsm.rs](../crates/codegraph-core/src/view/dsm.rs)**：
   - 只定义并导出一个上限常量（**不定义 `DSM_DEFAULT_LIMIT`**）：
     ```rust
     /// DSM 矩阵安全上限（稀疏单元格 + Canvas 2D 虚拟视口可流畅支撑 20,000 行/列）。
     pub const DSM_MAX_LIMIT: usize = 20_000;
     ```
   - 更新 `DsmGranularity`：
     ```rust
     #[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
     #[serde(rename_all = "snake_case")]
     pub enum DsmGranularity {
         /// 顶层分组（或当前 `scope` 下的直接子模块）。
         #[default]
         Group,
         /// 目录/子模块粒度。
         Directory,
         /// 文件。
         File,
     }
     ```
   - 更新 `DsmOptions`：
     ```rust
     #[derive(Debug, Clone, Serialize, Deserialize)]
     #[serde(default)]
     pub struct DsmOptions {
         /// 降噪与关系过滤。
         pub filters: FilterOptions,
         /// 分组、目录或文件矩阵。
         pub granularity: DsmGranularity,
         /// 最大行列数；`0` 表示全部（受 [`DSM_MAX_LIMIT`] 封顶）。
         pub limit: usize,
         /// 可选作用域目录前缀（如 `"src"` 或 `"src/api"`）；给出时仅矩阵化该目录内部依赖。
         pub scope: Option<String>,
     }

     impl Default for DsmOptions {
         fn default() -> Self {
             Self {
                 filters: FilterOptions::default(),
                 granularity: DsmGranularity::Group,
                 limit: 0,
                 scope: None,
             }
         }
     }
     ```
   - `DsmView` 新增字段：
     ```rust
     /// 回显归一化后的作用域目录前缀（无作用域时省略）。
     #[serde(default, skip_serializing_if = "Option::is_none")]
     pub scope: Option<String>,
     ```
   - 复用 Step 1 的 `super::arch::{normalize_scope, file_in_scope}`：
     1. `let scope = normalize_scope(options.scope.as_deref());`
     2. 仅保留满足 `file_in_scope(&node.file, scope.as_deref())` 的 `files`，以及两端均在 `scope` 内的 `links`；
     3. `let limit = if options.limit == 0 { DSM_MAX_LIMIT } else { options.limit.clamp(1, DSM_MAX_LIMIT) };`
     4. **三档粒度与 `scope` 组合口径（零歧义）**：
        - 定义辅助函数 `scope_bucket(file: &str, scope: &str) -> (String, ArchNodeKind, String, String)`（返回 `(item_id, item_kind, item_path, item_label)`）：
          - 设 `rel = file.strip_prefix(scope).and_then(|r| r.strip_prefix('/')).unwrap_or(file)`；
          - 若 `rel` 包含 `'/'`（第一段为 `seg`）：路径为 `dir_path = format!("{scope}/{seg}")`，返回 `(format!("dir:{dir_path}"), ArchNodeKind::Directory, dir_path, seg.to_string())`；
          - 若 `rel` 不含 `'/'`（`file` 是作用域的直属文件）：直接成文件项 `(format!("file:{file}"), ArchNodeKind::File, file.to_string(), file_name)`；这样无论作用域下只有直属文件还是混有子目录，都不会退化成 `1×1` 黑盒；
        - 三档总结如下表：
          | `granularity` | `scope = None` | `scope = Some(s)` |
          |---|---|---|
          | `Group` | 按 `group_of(file)` 分桶（`group:<g>`） | 按 `s` 下直接下一级子目录/直属文件分桶（直属文件成 `File` 项、子目录成 `Directory` 项） |
          | `Directory` | 按文件直接父目录分桶（`dir:<parent>`；根文件成 `File` 项） | 按 `s` 下直接下一级子目录分桶（`dir:{s}/{child}`），直属文件直接成 `File` 项 |
          | `File` | 所有文件（`file:<path>`） | `s` 下所有文件（`file:<path>`） |
     5. **`projected_pair` 必须与选中项映射保持唯一真值**：
        - 在构造 `items` 时，同时产出一张 `file_to_item_id: OrderedMap<String, String>`（记录每个被选中文件映射到的矩阵行/列 `item.id`）；
        - `projected_pair` 直接查 `file_to_item_id.get(&link.src_file)` 与 `file_to_item_id.get(&link.dst_file)`，**彻底杜绝「分组分桶逻辑和投影映射逻辑两处各自判断导致对不上号」的 bug**；
     6. **大矩阵稀疏样本保护**：
        - 生成 `DsmCell` 时，当 `items.len() > 1_000`，每个单元格保留 `accumulator.samples.truncate(3)`；否则保留 `truncate(10)`（`count` 计数与 `is_cycle`/`in_upper_triangle` 精确度完全不变）。

2. **[crates/codegraph-core/src/view/mod.rs](../crates/codegraph-core/src/view/mod.rs) & [crates/codegraph-core/src/lib.rs](../crates/codegraph-core/src/lib.rs)**：
   - 重导出 `DSM_MAX_LIMIT`（不重导出 `DSM_DEFAULT_LIMIT`）；
   - `ViewRecipe` 新增字段（默认与归一化同步）：
     ```rust
     /// 架构图目录作用域（None 表示全仓顶层分组）。
     pub arch_scope: Option<String>,
     /// DSM 聚合粒度。
     pub dsm_granularity: DsmGranularity,
     /// DSM 目录作用域前缀（None 表示全仓）。
     pub dsm_scope: Option<String>,
     /// DSM 行列上限；0 表示全部（受 [`DSM_MAX_LIMIT`] 封顶）。
     pub dsm_limit: usize,
     ```
     `ViewRecipe::default()` 中设 `arch_scope: None`、`dsm_granularity: DsmGranularity::Group`、`dsm_scope: None`、`dsm_limit: 0`；
     `ViewRecipe::normalize()` 中对 `arch_scope` 与 `dsm_scope` 调用 `arch::normalize_scope`，并将非零 `dsm_limit` 钳制为 `.clamp(1, DSM_MAX_LIMIT)`（`0` 保持 `0`）。

3. **同步调用点**：
   - [crates/codegraph-viz-server/src/api.rs](../crates/codegraph-viz-server/src/api.rs)（第 414 行附近）：`DsmOptions { ... }` 先补 `scope: None`（Step 3 再接查询参数与默认值 `0`）。

### 必须新增的单测（[crates/codegraph-core/src/view/tests.rs](../crates/codegraph-core/src/view/tests.rs)）
- `dsm_limit_zero_returns_all_items_beyond_2000`：
  - 构造 2,100 个文件节点及若干跨文件边；
  - 验证 `DsmOptions { granularity: DsmGranularity::File, ..DsmOptions::default() }`（即默认 `limit == 0`）返回 `items.len() == 2100` 且 `truncated == false`、`total_items == 2100`；
  - 验证 `limit: 500` 返回 `items.len() == 500` 且 `truncated == true`、`total_items == 2100`。
- `dsm_directory_granularity_and_scope_drilldown`：
  - 构造 `src/api/routes.rs`、`src/api/auth.rs`、`src/db/repo.rs`、`src/main.rs`、`deploy/job.sh`，以及 `main.rs -> api/routes.rs -> db/repo.rs` 的调用/导入边；
  - 验证 `scope: Some("src".into()), granularity: DsmGranularity::Directory` 返回 `dir:src/api`、`dir:src/db`、`file:src/main.rs` 三项（排除 `deploy`），且矩阵里 `file:src/main.rs -> dir:src/api` 与 `dir:src/api -> dir:src/db` 单元格存在；
  - 再验证钻取到 `scope: Some("src/api".into()), granularity: DsmGranularity::Directory` 时，因为 `src/api` 下只有直属文件，自动展开为 `file:src/api/routes.rs` 与 `file:src/api/auth.rs` 两项。
- 在 `grouping_and_recipe_are_stable` 中补充断言：`ViewRecipe::default().dsm_limit == 0`，且 `normalize()` 对 `arch_scope` / `dsm_scope` 去首尾斜杠、把 `"."` 归一化为 `None`。

### Step 2 验收命令（PowerShell 5.1）
```powershell
cargo test -p codegraph-core; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo clippy --workspace --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo check -p codegraph-viz-web --target wasm32-unknown-unknown; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

---

## 4. Step 3 — 桥接与前端协议贯通（Bridge / WASM / Types / Params / Client / Recipe）

### 目标
把 Step 1 与 Step 2 的核心新参数端到端打通到 HTTP Bridge、WASM 绑定、URL 状态配方及 TypeScript 客户端。

### 精确修改清单

1. **[crates/codegraph-viz-server/src/api.rs](../crates/codegraph-viz-server/src/api.rs)**：
   - `GET /api/view/arch`（第 212 行附近）：
     - 解析 `scope`（**不加 `expand_mode`**）：
       ```rust
       let scope = query
           .get("scope")
           .map(str::trim)
           .filter(|value| !value.is_empty())
           .map(str::to_string);
       ```
     - 填入 `ArchOptions { filters, expanded_containers, reduce, expand_cross_edges, scope }`；
   - `GET /api/view/dsm`（第 406 行附近）：
     - 粒度解析增加 `"directory" => DsmGranularity::Directory`，错误提示改为 `"granularity 仅支持 group/directory/file"`；
     - `limit` 改为 `query.usize("limit", 0)?`（**删掉原先的 `.clamp(1, 2_000)`**，默认全量不截断，上限由核心 `DSM_MAX_LIMIT` 统一把控）；
     - 解析 `scope` 并填入 `DsmOptions`。

2. **[crates/codegraph-viz-web/src/lib.rs](../crates/codegraph-viz-web/src/lib.rs)**：
   - 确认 `VizEngine::arch` 和 `VizEngine::dsm` 通过 `parse_or_default` 反序列化 `ArchOptions` / `DsmOptions`；
   - 新增单测 `arch_and_dsm_support_scope_and_unlimited_matrix`，验证通过 JSON 传 `{ "scope": "src" }` 与 `{ "granularity": "directory", "scope": "src", "limit": 0 }` 能够正确序列化返回结果。

3. **[web/src/api/types.ts](../web/src/api/types.ts)**：
   - 更新架构图类型（**不添加 `ArchExpandMode`**，`direct_child_count` 为必填）：
     ```ts
     export interface ArchParams extends ViewFilters {
       expanded: string[];
       reduce: boolean;
       expand_cross: boolean;
       scope: string | null;
     }

     export interface ArchNode {
       // ...保留全部现有字段...
       direct_child_count: number;
     }

     export interface ArchitectureView {
       nodes: ArchNode[];
       edges: ArchEdge[];
       isolated_groups: ArchNode[];
       expanded_containers: string[];
       scope?: string | null;
     }
     ```
   - 更新 DSM 类型：
     ```ts
     export type DsmGranularity = "group" | "directory" | "file";

     export interface DsmParams extends ViewFilters {
       granularity: DsmGranularity;
       scope: string | null;
       limit: number;
     }

     export interface DsmItem {
       id: string;
       label: string;
       path: string;
       kind: "group" | "directory" | "file";
       file_count: number;
       symbol_count: number;
       loc: number;
       scc_id: number | null;
       topo_layer: number;
       is_cycle: boolean;
     }

     export interface DsmView {
       items: DsmItem[];
       cells: DsmCell[];
       cycle_blocks: { scc_id: number; start: number; end: number; items: string[] }[];
       truncated: boolean;
       total_items: number;
       scope?: string | null;
     }
     ```

4. **[web/src/state/recipe.ts](../web/src/state/recipe.ts) 与 [web/src/state/recipeUrl.ts](../web/src/state/recipeUrl.ts)**：
   - 在 `ViewRecipe` 新增（**不加 `archExpandMode`**）：
     ```ts
     /** 架构图目录作用域（null 表示全仓顶层分组）。 */
     archScope: string | null;
     /** DSM 聚合粒度。 */
     dsmGranularity: DsmGranularity;
     /** DSM 目录作用域前缀（null 表示全仓）。 */
     dsmScope: string | null;
     /** DSM 行列上限；0 表示全部（受核心 DSM_MAX_LIMIT 保护）。 */
     dsmLimit: number;
     ```
   - `defaultRecipe()` 默认值：`archScope: null`、`dsmGranularity: "group"`、`dsmScope: null`、`dsmLimit: 0`；
   - `normalizeRecipe()` 增加目录作用域归一化辅助 `normalizeScopeToken(raw: string | null): string | null`（修剪空白、`\\` 转 `/`、去首尾 `/`、空或 `"."` 转 `null`），并将 `dsmLimit` 钳制在 `limit === 0 ? 0 : Math.max(1, Math.min(20_000, Math.round(limit)))`（非有限数字或负数回退 `0`）；
   - `serializeRecipe` / `parseRecipe` 双向读写 URL query：
     - `arch_scope`
     - `dsm_granularity`（`"group" | "directory" | "file"`）
     - `dsm_scope`
     - `dsm_limit`（允许 `"0"` 往返！）

5. **[web/src/api/params.ts](../web/src/api/params.ts) 与 [web/src/api/client.ts](../web/src/api/client.ts)**：
   - `archParams(recipe)` 增加 `scope: recipe.archScope`；
   - 新增 `export function dsmParams(recipe: ViewRecipe): DsmParams`；
   - **重要边界防呆**：检查 `client.ts:48` `queryString` 函数：`if (value === undefined || value === null || value === "") continue;`，注意 `0` 是数字（`0 !== ""`），`String(0)` 为 `"0"`，所以 `limit: 0` 会正确生成 `limit=0`。需写单测锁死这一点！
   - `HttpBridgeClient.arch` 传 `scope`；`HttpBridgeClient.dsm` 使用 `queryString(params)` 自动透传 `scope`、`granularity`、`limit`；
   - `WasmClient.arch` JSON 传 `{ filters, expanded_containers, reduce, expand_cross_edges, scope: params.scope }`；
   - `WasmClient.dsm` JSON 传 `{ filters, granularity: params.granularity, scope: params.scope, limit: params.limit }`。

### 必须新增/更新的测试
- [crates/codegraph-viz-server/src/api.rs](../crates/codegraph-viz-server/src/api.rs)：验证 `/api/view/arch?scope=src` 与 `/api/view/dsm?granularity=directory&scope=src&limit=0` 返回 200 且遵循参数；非法 `granularity` 返回 400；
- [web/src/api/params.test.ts](../web/src/api/params.test.ts)：更新 `archParams` 预期并补充 `dsmParams` 测试；
- [web/src/api/client.test.ts](../web/src/api/client.test.ts)：验证 `HttpBridgeClient.arch` / `.dsm` 与 `WasmClient.arch` / `.dsm` 透传新字段，尤其是 `limit: 0` 生成 `limit=0` 而不被丢弃；
- [web/src/state/recipeUrl.test.ts](../web/src/state/recipeUrl.test.ts)：验证 `archScope` / `dsmScope` / `dsmGranularity` / `dsmLimit = 0` 的 URL 往返；
- [web/src/layout/archGraph.test.ts](../web/src/layout/archGraph.test.ts)：给 `ArchNode` 夹具补上必填的 `direct_child_count` 字段。

### Step 3 验收命令（PowerShell 5.1）
```powershell
cargo test -p codegraph-viz-server -p codegraph-viz-web; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Push-Location web
npm test; $t = $LASTEXITCODE
Pop-Location
if ($t -ne 0) { exit $t }
```

---

## 5. Step 4 — 前端架构图升级：逐级展开、作用域面包屑与柔性护栏

### 目标
1. 彻底删除浏览器原生 `window.confirm` 与旧的 `expansionDecision` 回调接口；
2. 架构图统一逐级展开（每次 `+` 只展开当前一级子目录和直属文件），即使一个大目录有 400+ 文件也能逐层看清结构；
3. 支持任意目录「进入 ↘」设为作用域（带顶部可点击面包屑 `全部 / src / api`），配合画布内柔性横幅，给出「转到该目录 DSM」「进入此目录」「仍然展开」清晰路径。

### 精确修改清单

1. **重写 [web/src/views/expansion.ts](../web/src/views/expansion.ts)**：
   - 彻底删除 `ExpansionDecision` 与 `expansionDecision`，改为纯预算评估与级联收起函数（无模式判断与旧字段兜底）：
     ```ts
     import type { ArchNode } from "../api/types";

     /** 推荐软护栏：单屏 ELK 画布活跃节点数舒适上限。 */
     export const SOFT_NODE_BUDGET = 250;
     /** 硬护栏：一次性喂入过多节点会拖垮布局 Worker 甚至标签页。 */
     export const HARD_NODE_BUDGET = 1_200;

     export type ExpansionStatus = "allow" | "warn" | "block";

     export interface ExpansionAssessment {
       status: ExpansionStatus;
       projected: number;
     }

     /** 估算点击展开一层后，画布活跃节点总数。 */
     export function projectedExpandedCount(current: number, node: ArchNode): number {
       return current + node.direct_child_count;
     }

     /** 展开前预算评估：allow 直接展开；warn 给柔性提示但允许强制展开；block 建议聚焦目录或转 DSM。 */
     export function assessExpansion(current: number, node: ArchNode): ExpansionAssessment {
       const projected = Math.max(current, projectedExpandedCount(current, node));
       if (projected < SOFT_NODE_BUDGET) return { status: "allow", projected };
       if (projected < HARD_NODE_BUDGET) return { status: "warn", projected };
       return { status: "block", projected };
     }

     /** 收起某个容器时，同步从 expanded 列表中剔除它以及所有后代子目录，防止孤立路径残留在 URL 里。 */
     export function collapseWithDescendants(expanded: readonly string[], targetPath: string): string[] {
       const prefix = `${targetPath}/`;
       return expanded.filter((path) => path !== targetPath && !path.startsWith(prefix));
     }
     ```

2. **升级 [web/src/views/archAutoExpand.ts](../web/src/views/archAutoExpand.ts)**：
   - 直接使用 `dominant.direct_child_count` 计算预计节点数：
     ```ts
     const estimated = data.nodes.length + dominant.direct_child_count;
     if (estimated > guardLimit) return null;
     ```
   - 这样，哪怕是一个 400+ 文件的单一根 `src/` 仓库，只要 `src/` 下的一级子目录 + 直属文件总数 `< 250`（通常在 5–30 个之间），**首屏自动就能直接展开 `src/` 露出全部一级子模块**！

3. **升级 [web/src/views/ArchView.tsx](../web/src/views/ArchView.tsx)**：
   - 定义导出类型 `PendingExpansion`：
     ```ts
     export interface PendingExpansion {
       node: ArchNode;
       status: "warn" | "block";
       projected: number;
     }
     ```
   - 扩展 `ArchView` 的 `Props`（不加 `expandMode` / `onToggleExpandMode`）：
     ```ts
     interface Props {
       data: ArchitectureView | null;
       loading: boolean;
       error: string | null;
       scope: string | null;
       pendingExpansion: PendingExpansion | null;
       audit: AuditOverlay | null;
       impact: ImpactOverlay | null;
       onNode(node: InspectorNode): void;
       onToggleExpand(group: ArchNode): void;
       onEnterScope(path: string | null): void;
       onForceExpand(node: ArchNode): void;
       onDismissExpansion(): void;
       onOpenInDsm(path: string | null, hasSubdirs: boolean): void;
       onEdge(srcGroup: string, dstGroup: string, title: string, samples: PathEdge[]): void;
     }
     ```
   - **`ArchCard` 卡片改造**：
     - 凡 `node.kind === "group"` 或 `(node.kind === "directory" && node.file_count > 0)` 均认定为可钻取容器：
       - 右上角渲染 `+` / `−` 按钮（不再限定只有 `group` 才能展开，`directory` 也能逐级点开与收起！）；
       - 卡片操作区并排渲染紧凑按钮「↘」（`className="enter-scope-button"`，`title="仅看此目录内部架构"`，`aria-label={`进入 ${node.label} 目录`}`），点击调用 `event.stopPropagation(); data.onEnterScope()`；
       - 双击卡片触发 `data.onToggle()`（逐级展开/收起）；
   - **画布顶部工具栏 & 面包屑（`.view-status`）**：
     - 当 `scope !== null` 时，渲染作用域面包屑条 `.arch-breadcrumb`：
       - 第一项按钮「全部」（点击触发 `onEnterScope(null)`）；
       - 按 `/` 拆分 `scope`，逐段渲染按钮（例如 `src`、`api`，点击某一段即退回该级作用域 `onEnterScope(prefix)`，当前末段为高亮态）；
       - 附带按钮「在 DSM 查看此目录」（调用 `onOpenInDsm(scope, true)`）。
     - `.view-status` 内展示活跃节点数、聚合边数、流向按钮与重置布局（**不放「逐级/全展」按钮**）。
   - **画布内柔性护栏横幅（`.arch-guardrail-banner`，当 `pendingExpansion !== null` 时渲染，位于 `.flow-view` 内）**：
     - 文案：`{pendingExpansion.status === "block" ? "节点过多" : "节点较多"}：展开「{pendingExpansion.node.label}」后活跃节点预计达 {pendingExpansion.projected}（建议上限 {SOFT_NODE_BUDGET}）。`
     - 操作按钮区（全部普通 `<button type="button">`，**绝不调用 `window.confirm`**）：
       1. 主按钮（推荐）：`转到该目录 DSM` → 点击执行 `onOpenInDsm(pendingExpansion.node.path, pendingExpansion.node.directory_count > 0)`；
       2. 次按钮：`进入此目录单独看` → 点击执行 `onEnterScope(pendingExpansion.node.path)`；
       3. 条件按钮（仅当 `pendingExpansion.status === "warn"` 时显示）：`仍然展开` → 点击执行 `onForceExpand(pendingExpansion.node)`；
       4. 关闭按钮：`取消` → 点击执行 `onDismissExpansion()`。

4. **升级 [web/src/App.tsx](../web/src/App.tsx)**：
   - **删除第 278 行的 `window.confirm(...)`**；
   - 新增状态：`const [pendingExpansion, setPendingExpansion] = useState<PendingExpansion | null>(null);`；
   - 修改 `toggleExpand(node: ArchNode)`：
     - 同时接受 `node.kind === "group"` 和 `node.kind === "directory"`；
     - `setPendingExpansion(null); autoExpandedRef.current = true;`
     - 已展开时：使用 `collapseWithDescendants(recipe.expanded, node.path)` 级联收起后代并 `commit`；
     - 未展开时：调用 `assessExpansion(architecture.data?.nodes.length ?? 0, node)`：
       - `status === "allow"` → 把 `node.path` 加入 `recipe.expanded` 并 `commit`；
       - `status === "warn" | "block"` → `setPendingExpansion({ node, status, projected })`；
   - 实现 `enterScope(path: string | null)`：清空 `pendingExpansion`，`autoExpandedRef.current = false`，`commit({ ...recipe, view: "architecture", archScope: path, expanded: [] })`（让新作用域下的单根子目录自然重置）；
   - 实现 `openInDsm(scopePath: string | null, hasSubdirs: boolean)`：清空 `pendingExpansion`，跳转 DSM 视图并携带完整上下文：
     ```ts
     commit({
       ...recipe,
       view: "dsm",
       dsmScope: scopePath,
       dsmGranularity: hasSubdirs ? "directory" : "file",
       dsmLimit: 0,
     });
     ```
   - 实现 `forceExpand(node: ArchNode)`：清空 `pendingExpansion`，直接把 `node.path` 加入 `recipe.expanded` 并 `commit`。

5. **同步 [web/src/components/LeftSidebar.tsx](../web/src/components/LeftSidebar.tsx)** 与 **[web/src/styles/views-core.css](../web/src/styles/views-core.css)**：
   - `LeftSidebar.tsx` 允许点击 `directory` 与 `group` 节点展开/选中；
   - `views-core.css` 增加 `.arch-breadcrumb`、`.arch-guardrail-banner`、`.enter-scope-button` 样式，全部使用 `--bg-surface` / `--border-subtle` / `--text-primary` / `--accent` / `--sem-warn` / `--sem-risk` 等 `tokens.css` 语义变量。

### 必须新增/更新的前端测试
- [web/src/views/expansion.test.ts](../web/src/views/expansion.test.ts)：**重写测试**，删除对 `expansionDecision` 的引用，验证 `direct_child_count` 放行 422 文件 / 15 直属子项、`warn`（250–1199）允许强制、`block`（≥1200）拦停、以及 `collapseWithDescendants` 级联清理；
- [web/src/views/archAutoExpand.test.ts](../web/src/views/archAutoExpand.test.ts)：给夹具补上必填 `direct_child_count`，验证 `src/` 下 422 文件但 `direct_child_count = 12` 时仍自动展开 `src`；
- [web/src/views/viewActions.test.tsx](../web/src/views/viewActions.test.tsx)（或新增 `archView.test.tsx`）：渲染 `ArchView` 验证 `pendingExpansion` 横幅渲染「转到该目录 DSM」「进入此目录单独看」「仍然展开」且触发对应回调。

### Step 4 验收命令（PowerShell 5.1）
```powershell
$hits = Select-String -Path web\src\App.tsx,web\src\views\ArchView.tsx -Pattern 'window\.confirm'
if (@($hits).Count -gt 0) { Write-Error "仍存在 window.confirm"; exit 1 }
Push-Location web
npm test; $w1 = $LASTEXITCODE
if ($w1 -eq 0) { npm run build; $w2 = $LASTEXITCODE } else { $w2 = $w1 }
Pop-Location
if ($w2 -ne 0) { exit $w2 }
```

---

## 6. Step 5 — 前端 DSM 升级：全量矩阵、三档粒度、行头下钻与自适应缩放

### 目标
- 在 DSM 视图把默认上限改为 `0`（「全部（不截断）」）并提供常用分段档位（最大选单含 `5000` 与 `全部（不截断）`）；
- 把 `DsmView` 状态收编进 `ViewRecipe`，支持 URL 持久化与分享：包含「分组 / 目录 / 文件」三档粒度与 `dsmScope` 作用域面包屑；
- 支持点击/双击矩阵左侧行头直接下钻目录内部矩阵，以及 1px 最小格与大矩阵自适应缩放。

### 精确修改清单

1. **[web/src/views/dsmCanvas.ts](../web/src/views/dsmCanvas.ts)**：
   - 将 `DSM_MIN_CELL` 从 `2` 调整为 `1`（更新注释说明：`1px 时 5,000+ 文件也能一屏概览热力结构与循环块`）；
   - 新增纯函数 `dsmRowHeaderAt` 供行头点击/悬停下钻判定：
     ```ts
     /** 鼠标命中左侧冻结行头时返回对应行下标，落在左上角表头或矩阵格区域则返回 null。 */
     export function dsmRowHeaderAt(
       point: { x: number; y: number },
       scroll: DsmScroll,
       geometry: DsmGeometry,
     ): number | null {
       if (point.x < 0 || point.x >= geometry.rowHeader) return null;
       const localY = point.y + scroll.top - geometry.colHeader;
       if (localY < 0) return null;
       const row = Math.floor(localY / geometry.cell);
       if (row < 0 || row >= geometry.count) return null;
       return row;
     }
     ```
   - 核验 `drawDsm` 在 `cell === 1` 时的 `heat` 档位绘制：热力点宽高至少 `Math.max(1, cell)`，循环对角块边框与点击/悬停不除以 `0`。

2. **[web/src/views/DsmView.tsx](../web/src/views/DsmView.tsx)**：
   - 变更 `Props`：不再在本地单独 `useState` 维护 `granularity` 与 `limit`，改为接受 `recipe: ViewRecipe` 和 `onRecipe(next: ViewRecipe): void`（其余 `client`、`theme`、`audit`、`impact`、`onEdge`、`onOpenInArch` 保持）；
   - 更新 `LIMITS` 常量（将 `0` 放首位与默认值对齐）：
     ```ts
     const LIMITS = [0, 50, 100, 200, 500, 1_000, 2_000, 5_000] as const;
     ```
     `<option value={0}>全部（不截断）</option>`；
   - 更新粒度选择 `<select>`：
     ```tsx
     <option value="group">分组</option>
     <option value="directory">目录</option>
     <option value="file">文件</option>
     ```
   - 新增工具栏作用域面包屑（当 `recipe.dsmScope` 非空时展示 `全部` / 逐段路径按钮，点击任一级更新 `onRecipe({ ...recipe, dsmScope: prefix })`）；
   - **行头悬停与双击下钻**：
     - 辅助判定 `canDrillItem(item: DsmItem | undefined, currentScope: string | null): boolean`：`Boolean(item && item.kind !== "file" && item.file_count > 0 && item.path !== "(root)" && item.path !== currentScope)`；
     - `onPointerMove` 时：若 `dsmCellAt` 未命中但 `dsmRowHeaderAt` 命中 `rowIdx` 且 `canDrillItem(data.items[rowIdx], recipe.dsmScope)` 为真，把 canvas 光标设为 `pointer` 并用 `tooltip` 显示 `${item.path} · ${item.file_count} 文件（双击下钻内部矩阵）`；否则恢复默认光标；
     - 添加 `onDoubleClick` handler：若命中可下钻行头，调用：
       ```ts
       onRecipe({
         ...recipe,
         dsmScope: item.path,
         dsmGranularity: item.kind === "group" ? "directory" : "file",
         dsmLimit: 0,
       });
       ```
     - 单击可下钻行头时在工具栏显示快捷按钮 `下钻 ${item.label} ↘`，照顾触屏或不习惯双击的用户；
   - **大矩阵首屏自适应初始缩放到合理格子大小**：
     - 记录上一次加载时的轴口径签名（`granularity|scope|limit`）；每当切换到新维度且首次拿到非空 `data` 时，若 `count > 400` 且当前 `cell >= 20`，自动按 `count` 选择初始格子边长：
       ```ts
       const autoCell = count > 2_000 ? 3 : count > 800 ? 6 : 12;
       ```
       让几千行大矩阵一打开就看到整体依赖热力与对角循环块，而不是只能看到左上角 15 个名字。

3. **[web/src/App.tsx](../web/src/App.tsx)** & **[web/src/styles/views-core.css](../web/src/styles/views-core.css)**：
   - `App.tsx` 第 630 行 `<DsmView ... />` 改为传入 `recipe={recipe}` 与 `onRecipe={commit}`；
   - 更新 `onOpenInArch={(paths) => ...}`：计算 `paths` 中的公共前缀目录或逐级祖先链；如果该耦合落在某个大目录内且逐级节点未展开，自动填入祖先链到 `expanded` 或直接切入最深共同目录作为 `archScope`，保证点击「在分层图中展开此耦合 ↗」一定找得到对应节点；
   - `views-core.css` 增加 `.dsm-scope-bar` / `.dsm-drill-row` 轻量样式。

### 必须新增的前端测试
- [web/src/views/dsmCanvas.test.ts](../web/src/views/dsmCanvas.test.ts)：
  - 验证 `dsmRowHeaderAt`：行头内坐标返回正确行号，左上角交汇区与右侧矩阵网格区返回 `null`；
  - 验证 `DSM_MIN_CELL === 1` 且 `count = 5_000`、虚拟窗口可见格数有界（`dsmWindow` 仅返回可视区少量行列）；
- 新增 [web/src/views/dsmView.test.tsx](../web/src/views/dsmView.test.tsx)：
  - 验证默认 `dsmLimit === 0`（全部不截断），且切换下拉为 `500` / `0` 时触发 `onRecipe` 传入对应 `dsmLimit`；
  - 验证切换粒度到 `"directory"`、以及面包屑返回「全部」将 `dsmScope` 置 `null`。

### Step 5 验收命令（PowerShell 5.1）
```powershell
Push-Location web
npm test; $w1 = $LASTEXITCODE
if ($w1 -eq 0) { npm run build; $w2 = $LASTEXITCODE } else { $w2 = $w1 }
Pop-Location
if ($w2 -ne 0) { exit $w2 }
```

---

## 7. Step 6 — 文档同步、大仓库实机验证与全仓终验收门槛

### 目标
同步架构与设计文档、在真实大仓库样本及本仓上完成端到端浏览器实测并跑通全仓 CI 门禁。

### 精确修改清单
1. **[docs/design.md](design.md)**：
   - 更新视图 1（分层架构）描述：统一逐级一层展开、目录作用域下钻（`scope`）、`dir:` 端点证据以及前端柔性预算横幅；
   - 更新视图 6（DSM）描述：补充 `Directory` 粒度、`scope` 下钻、默认 `limit = 0`（受内部 `20,000` 安全上限保护的「全部不截断」）与行头双击下钻；
2. **[docs/large-repo-viz-plan.md](large-repo-viz-plan.md)**（本文件）：
   - 全部验收通过后将第 3 行状态更新为 `> **状态**：已实施并验收`。

### 大仓库浏览器实机验收检查清单（必测）
启动隔离 CLI 构建服务指向一个含单根大目录（如 400+ 文件 `src/`）的图索引（或构造夹具索引），用浏览器访问工作台检查：
1. **首屏架构图**：单一主目录（如 `src/`）在直接子项 `< 250` 时首屏自动展开一层，直接呈现二级子目录，**绝不弹出任何原生 `window.confirm` 对话框**；
2. **逐级展开 & 证据联动**：点击子目录 `+` 继续向下展开；点击两条 `dir:*` 之间聚合边，右侧检视器成功加载精准源码调用证据；
3. **作用域钻取 & 柔性护栏**：点击卡片 `↘` 按钮进入该目录作用域，顶部出现 `全部 / src / ...` 面包屑；当触发节点预计达到 `>= 250` 时，顶部优雅展示 `.arch-guardrail-banner`，点击「转到该目录 DSM」直达该目录矩阵；
4. **DSM 大矩阵与下钻**：在 DSM 视图切换 `分组` / `目录` / `文件`，确认默认即 `全部（不截断）`（请求发出 `limit=0` 且无截断）；双击可下钻目录行头进入更细粒度矩阵；Console errors = **0**，HTTP ≥ 400 = **0**。
5. （验证结束后务必关闭临时进程并清理隔离 `target\*` 构建目录。）

### 终验收门槛（PowerShell 5.1，全部 `exit 0` 才算完成）

```powershell
cargo fmt --all -- --check; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo clippy --workspace --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test --workspace; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo check -p codegraph-viz-web --target wasm32-unknown-unknown; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo check -p codegraph-core --no-default-features; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$wasmTree = cargo tree -p codegraph-viz-web
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$wasmLeaks = $wasmTree | Select-String 'notify|toml|sqlparser|ignore|codegraph-artifacts'
if (@($wasmLeaks).Count -gt 0) { Write-Error "WASM 依赖边界越界"; exit 1 }

$coreTree = cargo tree -p codegraph-core --no-default-features
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$coreLeaks = $coreTree | Select-String 'notify|toml|sqlparser|ignore|codegraph-artifacts'
if (@($coreLeaks).Count -gt 0) { Write-Error "Core 依赖边界越界"; exit 1 }

Push-Location web
npm test; $w1 = $LASTEXITCODE
if ($w1 -eq 0) { npm run build; $w2 = $LASTEXITCODE } else { $w2 = $w1 }
Pop-Location
if ($w2 -ne 0) { exit $w2 }

$confirmHits = Select-String -Path web\src\App.tsx,web\src\views\ArchView.tsx -Pattern 'window\.confirm'
if (@($confirmHits).Count -gt 0) { Write-Error "仍存在 window.confirm"; exit 1 }
```

---

## 8. 明确不纳入本批次的远期项（防范围蔓延）

- WebGL / WebGPU 图渲染引擎重写；
- 服务端流式分片推送超 20,000 行矩阵（现有 `DSM_MAX_LIMIT = 20_000` 稀疏 JSON + Canvas 2D 已覆盖主流千级至万级仓库）；
- 多仓库联邦跨仓拓扑钻取。
