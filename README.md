# codegraph

确定性的代码图服务：从源码解析符号与引用关系，提供定义定位、调用链与影响面查询。

## 功能

- **索引**：Rust、JavaScript、TypeScript、Python、C、C++、Java、Go，tree-sitter 原生解析；抽取符号、调用、引用、导入与实现关系，每条边标注 `EXTRACTED`（AST 直接可见）或 `INFERRED`（按名字/导入解析）。默认按文件戳增量重建，并行解析。
- **查询**：`query` 按名字或路径查符号；`callers` / `callees` 查调用链；`impact` 查一处或多处改动的波及面；`code-map` 出按 crate / 目录分组的仓库地图；`import-cycles` 查文件级导入环；`stats` / `status` 查统计与索引状态。
- **审计**：`verify` 把 `calls` / `references` / `implements` 边拿回源码逐条核对，输出位置精度与身份可解释率；`--min-precision` 可设阈值，低于阈值非零退出，可作 CI 门禁。
- **可视化**：`viz` 显示 crate / file / symbol 三层关系图，边带箭头表示依赖方向，支持缩放、拖拽、悬停查看依赖；`--snapshot` 截图退出。
- **MCP**：stdio server，提供 `find_symbol`、`callers`、`callees`、`impact`、`code_map`、`graph_stats`、`import_cycles`、`status`、`refresh`。

## 使用

```bash
cargo build --workspace

codegraph index .                  # 图写到 .codegraph/graph.json
codegraph code-map
codegraph query <text>
codegraph callers <symbol> --depth 2
codegraph impact <target> --depth 2
codegraph verify
codegraph viz --level file
codegraph mcp --watch 2
```

MCP 配置：

```json
{"mcpServers": {"codegraph": {"command": "codegraph",
  "args": ["mcp", "--graph", "/abs/path/.codegraph/graph.json", "--watch", "2"]}}}
```

## 许可

MIT