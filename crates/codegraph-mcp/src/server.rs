//! MCP stdio server:NDJSON JSON-RPC 2.0 循环。
//!
//! 本文件包含:
//! - [`McpServer`] —持有一个 [`GraphService`],处理 `initialize`/`ping`/
//!   `tools/list`/`tools/call`;
//! - [`McpServer::run_stdio`] —从 stdin 逐行读请求、向 stdout 写响应;
//! - [`McpServer::handle_value`] —纯函数式的单请求处理,便于单测。
//!
//! 边界:stdout 只写协议帧;所有诊断/日志走 stderr。工具执行失败用
//! `result.isError=true` 表达,协议错误才用 JSON-RPC `error`。

use std::io::{BufRead, Write};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::protocol;
use crate::resources;
use crate::service::GraphService;
use crate::tools;

/// 单行请求上限(防止异常客户端让 server 无限吃内存)。
const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

/// 一个 MCP server 实例。
pub struct McpServer {
    service: Arc<GraphService>,
}

impl McpServer {
    /// 绑定图服务。
    pub fn new(service: Arc<GraphService>) -> Self {
        Self { service }
    }

    /// 图服务(测试/宿主嵌入用)。
    pub fn service(&self) -> &Arc<GraphService> {
        &self.service
    }

    /// 处理一条 JSON-RPC 请求;通知返回 `None`。
    pub fn handle_value(&self, request: &Value) -> Option<Value> {
        let id = request.get("id").cloned();
        let Some(method) = request.get("method").and_then(Value::as_str) else {
            return Some(protocol::error(
                id.unwrap_or(Value::Null),
                -32600,
                "缺少 method",
            ));
        };
        // JSON-RPC 通知没有 id,不需要响应。
        let id = id?;
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "initialize" => Some(protocol::success(id, protocol::initialize_result())),
            "ping" => Some(protocol::success(id, json!({}))),
            "resources/list" => Some(protocol::success(id, resources::list())),
            "resources/read" => {
                let uri = params
                    .get("uri")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                match resources::read(uri) {
                    Some(resource) => Some(protocol::success(id, resource)),
                    None => Some(protocol::error(id, -32602, format!("未知资源 URI: {uri}"))),
                }
            }
            "tools/list" => Some(protocol::success(
                id,
                json!({ "tools": tools::definitions() }),
            )),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let arguments = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let result = match tools::call(&self.service, name, &arguments) {
                    Ok(result) => result,
                    Err(error) => protocol::text_result(error.to_string(), true),
                };
                Some(protocol::success(id, result))
            }
            _ => Some(protocol::error(id, -32601, format!("未知方法: {method}"))),
        }
    }

    /// 跑 stdio 循环;EOF 正常返回。
    pub fn run_stdio(&self) -> std::io::Result<()> {
        let stdin = std::io::stdin();
        let mut reader = std::io::BufReader::new(stdin.lock());
        let stdout = std::io::stdout();
        let mut writer = stdout.lock();
        let mut line = String::new();
        loop {
            line.clear();
            let read = reader.read_line(&mut line)?;
            if read == 0 {
                break;
            }
            if line.len() > MAX_LINE_BYTES {
                let response = protocol::error(Value::Null, -32600, "请求超过单行 8 MiB 上限");
                write_response(&mut writer, &response)?;
                continue;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let request: Value = match serde_json::from_str(trimmed) {
                Ok(request) => request,
                Err(error) => {
                    let response =
                        protocol::error(Value::Null, -32700, format!("JSON 解析失败: {error}"));
                    write_response(&mut writer, &response)?;
                    continue;
                }
            };
            if let Some(response) = self.handle_value(&request) {
                write_response(&mut writer, &response)?;
            }
        }
        Ok(())
    }
}

fn write_response(writer: &mut impl Write, response: &Value) -> std::io::Result<()> {
    serde_json::to_writer(&mut *writer, response).map_err(std::io::Error::other)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use codegraph_core::{Confidence, Edge, Graph, Node, NodeKind, Relation};

    fn server() -> McpServer {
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
        graph.add_edge(Edge {
            src: "src/lib.rs::main".into(),
            dst: "src/lib.rs::run".into(),
            relation: Relation::Calls,
            confidence: Confidence::Extracted,
            file: Some("src/lib.rs".into()),
            line: 2,
        });
        McpServer::new(Arc::new(GraphService::from_graph(graph, "/repo")))
    }

    #[test]
    fn initializes_and_lists_tools() {
        let server = server();
        let initialize = server
            .handle_value(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"}))
            .unwrap();
        assert_eq!(
            initialize["result"]["protocolVersion"],
            protocol::PROTOCOL_VERSION
        );
        let list = server
            .handle_value(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))
            .unwrap();
        assert!(list["result"]["tools"].as_array().unwrap().len() >= 5);
    }

    #[test]
    fn lists_and_reads_offline_micro_view_resource() {
        let server = server();
        let list = server
            .handle_value(&json!({"jsonrpc":"2.0","id":20,"method":"resources/list"}))
            .unwrap();
        assert_eq!(
            list["result"]["resources"][0]["uri"],
            resources::MICRO_VIEW_URI
        );
        let read = server
            .handle_value(&json!({
                "jsonrpc":"2.0","id":21,"method":"resources/read",
                "params":{"uri":resources::MICRO_VIEW_URI}
            }))
            .unwrap();
        assert_eq!(
            read["result"]["contents"][0]["mimeType"],
            resources::MICRO_VIEW_MIME
        );
        assert!(
            read["result"]["contents"][0]["text"]
                .as_str()
                .is_some_and(|html| html.contains("ui/initialize"))
        );
        let missing = server
            .handle_value(&json!({
                "jsonrpc":"2.0","id":22,"method":"resources/read","params":{"uri":"ui://missing"}
            }))
            .unwrap();
        assert_eq!(missing["error"]["code"], -32602);
    }

    #[test]
    fn calls_tool_and_wraps_errors() {
        let server = server();
        let response = server
            .handle_value(&json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "find_symbol", "arguments": { "query": "run" } }
            }))
            .unwrap();
        assert_eq!(response["result"]["isError"], false);

        let missing = server
            .handle_value(&json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "find_symbol", "arguments": {} }
            }))
            .unwrap();
        assert_eq!(missing["result"]["isError"], true);
    }

    #[test]
    fn notifications_have_no_response() {
        let server = server();
        assert!(
            server
                .handle_value(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
                .is_none()
        );
    }

    #[test]
    fn unknown_method_is_protocol_error() {
        let server = server();
        let response = server
            .handle_value(&json!({"jsonrpc": "2.0", "id": 5, "method": "nope"}))
            .unwrap();
        assert_eq!(response["error"]["code"], -32601);
    }
}
