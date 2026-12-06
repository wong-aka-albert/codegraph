//! MCP 工具定义与调度。
//!
//! 本文件包含:
//! - [`definitions`] —`tools/list` 返回的工具 schema;
//! - [`call`] —按工具名分发到查询函数;
//! - [`ToolError`] —工具级错误(以 `isError: true` 返回,不是协议错误)。
//!
//! 工具面只暴露"任务级"查询(找符号、谁调用、影响面、仓库地图),
//! 不暴露整张图;所有结果带 `file:line`,并受 `limit`/`budget` 约束。

use std::sync::Arc;

use codegraph_core::{
    DEFAULT_IMPACT_RELATIONS, Graph, NodeKind, QueryOptions, Relation, ResolveError, SymbolQuery,
    callees, callers, code_map, impact_many, import_cycles, resolve_target, search, trace_paths,
};
use serde_json::{Value, json};

use crate::micro;
use crate::protocol;
use crate::service::GraphService;

/// 工具级错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    /// 稳定错误码(给调用方分支,不看 message)。
    pub code: String,
    /// 人类可读错误。
    pub message: String,
}

impl ToolError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: "INVALID_ARGUMENT".into(),
            message: message.into(),
        }
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self {
            code: "NOT_FOUND".into(),
            message: message.into(),
        }
    }

    fn ambiguous(message: impl Into<String>) -> Self {
        Self {
            code: "AMBIGUOUS".into(),
            message: message.into(),
        }
    }

    fn internal(error: impl std::fmt::Display) -> Self {
        Self {
            code: "INTERNAL".into(),
            message: error.to_string(),
        }
    }
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "[{}] {}", self.code, self.message)
    }
}

/// `tools/list` 的 result 里的 `tools` 数组。
pub fn definitions() -> Value {
    let mut definitions = json!([
        {
            "name": "find_symbol",
            "description": "按符号名/ID/文件路径查找定义。知道符号名时优先于 grep;找任意文本/注释用 grep。返回 JSON {hits:[{id,label,kind,file,line,end_line,signature,score}]}。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "符号名、节点 ID 或路径片段" },
                    "kind": { "type": "string", "description": "可选:function/method/struct/enum/trait/module/file 等" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 }
                },
                "required": ["query"]
            }
        },
        {
            "name": "callers",
            "description": "列出一个符号的直接/间接调用者(反向 calls 边)。每项带 node_file:node_line 与 call_file:call_line。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string", "description": "符号名、节点 ID 或路径" },
                    "depth": { "type": "integer", "minimum": 1, "maximum": 4, "default": 1 },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 30 }
                },
                "required": ["symbol"]
            }
        },
        {
            "name": "callees",
            "description": "列出一个符号调用了谁(正向 calls 边)。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string", "description": "符号名、节点 ID 或路径" },
                    "depth": { "type": "integer", "minimum": 1, "maximum": 4, "default": 1 },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 30 }
                },
                "required": ["symbol"]
            }
        },
        {
            "name": "trace_path",
            "description": "追踪起点到终点的有向简单路径，最短路径优先；返回预算化路径子图，每条边保留 confidence 与 file:line。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "from": { "type": "string", "description": "起点符号名、节点 ID 或文件路径" },
                    "to": { "type": "string", "description": "终点符号名、节点 ID 或文件路径" },
                    "depth": { "type": "integer", "minimum": 1, "maximum": 4, "default": 4 },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50 },
                    "relations": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "可选:只走这些关系；缺省为 calls"
                    }
                },
                "required": ["from", "to"]
            }
        },
        {
            "name": "impact",
            "description": "评估改动一个或多个目标的波及面:沿 calls/imports/references/implements/inherits/uses/contains 反向遍历,返回受影响文件与节点。改过几个文件时把路径一次传进 targets,比逐个调用再合并更准也更快。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "符号名、节点 ID 或文件路径(单个目标)" },
                    "targets": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "多个目标(比如这次改过的文件);与 target 二选一,都给则合并"
                    },
                    "depth": { "type": "integer", "minimum": 1, "maximum": 4, "default": 2 },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 500, "default": 50 },
                    "relations": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "可选:只走这些关系(calls/imports/references/implements/inherits/uses/contains)"
                    }
                },
                "required": []
            }
        },
        {
            "name": "code_map",
            "description": "紧凑的仓库地图:按 crate/顶层目录分组,列文件数、符号数与最相关符号(按度数)。任务开始时用来定位。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "budget": { "type": "integer", "minimum": 200, "maximum": 8000, "default": 1200,
                                "description": "近似 token 预算;越大分组/符号越多" }
                }
            }
        },
        {
            "name": "graph_stats",
            "description": "图统计:节点/边/文件数,按种类、关系、置信度分组。",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "import_cycles",
            "description": "检测文件级循环导入(强连通分量)。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "max": { "type": "integer", "minimum": 1, "maximum": 200, "default": 20 }
                }
            }
        },
        {
            "name": "status",
            "description": "索引状态:ready/missing、文件/节点/边数、生成时间、警告。",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "refresh",
            "description": "从磁盘重新加载图文件(重新 index 后调用)。",
            "inputSchema": { "type": "object", "properties": {} }
        }
    ]);
    for tool in definitions.as_array_mut().into_iter().flatten() {
        let name = tool["name"].as_str().unwrap_or_default();
        if micro::UI_TOOLS.contains(&name)
            && let Some(object) = tool.as_object_mut()
        {
            object.insert("_meta".into(), micro::definition_meta());
        }
    }
    definitions
}

/// 调度一次工具调用。
pub fn call(service: &GraphService, name: &str, args: &Value) -> Result<Value, ToolError> {
    check_arguments(name, args)?;
    check_root(service, args)?;
    match name {
        "find_symbol" => find_symbol(service, args),
        "callers" => walk_tool(service, args, WalkDirection::Callers),
        "callees" => walk_tool(service, args, WalkDirection::Callees),
        "trace_path" => trace_path_tool(service, args),
        "impact" => impact_tool(service, args),
        "code_map" => code_map_tool(service, args),
        "graph_stats" => graph_stats_tool(service),
        "import_cycles" => import_cycles_tool(service, args),
        "status" => status_tool(service),
        "refresh" => refresh_tool(service),
        _ => Err(ToolError::invalid(format!("未知工具: {name}"))),
    }
}

/// 参数名必须是真的:`code_map` 传了 `path` 却只接受 `budget` 时,静默忽略会让
/// 调用方(尤其 agent)以为过滤生效了,拿到的是全量结果还以为是对的。
fn check_arguments(name: &str, args: &Value) -> Result<(), ToolError> {
    let Some(provided) = args.as_object() else {
        return Ok(());
    };
    let definitions = definitions();
    let Some(tool) = definitions
        .as_array()
        .and_then(|all| all.iter().find(|tool| tool["name"] == name))
    else {
        return Ok(());
    };
    let Some(allowed) = tool["inputSchema"]["properties"].as_object() else {
        return Ok(());
    };
    let mut unknown: Vec<&str> = provided
        .keys()
        .map(String::as_str)
        .filter(|key| !allowed.contains_key(*key))
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    unknown.sort_unstable();
    let mut accepted: Vec<&str> = allowed.keys().map(String::as_str).collect();
    accepted.sort_unstable();
    Err(ToolError::invalid(format!(
        "未知参数 {};{name} 接受: {}",
        unknown.join(", "),
        if accepted.is_empty() {
            "无参数".to_string()
        } else {
            accepted.join(", ")
        }
    )))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WalkDirection {
    Callers,
    Callees,
}

fn find_symbol(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let text = required_str(args, "query")?;
    let kind = args
        .get("kind")
        .and_then(Value::as_str)
        .map(NodeKind::from_token)
        .filter(|kind| *kind != NodeKind::Unknown);
    let limit = optional_usize(args, "limit", 20).clamp(1, 100);
    let graph = graph(service)?;
    let hits = search(
        &graph,
        &SymbolQuery {
            text: text.to_string(),
            kind,
            limit,
        },
    );
    let mut result = json!({ "hits": hits });
    // 空结果,或者只按**文件名**命中(该语言没有解析器):都要把口径说清楚。
    let file_only = !hits.is_empty() && hits.iter().all(|hit| hit.kind == NodeKind::File);
    if hits.is_empty() || file_only {
        add_notes(&mut result, &hints(service, file_only));
    }
    Ok(json_text(result))
}

/// 空结果时附带的口径提示:索引过期 / 有语言没被抽取。
///
/// 这两件事都会让"没找到"变成假否定,必须在结果里说清楚,而不是让模型自己猜。
fn hints(service: &GraphService, file_only: bool) -> Vec<String> {
    let status = service.status();
    let mut notes = Vec::new();
    if let Some(stale) = status.index.stale.as_ref()
        && stale.is_stale()
    {
        notes.push(format!(
            "索引已过期:{} 个文件在索引后被修改/新增、{} 个已删除;请重跑 `codegraph index`",
            stale.changed, stale.removed
        ));
    }
    let uncovered: Vec<String> = status
        .index
        .coverage
        .iter()
        .filter(|(_, coverage)| coverage.extracted < coverage.files)
        .map(|(language, coverage)| format!("{language} {}/{}", coverage.extracted, coverage.files))
        .collect();
    if !uncovered.is_empty() {
        notes.push(if file_only {
            format!(
                "命中的是文件名:这些语言没有解析器,类/函数级信息不可用({})",
                uncovered.join(", ")
            )
        } else {
            format!(
                "这些语言有文件但没抽取符号(未接入解析器),空结果不代表代码里没有: {}",
                uncovered.join(", ")
            )
        });
    }
    notes
}

/// 把提示拼进结果:单条用 `note`,多条用 `notes`。
fn add_notes(result: &mut Value, notes: &[String]) {
    if let Some(object) = result.as_object_mut() {
        match notes {
            [] => {}
            [only] => {
                object.insert("note".into(), Value::String(only.clone()));
            }
            many => {
                object.insert(
                    "notes".into(),
                    Value::Array(
                        many.iter()
                            .map(|note| Value::String(note.clone()))
                            .collect(),
                    ),
                );
            }
        }
    }
}

fn walk_tool(
    service: &GraphService,
    args: &Value,
    direction: WalkDirection,
) -> Result<Value, ToolError> {
    let symbol = required_str(args, "symbol")?;
    let depth = optional_usize(args, "depth", 1);
    let limit = optional_usize(args, "limit", 30);
    let graph = graph(service)?;
    let target = resolve(&graph, symbol)?;
    let options = QueryOptions {
        depth,
        limit,
        ..Default::default()
    };
    let sites = match direction {
        WalkDirection::Callers => callers(&graph, &target, &options),
        WalkDirection::Callees => callees(&graph, &target, &options),
    };
    let mut result = json!({ "target": target, "sites": sites });
    if sites.is_empty() {
        add_notes(&mut result, &hints(service, false));
    } else if sites.len() >= limit {
        add_notes(
            &mut result,
            &[format!(
                "结果已到上限 {limit} 条,可能还有更多;加大 limit 再看"
            )],
        );
    }
    Ok(ui_json_text(
        match direction {
            WalkDirection::Callers => "callers",
            WalkDirection::Callees => "callees",
        },
        args,
        &graph,
        &result,
    ))
}

fn trace_path_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let from = required_str(args, "from")?;
    let to = required_str(args, "to")?;
    let depth = optional_usize(args, "depth", 4).clamp(1, 4);
    let limit = optional_usize(args, "limit", 50).clamp(1, 200);
    let relations = match args.get("relations") {
        None | Some(Value::Null) => vec![Relation::Calls],
        Some(Value::Array(values)) if values.is_empty() => vec![Relation::Calls],
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(Relation::from_token)
                    .ok_or_else(|| ToolError::invalid("relations 必须是字符串数组"))
            })
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err(ToolError::invalid("relations 必须是字符串数组")),
    };
    let graph = graph(service)?;
    // 两端都走统一解析器；多义时原样透出 AMBIGUOUS 候选，绝不按同名猜测。
    let from = resolve(&graph, from)?;
    let to = resolve(&graph, to)?;
    let traced = trace_paths(
        &graph,
        &from,
        &to,
        &relations,
        &QueryOptions {
            depth,
            limit,
            ..Default::default()
        },
    );
    let mut value = json!(traced);
    if value["paths"].as_array().is_some_and(Vec::is_empty) {
        add_notes(&mut value, &hints(service, false));
    }
    Ok(ui_json_text("trace_path", args, &graph, &value))
}

fn impact_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let mut targets: Vec<String> = Vec::new();
    if let Some(target) = args.get("target").and_then(Value::as_str) {
        targets.push(target.to_string());
    }
    if let Some(values) = args.get("targets").and_then(Value::as_array) {
        for value in values {
            let Some(target) = value.as_str() else {
                return Err(ToolError::invalid("targets 必须是字符串数组"));
            };
            targets.push(target.to_string());
        }
    }
    if targets.is_empty() {
        return Err(ToolError::invalid("缺少 target 或 targets"));
    }
    let depth = optional_usize(args, "depth", 2);
    let limit = optional_usize(args, "limit", 50);
    let relations: Vec<Relation> = args
        .get("relations")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(Relation::from_token)
                .collect::<Vec<_>>()
        })
        .filter(|relations| !relations.is_empty())
        .unwrap_or_else(|| DEFAULT_IMPACT_RELATIONS.to_vec());
    let graph = graph(service)?;
    let mut resolved = Vec::with_capacity(targets.len());
    for target in &targets {
        resolved.push(resolve(&graph, target)?);
    }
    let result = impact_many(
        &graph,
        &resolved,
        &relations,
        &QueryOptions {
            depth,
            limit,
            ..Default::default()
        },
    );
    let mut value = json!(result);
    let site_count = value
        .get("sites")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if site_count == 0 {
        add_notes(&mut value, &hints(service, false));
    } else if site_count >= limit {
        add_notes(
            &mut value,
            &[format!(
                "结果已到上限 {limit} 条,可能还有更多;加大 limit 再看"
            )],
        );
    }
    Ok(ui_json_text("impact", args, &graph, &value))
}

fn code_map_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let budget = optional_usize(args, "budget", 1_200);
    let graph = graph(service)?;
    let map = code_map(&graph, budget);
    let value = serde_json::to_value(&map).map_err(ToolError::internal)?;
    Ok(micro::attach_text(
        "code_map",
        args,
        &graph,
        &value,
        map.render(),
    ))
}

fn graph_stats_tool(service: &GraphService) -> Result<Value, ToolError> {
    let graph = graph(service)?;
    let stats = serde_json::to_value(graph.stats()).map_err(ToolError::internal)?;
    Ok(json_text(stats))
}

fn import_cycles_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let max = optional_usize(args, "max", 20);
    let graph = graph(service)?;
    let cycles = import_cycles(&graph, max);
    Ok(json_text(json!({ "cycles": cycles })))
}

fn status_tool(service: &GraphService) -> Result<Value, ToolError> {
    let status = serde_json::to_value(service.status()).map_err(ToolError::internal)?;
    Ok(json_text(status))
}

fn refresh_tool(service: &GraphService) -> Result<Value, ToolError> {
    let status = service.reload().map_err(ToolError::internal)?;
    let status = serde_json::to_value(status).map_err(ToolError::internal)?;
    Ok(json_text(status))
}

fn graph(service: &GraphService) -> Result<Arc<Graph>, ToolError> {
    service.graph().map_err(ToolError::internal)
}

fn resolve(graph: &Graph, value: &str) -> Result<String, ToolError> {
    resolve_target(graph, value).map_err(|error| {
        let message = error.to_string();
        match error {
            ResolveError::NotFound { .. } => ToolError::not_found(message),
            ResolveError::Ambiguous { .. } => ToolError::ambiguous(message),
        }
    })
}

fn json_text(value: Value) -> Value {
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into());
    protocol::text_result(text, false)
}

fn ui_json_text(name: &str, args: &Value, graph: &Graph, value: &Value) -> Value {
    let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into());
    micro::attach_text(name, args, graph, value, text)
}

fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, ToolError> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ToolError::invalid(format!("缺少参数 {key}(非空字符串)")))
}

fn optional_usize(args: &Value, key: &str, default: usize) -> usize {
    args.get(key)
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .unwrap_or(default)
}

fn check_root(service: &GraphService, args: &Value) -> Result<(), ToolError> {
    let Some(root) = args.get("root").and_then(Value::as_str) else {
        return Ok(());
    };
    let expected = service.root();
    if expected.is_empty() {
        return Ok(());
    }
    if normalize_path(root) != normalize_path(&expected) {
        return Err(ToolError::invalid(format!(
            "本 server 只服务 {expected};收到 root={root}。多 workspace 在 P2 支持。"
        )));
    }
    Ok(())
}

fn normalize_path(path: &str) -> String {
    let mut value = path.replace('\\', "/");
    while value.ends_with('/') {
        value.pop();
    }
    if cfg!(windows) {
        value.to_lowercase()
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codegraph_core::{
        Confidence, Edge, ExtractorRegistry, GraphFile, IndexOptions, Node, build_index,
    };

    fn service() -> GraphService {
        let mut graph = Graph::new();
        graph.add_node(Node::file("src/lib.rs"));
        graph.add_node(Node {
            id: "src/lib.rs::run".into(),
            label: "run".into(),
            kind: NodeKind::Function,
            file: "src/lib.rs".into(),
            line: 3,
            end_line: 4,
            signature: Some("fn run()".into()),
            language: Some("rust".into()),
        });
        graph.add_node(Node {
            id: "src/lib.rs::main".into(),
            label: "main".into(),
            kind: NodeKind::Function,
            file: "src/lib.rs".into(),
            line: 1,
            end_line: 2,
            signature: None,
            language: Some("rust".into()),
        });
        graph.add_node(Node {
            id: "src/lib.rs::runner".into(),
            label: "runner".into(),
            kind: NodeKind::Function,
            file: "src/lib.rs".into(),
            line: 8,
            end_line: 9,
            signature: None,
            language: Some("rust".into()),
        });
        graph.add_edge(Edge {
            src: "src/lib.rs::main".into(),
            dst: "src/lib.rs::run".into(),
            relation: Relation::Calls,
            confidence: Confidence::Extracted,
            file: Some("src/lib.rs".into()),
            line: 2,
        });
        GraphService::from_graph(graph, "/repo")
    }

    fn text(result: &Value) -> String {
        result["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    #[test]
    fn lists_expected_tools() {
        let tools = definitions();
        let names: Vec<&str> = tools
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        assert!(names.contains(&"find_symbol"));
        assert!(names.contains(&"callers"));
        assert!(names.contains(&"trace_path"));
        assert!(names.contains(&"impact"));
        assert_eq!(names.len(), 10);
    }

    #[test]
    fn mcp_app_tools_declare_resource_and_bounded_structured_results() {
        let tools = definitions();
        for tool in tools.as_array().unwrap() {
            let name = tool["name"].as_str().unwrap_or_default();
            assert_eq!(
                tool["_meta"]["ui"]["resourceUri"].as_str().is_some(),
                micro::UI_TOOLS.contains(&name),
                "unexpected UI metadata on {name}"
            );
        }
        let result = call(&service(), "callers", &json!({"symbol":"run"})).unwrap();
        assert!(text(&result).contains("\"sites\""));
        assert_eq!(result["structuredContent"]["kind"], "callers");
        assert!(
            result["structuredContent"]["nodes"]
                .as_array()
                .map(Vec::len)
                .is_some_and(|len| len <= 20)
        );
        assert_eq!(
            result["_meta"]["ui"]["resourceUri"],
            crate::resources::MICRO_VIEW_URI
        );
    }

    #[test]
    fn find_symbol_returns_json_hits() {
        let result = call(&service(), "find_symbol", &json!({ "query": "run" })).unwrap();
        assert_eq!(result["isError"], false);
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["hits"][0]["label"], "run");
    }

    #[test]
    fn callers_reports_call_site() {
        let result = call(&service(), "callers", &json!({ "symbol": "run" })).unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["sites"][0]["label"], "main");
        assert_eq!(parsed["sites"][0]["call_line"], 2);
    }

    #[test]
    fn trace_path_returns_located_edges_and_rejects_unknown_arguments() {
        let result = call(
            &service(),
            "trace_path",
            &json!({ "from": "main", "to": "run", "depth": 2 }),
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["reachable"], true);
        assert_eq!(parsed["paths"][0][0], "src/lib.rs::main");
        assert_eq!(parsed["paths"][0][1], "src/lib.rs::run");
        assert_eq!(parsed["edges"][0]["file"], "src/lib.rs");
        assert_eq!(parsed["edges"][0]["line"], 2);
        assert_eq!(parsed["edges"][0]["confidence"], "EXTRACTED");

        let error = call(
            &service(),
            "trace_path",
            &json!({ "from": "main", "to": "run", "symbol": "run" }),
        )
        .unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
    }

    #[test]
    fn trace_path_preserves_ambiguous_candidates() {
        let error = call(
            &service(),
            "trace_path",
            &json!({ "from": "r", "to": "run" }),
        )
        .unwrap_err();
        assert_eq!(error.code, "AMBIGUOUS");
        assert!(error.message.contains("src/lib.rs:3"));
        assert!(error.message.contains("src/lib.rs:8"));
    }

    #[test]
    fn ambiguous_symbol_returns_tool_error() {
        let error = call(&service(), "callers", &json!({ "symbol": "r" })).unwrap_err();
        assert_eq!(error.code, "AMBIGUOUS");
    }

    #[test]
    fn root_mismatch_is_rejected() {
        let error = call(
            &service(),
            "find_symbol",
            &json!({ "query": "run", "root": "/other" }),
        )
        .unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
    }

    #[test]
    fn status_is_json() {
        let result = call(&service(), "status", &json!({})).unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["state"], "ready");
        assert_eq!(parsed["nodes"], json!(4));
    }

    /// 建一个只含 Python 文件、但没有 Python 解析器的索引:覆盖度应是 0/N。
    fn unbaked_service() -> (tempfile::TempDir, GraphService) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("app.py"), "def run():\n    pass\n").unwrap();
        let registry = ExtractorRegistry::new();
        let (graph, manifest) =
            build_index(dir.path(), &IndexOptions::default(), &registry).unwrap();
        let root = codegraph_core::display_path(&std::fs::canonicalize(dir.path()).unwrap());
        let graph_path = dir.path().join(".codegraph/graph.json");
        std::fs::create_dir_all(graph_path.parent().unwrap()).unwrap();
        GraphFile::from_parts(&graph, &root, Vec::new())
            .save_atomic(&graph_path)
            .unwrap();
        manifest
            .save_atomic(&graph_path.with_file_name("manifest.json"))
            .unwrap();
        let service = GraphService::open(&graph_path).unwrap();
        (dir, service)
    }

    #[test]
    fn impact_accepts_multiple_targets() {
        let service = service();
        let one = call(
            &service,
            "impact",
            &json!({ "target": "src/lib.rs::run", "depth": 1 }),
        )
        .expect("单目标");
        let many = call(
            &service,
            "impact",
            &json!({ "targets": ["src/lib.rs::run"], "depth": 1 }),
        )
        .expect("多目标");
        assert_eq!(one, many, "单目标与单元素数组应等价");
        let empty = call(&service, "impact", &json!({}));
        assert!(empty.is_err(), "没有目标要报参数错误");
    }

    #[test]
    fn empty_result_explains_unparsed_language() {
        let (_dir, service) = unbaked_service();
        let result = call(&service, "find_symbol", &json!({ "query": "run" })).expect("工具应成功");
        let text = result["content"][0]["text"].as_str().expect("文本结果");
        let value: Value = serde_json::from_str(text).expect("JSON");
        assert_eq!(value["hits"], json!([]));
        let note = value["note"].as_str().expect("应带口径提示");
        assert!(note.contains("python"), "提示要点名语言: {note}");
        assert!(note.contains("不代表"), "提示要说清空结果的含义: {note}");
    }

    #[test]
    fn stale_index_is_reported_in_notes() {
        let (dir, service) = unbaked_service();
        std::fs::write(
            dir.path().join("app.py"),
            "def run():\n    pass\n\ndef more():\n    pass\n",
        )
        .unwrap();
        service.refresh_stale();
        let notes = hints(&service, false);
        assert!(
            notes.iter().any(|note| note.contains("索引已过期")),
            "过期要在提示里说: {notes:?}"
        );
    }
}
