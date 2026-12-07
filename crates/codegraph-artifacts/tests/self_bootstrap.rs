//! 本仓自举链路集成测试(只读真实源码,不跑服务、不写仓库)。
//!
//! 本文件包含:
//! - [`self_bootstrap_http_contract_links_client_and_server`] —把真实
//!   `web/src/api/client.ts` 与 `crates/codegraph-viz-server/src/api.rs` 放进临时工作区索引,
//!   验证 19 个 `/api/...` 端点全部由 `calls_endpoint` + `handled_by` 连通;
//! - [`mcp_tools_of_this_repository_are_all_discovered`] —真实 `codegraph-mcp/src/tools.rs`
//!   的 17 个工具在索引后全部成为 `endpoint:mcp:<name>` 并指向分发器。
//!
//! 真实文件通过 `include_str!` 在编译期嵌入:测试不依赖当前工作目录,也不会读仓库外路径。

use std::collections::BTreeSet;

use codegraph_core::{
    DEFAULT_IMPACT_RELATIONS, ExtractorRegistry, Graph, IndexOptions, NodeKind, QueryOptions,
    Relation, impact_many, trace_paths,
};

const CLIENT_TS: &str = include_str!("../../../web/src/api/client.ts");
const VIZ_API_RS: &str = include_str!("../../../crates/codegraph-viz-server/src/api.rs");
const MCP_TOOLS_RS: &str = include_str!("../../codegraph-mcp/src/tools.rs");

/// Rust + 多语言解析器注册表(与 CLI 的生产注册一致)。
fn language_registry() -> ExtractorRegistry {
    let mut registry = ExtractorRegistry::new();
    registry.register(Box::new(codegraph_rust::RustExtractor::new()));
    for extractor in codegraph_langs::extractors() {
        registry.register(extractor);
    }
    registry
}

/// 把夹具写进临时工作区并索引,返回内存图。
fn index(files: &[(&str, &str)]) -> Graph {
    let dir = tempfile::tempdir().expect("临时目录");
    for (path, contents) in files {
        let target = dir.path().join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).expect("创建夹具目录");
        }
        std::fs::write(&target, contents).expect("写入夹具");
    }
    let options = IndexOptions {
        threads: 1,
        ..IndexOptions::default()
    };
    let (graph, _manifest) =
        codegraph_artifacts::build_index(dir.path(), &options, &language_registry())
            .expect("索引真实夹具");
    graph
}

/// 端点节点(按 ID 排序)。
fn endpoints(graph: &Graph) -> Vec<&codegraph_core::Node> {
    let mut nodes: Vec<&codegraph_core::Node> = graph
        .nodes()
        .filter(|node| node.kind == NodeKind::ApiEndpoint)
        .collect();
    nodes.sort_by(|left, right| left.id.cmp(&right.id));
    nodes
}

/// 取 `file` 中 `line` 行的文本(1 基);越界返回空串。
fn source_line(source: &str, line: u32) -> &str {
    source
        .split('\n')
        .nth(line.saturating_sub(1) as usize)
        .unwrap_or("")
}

#[test]
fn self_bootstrap_http_contract_links_client_and_server() {
    let graph = index(&[
        ("web/src/api/client.ts", CLIENT_TS),
        ("crates/codegraph-viz-server/src/api.rs", VIZ_API_RS),
    ]);
    let endpoints = endpoints(&graph);
    let http: Vec<&codegraph_core::Node> = endpoints
        .iter()
        .copied()
        .filter(|node| node.id.starts_with("endpoint:http:"))
        .collect();
    assert_eq!(http.len(), 19, "服务端 19 个 /api 路由: {http:#?}");

    // 每个端点都必须由真实 handler 处理,且没有"契约漂移"占位节点。
    let dispatcher = graph
        .nodes()
        .find(|node| node.kind == NodeKind::Method && node.id.ends_with("::Bridge::api"))
        .unwrap_or_else(|| panic!("应能识别 Bridge::api 分发方法"));
    for node in &http {
        assert_eq!(node.signature, None, "{} 应是真实定义", node.id);
        let handled: Vec<&codegraph_core::Edge> = graph
            .edges()
            .iter()
            .filter(|edge| edge.relation == Relation::HandledBy && edge.src == node.id)
            .collect();
        assert_eq!(handled.len(), 1, "{} 应恰好一条 handled_by", node.id);
        assert_eq!(handled[0].dst, dispatcher.id);
        let line = source_line(VIZ_API_RS, handled[0].line);
        let path = node.id.rsplit(':').next().unwrap_or("");
        assert!(
            line.contains(path),
            "{} 的 handled_by 行 {} 不含路径: {line}",
            node.id,
            handled[0].line
        );
    }

    // 每个端点都由 client.ts 中的一个真实方法发起调用,且引用行确实写着该路径。
    for node in &http {
        let calls: Vec<&codegraph_core::Edge> = graph
            .edges()
            .iter()
            .filter(|edge| edge.relation == Relation::CallsEndpoint && edge.dst == node.id)
            .collect();
        assert_eq!(calls.len(), 1, "{} 应由前端调用一次: {calls:#?}", node.id);
        let edge = calls[0];
        assert_eq!(edge.file.as_deref(), Some("web/src/api/client.ts"));
        let caller = graph.node(&edge.src).expect("调用方节点");
        assert_eq!(caller.kind, NodeKind::Method, "{}", caller.id);
        assert!(
            caller
                .id
                .starts_with("web/src/api/client.ts::HttpBridgeClient::"),
            "调用边应挂在最内层方法上: {}",
            caller.id
        );
        let path = node.id.rsplit(':').next().unwrap_or("");
        assert!(
            source_line(CLIENT_TS, edge.line).contains(path),
            "{} 的调用行 {} 不含路径: {}",
            node.id,
            edge.line,
            source_line(CLIENT_TS, edge.line)
        );
    }

    // 正向 trace_paths:前端方法 -> endpoint -> 后端分发方法。
    let arch_endpoint = "endpoint:http:GET:/api/view/arch";
    let arch_call = graph
        .edges()
        .iter()
        .find(|edge| edge.relation == Relation::CallsEndpoint && edge.dst == arch_endpoint)
        .expect("arch 的 calls_endpoint");
    let subgraph = trace_paths(
        &graph,
        &arch_call.src,
        &dispatcher.id,
        &[Relation::CallsEndpoint, Relation::HandledBy],
        &QueryOptions {
            depth: 3,
            limit: 5,
            max_visited: 500,
        },
    );
    assert!(subgraph.reachable, "trace_paths 应跨端连通: {subgraph:#?}");

    // 反向 impact:改后端端点的处理方,应波及前端调用文件。
    let impact = impact_many(
        &graph,
        std::slice::from_ref(&arch_endpoint.to_string()),
        DEFAULT_IMPACT_RELATIONS,
        &QueryOptions {
            depth: 2,
            limit: 50,
            max_visited: 2_000,
        },
    );
    assert!(
        impact
            .files
            .iter()
            .any(|file| file.file == "web/src/api/client.ts"),
        "impact 应穿透到前端: {impact:#?}"
    );
}

#[test]
fn mcp_tools_of_this_repository_are_all_discovered() {
    let graph = index(&[("crates/codegraph-mcp/src/tools.rs", MCP_TOOLS_RS)]);
    let mcp: Vec<&codegraph_core::Node> = endpoints(&graph)
        .into_iter()
        .filter(|node| node.id.starts_with("endpoint:mcp:"))
        .collect();
    let names: BTreeSet<&str> = mcp
        .iter()
        .filter_map(|node| node.id.strip_prefix("endpoint:mcp:"))
        .collect();
    // 独立口径:直接扫 `tools/list` 里的 `"name": "<tool>"`,不抄一份硬编码清单。
    // 这样未来新增工具时,只要注册表与分发器同步,测试自动覆盖。
    let expected: BTreeSet<&str> = MCP_TOOLS_RS
        .lines()
        .filter_map(|line| {
            let at = line.find("\"name\": \"")?;
            let rest = line.get(at + "\"name\": \"".len()..)?;
            let end = rest.find('"')?;
            rest.get(..end)
        })
        .collect();
    assert!(names.len() >= 17, "至少发现本仓当前 17 个工具: {names:?}");
    assert_eq!(names, expected, "注册表里的每个工具都应被发现");

    let dispatcher = graph
        .nodes()
        .find(|node| node.kind == NodeKind::Function && node.id.ends_with("::call"))
        .expect("应识别 tools::call 分发器");
    for node in &mcp {
        let name = node.id.strip_prefix("endpoint:mcp:").unwrap_or("");
        let handled: Vec<&codegraph_core::Edge> = graph
            .edges()
            .iter()
            .filter(|edge| edge.relation == Relation::HandledBy && edge.src == node.id)
            .collect();
        assert_eq!(handled.len(), 1, "{} 应有 handled_by", node.id);
        let handler = graph.node(&handled[0].dst).expect("处理函数节点");
        assert!(
            matches!(handler.kind, NodeKind::Function | NodeKind::Method),
            "{} 的处理方应是函数/方法: {}",
            node.id,
            handler.id
        );
        assert!(source_line(MCP_TOOLS_RS, node.line).contains("\"name\":"));
        assert!(
            source_line(MCP_TOOLS_RS, handled[0].line).contains(&format!("\"{name}\" =>")),
            "{} 的分发臂行不含工具名: {}",
            node.id,
            source_line(MCP_TOOLS_RS, handled[0].line)
        );
        assert!(
            source_line(MCP_TOOLS_RS, handled[0].line).contains(handler.label.as_str()),
            "{} 的处理函数名不在分发臂行上: {}",
            node.id,
            handler.label
        );
    }
    // 分发臂直接调用工具实现时,handled_by 应指向实现而不是总分发器。
    let trace = graph
        .node("endpoint:mcp:trace_path")
        .expect("trace_path 端点");
    let handled = graph
        .edges()
        .iter()
        .find(|edge| edge.relation == Relation::HandledBy && edge.src == trace.id)
        .expect("trace_path 的 handled_by");
    assert!(
        handled.dst.ends_with("::trace_path_tool"),
        "trace_path 应指向实际处理函数: {}",
        handled.dst
    );
    assert_ne!(handled.dst, dispatcher.id);
}
