//! MCP 工具定义与调度。
//!
//! 本文件包含:
//! - [`definitions`] —`tools/list` 返回的工具 schema;
//! - [`call`] —按工具名分发到查询函数;
//! - [`ToolError`] —工具级错误(以 `isError: true` 返回,不是协议错误)。
//!
//! 工具面只暴露"任务级"查询(找符号、谁调用、影响面、仓库地图),
//! 不暴露整张图;所有结果带 `file:line`,并受 `limit`/`budget` 约束。

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use codegraph_core::{
    ArchOptions, ContextSide, DEFAULT_IMPACT_RELATIONS, DomainOptions, FilterOptions,
    FlowLaneGranularity, FlowOptions, Graph, Node, NodeKind, QueryOptions, Relation, ResolveError,
    SymbolQuery, architecture_view, callees, callers, code_map, contributing_links_for_endpoints,
    domain_model_view, entry_flow_view, impact_many, import_cycles, resolve_target, search,
    symbol_context, trace_paths,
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
            "description": "评估改动一个或多个目标的波及面:沿 calls/imports/references/has_field/implements/inherits/uses/contains 反向遍历,返回受影响文件与节点。改过几个文件时把路径一次传进 targets,比逐个调用再合并更准也更快。",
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
                        "description": "可选:只走这些关系(calls/imports/references/has_field/implements/inherits/uses)"
                    },
                    "hide_tests": {
                        "type": "boolean",
                        "default": false,
                        "description": "可选:是否从结果中过滤测试代码"
                    }
                },
                "required": []
            }
        },
        {
            "name": "symbol_context",
            "description": "单次调用获取符号的定义位置、签名、作用域、双向多关系上下文(calls/references/has_field/implements/inherits)与本文件未解析盲区提示。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string", "description": "符号名、节点 ID 或路径" },
                    "hops_in": { "type": "integer", "minimum": 0, "maximum": 2, "default": 1 },
                    "hops_out": { "type": "integer", "minimum": 0, "maximum": 2, "default": 1 },
                    "relations": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "可选:过滤边关系(calls/references/has_field/implements/inherits/imports/uses)"
                    },
                    "hide_tests": { "type": "boolean", "default": false, "description": "可选:是否隐藏测试邻域" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 40 }
                },
                "required": ["symbol"]
            }
        },
        {
            "name": "architecture",
            "description": "返回模块/crate 分层拓扑(topo_layer、跨组聚合边、循环反馈边与孤立组)；同时传入 src 与 dst 时下钻两模块之间的精确引用证据。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "expanded": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "可选:展开指定分组路径到内部文件"
                    },
                    "src": { "type": "string", "description": "可选:与 dst 成对传入，查看两模块/文件间的精确贡献引用" },
                    "dst": { "type": "string", "description": "可选:目标模块/文件路径" },
                    "hide_tests": { "type": "boolean", "default": true },
                    "reduce": { "type": "boolean", "default": false, "description": "传递约简，折叠跨层冗余边" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50 }
                }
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
        },
        {
            "name": "entry_flow",
            "description": "沿源码调用行恢复业务入口执行顺序。无 entry 时仅返回最多 15 个确定性候选；有 entry 时返回预算化泳道、有序步骤、环回/复用与公共工具停展点。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entry": { "type": "string", "description": "可选:任意函数/方法的名字、完整 ID 或路径；缺省只列入口候选" },
                    "lane_granularity": { "type": "string", "enum": ["group", "file"], "default": "group" },
                    "max_depth": { "type": "integer", "minimum": 1, "maximum": 8, "default": 4 },
                    "max_steps": { "type": "integer", "minimum": 10, "maximum": 200, "default": 60 },
                    "hide_tests": { "type": "boolean", "default": true },
                    "collapse_same_lane": { "type": "boolean", "default": false, "description": "折叠不含跨泳道后代的纯同泳道包装" },
                    "collapse_fanout_over": { "type": "integer", "minimum": 0, "maximum": 10000, "default": 25, "description": "高入度公共工具停展阈值；0 关闭" }
                }
            }
        },
        {
            "name": "domain_model",
            "description": "返回预算化领域类型视图：字段组合 has_field、实现 implements、继承 inherits 与可选签名引用；支持顶层分组作用域和脚手架/孤立类型降噪，不返回整图。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scope": { "type": "string", "description": "可选:顶层分组路径，如 crates/codegraph-core" },
                    "limit": { "type": "integer", "minimum": 10, "maximum": 150, "default": 50 },
                    "hide_tests": { "type": "boolean", "default": true },
                    "hide_isolated": { "type": "boolean", "default": true },
                    "hide_scaffolding": { "type": "boolean", "default": true },
                    "include_signature_refs": { "type": "boolean", "default": false, "description": "是否展示低优先级 references 签名边" }
                }
            }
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
        "symbol_context" => symbol_context_tool(service, args),
        "architecture" => architecture_tool(service, args),
        "code_map" => code_map_tool(service, args),
        "graph_stats" => graph_stats_tool(service),
        "import_cycles" => import_cycles_tool(service, args),
        "status" => status_tool(service),
        "refresh" => refresh_tool(service),
        "entry_flow" => entry_flow_tool(service, args),
        "domain_model" => domain_model_tool(service, args),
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
        add_notes(&mut result, &hints(service, file_only, None));
    }
    Ok(json_text(result))
}

/// 空结果时附带的口径提示:索引过期 / 相关语言未被抽取。
///
/// 传入 `target_lang` 时只汇报该目标自身的未覆盖语言，避免查已抽取的 TS/Rust 时误报无关的 shell 覆盖率。
fn hints(service: &GraphService, file_only: bool, target_lang: Option<&str>) -> Vec<String> {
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
        .filter(|(language, coverage)| {
            coverage.extracted < coverage.files
                && target_lang.is_none_or(|expected| expected == language.as_str())
        })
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
    let target_lang = graph.node(&target).and_then(|n| n.language.as_deref());
    if sites.is_empty() {
        let mut notes = hints(service, false, target_lang);
        if let Some(file) = graph
            .node(&target)
            .map(|n| n.file.as_str())
            .filter(|f| !f.is_empty())
        {
            let unresolved = service.unresolved_in_file(file);
            if !unresolved.is_empty() {
                notes.push(format!(
                    "所在文件 {file} 存在 {} 条未解析/多义引用,空结果建议配合 grep/read 核实",
                    unresolved.len()
                ));
            }
        }
        add_notes(&mut result, &notes);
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
        let lang = graph.node(&from).and_then(|n| n.language.as_deref());
        add_notes(&mut value, &hints(service, false, lang));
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
    let hide_tests = args
        .get("hide_tests")
        .and_then(Value::as_bool)
        .unwrap_or(false);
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
    let mut result = impact_many(
        &graph,
        &resolved,
        &relations,
        &QueryOptions {
            depth,
            limit,
            ..Default::default()
        },
    );
    if hide_tests {
        result
            .sites
            .retain(|site| !graph.node(&site.id).is_some_and(Node::is_test_heuristic));
        result
            .files
            .retain(|file| !Node::file(&file.file).is_test_heuristic());
    }
    let target_files: BTreeSet<&str> = resolved
        .iter()
        .filter_map(|id| graph.node(id).map(|node| node.file.as_str()))
        .filter(|file| !file.is_empty())
        .collect();
    let unresolved_in_targets: usize = target_files
        .iter()
        .map(|file| service.unresolved_in_file(file).len())
        .sum();
    let mut value = json!(result);
    if unresolved_in_targets > 0
        && let Some(object) = value.as_object_mut()
    {
        object.insert("unresolved_in_targets".into(), json!(unresolved_in_targets));
    }
    let site_count = value
        .get("sites")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let target_lang = resolved
        .first()
        .and_then(|id| graph.node(id))
        .and_then(|node| node.language.as_deref());
    if site_count == 0 {
        add_notes(&mut value, &hints(service, false, target_lang));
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

fn symbol_context_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let symbol = required_str(args, "symbol")?;
    let hops_in = optional_usize(args, "hops_in", 1).min(2);
    let hops_out = optional_usize(args, "hops_out", 1).min(2);
    let hide_tests = args
        .get("hide_tests")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let limit = optional_usize(args, "limit", 40).clamp(1, 100);
    let relation_filter: Option<HashSet<Relation>> = match args.get("relations") {
        None | Some(Value::Null) => None,
        Some(Value::Array(values)) if values.is_empty() => None,
        Some(Value::Array(values)) => Some(
            values
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .map(Relation::from_token)
                        .ok_or_else(|| ToolError::invalid("relations 必须是字符串数组"))
                })
                .collect::<Result<HashSet<_>, _>>()?,
        ),
        Some(_) => return Err(ToolError::invalid("relations 必须是字符串数组")),
    };
    let graph = graph(service)?;
    let target = resolve(&graph, symbol)?;
    let ctx = symbol_context(
        &graph,
        &target,
        hops_in,
        hops_out,
        &QueryOptions {
            depth: hops_in.max(hops_out).max(1),
            limit: limit.saturating_mul(2).clamp(20, 200),
            ..Default::default()
        },
    );
    let focus = ctx
        .nodes
        .iter()
        .find(|node| node.id == target)
        .ok_or_else(|| ToolError::not_found(format!("未找到符号: {target}")))?;
    let node_map: std::collections::BTreeMap<&str, &codegraph_core::ContextNode> = ctx
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();

    #[derive(Clone)]
    struct SideEntry {
        is_test: bool,
        depth: usize,
        relation: Relation,
        id: String,
        call_line: u32,
        json: Value,
    }

    let make_entry = |peer_id: &str, edge: &codegraph_core::PathEdge| -> Option<SideEntry> {
        let peer_node = graph.node(peer_id)?;
        let is_test = peer_node.is_test_heuristic();
        if hide_tests && is_test {
            return None;
        }
        let depth = node_map.get(peer_id).map_or(1, |n| n.depth.max(1));
        let mut entry = json!({
            "id": peer_node.id,
            "label": peer_node.label,
            "kind": peer_node.kind,
            "file": peer_node.file,
            "line": peer_node.line,
            "depth": depth,
            "relation": edge.relation,
            "confidence": edge.confidence,
            "call_line": edge.line,
        });
        if let Some(call_file) = edge.file.as_deref()
            && call_file != peer_node.file
            && let Some(obj) = entry.as_object_mut()
        {
            obj.insert("call_file".into(), json!(call_file));
        }
        Some(SideEntry {
            is_test,
            depth,
            relation: edge.relation,
            id: peer_node.id.clone(),
            call_line: edge.line,
            json: entry,
        })
    };

    let mut inbound: Vec<SideEntry> = Vec::new();
    let mut outbound: Vec<SideEntry> = Vec::new();
    for edge in &ctx.edges {
        if let Some(allowed) = &relation_filter
            && !allowed.contains(&edge.relation)
        {
            continue;
        }
        if edge.src == edge.dst {
            continue;
        }
        let is_in = edge.dst == target
            || node_map
                .get(edge.src.as_str())
                .is_some_and(|n| n.side == ContextSide::Inbound);
        if is_in && let Some(item) = make_entry(&edge.src, edge) {
            inbound.push(item);
        }
        let is_out = edge.src == target
            || node_map
                .get(edge.dst.as_str())
                .is_some_and(|n| n.side == ContextSide::Outbound);
        if is_out && let Some(item) = make_entry(&edge.dst, edge) {
            outbound.push(item);
        }
    }
    let sort_entries = |list: &mut Vec<SideEntry>| {
        list.sort_by(|left, right| {
            left.is_test
                .cmp(&right.is_test)
                .then_with(|| left.depth.cmp(&right.depth))
                .then_with(|| left.relation.as_str().cmp(right.relation.as_str()))
                .then_with(|| left.id.cmp(&right.id))
                .then_with(|| left.call_line.cmp(&right.call_line))
        });
    };
    sort_entries(&mut inbound);
    sort_entries(&mut outbound);
    let mut truncated = ctx.truncated;
    if inbound.len() > limit {
        inbound.truncate(limit);
        truncated = true;
    }
    if outbound.len() > limit {
        outbound.truncate(limit);
        truncated = true;
    }

    let unresolved = service.unresolved_in_file(&focus.file);
    let mut target_obj = json!({
        "id": focus.id,
        "label": focus.label,
        "kind": focus.kind,
        "file": focus.file,
        "line": focus.line,
        "end_line": focus.end_line,
        "in_degree": focus.in_degree,
        "out_degree": focus.out_degree,
    });
    if let Some(obj) = target_obj.as_object_mut() {
        if let Some(sig) = &focus.signature {
            obj.insert("signature".into(), json!(sig));
        }
        if let Some(scope) = &focus.parent_scope {
            obj.insert("parent_scope".into(), json!(scope));
        }
    }
    let mut result = json!({
        "target": target_obj,
        "inbound": inbound.into_iter().map(|item| item.json).collect::<Vec<_>>(),
        "outbound": outbound.into_iter().map(|item| item.json).collect::<Vec<_>>(),
        "truncated": truncated,
    });
    if !unresolved.is_empty()
        && let Some(obj) = result.as_object_mut()
    {
        let sample: Vec<Value> = unresolved
            .iter()
            .take(5)
            .map(|u| {
                json!({
                    "name": u.name,
                    "relation": u.relation,
                    "line": u.line,
                })
            })
            .collect();
        obj.insert(
            "unresolved_in_file".into(),
            json!({ "count": unresolved.len(), "sample": sample }),
        );
    }
    let target_lang = graph.node(&target).and_then(|n| n.language.as_deref());
    let notes = hints(service, false, target_lang);
    add_notes(&mut result, &notes);
    Ok(json_text(result))
}

fn architecture_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let src = args
        .get("src")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let dst = args
        .get("dst")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let limit = optional_usize(args, "limit", 50).clamp(1, 200);
    let graph = graph(service)?;

    if src.is_some() || dst.is_some() {
        let (Some(src), Some(dst)) = (src, dst) else {
            return Err(ToolError::invalid("src 与 dst 需成对传入"));
        };
        let links = contributing_links_for_endpoints(&graph, src, dst, limit);
        let truncated = links.len() >= limit;
        let mut result = json!({
            "src": src,
            "dst": dst,
            "total": links.len(),
            "links": links,
            "truncated": truncated,
        });
        let stale_notes: Vec<String> = hints(service, false, None)
            .into_iter()
            .filter(|note| note.contains("索引已过期"))
            .collect();
        add_notes(&mut result, &stale_notes);
        return Ok(json_text(result));
    }

    let expanded_containers: Vec<String> = match args.get("expanded") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(|s| s.trim().to_string())
                    .ok_or_else(|| ToolError::invalid("expanded 必须是字符串数组"))
            })
            .collect::<Result<BTreeSet<_>, _>>()?
            .into_iter()
            .collect(),
        Some(_) => return Err(ToolError::invalid("expanded 必须是字符串数组")),
    };
    let hide_tests = args
        .get("hide_tests")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let reduce = args.get("reduce").and_then(Value::as_bool).unwrap_or(false);
    let view = architecture_view(
        &graph,
        &ArchOptions {
            filters: FilterOptions {
                hide_tests,
                ..Default::default()
            },
            expanded_containers,
            reduce,
            expand_cross_edges: false,
        },
    );
    let truncated = view.nodes.len() > limit || view.edges.len() > limit;
    let groups: Vec<Value> = view
        .nodes
        .iter()
        .take(limit)
        .map(|node| {
            json!({
                "id": node.id,
                "label": node.label,
                "path": node.path,
                "kind": node.kind,
                "topo_layer": node.topo_layer,
                "file_count": node.file_count,
                "symbol_count": node.symbol_count,
                "loc": node.loc,
                "in_degree": node.in_degree,
                "out_degree": node.out_degree,
                "has_cycle": node.has_cycle,
            })
        })
        .collect();
    let edges: Vec<Value> = view
        .edges
        .iter()
        .take(limit)
        .map(|edge| {
            let samples: Vec<&codegraph_core::PathEdge> =
                edge.sample_callsites.iter().take(3).collect();
            json!({
                "src": edge.src,
                "dst": edge.dst,
                "ref_count": edge.ref_count,
                "relation_counts": edge.relation_counts,
                "is_feedback_cycle": edge.is_feedback_cycle,
                "sample_callsites": samples,
            })
        })
        .collect();
    let isolated_groups: Vec<Value> = view
        .isolated_groups
        .iter()
        .map(|node| {
            json!({
                "path": node.path,
                "file_count": node.file_count,
            })
        })
        .collect();
    let mut result = json!({
        "groups": groups,
        "edges": edges,
        "isolated_groups": isolated_groups,
        "truncated": truncated,
    });
    let stale_notes: Vec<String> = hints(service, false, None)
        .into_iter()
        .filter(|note| note.contains("索引已过期"))
        .collect();
    add_notes(&mut result, &stale_notes);
    Ok(json_text(result))
}

fn entry_flow_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let lane_granularity = match args
        .get("lane_granularity")
        .and_then(Value::as_str)
        .unwrap_or("group")
    {
        "group" => FlowLaneGranularity::Group,
        "file" => FlowLaneGranularity::File,
        other => {
            return Err(ToolError::invalid(format!(
                "lane_granularity 只接受 group/file，收到 {other}"
            )));
        }
    };
    let hide_tests = args
        .get("hide_tests")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let options = FlowOptions {
        filters: FilterOptions {
            hide_tests,
            relations: vec![Relation::Calls],
            ..Default::default()
        },
        lane_granularity,
        max_depth: optional_usize(args, "max_depth", 4).clamp(1, 8),
        max_steps: optional_usize(args, "max_steps", 60).clamp(10, 200),
        max_nodes: 80,
        max_visited: 5_000,
        collapse_same_lane: args
            .get("collapse_same_lane")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        collapse_fanout_over: optional_usize(args, "collapse_fanout_over", 25),
    };
    let graph = graph(service)?;
    let requested = args
        .get("entry")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());

    let Some(requested) = requested else {
        let view = entry_flow_view(&graph, None, &options);
        let mut hints = hints(service, false, None);
        hints.push("传入 candidates[].id 作为 entry 可展开执行流；也可用任意函数/方法 ID。".into());
        return Ok(json_text(json!({
            "candidates": view.candidates,
            "hints": hints,
        })));
    };

    let target = resolve(&graph, requested)?;
    if !matches!(
        graph.node(&target).map(|node| node.kind),
        Some(NodeKind::Function | NodeKind::Method)
    ) {
        return Err(ToolError::invalid("entry_flow 只接受函数或方法作为入口"));
    }
    let target_lang = graph
        .node(&target)
        .and_then(|node| node.language.as_deref());
    let view = entry_flow_view(&graph, Some(&target), &options);
    let utility_stops: Vec<Value> = view
        .nodes
        .iter()
        .filter(|node| node.is_utility)
        .map(|node| {
            json!({
                "id": node.id,
                "label": node.label,
                "file": node.file,
                "line": node.line,
            })
        })
        .collect();
    let steps: Vec<Value> = view
        .steps
        .iter()
        .map(|step| {
            json!({
                "i": step.step_index,
                "depth": step.depth,
                "src": step.src,
                "dst": step.dst,
                "kind": step.edge_kind,
                "conf": step.confidence,
                "file": step.file,
                "line": step.line,
            })
        })
        .collect();
    let no_steps = steps.is_empty();
    let mut result = json!({
        "entry": view.entry,
        "lanes": view.lanes,
        "steps": steps,
        "utility_stops": utility_stops,
        "truncated": view.truncated,
        "truncate_reason": view.truncate_reason,
        "hints": hints(service, false, target_lang),
    });
    if no_steps && let Some(file) = graph.node(&target).map(|node| node.file.as_str()) {
        let unresolved = service.unresolved_in_file(file);
        if !unresolved.is_empty()
            && let Some(values) = result["hints"].as_array_mut()
        {
            values.push(json!(format!(
                "入口文件 {file} 有 {} 条未解析/多义引用；空步骤建议用 grep/read 核实",
                unresolved.len()
            )));
        }
    }
    Ok(json_text(result))
}

fn domain_model_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let hide_tests = args
        .get("hide_tests")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let scope = args
        .get("scope")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let options = DomainOptions {
        filters: FilterOptions {
            hide_tests,
            // references 同时服务显式签名边和旧索引 fallback；核心决定是否投影。
            relations: vec![
                Relation::HasField,
                Relation::Implements,
                Relation::Inherits,
                Relation::References,
            ],
            ..Default::default()
        },
        scope,
        limit: optional_usize(args, "limit", 50).clamp(10, 150),
        hide_isolated: args
            .get("hide_isolated")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        hide_scaffolding: args
            .get("hide_scaffolding")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        include_signature_refs: args
            .get("include_signature_refs")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    };
    let graph = graph(service)?;
    let view = domain_model_view(&graph, &options);
    let nodes: Vec<Value> = view
        .nodes
        .iter()
        .map(|node| {
            json!({
                "id": node.id,
                "label": node.label,
                "kind": node.kind,
                "role": node.role,
                "file": node.file,
                "line": node.line,
                "end_line": node.end_line,
                "group": node.group,
                "method_count": node.method_count,
                "methods": node.sample_methods,
                "field_out_count": node.field_out_count,
                "impl_count": node.impl_count,
                "in_degree": node.in_degree,
                "out_degree": node.out_degree,
                "is_external_to_scope": node.is_external_to_scope,
            })
        })
        .collect();
    let edges: Vec<Value> = view
        .edges
        .iter()
        .map(|edge| {
            let sample = edge.sample_locations.first();
            let source = graph.node(&edge.src);
            let sample_file = sample
                .and_then(|site| site.file.as_deref())
                .or_else(|| source.map(|node| node.file.as_str()));
            let sample_line = sample
                .map(|site| site.line)
                .filter(|line| *line > 0)
                .or_else(|| source.map(|node| node.line))
                .unwrap_or(0);
            json!({
                "src": edge.src,
                "dst": edge.dst,
                "kind": edge.kind,
                "count": edge.count,
                "confidence": edge.confidence,
                "sample_file": sample_file,
                "sample_line": sample_line,
            })
        })
        .collect();
    let mut hints = hints(service, false, None);
    if view.fallback_from_references {
        hints.push(
            "索引没有 has_field；本次以 references 降级。请重新 index 后再解释字段组合。".into(),
        );
    }
    if view.truncated {
        hints.push("结果已到 limit；请用 scope 缩小范围或提高 limit。".into());
    }
    if view.nodes.is_empty() && view.scope.is_some() {
        hints.push("scope 未命中任何类型；请使用顶层分组路径，如 crates/codegraph-core。".into());
    }
    Ok(json_text(json!({
        "scope": view.scope,
        "total_type_count": view.total_type_count,
        "truncated": view.truncated,
        "fallback": view.fallback_from_references,
        "nodes": nodes,
        "edges": edges,
        "isolated_count": view.isolated_types.len(),
        "hints": hints,
    })))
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
        let mut message = error.to_string();
        match error {
            ResolveError::NotFound { .. } => {
                if let Some((file_hint, _)) = value.split_once("::") {
                    let file_hint = file_hint.trim();
                    let mut candidates: Vec<&Node> = graph
                        .nodes()
                        .filter(|node| {
                            node.kind != NodeKind::File
                                && (node.file == file_hint
                                    || node.file.ends_with(&format!("/{file_hint}")))
                        })
                        .collect();
                    if !candidates.is_empty() {
                        candidates.sort_by(|left, right| {
                            left.is_test_heuristic()
                                .cmp(&right.is_test_heuristic())
                                .then_with(|| left.kind.rank().cmp(&right.kind.rank()))
                                .then_with(|| left.line.cmp(&right.line))
                                .then_with(|| left.label.cmp(&right.label))
                        });
                        let names: Vec<&str> = candidates
                            .into_iter()
                            .take(6)
                            .map(|node| node.label.as_str())
                            .collect();
                        message.push_str(&format!("；该文件可用符号: {}", names.join(", ")));
                    }
                }
                ToolError::not_found(message)
            }
            ResolveError::Ambiguous { .. } => ToolError::ambiguous(message),
        }
    })
}

fn json_text(value: Value) -> Value {
    let text = serde_json::to_string(&value).unwrap_or_else(|_| "{}".into());
    protocol::text_result(text, false)
}

fn ui_json_text(name: &str, args: &Value, graph: &Graph, value: &Value) -> Value {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "{}".into());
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

    fn business_service(field_relation: Relation) -> GraphService {
        let service = service();
        let mut graph = (*service.graph().unwrap()).clone();
        graph.add_node(Node {
            id: "src/model.rs::Order".into(),
            label: "Order".into(),
            kind: NodeKind::Struct,
            file: "src/model.rs".into(),
            line: 10,
            end_line: 15,
            signature: Some("struct Order".into()),
            language: Some("rust".into()),
        });
        graph.add_node(Node {
            id: "src/model.rs::Item".into(),
            label: "Item".into(),
            kind: NodeKind::Struct,
            file: "src/model.rs".into(),
            line: 20,
            end_line: 24,
            signature: Some("struct Item".into()),
            language: Some("rust".into()),
        });
        graph.add_edge(Edge {
            src: "src/model.rs::Order".into(),
            dst: "src/model.rs::Item".into(),
            relation: field_relation,
            confidence: Confidence::Extracted,
            file: Some("src/model.rs".into()),
            line: 12,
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
        assert!(names.contains(&"symbol_context"));
        assert!(names.contains(&"architecture"));
        assert!(names.contains(&"entry_flow"));
        assert!(names.contains(&"domain_model"));
        assert_eq!(names.len(), 14);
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
    fn entry_flow_lists_candidates_then_returns_ordered_source_steps() {
        let service = business_service(Relation::HasField);
        let candidates = call(&service, "entry_flow", &json!({})).unwrap();
        assert_eq!(candidates["isError"], false);
        assert!(!text(&candidates).contains('\n'));
        let parsed: Value = serde_json::from_str(&text(&candidates)).unwrap();
        assert!(
            parsed["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| { entry["label"] == "main" && entry["entry_kind"] == "binary_main" })
        );
        assert!(parsed.get("steps").is_none());

        let result = call(
            &service,
            "entry_flow",
            &json!({"entry":"src/lib.rs::main","max_depth":2,"max_steps":10,"lane_granularity":"file"}),
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["entry"]["label"], "main");
        assert_eq!(parsed["steps"][0]["i"], 1);
        assert_eq!(parsed["steps"][0]["kind"], "call");
        assert_eq!(parsed["steps"][0]["file"], "src/lib.rs");
        assert_eq!(parsed["steps"][0]["line"], 2);
        assert!(parsed["steps"][0].get("out_degree").is_none());

        let error = call(
            &service,
            "entry_flow",
            &json!({"entry":"src/model.rs::Order"}),
        )
        .unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
    }

    #[test]
    fn domain_model_is_bounded_and_marks_legacy_reference_fallback() {
        let service = business_service(Relation::HasField);
        let result = call(&service, "domain_model", &json!({"scope":"src","limit":10})).unwrap();
        assert!(!text(&result).contains('\n'));
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["scope"], "src");
        assert_eq!(parsed["fallback"], false);
        assert_eq!(parsed["nodes"].as_array().unwrap().len(), 2);
        assert_eq!(parsed["edges"][0]["kind"], "has_field");
        assert_eq!(parsed["edges"][0]["sample_file"], "src/model.rs");
        assert_eq!(parsed["edges"][0]["sample_line"], 12);

        let legacy = business_service(Relation::References);
        let result = call(&legacy, "domain_model", &json!({"limit":10})).unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["fallback"], true);
        assert_eq!(parsed["edges"][0]["kind"], "references");
        assert!(parsed["hints"].as_array().unwrap().iter().any(|hint| {
            hint.as_str()
                .is_some_and(|text| text.contains("重新 index"))
        }));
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
        let notes = hints(&service, false, None);
        assert!(
            notes.iter().any(|note| note.contains("索引已过期")),
            "过期要在提示里说: {notes:?}"
        );
    }

    #[test]
    fn symbol_context_returns_compact_target_and_bidirectional_edges() {
        let result = call(
            &service(),
            "symbol_context",
            &json!({ "symbol": "src/lib.rs::run", "hops_in": 1, "hops_out": 1 }),
        )
        .unwrap();
        let raw = text(&result);
        assert!(!raw.contains("\n  "), "输出应为紧凑 JSON，不含 pretty 缩进");
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["target"]["label"], "run");
        assert_eq!(parsed["target"]["signature"], "fn run()");
        assert_eq!(parsed["inbound"][0]["label"], "main");
        assert_eq!(parsed["inbound"][0]["relation"], "calls");
        assert_eq!(parsed["inbound"][0]["call_line"], 2);
    }

    #[test]
    fn architecture_returns_topology_and_contributing_links() {
        let mut graph = Graph::new();
        graph.add_node(Node::file_with_meta(
            "crates/a/src/lib.rs",
            10,
            Some("rust"),
        ));
        graph.add_node(Node::file_with_meta(
            "crates/b/src/lib.rs",
            10,
            Some("rust"),
        ));
        graph.add_node(Node {
            id: "crates/a/src/lib.rs::foo".into(),
            label: "foo".into(),
            kind: NodeKind::Function,
            file: "crates/a/src/lib.rs".into(),
            line: 1,
            end_line: 3,
            signature: Some("pub fn foo()".into()),
            language: Some("rust".into()),
        });
        graph.add_node(Node {
            id: "crates/b/src/lib.rs::bar".into(),
            label: "bar".into(),
            kind: NodeKind::Function,
            file: "crates/b/src/lib.rs".into(),
            line: 1,
            end_line: 3,
            signature: Some("pub fn bar()".into()),
            language: Some("rust".into()),
        });
        graph.add_edge(Edge {
            src: "crates/a/src/lib.rs::foo".into(),
            dst: "crates/b/src/lib.rs::bar".into(),
            relation: Relation::Calls,
            confidence: Confidence::Extracted,
            file: Some("crates/a/src/lib.rs".into()),
            line: 2,
        });
        let svc = GraphService::from_graph(graph, "/repo");

        let overview = call(&svc, "architecture", &json!({})).unwrap();
        let parsed: Value = serde_json::from_str(&text(&overview)).unwrap();
        assert_eq!(parsed["groups"].as_array().unwrap().len(), 2);
        assert_eq!(parsed["edges"][0]["src"], "group:crates/a");
        assert_eq!(parsed["edges"][0]["dst"], "group:crates/b");

        let links = call(
            &svc,
            "architecture",
            &json!({ "src": "crates/a", "dst": "crates/b" }),
        )
        .unwrap();
        let parsed_links: Value = serde_json::from_str(&text(&links)).unwrap();
        assert_eq!(parsed_links["total"], 1);
        assert_eq!(parsed_links["links"][0]["line"], 2);
    }

    #[test]
    fn not_found_with_file_prefix_suggests_file_symbols() {
        let error = call(
            &service(),
            "trace_path",
            &json!({ "from": "src/lib.rs::missing", "to": "src/lib.rs::run" }),
        )
        .unwrap_err();
        assert_eq!(error.code, "NOT_FOUND");
        assert!(
            error.message.contains("该文件可用符号") && error.message.contains("main"),
            "未命中应提示同文件可用符号: {}",
            error.message
        );
    }
}
