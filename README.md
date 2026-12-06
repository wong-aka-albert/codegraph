# codegraph

确定性的代码图服务：从源码解析符号与引用关系，提供定义定位、调用链与影响面查询。

## 功能

- **索引**：Rust、JavaScript、TypeScript、Python、C、C++、Java、Go，tree-sitter 原生解析；抽取符号、调用、引用、导入与实现关系，每条边标注 `EXTRACTED`（AST 直接可见）或 `INFERRED`（按名字/导入解析）。默认按文件戳增量重建，并行解析。
- **跨端制品**：`codegraph-artifacts` 额外解析非 AST 制品——HTTP 路由与客户端调用、MCP 工具注册、`.proto`、白名单 OpenAPI/Swagger JSON、SQL DDL/迁移、Diesel/Prisma/SQLAlchemy Schema 与源码嵌入式 SQL，产出语言无关的 `endpoint:`/`table:` 规范节点和 `calls_endpoint` / `handled_by` / `reads_table` / `writes_table` / `foreign_key` 五种关系；动态 URL/SQL 不猜，`sqlparser` 只被这一个 crate 依赖。
- **查询**：`query` 按名字或路径查符号；`callers` / `callees` 查调用链；`impact` 查一处或多处改动的波及面（可跨端：改后端接口能反查到前端调用点，改表能反查到读写方与子表）；`code-map` 出按 crate / 目录分组的仓库地图；`import-cycles` 查文件级导入环；`stats` / `status` 查统计与索引状态。
- **审计**：`verify` 把 `calls` / `references` / `has_field` / `implements` / `inherits` 与 5 种跨端关系拿回源码逐条核对，输出位置精度与身份可解释率；`--min-precision` 可设阈值，低于阈值非零退出，可作 CI 门禁。
- **可视化**：`viz` 启动仅监听 `127.0.0.1` 的只读工作台，按 `模块结构`（分层架构 / DSM / Treemap）、`调用流转`（执行流 / 蝴蝶流 / 路径追踪）、`领域与契约`（领域模型 / 接口契约 / 数据模型）三大类组织九个视图。顶栏是 44px 单行：点大类文字进入该组最近视图（已激活大类则就地开合子视图浮层），chevron 打开锚定浮层选子视图（浮层不占文档流）。图视图使用 ELK 正交避让、方向箭头、拖动/复位和上下游聚焦，支持 Audit Lens、Blast Radius、精确 `file:line` 源码定位和 ViewRecipe URL 恢复；接口契约图给出 HTTP/RPC/MCP 端点的联通/悬空/孤立健康态，数据模型图给出表读写所有权、`⚠ 多域共写`、隐式表与 1–2 跳局部 ERD；筛选统一在左栏，画布工具栏只留摘要与上下文动作。分层架构默认把 HTTP/表跨边界耦合并入投影（虚线边），与契约/数据模型视图口径一致；DSM 用单张 Canvas 2D 绘制（无逐格 DOM、原生滚动条、2–36px 语义缩放，2,000 项矩阵单帧 <3ms）。
- **MCP / MCP Apps**：stdio server 提供 `find_symbol`、`callers`、`callees`、`trace_path`、`impact`、`symbol_context`、`architecture`、`code_map`、`entry_flow`、`domain_model`、`query_contracts`、`query_tables` 等 **16 个工具**；另声明 `resources/list` / `resources/read` 与 `ui://codegraph/micro-view` 离线单文件微视图。普通客户端的 `content[0].text` 契约保持不变。

## 使用

```bash
cargo build --workspace

codegraph index .                  # 图写到 .codegraph/graph.json
codegraph code-map
codegraph query <text>
codegraph callers <symbol> --depth 2
codegraph impact <target> --depth 2
codegraph verify
codegraph viz --port 5173
codegraph mcp --watch 2

# Web 工作台与离线 MCP 微视图
cd web && pnpm install && npm run build
# 可选：重建 <500 KiB 的纯计算 WASM（需 nightly rust-src）
npm run build:wasm
```

MCP 配置：

```json
{"mcpServers": {"codegraph": {"command": "codegraph",
  "args": ["mcp", "--graph", "/abs/path/.codegraph/graph.json", "--watch", "2"]}}}
```

## 许可

MIT