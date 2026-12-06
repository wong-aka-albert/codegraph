# codegraph

确定性的代码图服务：从源码解析符号与引用关系，提供定义定位、调用链与影响面查询。

## 功能

- **索引**：Rust、JavaScript、TypeScript、Python、C、C++、Java、Go，tree-sitter 原生解析；抽取符号、调用、引用、导入与实现关系，每条边标注 `EXTRACTED`（AST 直接可见）或 `INFERRED`（按名字/导入解析）。默认按文件戳增量重建，并行解析。
- **查询**：`query` 按名字或路径查符号；`callers` / `callees` 查调用链；`impact` 查一处或多处改动的波及面；`code-map` 出按 crate / 目录分组的仓库地图；`import-cycles` 查文件级导入环；`stats` / `status` 查统计与索引状态。
- **审计**：`verify` 把 `calls` / `references` / `has_field` / `implements` 边拿回源码逐条核对，输出位置精度与身份可解释率；`--min-precision` 可设阈值，低于阈值非零退出，可作 CI 门禁。
- **可视化**：`viz` 启动仅监听 `127.0.0.1` 的只读工作台，提供分层架构、业务入口执行流、领域模型、焦点蝴蝶流、A→B 路径、虚拟化 DSM 与 Canvas Treemap 七个视图；图视图使用 ELK 正交避让、方向箭头、拖动/复位和上下游聚焦，支持 Audit Lens、Blast Radius、精确 `file:line` 源码定位和 ViewRecipe URL 恢复。
- **MCP / MCP Apps**：stdio server 提供 `find_symbol`、`callers`、`callees`、`trace_path`、`impact`、`symbol_context`、`architecture`、`code_map`、`entry_flow`、`domain_model` 等 14 个工具；另声明 `resources/list` / `resources/read` 与 `ui://codegraph/micro-view` 离线单文件微视图。普通客户端的 `content[0].text` 契约保持不变。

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