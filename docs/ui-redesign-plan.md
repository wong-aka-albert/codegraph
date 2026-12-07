# CodeGraph 工作台 UI 去噪与单线排障重构实施方案（详细执行蓝图）

> **状态**：已实施并通过审查复验整改（基线 `main` @ `308801e`，实现提交 `b5d58c7`）  
> **适用对象**：本方案面向所有实现者（包括较轻量级的编码模型）。所有文件路径、类型签名、文案映射表、边界条件、测试同步点与验收命令已全部写定。  
> **执行纪律**：严格按 **Step 1 → Step 7** 顺序串行实施。**禁止自由发挥、禁止跳步、禁止合并未验收步骤、禁止静默删除或弱化已有测试。**

---

## 0. 硬红线（任何一步都不得违背）

1. **只读与依赖边界**：
   - **禁止**在 `crates/codegraph-viz-server` 中新增任何写磁盘端点或索引重建 HTTP API（`索引过期` 改为只读浮层 + 复制命令）。
   - **禁止**新增任何 npm 依赖或 Cargo crate 依赖；`crates/codegraph-viz-web` 必须继续保持 `default-features = false`（零 `fs`/`toml`/`sqlparser`）。
   - **禁止**修改 `crates/codegraph-mcp`、`crates/codegraph-cli` 或 `crates/codegraph-artifacts`（本文档只做 UI 改造与 `codegraph-core::view::domain` 第三方目录降噪，不越界改 MCP 工具面）。
2. **URL 与契约向后兼容**：
   - [web/src/state/recipeUrl.ts](web/src/state/recipeUrl.ts) 中的 `expanded`、`v=` 全部 11 个视图值及全部查询参数键名保持 **100% 兼容**，旧链接可正常解析。
   - 不改已有 HTTP API 路径，不删除或改名已有 JSON 响应字段。
3. **44px 顶栏红线**：
   - `<header class="topbar">` 高度严格保持 **44px**、单行零折行。
   - **所有**顶栏弹出层（`CategoryMenu`、`ExportMenu`、本方案新增的 `.stale-popover`）一律使用 `position: fixed` + 按触发按钮视口矩形定位；**绝对禁止**在 `.topbar`（`overflow-x: auto`）内部放 `position: absolute` 的弹出层。
4. **样式与变量红线**：
   - 所有新增/修改的 CSS 只能引用 `:root` / `tokens.css` 里真实存在的变量（如 `--bg-card`、`--bg-shell`、`--bg-canvas`、`--border-subtle`、`--border-hi`、`--backdrop-scrim`），**禁止编造** `--bg-panel`、`--border-strong` 等不存在的变量。
   - ELK 布局只能在 Worker 中执行，不退回自定义贝塞尔直连；Rust 代码严格遵守 `#![forbid(unsafe_code)]`、非测试代码零 `unwrap`/`expect`、核心层零 `println!`/`eprintln!`。
   - 公开仓库规范（[AGENTS.md](../AGENTS.md) §7）：任何代码、注释、测试、提交日志中**禁止出现本机绝对路径或私有参考仓库名**。
5. **每步验收闭环**：
   - Windows PowerShell 5.1 中**禁止使用 `&&` 或 `||` 连接命令**，统一使用 `;` 分隔并检查 `$LASTEXITCODE`。
   - 每完成一个 Step，立即跑完该 Step 指定的测试与构建命令并确认 `exit 0`，才可进入下一 Step。

---

## 1. 进度总览

| 步骤 | 主题 | 关键改动文件 | 每步验收重点 |
|---|---|---|---|
| **Step 1** | 全站去后端枚举裸露与统一中文词汇层 | `ui.ts`, `recipe.ts`, `LeftSidebar.tsx`, `RightInspector.tsx`, `DomainView.tsx`, `FlowToolbar.tsx` | `ui.test.ts` + `LeftSidebar.test.tsx` + `flowToolbar.test.tsx` + `npm test` |
| **Step 2** | 顶栏去重、只读过期浮层与只读图例分离 | `TopBar.tsx`, `CanvasLegend.tsx`(新), `ArchView.tsx`, `DomainView.tsx`, `FlowView.tsx`, `FlowToolbar.tsx`, `styles.css` | `TopBar.test.tsx` + `CanvasLegend.test.tsx`(新) + 控件零重复检查 |
| **Step 3** | 首屏可读性（单根自动展开 + 领域居中与第三方降噪） | `archAutoExpand.ts`(新), `App.tsx`, `ArchView.tsx`, `domain.rs`, `viz-server/api.rs`, `businessGraph.ts`, `DomainView.tsx` | `cargo test --workspace` + `archAutoExpand.test.ts` + `npm test` |
| **Step 4** | 右侧检视器（源码 \| 引用双标签 + 跨视图跳转枢纽） | `inspectorContext.ts`(新), `RightInspector.tsx`, `App.tsx`, `styles.css` | `inspectorContext.test.ts`(新) + `RightInspector.test.tsx`(新) |
| **Step 5** | 执行流泳道视觉减法（去胶囊、去刷屏文字、保行号完整） | `flowShared.ts`, `FlowTimeline.tsx`, `flowShared.test.ts` | `flowShared.test.ts`（含超长方法名不裁切 `:line`） |
| **Step 6** | 左栏任务化切换（业务视图默认呈现当前筛选） | `LeftSidebar.tsx`, `LeftSidebar.test.tsx`, `styles.css` | 业务视图默认 Tab 为「当前筛选」且可切「目录大纲」 |
| **Step 7** | 拆分 86.7 KB `styles.css` 与全仓终验收 | `web/src/styles/*.css`(6 个文件), `web/src/styles.css` | 全仓 Rust/WASM/Web 门禁 + 浏览器 1440×900 & 1280×800 双主题实测 |

---

## 2. Step 1 — 全站去“后端枚举裸露”与统一中文词汇层

### 目标
把界面里直接裸露的 `EXTRACTED`、`INFERRED`、`calls_endpoint`、`reads_table`、`writes_table`、`foreign_key`、`has_field`、`implements`、`inherits`、`references`、`scope`、`path 前缀`、`topic 前缀`、`max_depth`/`max_steps`/`max_nodes` 和右侧栏 `http`/`wasm` 调试标签全部替换为自然中文或收进折叠面板。

### 精确修改清单

1. **`web/src/components/ui.ts`**（在文件末尾或对应区域新增以下导出函数）：
   - **修复 `endpointPresentation(id)`**：在 `if (id.startsWith("table:"))` 之后追加：
     ```ts
     if (id.startsWith("event:")) {
       const tail = id.slice("event:".length);
       const sep = tail.indexOf(":");
       if (sep > 0) {
         return { name: `${tail.slice(0, sep)}:${tail.slice(sep + 1)}`, file: null };
       }
       return { name: tail, file: null };
     }
     ```
   - **新增 `relationShortLabel(relation: Relation): string`**（先从 `../api/types` 导入 `Confidence, Relation`；严格使用下表全部 16 项）：
     ```ts
     export function relationShortLabel(relation: Relation): string {
       switch (relation) {
         case "calls": return "调用";
         case "imports": return "导入";
         case "references": return "引用";
         case "has_field": return "字段组合";
         case "implements": return "接口实现";
         case "inherits": return "类型继承";
         case "uses": return "类型使用";
         case "contains": return "包含";
         case "defines": return "定义";
         case "calls_endpoint": return "接口调用";
         case "handled_by": return "路由处理";
         case "reads_table": return "读表";
         case "writes_table": return "写表";
         case "foreign_key": return "表外键";
         case "publishes_event": return "发事件";
         case "subscribes_event": return "收事件";
       }
     }
     ```
   - **新增 `confidenceLabel(confidence: Confidence): string`**：
     `"EXTRACTED"` 返回 `"源码直连"`，`"INFERRED"` 返回 `"跨文件解析"`。
   - **新增 `truncateReasonLabel(reason: string | null): string`**：
     - `"max_steps"` → `"步数上限"`
     - `"max_nodes"` → `"节点上限"`
     - `"max_depth"` → `"深度上限"`
     - `"max_visited"` → `"遍历上限"`
     - `"limit"` → `"数量上限"`
     - 其他或 `null` → `"预算上限"`
   - **新增 `nodeKindLabel(kind: string): string`**：
     - `function`→`"函数"`、`method`→`"方法"`、`struct`→`"结构体"`、`enum`→`"枚举"`、`trait`→`"Trait"`、`interface`→`"接口"`、`class`→`"类"`、`type_alias`→`"类型别名"`、`module`→`"模块"`、`file`→`"文件"`、`group`→`"分组"`、`directory`→`"目录"`、`api_endpoint`→`"接口端点"`、`db_table`→`"数据表"`、`event_channel`→`"事件通道"`、`macro`→`"宏"`，其余原样返回。

2. **`web/src/state/recipe.ts`**：
   - 将 `BOUNDARY_RELATIONS`（约第 112 行）补全事件关系：
     ```ts
     export const BOUNDARY_RELATIONS: Relation[] = [
       "calls_endpoint",
       "handled_by",
       "reads_table",
       "writes_table",
       "foreign_key",
       "publishes_event",
       "subscribes_event",
     ];
     ```
   - 确保 `recipeUrl.test.ts`、`recipe.test.ts` 与依赖 `ALL_RELATIONS` 长度的测试兼容（若已有测试断言 `ALL_RELATIONS` 包含全部默认关系，需确认 `migrateLegacyRecipe` 只判断 `LEGACY_DEFAULT_RELATIONS` 7 项源码关系，不受影响）。

3. **`web/src/components/LeftSidebar.tsx`**：
   - 导入 `relationShortLabel` 与 `nodeKindLabel`（若需显示）。
   - **文案中文化**（逐处替换，不留英文字段名）：
     - `contracts`：`label="scope"` → `label="作用域"`；`label="path 前缀"` → `label="路径前缀"`；
     - `data_model`：`label="scope"` → `label="作用域"`；
     - `events`：`label="topic 前缀"` → `label="主题前缀"`（`placeholder="如 order."`）；
     - `降噪与投影`：`仅 EXTRACTED` → `仅精确解析`（加 `title="只保留语法树直接确认的关系，隐藏跨文件推断连线"`）。
   - **修复遗漏**：`隐藏测试` 复选框补齐 `props.recipe.view === "events"` 分支，读取与修改 `props.recipe.eventsHideTests`。
   - **高级参数折叠**（`flow` 视图）：
     - 保留「泳道粒度」「调用深度」在一级位置；
     - 把「最大步骤」「最大节点」「折叠纯同泳道分支」「公共工具入度停展（0 关闭）」改名为 `步数上限`、`节点上限`、`折叠纯同泳道包装`、`公共工具折叠阈值（0 关闭）`，整体包进：
       ```tsx
       <details className="advanced-section">
         <summary>高级参数</summary>
         {/* 步数上限、节点上限、折叠开关、公共工具折叠阈值 */}
       </details>
       ```
   - **关系类型按钮中文化并折叠**（`!isBusiness` 分支）：
     - 每个按钮文字改为 `{relationShortLabel(relation)}`，保留 `title={RELATION_HINTS[relation]}`；
     - 整体包进 `<details className="advanced-section"><summary>关系类型筛选</summary>...</details>`（默认收起，避免 14 个按钮在左栏底部折成多排）。
   - `RELATION_HINTS` 补齐 `publishes_event: "发布到异步事件通道"` 与 `subscribes_event: "从异步事件通道消费"`。

4. **`web/src/components/RightInspector.tsx`**：
   - 删除第 293 行的 `<span>{client.mode}</span>`（不再在标题栏关闭按钮旁暴露 `http` / `wasm`）；
   - 第 304 行 `<span className="kind-badge">` 展示 `{nodeKindLabel(selectedNode.kind)}`（保留 `title={selectedNode.kind}`）。

5. **`web/src/views/DomainView.tsx`**：
   - 第 196 行（本步先替换英文术语，Step 2 会整体迁移到 `CanvasLegend`）：将 `◆ has_field 组合`、`△ implements 实现`、`△ inherits 继承`、`⋯ references 签名引用` 替换为 `◆ 字段组合`、`△ 接口实现`、`△ 类型继承`、`⋯ 签名引用`；
   - 第 168 行边 `label` 保持 `${domain.kind}` 或改用中文标签函数 `domainEdgeLabel(domain.kind)`（`has_field`→`"字段"`、`implements`→`"实现"`、`inherits`→`"继承"`、`references`→`"引用"`）。

6. **`web/src/views/FlowToolbar.tsx`**：
   - 导入 `truncateReasonLabel`；
   - 第 50 行移除硬编码 `EXTRACTED` / `INFERRED` 英文图例文本，替换为 `实线=源码直连 · 虚线=跨文件解析 · ↺=环回 · ↗=复用`（Step 2 会移入 `CanvasLegend`）；
   - 第 51 行 `预算截断：{truncateReason ?? "unknown"}` 改为 `已按{truncateReasonLabel(truncateReason)}截断`；
   - 第 19 行（或 `flowShared.ts` 中 `entryKindLabel`）：`Binary / Application` → `"主程序入口"`、`Handler / Route / UI` → `"路由 / 事件处理"`、`Public API` → `"公开接口入口"`。

7. **`web/src/styles.css`**：
   - 新增 `.advanced-section` 样式：`border-top: 1px dashed var(--border-subtle); padding-top: 6px; margin-top: 4px;` 及 `summary { cursor: pointer; font-size: 11px; color: var(--text-muted); }`。

### 必须同步更新的测试
- `web/src/components/ui.test.ts`：补充 `endpointPresentation("event:kafka:order.created")`、`relationShortLabel` 全 16 种枚举覆盖、`confidenceLabel`、`truncateReasonLabel`、`nodeKindLabel` 的单测。
- `web/src/components/LeftSidebar.test.tsx`：
  - 第 41/42/56 行：`expect(html).toContain("scope")` → `expect(html).toContain("作用域")`；`expect(html).toContain("path 前缀")` → `expect(html).toContain("路径前缀")`；新增断言 `expect(html).not.toContain("EXTRACTED")`。
- `web/src/views/flowToolbar.test.tsx`：
  - 第 50 行：`expect(html).toContain("预算截断：max_steps")` → `expect(html).toContain("已按步数上限截断")`。

### Step 1 验收命令（PowerShell 5.1）
```powershell
Set-Location web; npm test; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; npm run build
```

---

## 3. Step 2 — 顶栏去重、只读「索引过期」浮层与画布只读图例分离

### 目标
- 消除顶栏大类激活文字与右侧面包屑的重复信息；
- 将「索引过期 · N ×」改为可点击弹出只读修复指引的浮层（**不写磁盘**）；
- 删掉 `DomainView` 工具栏与左栏对角线重复的 3 组控件；
- 将所有视图混排在工具栏里的只读图例（`A → B = A 依赖 B`、实虚线说明等）统一拆出到画布左下角的轻量只读组件 `CanvasLegend`。

### 精确修改清单

1. **`web/src/components/TopBar.tsx`**：
   - **面包屑去重**（原第 247–252 行）：
     - 当 `detail === null`（未进入具体入口/作用域聚焦）时，仅渲染：
       ```tsx
       <div className="breadcrumbs" title="当前工作区">
         <span>工作区</span>
       </div>
       ```
     - 当 `detail !== null` 时，渲染：
       ```tsx
       <div className="breadcrumbs" title={detail.raw}>
         <span>工作区</span><span>›</span><strong>{detail.display}</strong>
       </div>
       ```
     - （不再重复 `categoryLabel(props.activeCategory)` 和 `VIEW_LABELS[recipe.view]`，因为左侧已激活的大类按钮已经展示 `· 当前子视图名`。）
   - **只读「索引过期」浮层**：
     - 在 `TopBar` 内新增状态 `const [staleAnchor, setStaleAnchor] = useState<{ top: number; right: number } | null>(null)`、`const [staleCopied, setStaleCopied] = useState(false)` 与 `const staleButtonRef = useRef<HTMLButtonElement | null>(null)`；
     - 打开条件：`staleAnchor !== null && props.stale !== null`；与 `menu` 互斥（打开 `staleAnchor` 时调用 `closeMenu()`，反之亦然），且在 `Escape` / 窗口 `resize` / `recipe` 变化时自动关闭；
     - 顶栏按钮保留在 `.topbar` 内（只占单一紧凑按钮高度，不超出 44px）：
       ```tsx
       {props.stale && (
         <button
           ref={staleButtonRef}
           type="button"
           className={`stale-status${staleAnchor ? " open" : ""}`}
           aria-haspopup="dialog"
           aria-expanded={staleAnchor !== null}
           title="索引与磁盘文件存在差异，点击查看变更文件与重建命令"
           onClick={() => {
             if (staleAnchor) {
               setStaleAnchor(null);
               return;
             }
             closeMenu();
             const rect = staleButtonRef.current?.getBoundingClientRect();
             const bar = headerRef.current?.getBoundingClientRect();
             if (!rect) return;
             setStaleAnchor({
               top: Math.round(Math.max(rect.bottom, bar?.bottom ?? rect.bottom) + 6),
               right: Math.round(Math.max(8, window.innerWidth - rect.right)),
             });
           }}
         >索引过期 · {props.stale.changed + props.stale.removed}</button>
       )}
       ```
     - 弹出面板渲染在 `.topbar` 外（紧跟 `{menu && ...}` 之后，使用 `position: fixed; z-index: 46`）：
       - 标题：`索引与当前工作区存在差异（只读）`；
       - 统计：`修改 ${props.stale.changed} 个文件 · 删除 ${props.stale.removed} 个文件`；
       - `sample` 列表：展示 `props.stale.sample.slice(0, 8)`（若有）；
       - 命令提示：`<code>codegraph index .</code>` + 「复制命令」按钮（用 `navigator.clipboard.writeText("codegraph index .")`，失败时降级提示手动执行）+ 「忽略本次提醒」按钮（调用 `props.onDismissStale(); setStaleAnchor(null);`）。

2. **新建 `web/src/components/CanvasLegend.tsx`**：
   - 纯展示组件，Props 精确定义为：
     ```ts
     export interface LegendItem {
       swatch: "solid" | "dashed" | "cycle" | "diamond" | "hollow" | "text";
       color?: string;
       symbol?: string;
       label: string;
     }
     interface Props {
       items: readonly LegendItem[];
       defaultOpen?: boolean;
       title?: string;
     }
     ```
   - 渲染逻辑：
     - 定位：在各自视图画布容器（`.flow-view` / `.domain-canvas` / `.entry-flow-content` 等 `position: relative` 容器）内 `position: absolute; right: 12px; top: 12px; z-index: 5;`（避免遮挡左下角 `<Controls />` 缩放条，也避开右下角 `React Flow` attribution）；
     - 内部为 `<div className="canvas-legend">`：一个紧凑切换按钮 `? 图例`（`aria-expanded={open}`），展开后渲染 `<ul className="canvas-legend-list" role="note">`（列表项用 `<li>`，**禁止使用 `<button>`**，确保无“假按钮”误导）。

3. **`web/src/views/ArchView.tsx`**：
   - 删除第 253–257 行二级工具栏 `.view-status` 里的 `<span className="direction-legend">A → B = A 依赖 B</span>`、`<span className="direction-colors">出=橙 · 入=青 · 环=红</span>`、`<span className="boundary-legend">...</span>`；
   - 在 `<ReactFlow>` 旁边（`.flow-view` 内部）渲染 `<CanvasLegend title="架构图例" items={[...]} />`，包含：`A → B = A 依赖 B`、`实线 = 源码直连`、`虚线 = 跨边界（接口/表/事件）`、`橙色 = 选中出边`、`青色 = 选中入边`、`红色 = 循环依赖`。

4. **`web/src/views/DomainView.tsx`**：
   - 删除第 188–191 行工具栏里与左栏重复的 `恢复 N 孤立` 按钮、`签名引用` 按钮与 `Top N` 胶囊；
   - 若 `data.truncated` 为真，直接在第 187 行统计 `<span>` 后拼接纯文本 `（按核心度截取前 ${recipe.domainLimit} 项）`；
   - 删除第 196 行 `<div className="domain-legend">`，将其迁移至 `.domain-canvas` 内的 `<CanvasLegend title="领域关系" items={[...]} />`（`◆ 字段组合`、`△ 接口实现`、`△ 类型继承`、`⋯ 签名引用`）。

5. **`web/src/views/FlowToolbar.tsx` & `web/src/views/FlowView.tsx`**：
   - 删除 `FlowToolbar.tsx` 第 50 行 `<span className="direction-colors">...</span>`；
   - 在 `FlowView.tsx` 的 `.entry-flow-content` 内增加 `<CanvasLegend title="调用图例" items={[...]} />`（`实线 = 源码直连`、`虚线 = 跨文件解析`、`↺ = 递归/环回`、`↗ = 已在前面步骤展开`、`◆ = 公共工具停展`）。

6. **`web/src/styles.css`**：
   - 为 `.stale-popover`、`canvas-legend`、`canvas-legend-list`、`legend-swatch` 编写清晰亮/暗双主题样式（背景使用 `var(--bg-card)`，边框使用 `var(--border-hi)`）。

### 必须同步更新与新增的测试
- 新建 `web/src/components/CanvasLegend.test.tsx`：验证默认收起仅渲染 `? 图例` 切换按钮，展开时渲染只读 `<ul>/<li>`（不包含多余动作按钮）。
- 更新 `web/src/components/TopBar.test.tsx`：
  - 第 72/74 行 `aria-expanded` / `aria-haspopup` 断言说明保持（`stale === null` 时仍为 4）；新增 `stale` 非空时的测试，确认 `.stale-status` 带有 `aria-haspopup="dialog"` 与 `aria-expanded="false"`；
  - 面包屑测试（第 98 行）：当 `scope: "web"` 时仍含 `"工作区"` 和 `"web"`；当未传递 `scope`（`detail === null`）时不应包含冗余的 `"› 模块结构 › 分层架构"`。
- 更新 `web/src/views/flowToolbar.test.tsx`：确认不再包含 `EXTRACTED` / `INFERRED`。

### Step 2 验收命令（PowerShell 5.1）
```powershell
Set-Location web; npm test; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; npm run build
```

---

## 4. Step 3 — 首屏可读性修复（分层架构单根自动展开 + 领域模型居中适配与第三方目录降噪）

### 目标
- 解决“整个仓库全折叠在单一 `src` 块导致首屏空洞”与 `name === path` 重复副标题、`展开 双击` 矛盾；
- 解决 `DomainView` 首次打开顶部被裁切、容器纵向过窄排成单列、以及 `vendor`/`third_party` 第三方类型混入“全仓核心”的问题。

### 精确修改清单

1. **新建 `web/src/views/archAutoExpand.ts` & `web/src/views/archAutoExpand.test.ts`**：
   - 导出纯函数：
     ```ts
     import type { ArchitectureView } from "../api/types";

     export function pickAutoExpandGroup(
       data: ArchitectureView,
       currentExpanded: readonly string[],
       guardLimit = 250,
     ): string | null
     ```
   - 精确判定规则（按顺序判断）：
     1. 若 `currentExpanded.length > 0`，返回 `null`；
     2. 计算所有顶层分组总文件数：`totalFiles = data.nodes.filter((n) => n.kind === "group").reduce((s, n) => s + n.file_count, 0) + data.isolated_groups.reduce((s, n) => s + n.file_count, 0)`；若 `totalFiles <= 0`，返回 `null`；
     3. 在 `data.nodes` 中寻找 `n.kind === "group" && !n.expanded && n.file_count / totalFiles >= 0.8` 的唯一主导分组 `dominant`（优先取 `file_count` 最大者）；若不存在，返回 `null`；
     4. 预算保护：计算展开后估算节点数 `estimated = data.nodes.length + dominant.file_count + dominant.directory_count`；若 `estimated > guardLimit`，返回 `null`；
     5. 返回 `dominant.path`。

2. **`web/src/App.tsx`**：
   - 导入 `pickAutoExpandGroup`；
   - 在 `Workbench` 内增加 `const autoExpandedRef = useRef<boolean>(initialRecipe.expanded.length > 0 || window.location.hash.includes("expanded="));`；
   - 在 `toggleExpand` 中一并置位 `autoExpandedRef.current = true;`（用户手动展开/收起后不再自动触发）；
   - 新增 `useEffect`：当 `recipe.view === "architecture" && !autoExpandedRef.current && architecture.data` 时，调用 `pickAutoExpandGroup(architecture.data, recipe.expanded)`；若返回非 `null` 的 `groupPath`，置 `autoExpandedRef.current = true` 并调用 `setRecipe((prev) => normalizeRecipe({ ...prev, expanded: [groupPath] }))`（注意用 `setRecipe` 而非 `historyRef.current.push`，避免把自动首屏展开塞进浏览器历史回退栈）。

3. **`web/src/views/ArchView.tsx`**：
   - 第 93 行：仅当 `node.path && node.path !== node.label && shortPath(node.path, 30) !== node.label` 时渲染 `<div className="card-path">`，否则省略，消除两行重复路径；
   - 第 100–102 行：展开按钮改写为：
     ```tsx
     <button
       className="expand-button"
       title={node.expanded ? "收起模块（也可双击卡片）" : "展开内部目录（也可双击卡片）"}
       aria-label={node.expanded ? `收起 ${node.label}` : `展开 ${node.label}`}
       onClick={(event) => { event.stopPropagation(); data.onToggle(); }}
     >{node.expanded ? "−" : "+"}</button>
     ```

4. **Rust 核心与 Bridge 第三方目录降噪**：
   - **`crates/codegraph-core/src/view/domain.rs`**：
     - 新增常量 `const THIRD_PARTY_SEGMENTS: &[&str] = &["vendor", "third_party", "node_modules", "extern", "external"];` 与纯函数 `fn is_third_party_path(path: &str) -> bool`（检查 `path.split('/').any(|seg| THIRD_PARTY_SEGMENTS.contains(&seg))`）；
     - `DomainOptions` 新增字段：
       ```rust
       fn default_true() -> bool {
           true
       }
       // 放入 DomainOptions:
       #[serde(default = "default_true")]
       pub hide_third_party: bool,
       ```
       `Default` 实现中设 `hide_third_party: true`；
     - 在 `domain_model_view` 第 153 行过滤 `type_nodes` 时增加：
       `&& (!options.hide_third_party || scope.is_some() || !is_third_party_path(&node.file))`
       （当用户显式传入 `scope` 查看特定目录时不隐藏，只在「全仓核心」默认视图降噪）。
   - **`crates/codegraph-viz-server/src/api.rs`**（约第 279–290 行）：
     - 给 `/api/view/domain` 的 `DomainOptions` 补 `hide_third_party: query.flag_or("hide_third_party", true)`。
   - **单测**：在 `domain.rs` 的 `#[cfg(test)] mod tests` 补充 `full_repo_domain_hides_vendor_by_default_but_keeps_when_scoped` 单测。

5. **`web/src/layout/businessGraph.ts` & `web/src/views/DomainView.tsx`**：
   - `businessGraph.ts`：在 `domainLayoutGraph` 的容器 `layoutOptions` 中增加 `"elk.aspectRatio": "1.6"`（同时保留 `"elk.padding"` 与 `"elk.spacing.nodeNode"`），防止全部卡片叠成极窄单列；
   - `DomainView.tsx`：
     - 导入并渲染 `LayoutFitController` 与 `layoutSignature`（来自 `./dataModelFit`）；
     - 移除 `<ReactFlow>` 上的静态 `fitView` / `fitViewOptions` 属性，改为在 `<ReactFlow>` 内部渲染 `<LayoutFitController identity={fitIdentity} nodeCount={baseNodes.length} />`（其中 `fitIdentity = baseNodes.length > 0 ? \`domain:${recipe.domainScope ?? "all"}:${layoutSignature(baseNodes)}\` : null`）。

### Step 3 验收命令（PowerShell 5.1）
```powershell
cargo test -p codegraph-core -p codegraph-viz-server -p codegraph-viz-web; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; Set-Location web; npm test; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; npm run build
```

---

## 5. Step 4 — 右侧检视器升级（「源码 \| 引用」双标签、过滤差异提示与跨视图跳转枢纽）

### 目标
解决右侧「源码与引用」名实不符（点击节点时有入度/出度数字却看不到引用清单）、侧栏数字与画布视觉口径打架无提示、以及视图间沦为孤岛的问题。

### 精确修改清单

1. **新建 `web/src/components/inspectorContext.ts` & `web/src/components/inspectorContext.test.ts`**：
   - 导出 3 个纯函数：
     - `canQuerySymbolContext(node: InspectorNode): boolean`：容器/虚拟分组节点不能查询符号上下文，返回 `!(/^(group|dir|cluster|module):/.test(node.id) || node.id === "unmapped")`；
     - `isExecutableSymbol(kind: string): boolean`：返回 `kind === "function" || kind === "method"`；
     - `splitNodeReferences(nodeId: string, edges: readonly PathEdge[]): { inbound: PathEdge[]; outbound: PathEdge[] }`：按 `edge.dst === nodeId` 归入 `inbound`、`edge.src === nodeId` 归入 `outbound`，按「非测试文件（路径不含 `/tests/`、`_test.`、`.test.`）优先 → 关系中文名 → `file` 字典序 → `line` 升序」稳定排序，各截断至最多 40 条。

2. **`web/src/components/RightInspector.tsx`**：
   - Props 扩展（全部可选，保证已有测试不崩）：
     ```ts
     onFocusButterfly?(id: string): void;
     onBlast?(id: string): void;
     onTraceFlow?(id: string): void;
     ```
   - 新增状态：
     - `activeTab: "source" | "refs"`（默认：边模式走 `"refs"`，节点模式走 `"source"`）；
     - `wrapLines: boolean`（源码自动折行开关，默认 `false`）；
     - `contextQuery`: 选中节点且 `canQuerySymbolContext(selectedNode)` 时，通过 `client.butterfly({ target: selectedNode.id, hops_in: 1, hops_out: 1, limit: 40, type_only: false, hide_tests: false, extracted_only: false, relations: [] })` 拉取真实 1 跳上下文（使用 `contextReqIdRef` 防竞态，失败降级显示提示不阻塞源码区）。
   - 节点卡片区域：
     - 原第 309–311 行不可点击的 `<span>入度 ...</span><span>出度 ...</span>` 改为两个可点击 `<button type="button" className="degree-pill-btn">`，点击后直接 `setActiveTab("refs")`；
     - 新增快捷流转条 `.inspector-actions`（在「在 VS Code 中打开 ↗」同一组或紧邻下方）：
       - `canQuerySymbolContext(selectedNode)` 时显示：
         - `聚焦蝴蝶流`（触发 `props.onFocusButterfly?.(selectedNode.id)`）
         - `查看爆炸半径`（触发 `props.onBlast?.(selectedNode.id)`）
       - `isExecutableSymbol(selectedNode.kind)` 时额外显示：
         - `追踪执行流`（触发 `props.onTraceFlow?.(selectedNode.id)`）
   - 节点双标签页（节点模式才显示）：
     - 标签条：`<button>源码</button>` 和 `<button>引用 ({inbound.length + outbound.length})</button>`；
     - `源码` 标签页：非 `evidenceMode` 且 `selectedNode?.file === source.file` 时，`.source-title` 左侧标题显示 `"源码定义"`（不再重复长文件路径）；右侧增加「折行」切换开关（给 `<pre>` 添加 `.wrap-lines` 类）并确保「查看完整文件」在窄栏 `flex-wrap` 下永不被裁切；
     - `引用` 标签页：
       - 若节点 `in_degree + out_degree > 0` 但当前视图下可能被过滤，顶部展示轻量说明 `.context-filter-hint`：`此处展示完整 1 跳上下游引用（不受当前视图过滤或 Top N 折叠影响）`；
       - 分两组展示 `上游被引用 / 调用方（{inbound.length}）` 与 `下游依赖目标（{outbound.length}）`，复用现有 `RelationCard`；点击任一卡片触发 `onSource(link.file, link.line)` 并自动切换回 `源码` 标签页高亮该行。

3. **`web/src/App.tsx`**：
   - 给 `<RightInspector>` 传入：
     - `onFocusButterfly={(id) => commit({ ...recipe, view: "butterfly", focus: id })}`
     - `onBlast={blastTarget}`
     - `onTraceFlow={(id) => commit({ ...recipe, view: "flow", focus: id })}`

4. **新建 `web/src/components/RightInspector.test.tsx`**：
   - 使用 `renderToStaticMarkup`（或 Vitest 组件渲染）测试节点模式下的工作台内流转按钮条件渲染、无调试标签 `http`/`wasm`、边模式引用列表等。

5. **`web/src/styles.css`**：
   - 增加 `.inspector-tabs`、`.inspector-actions`、`.degree-pill-btn`、`.context-filter-hint`、`.source-viewer pre.wrap-lines { white-space: pre-wrap; word-break: break-word; }`，并强化 `.pane-resizer:hover` 可视宽度与提示色。

### Step 4 验收命令（PowerShell 5.1）
```powershell
Set-Location web; npm test; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; npm run build
```

---

## 6. Step 5 — 执行流泳道视觉减法（去截断胶囊、去刷屏文字、保行号完整）

### 目标
清理 `FlowTimeline` 泳道顶部的截断胶囊噪声、箭头下方的重复文件名与 `EXTRACTED`/`INFERRED` 刷屏文本，且保证超长函数调用尾部 `:line` 行号永不被裁切。

### 精确修改清单

1. **`web/src/views/flowShared.ts`**：
   - 将 `SEQUENCE_LANE_WIDTH` 从 `196` 增至 `248`（给长函数名和行号留出足够空间）；
   - 新增纯函数：
     ```ts
     export function formatStepMainLabel(
       stepIndex: number,
       target: string,
       line: number,
       maxChars = 34,
     ): string {
       const prefix = `#${stepIndex} · `;
       const suffix = `() :${line}`;
       const budget = Math.max(8, maxChars - prefix.length - suffix.length);
       const cleanTarget = target.length > budget
         ? `${target.slice(0, budget - 1)}…`
         : target;
       return `${prefix}${cleanTarget}${suffix}`;
     }
     ```
     （注意：`suffix` 永远完整保留，**绝不从整个字符串末尾截断**。）

2. **`web/src/views/FlowTimeline.tsx`**：
   - **删去**第 62–67 行泳道头部的 `<div className="sequence-node-links">...</div>`（不再渲染被截断的函数胶囊）；
   - 第 106 行：`mainText` 改为调用 `formatStepMainLabel(step.step_index, target, step.line, sameLane ? 30 : 44)`；
   - 第 107 行（及对应 `<text className="sequence-meta">` 渲染位置）：去掉 `${sourceName} · ${step.confidence}`；仅当 `badge !== null`（即 `↺ 递归/环回` / `↗ 已于 #N 展开` / `◆ 工具停展`）时才渲染 `badge`，`badge === null` 时不渲染第二行副文本 `<text>`；完整文件名、行号与中文置信度 `confidenceLabel(step.confidence)` 统一放入 `<title>` hover 提示，点击直接打开右侧 Inspector。

3. **`web/src/views/flowShared.test.ts`**：
   - 新增单测验证极长方法名（如 80 字符）传给 `formatStepMainLabel` 时，中间函数名截断而末尾 `() :312` 100% 保留完整。

### Step 5 验收命令（PowerShell 5.1）
```powershell
Set-Location web; npm test; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; npm run build
```

---

## 7. Step 6 — 左栏任务化切换（业务视图默认呈现当前筛选）

### 目标
当用户切入非架构图任务视图（执行流、领域模型、契约、数据模型、域聚类与反射、事件流、蝴蝶流、路径追踪）时，左栏上半屏默认展示当前视图的任务筛选与降噪控件，把静态物理「目录大纲」收作次级标签页。

### 精确修改清单

1. **`web/src/components/LeftSidebar.tsx`**：
   - 导出纯函数 `isStructureView(view: ViewKind): boolean`（仅 `"architecture" | "dsm" | "treemap"` 返回 `true`，其余返回 `false`）；
   - 新增状态 `const [sidebarTab, setSidebarTab] = useState<"task" | "outline">(() => isStructureView(props.recipe.view) ? "outline" : "task")`；
   - 新增 `useEffect`：每当 `props.recipe.view` 变化时，同步执行 `setSidebarTab(isStructureView(props.recipe.view) ? "outline" : "task")`；
   - 渲染规则：
     - 顶部 `.panel-heading` 左侧标题：当 `!isStructureView(props.recipe.view)` 时展示紧凑双标签切换（`当前筛选` | `目录大纲`），当 `isStructureView(props.recipe.view)` 时保持 `目录大纲`；
     - `sidebarTab === "outline"`（或结构视图）：按原有顺序展示 `.outline-tree`（含无跨组连边折叠区）+ 底部 `降噪与投影`；
     - `sidebarTab === "task"`（非结构视图默认）：**直接置顶展示**当前视图的业务筛选面板 + `降噪与投影`，隐藏 `.outline-tree`（用户点击顶部 `目录大纲` 标签可随时切回物理目录树）。

2. **`web/src/components/LeftSidebar.test.tsx`**：
   - 验证结构视图（如 `architecture`）渲染 `.outline-tree`；
   - 验证非结构视图（`contracts`、`data_model`）默认高亮 `当前筛选` 且业务筛选区在 DOM 中先于/替代物理目录出现，不再在空数据或有数据时被大段 `.outline-tree` 挤到底部。

3. **`web/src/styles.css`**：
   - 增加 `.sidebar-tabs`（与左侧栏头部同高的紧凑分段开关样式）。

### Step 6 验收命令（PowerShell 5.1）
```powershell
Set-Location web; npm test; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; npm run build
```

---

## 8. Step 7 — 拆分 86.7 KB 单体 `styles.css` 与全仓终验收

### 目标
把超过 1,240 行的单体 [web/src/styles.css](web/src/styles.css) 按关注点拆分为 6 个独立 CSS 文件，消除长期迭代累积的圆角/间距/字号不一致，并运行全仓终验收。

### 精确拆分方案

在 `web/src/styles/` 下建立以下 6 个文件（保持原有选择器的级联先后顺序不变，Vite 会自动内联并打包）：
1. `web/src/styles/tokens.css`：`:root`、`[data-theme="light"]`、`[data-theme="dark"]` 全部颜色/字体/语义变量与基础重置（`* { box-sizing }`、`html, body, #root`、`kbd`、`button`）。
2. `web/src/styles/shell.css`：`.topbar`（严格 44px）、`.nav-split`/`.nav-menu`、`.breadcrumbs`、`.stale-status`/`.stale-popover`、`.workbench-shell`/`.workbench-grid`/`.pane-resizer`、`.fatal-message`。
3. `web/src/styles/panels.css`：`.left-sidebar`、`.sidebar-tabs`、`.outline-tree`、`.filter-section`、`.advanced-section`、`.right-inspector`、`.inspector-tabs`、`.inspector-actions`、`.definition-card`、`.relation-card`、`.source-viewer`、`.search-palette`、`.diagnostic-bars`（`AuditPanel`/`BlastPanel`）。
4. `web/src/styles/graph.css`：`.react-flow` 容器覆盖、`.elk-edge-label`、`.dimmed-node`/`.focused-node`/`.dimmed-edge`、`.arch-card`/`.symbol-card` 共用卡片圆角与语义色条、`.canvas-legend`。
5. `web/src/styles/views-core.css`：`ArchView`、`FlowView`/`FlowTimeline`（`.sequence-*`）、`DomainView`、`ButterflyView`、`PathView`、`DsmView`、`TreemapView`。
6. `web/src/styles/views-business.css`：`ContractsView`、`DataModelView`、`ReflexionView`（含 `.draft-scrim`/`.draft-dialog`）、`EventsView`、`ExportMenu`（`.export-dropdown`）。

最后将 `web/src/styles.css` 精简为 6 行严格有序的导入：
```css
@import "./styles/tokens.css";
@import "./styles/shell.css";
@import "./styles/panels.css";
@import "./styles/graph.css";
@import "./styles/views-core.css";
@import "./styles/views-business.css";
```

### 终验收门槛（Step 7 全部通过才算完成）

1. **全仓自动化门禁（PowerShell 5.1）**：
   ```powershell
   cargo fmt --all -- --check; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
   cargo clippy --workspace --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
   cargo test --workspace; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
   cargo check -p codegraph-viz-web --target wasm32-unknown-unknown; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
   Set-Location web; npm test; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; npm run build
   ```
2. **浏览器 5 分钟实测验收（`1440×900` & `1280×800`，亮/暗双主题，0 console errors / 0 HTTP >= 400）**：
   - **零枚举泄漏**：主界面与一级侧栏不再出现 `EXTRACTED`、`INFERRED`、`reads_table`、`writes_table`、`calls_endpoint`、`max_depth`、`http`/`wasm` 调试字样；
   - **顶栏 44px 与浮层**：顶栏不重复显示激活大类的子视图面包屑；「索引过期」点击弹出只读修复浮层（含 `codegraph index .` 复制）；「导出 ▾」下拉展开不被裁切且可发起 `/api/export` 200；
   - **首屏可读**：打开本仓 `ArchView`（若主导分组占比 ≥80% 且未超 250 护栏）直接看到内部目录结构，卡片无 `name === path` 重复行，展开按钮为 `+`/`−`；打开 `DomainView` 居中完整展示、默认不含 `vendor`/`third_party`，且无与左栏重复的控件；
   - **单线排障闭环**：任意视图点击节点打开右侧检视器 → 顶部可见「入度 / 出度」按钮与「聚焦蝴蝶流 / 查看爆炸半径 / 追踪执行流」跳转按钮 → 切换「引用」标签可点击上下游引用并跳回「源码」高亮对应行 → 开启「折行」长注释可读；
   - **业务视图左栏 & 执行流**：切到业务视图时左栏默认显示「当前筛选」；进入 `FlowTimeline` 时泳道顶部无截断函数胶囊，长函数名调用尾部 `:line` 行号完整保留。

---

## 9. 明确不纳入本文档范围的后续批次（防范围蔓延）

以下内容属于独立规划的 **第二批（MCP 工具面与写入期架构护栏）**，本 UI 改造实施过程中**不要修改**：
- `codegraph-mcp` 工具数量收敛（`--toolset core|full`）、MCP `annotations`（`readOnlyHint` 等）、非致命 `isError: false` 引导与新鲜度/盲区响应信封；
- `codegraph-cli` / `codegraph-mcp` 中的 `arch check --changed --format sarif`、基线棘轮（shrink-only）、原生 OS 文件监听、跨宿主 Hook 模板、`codegraph install`、`SKILL.md` 及 `.github/workflows/` CI 流水线。
