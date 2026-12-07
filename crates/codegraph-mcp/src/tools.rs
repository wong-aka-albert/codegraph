//! MCP 工具定义与调度。
//!
//! 本文件包含:
//! - [`definitions`] —`tools/list` 返回的工具 schema;
//! - [`call`] —按工具名分发到查询函数;
//! - [`ToolError`] —工具级错误(以 `isError: true` 返回,不是协议错误)。
//!
//! 工具面只暴露"任务级"查询(找符号、谁调用、影响面、仓库地图),
//! 不暴露整张图;所有结果带 `file:line`,并受 `limit`/`budget` 约束。

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

use codegraph_core::{
    ArchOptions, ClusterOptions, ContextSide, ContractHealth, ContractOptions, ContractPartyNode,
    ContractProtocol, ContractSide, DEFAULT_IMPACT_RELATIONS, DataModelEdge, DataModelOptions,
    DataModelView, DataPartyNode, DataTableNode, DataViewMode, DomainOptions, EventBroker,
    EventChannelHealth, EventSide, EventsOptions, ExportFormat, ExportRequest, ExportView,
    ExportViewOptions, FilterOptions, FlowLaneGranularity, FlowOptions, Graph, GraphFile, Node,
    NodeKind, QueryOptions, ReflexionOptions, ReflexionState, Relation, ResolveError, SymbolQuery,
    architecture_view, callees, callers, cluster_view, code_map, contracts_view,
    contributing_links_for_endpoints, data_model_view, domain_model_view, entry_flow_view,
    events_view, export_view, find_arch_spec, impact_many, import_cycles, load_arch_spec,
    reflexion_view, resolve_target, search, symbol_context, trace_paths,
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
        },
        {
            "name": "query_contracts",
            "description": "查询接口契约与跨端通信：HTTP/RPC/MCP 端点及健康态(已联通/悬空调用/无站内调用)、调用方与处理方 file:line；端点与每侧参与方都有预算上限，不返回整图。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "protocol": {
                        "oneOf": [
                            { "type": "string", "enum": ["http", "rpc", "mcp"] },
                            { "type": "array", "items": { "type": "string", "enum": ["http", "rpc", "mcp"] } }
                        ],
                        "description": "可选:协议过滤；单值或数组，缺省表示全部"
                    },
                    "health": {
                        "oneOf": [
                            { "type": "string", "enum": ["connected", "dangling_client", "orphan_server"] },
                            { "type": "array", "items": { "type": "string", "enum": ["connected", "dangling_client", "orphan_server"] } }
                        ],
                        "description": "可选:健康态过滤；单值或数组，缺省表示全部"
                    },
                    "path_prefix": { "type": "string", "description": "可选:路径或端点名前缀，如 /api/" },
                    "scope": { "type": "string", "description": "可选:调用方/处理方或端点定义所在文件与顶层分组前缀" },
                    "limit": { "type": "integer", "minimum": 10, "maximum": 200, "default": 40 },
                    "hide_tests": { "type": "boolean", "default": true }
                }
            }
        },
        {
            "name": "query_tables",
            "description": "查询数据表读写所有权与局部外键邻域：按顶层业务分组判定单域持有/多域共写/只读/隐式表(代码有读写但无 DDL)，每张表列出读/写方与外键的 file:line(readers/writers 的 file:line 是读/写发生处)；传 table 得到该表完整所有权 + 1 跳外键邻域。参与方与外键都有预算上限，不返回整图。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "table": { "type": "string", "description": "可选:单表查询(table:orders 或 orders)，附带 1 跳外键邻域" },
                    "scope": { "type": "string", "description": "可选:表定义或读/写方所在文件与顶层分组前缀" },
                    "shared_writes_only": { "type": "boolean", "default": false, "description": "可选:只看被 2 个及以上顶层分组共写的表" },
                    "limit": { "type": "integer", "minimum": 10, "maximum": 200, "default": 40 },
                    "hide_tests": { "type": "boolean", "default": true }
                }
            }
        },
        {
            "name": "query_architecture_check",
            "description": "架构红线与业务域聚类。mode=cluster 返回确定性加权 Leiden 业务域(内聚度/耦合边/物理目录错位候选与真实 file:line 证据);mode=reflexion 读取工作区 codegraph.arch.toml,按 allowlist/denylist 规则做四态校验(一致/违规/缺失/未归档),每条违规带原因与调用处。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["cluster", "reflexion"], "default": "cluster" },
                    "resolution": { "type": "number", "minimum": 0.4, "maximum": 2.5, "default": 1.0, "description": "可选:聚类分辨率 γ,越大越细粒度" },
                    "scope": { "type": "string", "description": "可选:reflexion 的模块 ID 或文件路径前缀" },
                    "violations_only": { "type": "boolean", "default": false, "description": "可选:reflexion 只返回违规边" },
                    "hide_isolated": { "type": "boolean", "default": true },
                    "min_cluster_size": { "type": "integer", "minimum": 1, "maximum": 1000, "default": 2 },
                    "hide_tests": { "type": "boolean", "default": true },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 500, "default": 60 }
                }
            }
        },
        {
            "name": "query_events",
            "description": "查询异步事件流：发布方 → 事件通道 → 消费方的三段投影，按通道给出健康态(connected/unconsumed/orphan_consumer)、协议家族(kafka/amqp/nats/redis/bus)与发布/消费计数，每条边带发布处/订阅处的 file:line。支持按协议家族、健康态、topic 前缀与文件/分组作用域过滤；参与方与通道都有预算上限，不返回整图。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "broker": { "type": "string", "description": "可选:kafka/amqp/nats/redis/bus，也接受逗号串或数组" },
                    "health": { "type": "string", "description": "可选:connected/unconsumed/orphan_consumer，也接受逗号串或数组" },
                    "topic_prefix": { "type": "string", "description": "可选:topic 前缀，如 order." },
                    "scope": { "type": "string", "description": "可选:发布方/消费方或通道定义所在文件与顶层分组前缀" },
                    "limit": { "type": "integer", "minimum": 10, "maximum": 200, "default": 100 },
                    "hide_tests": { "type": "boolean", "default": true }
                }
            }
        },
        {
            "name": "export_diagram",
            "description": "把任一视图导出成工程图 DSL(Mermaid / D2 / LikeC4),供 agent 在写设计文档、PR 总结时直接粘贴。视图口径与工作台完全一致(复用同一份投影,不重新过滤/排序),出口预算 ≤300 节点/≤800 边,超限在首行注释标 TRUNCATED。只读纯文本,不写磁盘。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "view": {
                        "type": "string",
                        "enum": ["architecture", "flow", "domain", "butterfly", "path", "dsm", "treemap", "contracts", "data_model", "reflexion", "events"],
                        "description": "要导出的视图(11 个之一)"
                    },
                    "format": { "type": "string", "enum": ["mermaid", "d2", "likec4"], "default": "mermaid" },
                    "focus": { "type": "string", "description": "可选:执行流入口 / 蝴蝶流焦点 / 路径起点" },
                    "to": { "type": "string", "description": "可选:路径终点(仅 path)" },
                    "scope": { "type": "string", "description": "可选:领域模型/数据模型作用域前缀" },
                    "mode": { "type": "string", "enum": ["ownership", "erd"], "description": "可选:数据模型模式" },
                    "reduce": { "type": "boolean", "description": "可选:架构图折叠无关目录" },
                    "expand": { "type": "string", "description": "可选:架构图展开的容器,逗号分隔" },
                    "topic_prefix": { "type": "string", "description": "可选:事件 topic 前缀" },
                    "depth": { "type": "integer", "minimum": 1, "maximum": 8 },
                    "hops_in": { "type": "integer", "minimum": 1, "maximum": 3 },
                    "hops_out": { "type": "integer", "minimum": 1, "maximum": 3 },
                    "max_nodes": { "type": "integer", "minimum": 1, "maximum": 300, "default": 300 },
                    "max_edges": { "type": "integer", "minimum": 1, "maximum": 800, "default": 800 },
                    "title": { "type": "string", "description": "可选:图标题" }
                },
                "required": ["view"]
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
        "query_contracts" => query_contracts_tool(service, args),
        "query_tables" => query_tables_tool(service, args),
        "query_architecture_check" => query_architecture_check_tool(service, args),
        "query_events" => query_events_tool(service, args),
        "export_diagram" => export_diagram_tool(service, args),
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
        // MCP 输出面保持既有口径：第三方目录降噪只作用于工作台首屏。
        hide_third_party: false,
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

/// 单个端点每侧最多返回的参与方数量(紧凑输出预算)。
const MAX_CONTRACT_PARTIES_PER_SIDE: usize = 12;

fn query_contracts_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let options = ContractOptions {
        filters: FilterOptions {
            hide_tests: args
                .get("hide_tests")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            relations: vec![Relation::CallsEndpoint, Relation::HandledBy],
            ..FilterOptions::default()
        },
        protocols: contract_protocols(args)?,
        health: contract_health(args)?,
        scope: optional_text(args, "scope"),
        path_prefix: optional_text(args, "path_prefix"),
        limit: optional_usize(args, "limit", 40).clamp(10, 200),
    };
    let graph = graph(service)?;
    let view = contracts_view(&graph, &options);
    // 参与方按 (id, side) 去重;边与参与方都由核心投影给出,工具不再自己扫图。
    let mut parties: BTreeMap<(&str, ContractSide), &ContractPartyNode> = BTreeMap::new();
    for party in &view.parties {
        parties.insert((party.id.as_str(), party.side), party);
    }
    let mut trimmed = false;
    let mut endpoints = Vec::with_capacity(view.endpoints.len());
    for card in &view.endpoints {
        let mut callers = Vec::new();
        let mut handlers = Vec::new();
        let mut caller_seen: BTreeSet<String> = BTreeSet::new();
        let mut handler_seen: BTreeSet<String> = BTreeSet::new();
        for edge in &view.edges {
            match edge.relation {
                Relation::CallsEndpoint if edge.dst == card.id => push_contract_party(
                    &mut callers,
                    &mut caller_seen,
                    parties
                        .get(&(edge.src.as_str(), ContractSide::Client))
                        .copied(),
                    &mut trimmed,
                ),
                Relation::HandledBy if edge.src == card.id => push_contract_party(
                    &mut handlers,
                    &mut handler_seen,
                    parties
                        .get(&(edge.dst.as_str(), ContractSide::Server))
                        .copied(),
                    &mut trimmed,
                ),
                _ => {}
            }
        }
        endpoints.push(json!({
            "id": card.id,
            "protocol": card.protocol,
            "label": card.label,
            "health": card.health,
            "file": card.file,
            "line": card.line,
            "caller_count": card.caller_count,
            "handler_count": card.handler_count,
            "callers": callers,
            "handlers": handlers,
        }));
    }

    let mut hints = hints(service, false, None);
    if view.truncated {
        hints.push(format!(
            "结果已到 limit({});请用 protocol/health/path_prefix/scope 缩小范围或提高 limit。",
            options.limit
        ));
    }
    if trimmed {
        hints.push(format!(
            "单端点的调用方/处理方每侧最多列 {MAX_CONTRACT_PARTIES_PER_SIDE} 条;caller_count/handler_count 是去重后的完整数量。"
        ));
    }
    if view.summary.total_endpoints == 0 {
        hints.push(
            "没有匹配的接口契约端点:确认索引包含路由/HTTP 客户端/.proto/MCP 工具注册(需要制品提取器参与索引),或放宽 protocol/health/path_prefix/scope 过滤。"
                .into(),
        );
    }
    if view.summary.dangling_client_count > 0 {
        hints.push(format!(
            "{} 个端点只有调用方(契约漂移):调用侧路径在仓库里找不到对应路由定义,通常是接口改名或删路由后的残留调用。",
            view.summary.dangling_client_count
        ));
    }
    if view.summary.orphan_server_count > 0 {
        hints.push(format!(
            "{} 个端点没有站内调用方:可能是外部消费端或孤立接口,改动前先确认调用方在仓库外。",
            view.summary.orphan_server_count
        ));
    }
    Ok(json_text(json!({
        "summary": view.summary,
        "endpoints": endpoints,
        "truncated": view.truncated || trimmed,
        "hints": hints,
    })))
}

/// 每张表每侧最多列出的读写参与方数量(紧凑输出预算)。
const MAX_TABLE_PARTIES: usize = 12;
/// 每张表最多列出的外键数量(紧凑输出预算)。
const MAX_TABLE_FOREIGN_KEYS: usize = 12;

/// `query_tables`:数据表读写所有权(+ 可选单表 1 跳外键邻域)。
///
/// 事实全部来自核心投影:所有权用 [`DataViewMode::Ownership`](1 表或多表),
/// 外键邻域用 [`DataViewMode::Erd`](只在 `table` 给出时跑一次,1 跳)。工具只做
/// 紧凑化(去重 / 限量 / 位置平铺),不再自己扫图或补边。
fn query_tables_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let table = strict_text_argument(args, "table")?;
    let scope = strict_text_argument(args, "scope")?;
    let shared_writes_only = args
        .get("shared_writes_only")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let hide_tests = args
        .get("hide_tests")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let limit = optional_usize(args, "limit", 40).clamp(10, 200);
    let graph = graph(service)?;
    let options = DataModelOptions {
        filters: FilterOptions {
            hide_tests,
            relations: vec![
                Relation::ReadsTable,
                Relation::WritesTable,
                Relation::ForeignKey,
            ],
            ..FilterOptions::default()
        },
        mode: DataViewMode::Ownership,
        focus_table: table.clone(),
        scope: scope.clone(),
        shared_writes_only,
        erd_hops: 1,
        limit,
    };
    let ownership = data_model_view(&graph, &options);
    // 单表查询额外取 1 跳外键邻域:邻表只用来给外键入口定位,不塞进 tables。
    let neighborhood = table.as_ref().map(|_| {
        data_model_view(
            &graph,
            &DataModelOptions {
                mode: DataViewMode::Erd,
                ..options.clone()
            },
        )
    });
    let mut locations: BTreeMap<&str, &DataTableNode> = BTreeMap::new();
    for node in ownership
        .tables
        .iter()
        .chain(neighborhood.iter().flat_map(|view| view.tables.iter()))
    {
        locations.entry(node.id.as_str()).or_insert(node);
    }
    let fk_edges: &[DataModelEdge] = match &neighborhood {
        Some(view) => &view.edges,
        None => &ownership.edges,
    };
    let parties = parties_by_id(&ownership);

    let mut trimmed = false;
    let mut tables = Vec::with_capacity(ownership.tables.len());
    for node in &ownership.tables {
        let (readers, readers_cut) =
            table_parties(&parties, &ownership.edges, &node.id, Relation::ReadsTable);
        let (writers, writers_cut) =
            table_parties(&parties, &ownership.edges, &node.id, Relation::WritesTable);
        let (foreign_keys, keys_cut) = table_foreign_keys(fk_edges, &locations, &node.id);
        trimmed |= readers_cut || writers_cut || keys_cut;
        tables.push(json!({
            "id": node.id,
            "label": node.label,
            "ownership_status": node.ownership_status,
            "writer_groups": node.writer_groups,
            "readers": readers,
            "writers": writers,
            "foreign_keys": foreign_keys,
            "file": node.file,
            "line": node.line,
        }));
    }

    let truncated =
        ownership.truncated || neighborhood.as_ref().is_some_and(|view| view.truncated) || trimmed;
    let mut hints = hints(service, false, None);
    for hint in ownership
        .hints
        .iter()
        .chain(neighborhood.iter().flat_map(|view| view.hints.iter()))
    {
        if !hints.contains(hint) {
            hints.push(hint.clone());
        }
    }
    if ownership.summary.total_tables == 0 {
        hints.push(
            "没有匹配的数据表:确认索引包含 .sql DDL/迁移、Diesel/Prisma/SQLAlchemy Schema 或源码嵌入式 SQL 读写(需要制品提取器 data),或放宽 table/scope/shared_writes_only。"
                .into(),
        );
    }
    if truncated {
        hints.push(format!(
            "结果已到 limit({limit});请用 table/scope/shared_writes_only 缩小范围或提高 limit。"
        ));
    }
    if trimmed {
        hints.push(format!(
            "单表每侧最多列 {MAX_TABLE_PARTIES} 个读写方、{MAX_TABLE_FOREIGN_KEYS} 条外键;完整数量看该表的读/写边总数。"
        ));
    }
    if ownership.summary.shared_write_count > 0 {
        hints.push(format!(
            "{} 张表被 2 个及以上顶层业务分组共写:这些模块之间没有调用/导入边也会通过表结构互相波及,改表字段前先看 writer_groups。",
            ownership.summary.shared_write_count
        ));
    }
    if ownership.summary.implicit_count > 0 {
        hints.push(format!(
            "{} 张表只有读写、没有 DDL/ORM 定义(隐式表):迁移里可能出现别的表名或该表由外部系统维护,改动前先确认归属。",
            ownership.summary.implicit_count
        ));
    }
    Ok(json_text(json!({
        "summary": {
            "total_tables": ownership.summary.total_tables,
            "shared_write_count": ownership.summary.shared_write_count,
            "implicit_count": ownership.summary.implicit_count,
        },
        "tables": tables,
        "truncated": truncated,
        "hints": hints,
    })))
}

fn parties_by_id(view: &DataModelView) -> BTreeMap<&str, &DataPartyNode> {
    view.parties
        .iter()
        .map(|party| (party.id.as_str(), party))
        .collect()
}

/// 一张表某一侧的读写参与方(按 ID 去重,`file:line` 取读写发生处)。
fn table_parties(
    parties: &BTreeMap<&str, &DataPartyNode>,
    edges: &[DataModelEdge],
    table: &str,
    relation: Relation,
) -> (Vec<Value>, bool) {
    let mut seen: BTreeMap<&str, &DataModelEdge> = BTreeMap::new();
    for edge in edges {
        if edge.relation == relation && edge.dst == table {
            // 边已由核心投影稳定排序:同一定义保留最靠前的读写处。
            seen.entry(edge.src.as_str()).or_insert(edge);
        }
    }
    let mut list = Vec::with_capacity(seen.len().min(MAX_TABLE_PARTIES));
    let mut trimmed = false;
    for (id, edge) in seen {
        if list.len() >= MAX_TABLE_PARTIES {
            trimmed = true;
            break;
        }
        let party = parties.get(id);
        list.push(json!({
            "id": id,
            "label": party.map_or(id, |party| party.label.as_str()),
            "kind": party.map(|party| party.kind),
            "file": edge.file,
            "line": edge.line,
        }));
    }
    (list, trimmed)
}

/// 一张表的外键入口:对端表的位置 + 外键定义处,方向永远 `父/子` 明确。
fn table_foreign_keys(
    edges: &[DataModelEdge],
    locations: &BTreeMap<&str, &DataTableNode>,
    table: &str,
) -> (Vec<Value>, bool) {
    let mut list = Vec::new();
    let mut trimmed = false;
    for edge in edges {
        if edge.relation != Relation::ForeignKey {
            continue;
        }
        let (other, direction) = if edge.src == table {
            (edge.dst.as_str(), "parent")
        } else if edge.dst == table {
            (edge.src.as_str(), "child")
        } else {
            continue;
        };
        if list.len() >= MAX_TABLE_FOREIGN_KEYS {
            trimmed = true;
            break;
        }
        let location = locations.get(other);
        list.push(json!({
            "id": other,
            "label": location.map_or(other, |node| node.label.as_str()),
            "direction": direction,
            "file": location.map(|node| node.file.clone()),
            "line": location.map(|node| node.line),
            "via_file": edge.file,
            "via_line": edge.line,
        }));
    }
    (list, trimmed)
}

/// 追加一个调用方/处理方,按 ID 去重并受每侧预算约束。
fn push_contract_party(
    list: &mut Vec<Value>,
    seen: &mut BTreeSet<String>,
    party: Option<&ContractPartyNode>,
    trimmed: &mut bool,
) {
    let Some(party) = party else {
        return;
    };
    if !seen.insert(party.id.clone()) {
        return;
    }
    if list.len() >= MAX_CONTRACT_PARTIES_PER_SIDE {
        *trimmed = true;
        return;
    }
    list.push(json!({
        "id": party.id,
        "label": party.label,
        "kind": party.kind,
        "file": party.file,
        "line": party.line,
    }));
}

/// `protocol` 接受单值或数组(与 `impact` 的 target/targets 风格一致)。
fn contract_protocols(args: &Value) -> Result<Vec<ContractProtocol>, ToolError> {
    let mut protocols = Vec::new();
    for token in argument_tokens(args, "protocol")? {
        protocols.push(match token.to_ascii_lowercase().as_str() {
            "http" => ContractProtocol::Http,
            "rpc" => ContractProtocol::Rpc,
            "mcp" => ContractProtocol::Mcp,
            _ => {
                return Err(ToolError::invalid(format!(
                    "protocol 仅支持 http/rpc/mcp;收到 {token}"
                )));
            }
        });
    }
    protocols.sort();
    protocols.dedup();
    Ok(protocols)
}

/// `health` 接受单值或数组,取值与 [`ContractHealth`] 的序列化值一致。
fn contract_health(args: &Value) -> Result<Vec<ContractHealth>, ToolError> {
    let mut health = Vec::new();
    for token in argument_tokens(args, "health")? {
        health.push(match token.to_ascii_lowercase().as_str() {
            "connected" => ContractHealth::Connected,
            "dangling_client" => ContractHealth::DanglingClient,
            "orphan_server" => ContractHealth::OrphanServer,
            _ => {
                return Err(ToolError::invalid(format!(
                    "health 仅支持 connected/dangling_client/orphan_server;收到 {token}"
                )));
            }
        });
    }
    health.sort();
    health.dedup();
    Ok(health)
}

/// 读取「单值或字符串数组」参数;缺省为空。
fn argument_tokens(args: &Value, key: &str) -> Result<Vec<String>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(token)) => Ok(split_tokens(token)),
        Some(Value::Array(values)) => {
            let mut tokens = Vec::new();
            for value in values {
                let token = value
                    .as_str()
                    .ok_or_else(|| ToolError::invalid(format!("{key} 数组元素必须是字符串")))?;
                tokens.extend(split_tokens(token));
            }
            Ok(tokens)
        }
        Some(_) => Err(ToolError::invalid(format!(
            "{key} 必须是字符串或字符串数组"
        ))),
    }
}

/// 逗号分隔兼容:`protocol: "http,mcp"` 与 `["http","mcp"]` 等价。
fn split_tokens(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

fn optional_text(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// 可选字符串参数:类型不对直接报参数错误(静默忽略会让调用方以为过滤生效了)。
fn strict_text_argument(args: &Value, key: &str) -> Result<Option<String>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            Ok((!trimmed.is_empty()).then(|| trimmed.to_string()))
        }
        Some(_) => Err(ToolError::invalid(format!("{key} 必须是字符串"))),
    }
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

/// `query_architecture_check`:业务域聚类 / 逻辑反射四态校验。
///
/// 事实全部来自核心投影([`cluster_view`]/[`reflexion_view`]);工具只做紧凑化
/// (去重、限量、位置平铺),规则文件从服务根目录读取(`codegraph.arch.toml`)。
fn query_architecture_check_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let mode = strict_text_argument(args, "mode")?.unwrap_or_else(|| "cluster".to_string());
    if !matches!(mode.as_str(), "cluster" | "reflexion") {
        return Err(ToolError::invalid("mode 仅支持 cluster/reflexion"));
    }
    let hide_tests = args
        .get("hide_tests")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let limit = optional_usize(args, "limit", 60).clamp(1, 500);
    let filters = FilterOptions {
        hide_tests,
        ..FilterOptions::default()
    };
    let graph = graph(service)?;

    if mode == "cluster" {
        let resolution = match args.get("resolution") {
            None | Some(Value::Null) => 1.0,
            Some(value) => value
                .as_f64()
                .ok_or_else(|| ToolError::invalid("resolution 必须是数字"))?,
        };
        let view = cluster_view(
            &graph,
            &ClusterOptions {
                filters,
                resolution,
                hide_isolated: args
                    .get("hide_isolated")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                min_cluster_size: optional_usize(args, "min_cluster_size", 2).clamp(1, 1_000),
                max_files: 12,
                limit,
                max_iterations: 20,
            },
        );
        let clusters: Vec<Value> = view
            .clusters
            .iter()
            .map(|cluster| {
                json!({
                    "id": cluster.id,
                    "label": cluster.label,
                    "file_count": cluster.file_count,
                    "dominant_group": cluster.dominant_group,
                    "cohesion": cluster.cohesion,
                    "coupling": cluster.coupling,
                    "misplaced_count": cluster.misplaced_count,
                    "top_file": cluster.top_file,
                    "files": cluster.files.iter().map(|file| json!({
                        "file": file.file,
                        "weight": file.weight,
                    })).collect::<Vec<_>>(),
                    "misplaced": cluster.misplaced_files.iter().map(|misplaced| json!({
                        "file": misplaced.file,
                        "group": misplaced.group,
                        "to_cluster_weight": misplaced.to_cluster_weight,
                        "to_group_weight": misplaced.to_group_weight,
                        "evidence": misplaced.evidence.iter().map(|edge| json!({
                            "file": edge.file,
                            "line": edge.line,
                            "relation": edge.relation.as_str(),
                        })).collect::<Vec<_>>(),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let edges: Vec<Value> = view
            .edges
            .iter()
            .map(|edge| {
                json!({
                    "from": edge.src,
                    "to": edge.dst,
                    "ref_count": edge.ref_count,
                    "relations": edge.relation_counts,
                })
            })
            .collect();
        let mut notes = hints(service, false, None);
        notes.extend(view.hints.iter().cloned());
        notes.push(
            "标签由路径频次与度中心性派生,不做语义猜测;错位候选只表示「耦合强于自身物理分组」,重构前请核对 evidence 的 file:line。"
                .into(),
        );
        return Ok(json_text(json!({
            "mode": "cluster",
            "summary": view.summary,
            "clusters": clusters,
            "edges": edges,
            "isolated_files": view.isolated_files,
            "hints": notes,
        })));
    }

    let root = service.root();
    let Some(path) = find_arch_spec(Path::new(&root)) else {
        return Ok(json_text(json!({
            "mode": "reflexion",
            "configured": false,
            "config_path": "codegraph.arch.toml",
            "summary": Value::Null,
            "divergences": [],
            "absent": [],
            "unmapped": [],
            "hints": [format!(
                "工作区 {root} 没有 codegraph.arch.toml;先运行 `codegraph arch init` 生成草案,或改用 mode=\"cluster\""
            )],
        })));
    };
    let spec = load_arch_spec(&path).map_err(|error| ToolError::invalid(error.to_string()))?;
    let view = reflexion_view(
        &graph,
        &spec,
        &ReflexionOptions {
            filters,
            scope: strict_text_argument(args, "scope")?,
            violations_only: args
                .get("violations_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            limit,
            max_files: 8,
            max_unmapped: 100,
        },
    );
    let divergences: Vec<Value> = view
        .edges
        .iter()
        .filter(|edge| edge.state == ReflexionState::Divergent)
        .map(|edge| {
            json!({
                "from": edge.src,
                "to": edge.dst,
                "reason": edge.reason,
                "ref_count": edge.ref_count,
                "relations": edge.relation_counts,
                "evidence": edge.sample_callsites.iter().map(|sample| json!({
                    "file": sample.file,
                    "line": sample.line,
                    "relation": sample.relation.as_str(),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let absent: Vec<Value> = view
        .absent_rules
        .iter()
        .map(|rule| json!({"from": rule.from, "to": rule.to, "relations": rule.relations}))
        .collect();
    let unmapped: Vec<Value> = view
        .unmapped_files
        .iter()
        .map(|file| json!({"file": file.file, "group": file.group, "link_count": file.link_count}))
        .collect();
    let mut notes = hints(service, false, None);
    notes.extend(view.warnings.iter().cloned());
    if view.summary.divergent_count > 0 {
        notes.push(format!(
            "{} 条跨模块依赖违规:逐条核对 evidence 的 file:line,再决定改代码或改规则。",
            view.summary.divergent_count
        ));
    }
    if view.summary.absent_count > 0 {
        notes.push(format!(
            "{} 条 [[allow]] 规则在当前图里没有真实边(文档过期或代码已删除)。",
            view.summary.absent_count
        ));
    }
    if view.summary.unmapped_files > 0 {
        notes.push(format!(
            "{} 个文件不在任何模块的 include 范围内:新代码可能逃逸了架构治理。",
            view.summary.unmapped_files
        ));
    }
    if view.truncated {
        notes.push(format!(
            "结果已到 limit({limit}),请用 scope/violations_only 收窄。"
        ));
    }
    Ok(json_text(json!({
        "mode": "reflexion",
        "configured": true,
        "config_path": "codegraph.arch.toml",
        "summary": view.summary,
        "modules": view.modules,
        "divergences": divergences,
        "absent": absent,
        "unmapped": unmapped,
        "truncated": view.truncated,
        "hints": notes,
    })))
}

/// `export_diagram`:把 11 个视图里的任意一个导成 Mermaid / D2 / LikeC4 文本。
///
/// 语义全部来自核心投影与导出器 [`export_view`];工具只做参数适配与预算透传,
/// 返回的 `dsl` 注释头按目标格式使用各自的注释符(Mermaid `%%`、D2 `#`、LikeC4 `//`)。
fn export_diagram_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let raw_view = args
        .get("view")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::invalid("export_diagram 需要 view 参数"))?;
    let view = ExportView::from_token(raw_view).ok_or_else(|| {
        ToolError::invalid(format!(
            "未知视图 {raw_view};支持 architecture/flow/domain/butterfly/path/dsm/treemap/contracts/data_model/reflexion/events"
        ))
    })?;
    let raw_format = args
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or("mermaid");
    let format = ExportFormat::from_token(raw_format).ok_or_else(|| {
        ToolError::invalid(format!("未知格式 {raw_format};支持 mermaid/d2/likec4"))
    })?;
    let options = ExportViewOptions {
        focus: strict_text_argument(args, "focus")?,
        to: strict_text_argument(args, "to")?,
        scope: strict_text_argument(args, "scope")?,
        mode: strict_text_argument(args, "mode")?,
        reduce: args.get("reduce").and_then(Value::as_bool).unwrap_or(false),
        expand: strict_text_argument(args, "expand")?
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        topic_prefix: strict_text_argument(args, "topic_prefix")?,
        depth: optional_usize(args, "depth", 4).clamp(1, 8),
        hops_in: optional_usize(args, "hops_in", 2).clamp(1, 3),
        hops_out: optional_usize(args, "hops_out", 2).clamp(1, 3),
    };
    let request = ExportRequest {
        format,
        title: strict_text_argument(args, "title")?,
        max_nodes: optional_usize(args, "max_nodes", 300).clamp(1, 300),
        max_edges: optional_usize(args, "max_edges", 800).clamp(1, 800),
    };
    let graph = graph(service)?;
    let root = service.root();
    let graph_file = GraphFile::from_parts(&graph, &root, Vec::new());
    let spec = if view == ExportView::Reflexion {
        let path = find_arch_spec(Path::new(&root)).ok_or_else(|| {
            ToolError::invalid("逻辑反射导出需要 codegraph.arch.toml;先运行 `codegraph arch init`")
        })?;
        Some(load_arch_spec(&path).map_err(|error| ToolError::invalid(error.to_string()))?)
    } else {
        None
    };
    let document = export_view(&graph, &graph_file, view, &request, &options, spec.as_ref())
        .map_err(ToolError::invalid)?;
    Ok(json_text(json!({
        "format": document.format.as_str(),
        "view": document.view.as_str(),
        "dsl": document.content,
        "truncated": document.truncated,
        "node_count": document.node_count,
        "edge_count": document.edge_count,
        "hints": document.hints,
    })))
}

fn query_events_tool(service: &GraphService, args: &Value) -> Result<Value, ToolError> {
    let hide_tests = args
        .get("hide_tests")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let limit = optional_usize(args, "limit", 100).clamp(10, 200);
    let graph = graph(service)?;
    let view = events_view(
        &graph,
        &EventsOptions {
            filters: FilterOptions {
                hide_tests,
                relations: vec![Relation::PublishesEvent, Relation::SubscribesEvent],
                ..FilterOptions::default()
            },
            brokers: event_brokers(args)?,
            health: event_health(args)?,
            scope: strict_text_argument(args, "scope")?,
            topic_prefix: strict_text_argument(args, "topic_prefix")?,
            limit,
        },
    );
    let channels: Vec<Value> = view
        .channels
        .iter()
        .map(|channel| {
            json!({
                "id": channel.id,
                "broker": channel.broker.as_str(),
                "topic": channel.topic,
                "label": channel.label,
                "health": channel.health,
                "file": channel.file,
                "line": channel.line,
                "signature": channel.signature,
                "publisher_count": channel.publisher_count,
                "consumer_count": channel.consumer_count,
            })
        })
        .collect();
    let party = |side: EventSide| -> Vec<Value> {
        view.parties
            .iter()
            .filter(|party| party.side == side)
            .map(|party| {
                json!({
                    "id": party.id,
                    "label": party.label,
                    "kind": party.kind.as_str(),
                    "file": party.file,
                    "line": party.line,
                    "container_id": party.container_id,
                })
            })
            .collect()
    };
    let edges: Vec<Value> = view
        .edges
        .iter()
        .map(|edge| {
            json!({
                "from": edge.src,
                "to": edge.dst,
                "relation": edge.relation.as_str(),
                "confidence": edge.confidence.as_str(),
                "file": edge.file,
                "line": edge.line,
            })
        })
        .collect();
    let mut notes = hints(service, false, None);
    notes.extend(view.hints.iter().cloned());
    if view.summary.orphan_consumer_count > 0 {
        notes.push(format!(
            "{} 个通道只有消费方、没有发布方:可能是外部上游事件,也可能是遗留死订阅。",
            view.summary.orphan_consumer_count
        ));
    }
    if view.summary.unconsumed_count > 0 {
        notes.push(format!(
            "{} 个通道只有发布方、没有消费方:核对是否缺订阅者或事件已废弃。",
            view.summary.unconsumed_count
        ));
    }
    if view.truncated {
        notes.push(format!(
            "结果已到 limit({limit}),请用 broker/health/topic_prefix/scope 收窄。"
        ));
    }
    Ok(json_text(json!({
        "summary": view.summary,
        "channels": channels,
        "publishers": party(EventSide::Publisher),
        "consumers": party(EventSide::Consumer),
        "edges": edges,
        "truncated": view.truncated,
        "hints": notes,
    })))
}

/// `brokers` 接受单值或数组,取值与 [`EventBroker::as_str`] 一致。
fn event_brokers(args: &Value) -> Result<Vec<EventBroker>, ToolError> {
    let mut brokers = Vec::new();
    for token in argument_tokens(args, "broker")? {
        let broker = EventBroker::from_token(&token.to_ascii_lowercase()).ok_or_else(|| {
            ToolError::invalid(format!(
                "broker 仅支持 kafka/amqp/nats/redis/bus;收到 {token}"
            ))
        })?;
        brokers.push(broker);
    }
    brokers.sort();
    brokers.dedup();
    Ok(brokers)
}

/// `health` 接受单值或数组,取值与 [`EventChannelHealth`] 的序列化值一致。
fn event_health(args: &Value) -> Result<Vec<EventChannelHealth>, ToolError> {
    let mut health = Vec::new();
    for token in argument_tokens(args, "health")? {
        health.push(match token.to_ascii_lowercase().as_str() {
            "connected" => EventChannelHealth::Connected,
            "unconsumed" => EventChannelHealth::Unconsumed,
            "orphan_consumer" => EventChannelHealth::OrphanConsumer,
            _ => {
                return Err(ToolError::invalid(format!(
                    "health 仅支持 connected/unconsumed/orphan_consumer;收到 {token}"
                )));
            }
        });
    }
    health.sort();
    health.dedup();
    Ok(health)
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

    /// 契约工具夹具:已联通 HTTP、契约漂移占位、孤立 MCP 与 RPC 定义。
    fn contracts_service() -> GraphService {
        let mut graph = Graph::new();
        for (id, file, line, signature) in [
            (
                "endpoint:http:GET:/api/view/arch",
                "crates/api/src/api.rs",
                10,
                None,
            ),
            (
                "endpoint:http:POST:/api/missing",
                "web/src/client.ts",
                40,
                Some("unresolved_endpoint"),
            ),
            ("endpoint:rpc:demo.Api/Ping", "proto/routes.proto", 3, None),
            (
                "endpoint:mcp:query_map",
                "crates/mcp/src/tools.rs",
                50,
                None,
            ),
        ] {
            let rest = id.strip_prefix("endpoint:").unwrap_or(id);
            let label = rest.split_once(':').map_or(rest, |(_, tail)| tail);
            graph.add_node(Node {
                id: id.into(),
                label: label.to_string(),
                kind: NodeKind::ApiEndpoint,
                file: file.into(),
                line,
                end_line: line,
                signature: signature.map(str::to_string),
                language: None,
            });
        }
        for (id, label, kind, file, line) in [
            (
                "web/src/client.ts::HttpClient::arch",
                "arch",
                NodeKind::Method,
                "web/src/client.ts",
                30,
            ),
            (
                "web/src/client.ts::HttpClient::callers",
                "callers",
                NodeKind::Method,
                "web/src/client.ts",
                60,
            ),
            (
                "crates/api/src/api.rs::Bridge::api",
                "api",
                NodeKind::Method,
                "crates/api/src/api.rs",
                12,
            ),
            (
                "crates/mcp/src/tools.rs::query_map_tool",
                "query_map_tool",
                NodeKind::Function,
                "crates/mcp/src/tools.rs",
                52,
            ),
        ] {
            graph.add_node(Node {
                id: id.into(),
                label: label.into(),
                kind,
                file: file.into(),
                line,
                end_line: line,
                signature: Some(format!("fn {label}()")),
                language: Some("rust".into()),
            });
        }
        for (src, dst, relation, file, line) in [
            (
                "web/src/client.ts::HttpClient::arch",
                "endpoint:http:GET:/api/view/arch",
                Relation::CallsEndpoint,
                "web/src/client.ts",
                31,
            ),
            (
                "web/src/client.ts::HttpClient::callers",
                "endpoint:http:POST:/api/missing",
                Relation::CallsEndpoint,
                "web/src/client.ts",
                61,
            ),
            (
                "endpoint:http:GET:/api/view/arch",
                "crates/api/src/api.rs::Bridge::api",
                Relation::HandledBy,
                "crates/api/src/api.rs",
                11,
            ),
            (
                "endpoint:mcp:query_map",
                "crates/mcp/src/tools.rs::query_map_tool",
                Relation::HandledBy,
                "crates/mcp/src/tools.rs",
                51,
            ),
        ] {
            graph.add_edge(Edge {
                src: src.into(),
                dst: dst.into(),
                relation,
                confidence: Confidence::Extracted,
                file: Some(file.into()),
                line,
            });
        }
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
        assert!(names.contains(&"query_contracts"));
        assert!(names.contains(&"query_tables"));
        assert!(names.contains(&"query_architecture_check"));
        assert!(names.contains(&"query_events"));
        assert!(names.contains(&"export_diagram"));
        assert_eq!(names.len(), 19);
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
    fn query_contracts_reports_health_participants_and_is_single_line() {
        let service = contracts_service();
        let result = call(&service, "query_contracts", &json!({})).unwrap();
        assert_eq!(result["isError"], false);
        // 该工具不声明 structuredContent,保持 content[0].text 契约。
        assert!(result.get("structuredContent").is_none());
        assert_eq!(result["content"][0]["type"], "text");
        let text = text(&result);
        assert!(!text.contains('\n'), "输出必须是单行紧凑 JSON");
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["truncated"], false);
        assert_eq!(parsed["summary"]["total_endpoints"], 4);
        assert_eq!(parsed["summary"]["connected_count"], 1);
        assert_eq!(parsed["summary"]["dangling_client_count"], 1);
        assert_eq!(parsed["summary"]["orphan_server_count"], 2);
        let ids: Vec<&str> = parsed["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|endpoint| endpoint["id"].as_str())
            .collect();
        assert_eq!(
            ids,
            vec![
                "endpoint:http:POST:/api/missing",
                "endpoint:http:GET:/api/view/arch",
                "endpoint:rpc:demo.Api/Ping",
                "endpoint:mcp:query_map",
            ]
        );
        let connected = &parsed["endpoints"][1];
        assert_eq!(connected["protocol"], "http");
        assert_eq!(connected["label"], "GET /api/view/arch");
        assert_eq!(connected["health"], "connected");
        assert_eq!(connected["file"], "crates/api/src/api.rs");
        assert_eq!(connected["line"], 10);
        assert_eq!(connected["caller_count"], 1);
        assert_eq!(connected["handler_count"], 1);
        assert_eq!(
            connected["callers"][0]["id"],
            "web/src/client.ts::HttpClient::arch"
        );
        assert_eq!(connected["callers"][0]["label"], "arch");
        assert_eq!(connected["callers"][0]["file"], "web/src/client.ts");
        assert_eq!(connected["callers"][0]["line"], 30);
        assert_eq!(
            connected["handlers"][0]["id"],
            "crates/api/src/api.rs::Bridge::api"
        );
        assert_eq!(connected["handlers"][0]["file"], "crates/api/src/api.rs");
        assert_eq!(connected["handlers"][0]["line"], 12);
        let dangling = &parsed["endpoints"][0];
        assert_eq!(dangling["health"], "dangling_client");
        assert_eq!(dangling["handler_count"], 0);
        assert_eq!(dangling["handlers"].as_array().map(Vec::len), Some(0));
        // 悬空提示会点名漂移原因。
        assert!(
            parsed["hints"]
                .as_array()
                .unwrap()
                .iter()
                .any(|hint| { hint.as_str().is_some_and(|hint| hint.contains("契约漂移")) })
        );
    }

    #[test]
    fn query_contracts_filters_by_protocol_health_scope_prefix_and_limit() {
        let service = contracts_service();
        let parsed = |args: Value| -> Value {
            let result = call(&service, "query_contracts", &args).unwrap();
            serde_json::from_str(&text(&result)).unwrap()
        };

        let http = parsed(json!({ "protocol": "http" }));
        assert_eq!(http["summary"]["total_endpoints"], 2);
        let both = parsed(json!({ "protocol": ["mcp", "rpc"] }));
        assert_eq!(both["summary"]["total_endpoints"], 2);
        let merged = parsed(json!({ "protocol": "http,mcp" }));
        assert_eq!(merged["summary"]["total_endpoints"], 3);

        let orphan = parsed(json!({ "health": ["orphan_server"] }));
        assert_eq!(orphan["summary"]["total_endpoints"], 2);
        assert!(
            orphan["endpoints"]
                .as_array()
                .unwrap()
                .iter()
                .all(|endpoint| endpoint["health"] == "orphan_server")
        );

        let prefixed = parsed(json!({ "path_prefix": "/api/view/" }));
        assert_eq!(prefixed["summary"]["total_endpoints"], 1);
        assert_eq!(
            prefixed["endpoints"][0]["id"],
            "endpoint:http:GET:/api/view/arch"
        );

        let scoped = parsed(json!({ "scope": "crates/mcp" }));
        assert_eq!(scoped["summary"]["total_endpoints"], 1);
        assert_eq!(scoped["endpoints"][0]["id"], "endpoint:mcp:query_map");

        // limit 默认 40,下界收敛到 10:4 个端点不会被截。
        let clamped = parsed(json!({ "limit": 1 }));
        assert_eq!(clamped["summary"]["total_endpoints"], 4);
        assert_eq!(clamped["truncated"], false);

        let empty = parsed(json!({ "protocol": "mcp", "path_prefix": "/api/" }));
        assert_eq!(empty["summary"]["total_endpoints"], 0);
        assert!(
            empty["hints"]
                .as_array()
                .unwrap()
                .iter()
                .any(|hint| hint.as_str().is_some_and(|hint| hint.contains("没有匹配"))),
            "空结果要说明口径: {empty}"
        );
    }

    #[test]
    fn query_contracts_rejects_invalid_arguments() {
        let service = contracts_service();
        for args in [
            json!({ "protocol": "ws" }),
            json!({ "protocol": [3] }),
            json!({ "health": "oops" }),
            json!({ "health": ["connected", false] }),
            json!({ "protocol": 7 }),
            json!({ "unknown": 1 }),
        ] {
            let error = call(&service, "query_contracts", &args).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{args}: {error}");
        }
        // 类型不对的 limit 与其它工具一致:忽略并落回默认预算,而不是报错。
        let result = call(&service, "query_contracts", &json!({ "limit": -1 })).unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["summary"]["total_endpoints"], 4);
    }

    #[test]
    fn query_contracts_caps_participants_per_side() {
        let service = contracts_service();
        let mut graph = (*service.graph().unwrap()).clone();
        for index in 0..(MAX_CONTRACT_PARTIES_PER_SIDE + 4) {
            let id = format!("web/src/client.ts::HttpClient::call{index:02}");
            graph.add_node(Node {
                id: id.clone(),
                label: format!("call{index:02}"),
                kind: NodeKind::Method,
                file: "web/src/client.ts".into(),
                line: 100 + index as u32,
                end_line: 101 + index as u32,
                signature: Some("fn call()".into()),
                language: Some("rust".into()),
            });
            graph.add_edge(Edge {
                src: id,
                dst: "endpoint:http:GET:/api/view/arch".into(),
                relation: Relation::CallsEndpoint,
                confidence: Confidence::Extracted,
                file: Some("web/src/client.ts".into()),
                line: 200 + index as u32,
            });
        }
        let service = GraphService::from_graph(graph, "/repo");
        let result = call(&service, "query_contracts", &json!({})).unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        let arch = parsed["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|endpoint| endpoint["id"] == "endpoint:http:GET:/api/view/arch")
            .cloned()
            .unwrap_or(Value::Null);
        assert_eq!(
            arch["callers"].as_array().map(Vec::len),
            Some(MAX_CONTRACT_PARTIES_PER_SIDE)
        );
        assert_eq!(
            arch["caller_count"].as_u64(),
            Some((MAX_CONTRACT_PARTIES_PER_SIDE + 5) as u64),
            "count 报完整去重数量"
        );
        assert_eq!(parsed["truncated"], true);
        assert!(
            parsed["hints"]
                .as_array()
                .unwrap()
                .iter()
                .any(|hint| { hint.as_str().is_some_and(|hint| hint.contains("最多列")) })
        );
    }

    #[test]
    fn query_contracts_honours_endpoint_limit_budget() {
        let mut graph = Graph::new();
        for index in 0..14 {
            let id = format!("endpoint:mcp:tool_{index:02}");
            graph.add_node(Node {
                id: id.clone(),
                label: format!("tool_{index:02}"),
                kind: NodeKind::ApiEndpoint,
                file: "crates/mcp/src/tools.rs".into(),
                line: 10 + index,
                end_line: 10 + index,
                signature: None,
                language: None,
            });
        }
        let service = GraphService::from_graph(graph, "/repo");
        let result = call(&service, "query_contracts", &json!({ "limit": 10 })).unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["endpoints"].as_array().map(Vec::len), Some(10));
        assert_eq!(parsed["summary"]["total_endpoints"], 14);
        assert_eq!(parsed["summary"]["orphan_server_count"], 14);
        assert_eq!(parsed["truncated"], true);
        assert!(
            parsed["hints"]
                .as_array()
                .unwrap()
                .iter()
                .any(|hint| hint.as_str().is_some_and(|hint| hint.contains("limit(10)"))),
            "截断要说明口径: {parsed}"
        );
    }

    /// 数据模型夹具:多域共写、单域持有、只读、隐式表与外键链 users ← orders ← order_items。
    fn tables_service() -> GraphService {
        use codegraph_core::{IMPLICIT_TABLE_SIGNATURE, canonical_node, table_id};

        let mut graph = Graph::new();
        for (name, file, line, signature) in [
            (
                "orders",
                "db/migrations/001_init.sql",
                3,
                Some("id: bigint PK, user_id: bigint FK"),
            ),
            (
                "order_items",
                "db/migrations/001_init.sql",
                20,
                Some("id: bigint PK, order_id: bigint FK"),
            ),
            (
                "users",
                "db/migrations/001_init.sql",
                10,
                Some("id: bigint PK, email: text"),
            ),
            (
                "audit_log",
                "db/migrations/002_audit.sql",
                4,
                Some("id: bigint PK"),
            ),
            (
                "legacy_events",
                "web/src/api/client.ts",
                20,
                Some(IMPLICIT_TABLE_SIGNATURE),
            ),
        ] {
            let id = table_id(name).expect("表 ID");
            graph.add_node(
                canonical_node(NodeKind::DbTable, &id, file, line, signature).expect("规范表节点"),
            );
        }
        for (id, label, file, line) in [
            (
                "crates/orders/src/repo.rs::create",
                "create",
                "crates/orders/src/repo.rs",
                12,
            ),
            (
                "crates/billing/src/sync.rs::sync",
                "sync",
                "crates/billing/src/sync.rs",
                30,
            ),
            (
                "crates/auth/src/session.rs::load",
                "load",
                "crates/auth/src/session.rs",
                5,
            ),
            (
                "crates/reporting/src/report.rs::totals",
                "totals",
                "crates/reporting/src/report.rs",
                40,
            ),
        ] {
            graph.add_node(Node {
                id: id.into(),
                label: label.into(),
                kind: NodeKind::Function,
                file: file.into(),
                line,
                end_line: line + 2,
                signature: Some(format!("fn {label}()")),
                language: Some("rust".into()),
            });
        }
        for (src, dst, relation, file, line) in [
            (
                "crates/orders/src/repo.rs::create",
                "table:orders",
                Relation::WritesTable,
                "crates/orders/src/repo.rs",
                13,
            ),
            (
                "crates/billing/src/sync.rs::sync",
                "table:orders",
                Relation::WritesTable,
                "crates/billing/src/sync.rs",
                31,
            ),
            (
                "crates/reporting/src/report.rs::totals",
                "table:orders",
                Relation::ReadsTable,
                "crates/reporting/src/report.rs",
                41,
            ),
            (
                "crates/orders/src/repo.rs::create",
                "table:order_items",
                Relation::WritesTable,
                "crates/orders/src/repo.rs",
                14,
            ),
            (
                "crates/auth/src/session.rs::load",
                "table:users",
                Relation::ReadsTable,
                "crates/auth/src/session.rs",
                6,
            ),
            (
                "crates/reporting/src/report.rs::totals",
                "table:audit_log",
                Relation::ReadsTable,
                "crates/reporting/src/report.rs",
                42,
            ),
            (
                "crates/orders/src/repo.rs::create",
                "table:legacy_events",
                Relation::WritesTable,
                "crates/orders/src/repo.rs",
                15,
            ),
            (
                "crates/reporting/src/report.rs::totals",
                "table:legacy_events",
                Relation::WritesTable,
                "crates/reporting/src/report.rs",
                43,
            ),
            (
                "table:order_items",
                "table:orders",
                Relation::ForeignKey,
                "db/migrations/001_init.sql",
                24,
            ),
            (
                "table:orders",
                "table:users",
                Relation::ForeignKey,
                "db/migrations/001_init.sql",
                7,
            ),
        ] {
            graph.add_edge(Edge {
                src: src.into(),
                dst: dst.into(),
                relation,
                confidence: Confidence::Extracted,
                file: Some(file.into()),
                line,
            });
        }
        GraphService::from_graph(graph, "/repo")
    }

    #[test]
    fn query_tables_reports_ownership_participants_and_is_single_line() {
        let service = tables_service();
        let result = call(&service, "query_tables", &json!({})).unwrap();
        assert_eq!(result["isError"], false);
        // 与 query_contracts 一致:不声明 structuredContent / _meta。
        assert!(result.get("structuredContent").is_none());
        assert!(result.get("_meta").is_none());
        assert_eq!(result["content"][0]["type"], "text");
        let raw = text(&result);
        assert!(!raw.contains('\n'), "输出必须是单行紧凑 JSON");
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["summary"]["total_tables"], 5);
        assert_eq!(parsed["summary"]["shared_write_count"], 2);
        assert_eq!(parsed["summary"]["implicit_count"], 1);
        assert_eq!(parsed["truncated"], false);
        let ids: Vec<&str> = parsed["tables"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|table| table["id"].as_str())
            .collect();
        assert_eq!(
            ids,
            vec![
                "table:orders",
                "table:legacy_events",
                "table:order_items",
                "table:users",
                "table:audit_log",
            ],
            "风险优先 + 中心度 + ID"
        );
        let orders = &parsed["tables"][0];
        assert_eq!(orders["label"], "orders");
        assert_eq!(orders["ownership_status"], "shared_write");
        assert_eq!(
            orders["writer_groups"],
            json!(["crates/billing", "crates/orders"])
        );
        assert_eq!(orders["file"], "db/migrations/001_init.sql");
        assert_eq!(orders["line"], 3);
        // readers/writers 的 file:line 是读写发生处。
        assert_eq!(
            orders["readers"][0]["id"],
            "crates/reporting/src/report.rs::totals"
        );
        assert_eq!(orders["readers"][0]["label"], "totals");
        assert_eq!(
            orders["readers"][0]["file"],
            "crates/reporting/src/report.rs"
        );
        assert_eq!(orders["readers"][0]["line"], 41);
        assert_eq!(orders["writers"].as_array().map(Vec::len), Some(2));
        assert_eq!(
            orders["writers"][1]["id"],
            "crates/orders/src/repo.rs::create"
        );
        assert_eq!(orders["writers"][1]["line"], 13);
        // 多表模式下外键只列两端都可见的表之间那一条。
        assert_eq!(orders["foreign_keys"][0]["id"], "table:order_items");
        assert_eq!(orders["foreign_keys"][0]["direction"], "child");
        assert_eq!(orders["foreign_keys"][0]["via_line"], 24);
        let legacy = &parsed["tables"][1];
        assert_eq!(legacy["ownership_status"], "implicit_only");
        assert_eq!(legacy["file"], "web/src/api/client.ts");
        assert_eq!(legacy["line"], 20);
        assert!(
            parsed["hints"]
                .as_array()
                .unwrap()
                .iter()
                .any(|hint| hint.as_str().is_some_and(|hint| hint.contains("共写"))),
            "多域共写要给风险提示: {parsed}"
        );
        assert!(
            parsed["hints"]
                .as_array()
                .unwrap()
                .iter()
                .any(|hint| hint.as_str().is_some_and(|hint| hint.contains("隐式表"))),
            "隐式表要给口径提示"
        );
    }

    #[test]
    fn query_tables_single_table_adds_one_hop_foreign_keys() {
        let service = tables_service();
        let result = call(
            &service,
            "query_tables",
            &json!({ "table": "table:orders" }),
        )
        .unwrap();
        let raw = text(&result);
        assert!(!raw.contains('\n'));
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["summary"]["total_tables"], 1);
        assert_eq!(parsed["tables"].as_array().map(Vec::len), Some(1));
        let orders = &parsed["tables"][0];
        assert_eq!(orders["id"], "table:orders");
        assert_eq!(orders["ownership_status"], "shared_write");
        assert_eq!(orders["readers"].as_array().map(Vec::len), Some(1));
        assert_eq!(orders["writers"].as_array().map(Vec::len), Some(2));
        // 1 跳邻域:父表 users 与子表 order_items 各一条,位置真实。
        let keys = orders["foreign_keys"].as_array().unwrap();
        assert_eq!(keys.len(), 2, "{parsed}");
        assert_eq!(keys[0]["id"], "table:order_items");
        assert_eq!(keys[0]["direction"], "child");
        assert_eq!(keys[0]["label"], "order_items");
        assert_eq!(keys[0]["file"], "db/migrations/001_init.sql");
        assert_eq!(keys[0]["line"], 20);
        assert_eq!(keys[0]["via_file"], "db/migrations/001_init.sql");
        assert_eq!(keys[0]["via_line"], 24);
        assert_eq!(keys[1]["id"], "table:users");
        assert_eq!(keys[1]["direction"], "parent");
        assert_eq!(keys[1]["line"], 10);
        assert_eq!(keys[1]["via_line"], 7);

        // 焦点表归一化:裸表名 / 大小写等价。
        let bare = call(&service, "query_tables", &json!({ "table": "Orders" })).unwrap();
        assert_eq!(text(&bare), raw);

        // 焦点不存在:空表 + 明确 hints,不换成随便一张表。
        let missing = call(&service, "query_tables", &json!({ "table": "ghosts" })).unwrap();
        let parsed: Value = serde_json::from_str(&text(&missing)).unwrap();
        assert_eq!(parsed["summary"]["total_tables"], 0);
        assert_eq!(parsed["tables"].as_array().map(Vec::len), Some(0));
        assert!(parsed["hints"].as_array().unwrap().iter().any(|hint| {
            hint.as_str()
                .is_some_and(|hint| hint.contains("不在索引里"))
        }));
        assert!(
            parsed["hints"]
                .as_array()
                .unwrap()
                .iter()
                .any(|hint| hint.as_str().is_some_and(|hint| hint.contains("可选表")))
        );
    }

    #[test]
    fn query_tables_filters_by_scope_shared_writes_and_limit() {
        let service = tables_service();
        let parsed = |args: Value| -> Value {
            let result = call(&service, "query_tables", &args).unwrap();
            serde_json::from_str(&text(&result)).unwrap()
        };

        let scoped = parsed(json!({ "scope": "crates/auth" }));
        assert_eq!(scoped["summary"]["total_tables"], 1);
        assert_eq!(scoped["tables"][0]["id"], "table:users");
        assert_eq!(
            scoped["tables"][0]["readers"][0]["id"],
            "crates/auth/src/session.rs::load"
        );

        let shared = parsed(json!({ "shared_writes_only": true }));
        let ids: Vec<&str> = shared["tables"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|table| table["id"].as_str())
            .collect();
        assert_eq!(ids, vec!["table:orders", "table:legacy_events"]);
        assert_eq!(shared["summary"]["total_tables"], 2);

        // limit 收敛:下界 10,5 张表不会被截断;上界 200。
        let clamped = parsed(json!({ "limit": 1 }));
        assert_eq!(clamped["summary"]["total_tables"], 5);
        assert_eq!(clamped["truncated"], false);
        assert_eq!(clamped["tables"].as_array().map(Vec::len), Some(5));

        // hide_tests 关掉不会改变本夹具,但口径要能透传(不报未知参数)。
        let with_tests = parsed(json!({ "hide_tests": false }));
        assert_eq!(with_tests["summary"]["total_tables"], 5);
    }

    #[test]
    fn query_tables_caps_parties_per_table() {
        let mut graph = (*tables_service().graph().unwrap()).clone();
        for index in 0..(MAX_TABLE_PARTIES + 3) {
            let id = format!("crates/orders/src/repo.rs::write{index:02}");
            graph.add_node(Node {
                id: id.clone(),
                label: format!("write{index:02}"),
                kind: NodeKind::Function,
                file: "crates/orders/src/repo.rs".into(),
                line: 200 + index as u32,
                end_line: 201 + index as u32,
                signature: Some("fn write()".into()),
                language: Some("rust".into()),
            });
            graph.add_edge(Edge {
                src: id,
                dst: "table:orders".into(),
                relation: Relation::WritesTable,
                confidence: Confidence::Extracted,
                file: Some("crates/orders/src/repo.rs".into()),
                line: 300 + index as u32,
            });
        }
        let service = GraphService::from_graph(graph, "/repo");
        let result = call(&service, "query_tables", &json!({ "table": "orders" })).unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        let writers = parsed["tables"][0]["writers"].as_array().unwrap();
        assert_eq!(writers.len(), MAX_TABLE_PARTIES);
        assert_eq!(parsed["truncated"], true);
        assert!(
            parsed["hints"]
                .as_array()
                .unwrap()
                .iter()
                .any(|hint| hint.as_str().is_some_and(|hint| hint.contains("最多列")))
        );
    }

    #[test]
    fn query_tables_rejects_invalid_arguments() {
        let service = tables_service();
        for args in [
            json!({ "table": 3 }),
            json!({ "scope": ["crates/a"] }),
            json!({ "table": { "id": "orders" } }),
            json!({ "unknown": true }),
        ] {
            let error = call(&service, "query_tables", &args).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{args}: {error}");
        }
        // limit 类型不对与其它工具一致:落回默认预算而不是报错。
        let result = call(&service, "query_tables", &json!({ "limit": "many" })).unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["summary"]["total_tables"], 5);
    }

    #[test]
    fn query_tables_empty_graph_explains_supported_sources() {
        let service = GraphService::from_graph(Graph::new(), "/repo");
        let result = call(&service, "query_tables", &json!({})).unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["summary"]["total_tables"], 0);
        assert_eq!(parsed["summary"]["shared_write_count"], 0);
        assert_eq!(parsed["summary"]["implicit_count"], 0);
        assert_eq!(parsed["tables"].as_array().map(Vec::len), Some(0));
        assert_eq!(parsed["truncated"], false);
        assert!(
            parsed["hints"].as_array().unwrap().iter().any(|hint| hint
                .as_str()
                .is_some_and(|hint| hint.contains("没有扫描到数据库表"))),
            "空库要说明支持的数据源: {parsed}"
        );
    }

    /// 事件工具夹具:一条已联通 Kafka 事件 + 一条孤儿订阅 + 一个未消费的 bus 事件。
    fn events_service() -> GraphService {
        let mut graph = Graph::new();
        for (kind, id, file, line) in [
            (
                NodeKind::Function,
                "src/publish.rs::send",
                "src/publish.rs",
                4,
            ),
            (
                NodeKind::Function,
                "src/consume.rs::handle",
                "src/consume.rs",
                8,
            ),
            (
                NodeKind::Function,
                "src/legacy.rs::on_old",
                "src/legacy.rs",
                12,
            ),
            (
                NodeKind::Function,
                "src/audit.rs::emit_audit",
                "src/audit.rs",
                16,
            ),
            (
                NodeKind::EventChannel,
                "event:kafka:order.created",
                "docs/asyncapi.json",
                3,
            ),
            (
                NodeKind::EventChannel,
                "event:kafka:order.cancelled",
                "src/legacy.rs",
                10,
            ),
            (
                NodeKind::EventChannel,
                "event:bus:audit",
                "src/audit.rs",
                14,
            ),
        ] {
            let label = if kind == NodeKind::EventChannel {
                id.strip_prefix("event:").unwrap_or(id).to_string()
            } else {
                id.rsplit("::").next().unwrap_or(id).to_string()
            };
            graph.add_node(Node {
                id: id.into(),
                label,
                kind,
                file: file.into(),
                line,
                end_line: line,
                signature: None,
                language: None,
            });
        }
        for (src, dst, relation, file, line) in [
            (
                "src/publish.rs::send",
                "event:kafka:order.created",
                Relation::PublishesEvent,
                "src/publish.rs",
                5,
            ),
            (
                "event:kafka:order.created",
                "src/consume.rs::handle",
                Relation::SubscribesEvent,
                "src/consume.rs",
                9,
            ),
            (
                "event:kafka:order.cancelled",
                "src/legacy.rs::on_old",
                Relation::SubscribesEvent,
                "src/legacy.rs",
                13,
            ),
            (
                "src/audit.rs::emit_audit",
                "event:bus:audit",
                Relation::PublishesEvent,
                "src/audit.rs",
                17,
            ),
        ] {
            graph.add_edge(Edge {
                src: src.into(),
                dst: dst.into(),
                relation,
                confidence: Confidence::Extracted,
                file: Some(file.into()),
                line,
            });
        }
        GraphService::from_graph(graph, "/repo")
    }

    #[test]
    fn query_events_reports_three_columns_and_health() {
        let result = call(&events_service(), "query_events", &json!({})).unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["summary"]["total_channels"], 3);
        assert_eq!(parsed["summary"]["connected_count"], 1);
        assert_eq!(parsed["summary"]["unconsumed_count"], 1);
        assert_eq!(parsed["summary"]["orphan_consumer_count"], 1);
        assert_eq!(parsed["summary"]["publisher_count"], 2);
        assert_eq!(parsed["summary"]["consumer_count"], 2);
        // 排序:broker 家族 kafka < amqp < nats < redis < bus。
        assert_eq!(parsed["channels"][0]["id"], "event:kafka:order.cancelled");
        assert_eq!(parsed["channels"][0]["health"], "orphan_consumer");
        assert_eq!(parsed["channels"][2]["id"], "event:bus:audit");
        assert_eq!(parsed["channels"][2]["health"], "unconsumed");
        assert_eq!(parsed["publishers"].as_array().map(Vec::len), Some(2));
        assert_eq!(parsed["consumers"].as_array().map(Vec::len), Some(2));
        assert_eq!(parsed["edges"].as_array().map(Vec::len), Some(4));
        assert!(parsed["hints"].as_array().unwrap().iter().any(|hint| {
            hint.as_str()
                .is_some_and(|hint| hint.contains("没有发布方"))
        }));
    }

    #[test]
    fn query_events_filters_and_validation() {
        let connected = call(
            &events_service(),
            "query_events",
            &json!({ "health": "connected" }),
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&text(&connected)).unwrap();
        assert_eq!(parsed["summary"]["total_channels"], 1);
        assert_eq!(parsed["channels"][0]["id"], "event:kafka:order.created");

        let kafka = call(
            &events_service(),
            "query_events",
            &json!({ "broker": ["kafka"], "topic_prefix": "order." }),
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&text(&kafka)).unwrap();
        assert_eq!(parsed["summary"]["total_channels"], 2);

        let scoped = call(
            &events_service(),
            "query_events",
            &json!({ "scope": "src/legacy.rs" }),
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&text(&scoped)).unwrap();
        assert_eq!(parsed["summary"]["total_channels"], 1);

        for args in [
            json!({ "broker": "sqs" }),
            json!({ "health": "broken" }),
            json!({ "broker": 3 }),
        ] {
            let error = call(&events_service(), "query_events", &args).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{args}");
        }
    }

    #[test]
    fn export_diagram_returns_reusable_dsl_and_rejects_bad_input() {
        let result = call(
            &events_service(),
            "export_diagram",
            &json!({ "view": "events", "format": "mermaid" }),
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["format"], "mermaid");
        assert_eq!(parsed["view"], "events");
        assert_eq!(parsed["truncated"], false);
        let dsl = parsed["dsl"].as_str().unwrap_or_default();
        // Mermaid 的注释是 `%%`;用 `//` 会让外部渲染器首行就报错。
        assert!(dsl.starts_with("%% codegraph export"), "{dsl}");
        assert!(dsl.contains("flowchart LR"), "{dsl}");
        assert!(dsl.contains("发布"), "{dsl}");

        // 预算截断要在文本与结构化字段里同时体现。
        let truncated = call(
            &events_service(),
            "export_diagram",
            &json!({ "view": "events", "format": "d2", "max_nodes": 1 }),
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&text(&truncated)).unwrap();
        assert_eq!(parsed["truncated"], true);
        assert_eq!(parsed["node_count"], 1);
        assert!(
            parsed["dsl"]
                .as_str()
                .unwrap_or_default()
                .contains("TRUNCATED")
        );

        for args in [
            json!({}),
            json!({ "view": "nope" }),
            json!({ "view": "events", "format": "svg" }),
        ] {
            let error = call(&events_service(), "export_diagram", &args).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{args}");
        }

        // 反射导出必须读到规则文件:没有配置就明确报错,不返回空图。
        let error = call(
            &events_service(),
            "export_diagram",
            &json!({ "view": "reflexion" }),
        )
        .unwrap_err();
        assert!(error.message.contains("arch.toml"), "{error:?}");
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

    #[test]
    fn query_architecture_check_clusters_and_reports_misplaced_files() {
        // 单文件仓库没有跨文件依赖:默认隐藏孤立文件,给出诚实空态与提示。
        let result = call(
            &service(),
            "query_architecture_check",
            &json!({ "mode": "cluster", "limit": 10 }),
        )
        .expect("聚类应成功");
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["mode"], "cluster");
        assert_eq!(parsed["summary"]["file_count"], 1);
        assert_eq!(parsed["summary"]["isolated_count"], 1);
        assert_eq!(parsed["clusters"].as_array().map(Vec::len), Some(0));
        assert!(
            parsed["hints"]
                .as_array()
                .is_some_and(|hints| hints.iter().any(|hint| hint
                    .as_str()
                    .is_some_and(|text| text.contains("已单独列出") || text.contains("孤立")))),
            "{parsed}"
        );

        // 显式关闭孤立隐藏时,单文件仍是独立候选域;不能编造错位文件。
        let result = call(
            &service(),
            "query_architecture_check",
            &json!({ "mode": "cluster", "hide_isolated": false, "min_cluster_size": 1 }),
        )
        .expect("聚类应成功");
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["clusters"].as_array().map(Vec::len), Some(1));
        assert_eq!(parsed["clusters"][0]["misplaced_count"], 0);
    }

    #[test]
    fn query_architecture_check_reads_workspace_spec() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("codegraph.arch.toml"),
            r#"
version = 1
mode = "allowlist"
[[modules]]
id = "src"
include = ["src/**"]
"#,
        )
        .unwrap();
        let root = codegraph_core::display_path(&std::fs::canonicalize(directory.path()).unwrap());
        let mut graph = Graph::new();
        graph.add_node(Node::file("src/lib.rs"));
        let service = GraphService::from_graph(graph, root);
        let result = call(
            &service,
            "query_architecture_check",
            &json!({ "mode": "reflexion" }),
        )
        .expect("反射应成功");
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["configured"], true);
        assert_eq!(parsed["summary"]["mapped_files"], 1);
        assert_eq!(parsed["summary"]["unmapped_files"], 0);
        assert_eq!(parsed["divergences"].as_array().map(Vec::len), Some(0));

        // 没有配置文件的仓库给出明确提示,而不是错误。
        let empty = tempfile::tempdir().unwrap();
        let bare = GraphService::from_graph(
            Graph::new(),
            codegraph_core::display_path(&std::fs::canonicalize(empty.path()).unwrap()),
        );
        let result = call(
            &bare,
            "query_architecture_check",
            &json!({ "mode": "reflexion" }),
        )
        .expect("缺配置不是错误");
        let parsed: Value = serde_json::from_str(&text(&result)).unwrap();
        assert_eq!(parsed["configured"], false);
        assert!(
            parsed["hints"][0]
                .as_str()
                .is_some_and(|hint| hint.contains("arch init")),
            "{parsed}"
        );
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
