//! Bridge 路由、查询参数、静态资源和源码路径边界。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use codegraph_core::{
    ArchOptions, ButterflyOptions, DomainOptions, DsmGranularity, DsmOptions, FilterOptions,
    FlowLaneGranularity, FlowOptions, IndexStatus, NodeKind, QueryOptions, Relation, SymbolQuery,
    TreemapOptions, architecture_view, audit_overlay, butterfly_view,
    contributing_links_for_endpoints, detect_stale, display_path, domain_model_view, dsm_view,
    entry_flow_view, impact_overlay, resolve_target, search, trace_paths, treemap_view,
};
use serde::Serialize;
use serde_json::{Value, json};

use crate::Bridge;

/// 单次 `/api/source` 请求最多返回的行数。
const MAX_SOURCE_WINDOW_LINES: usize = 2_000;

/// 已完成内容协商的 HTTP 响应。
pub struct ApiResponse {
    /// HTTP 状态码。
    pub status: u16,
    /// MIME 类型。
    pub content_type: String,
    /// 响应体。
    pub body: Vec<u8>,
}

impl ApiResponse {
    pub(crate) fn json<T: Serialize>(status: u16, value: T) -> Self {
        match serde_json::to_vec(&value) {
            Ok(body) => Self {
                status,
                content_type: "application/json; charset=utf-8".into(),
                body,
            },
            Err(error) => Self {
                status: 500,
                content_type: "application/json; charset=utf-8".into(),
                body: format!("{{\"error\":\"{error}\"}}").into_bytes(),
            },
        }
    }

    fn bytes(status: u16, content_type: String, body: Vec<u8>) -> Self {
        Self {
            status,
            content_type,
            body,
        }
    }
}

struct ApiError {
    status: u16,
    message: String,
}

impl ApiError {
    fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    fn response(self) -> ApiResponse {
        ApiResponse::json(
            self.status,
            json!({"error": {"status": self.status, "message": self.message}}),
        )
    }
}

#[derive(Default)]
struct Query(BTreeMap<String, Vec<String>>);

impl Query {
    fn parse(raw: &str) -> Result<Self, ApiError> {
        let mut values = BTreeMap::new();
        for pair in raw.split('&').filter(|pair| !pair.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let key = percent_decode(key)?;
            let value = percent_decode(value)?;
            values.entry(key).or_insert_with(Vec::new).push(value);
        }
        Ok(Self(values))
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .get(key)
            .and_then(|values| values.last())
            .map(String::as_str)
    }

    fn required(&self, key: &str) -> Result<&str, ApiError> {
        self.get(key)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| ApiError::new(400, format!("缺少参数 {key}")))
    }

    fn usize(&self, key: &str, default: usize) -> Result<usize, ApiError> {
        self.get(key)
            .filter(|value| !value.is_empty())
            .map(|value| {
                value
                    .parse::<usize>()
                    .map_err(|_| ApiError::new(400, format!("{key} 必须是非负整数")))
            })
            .unwrap_or(Ok(default))
    }

    fn flag(&self, key: &str) -> bool {
        self.get(key)
            .is_some_and(|value| matches!(value, "1" | "true" | "yes" | "on"))
    }

    fn flag_or(&self, key: &str, default: bool) -> bool {
        self.get(key).map_or(default, |_| self.flag(key))
    }

    fn relations(&self, default: Vec<Relation>) -> Vec<Relation> {
        let Some(raw) = self.get("relations") else {
            return default;
        };
        let relations: Vec<Relation> = raw
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(Relation::from_token)
            .collect();
        if relations.is_empty() {
            default
        } else {
            relations
        }
    }
}

impl Bridge {
    /// 处理一个原始 HTTP 请求；网络适配层只负责转发，不含查询逻辑。
    pub(crate) fn handle(&self, method: &str, target: &str, body: &str) -> ApiResponse {
        if target.starts_with("/api/") {
            return match self.api(method, target, body) {
                Ok(response) => response,
                Err(error) => error.response(),
            };
        }
        if method != "GET" {
            return ApiError::new(405, "静态资源只支持 GET").response();
        }
        match self.static_resource(target) {
            Ok(response) => response,
            Err(error) => error.response(),
        }
    }

    fn api(&self, method: &str, target: &str, body: &str) -> Result<ApiResponse, ApiError> {
        let (path, raw_query) = target.split_once('?').unwrap_or((target, ""));
        let query = Query::parse(raw_query)?;
        match (method, path) {
            ("GET", "/api/status") => {
                let mut status = IndexStatus::from_parts(&self.graph, Some(&self.manifest));
                status.root = display_path(&self.root);
                status.stale = detect_stale(
                    &self.root,
                    &codegraph_core::IndexOptions::default(),
                    &self.manifest,
                )
                .ok();
                Ok(ApiResponse::json(200, status))
            }
            ("GET", "/api/search") => {
                let kind = query
                    .get("kind")
                    .filter(|kind| !kind.is_empty())
                    .map(NodeKind::from_token);
                if kind == Some(NodeKind::Unknown) {
                    return Err(ApiError::new(400, "未知节点 kind"));
                }
                let hits = search(
                    &self.graph,
                    &SymbolQuery {
                        text: query.required("q")?.to_string(),
                        kind,
                        limit: query.usize("limit", 20)?.clamp(1, 100),
                    },
                );
                Ok(ApiResponse::json(200, json!({"hits": hits})))
            }
            ("GET", "/api/view/arch") => {
                let expanded_containers = query
                    .get("expanded")
                    .into_iter()
                    .flat_map(|value| value.split(','))
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .collect();
                let view = architecture_view(
                    &self.graph,
                    &ArchOptions {
                        filters: filters(&query, FilterOptions::default()),
                        expanded_containers,
                        reduce: query.flag("reduce"),
                        expand_cross_edges: query.flag("expand_cross"),
                    },
                );
                Ok(ApiResponse::json(200, view))
            }
            ("GET", "/api/view/flow") => {
                let entry = query
                    .get("entry")
                    .map(str::trim)
                    .filter(|entry| !entry.is_empty())
                    .map(|entry| self.resolve(entry))
                    .transpose()?;
                if let Some(entry) = &entry
                    && self.graph.node(entry).is_some_and(|node| {
                        !matches!(node.kind, NodeKind::Function | NodeKind::Method)
                    })
                {
                    return Err(ApiError::new(400, "entry 必须是函数或方法"));
                }
                let granularity = match query.get("granularity").unwrap_or("group") {
                    "group" => FlowLaneGranularity::Group,
                    "file" => FlowLaneGranularity::File,
                    _ => return Err(ApiError::new(400, "granularity 仅支持 group/file")),
                };
                let defaults = FilterOptions {
                    hide_tests: true,
                    relations: vec![Relation::Calls],
                    ..FilterOptions::default()
                };
                let view = entry_flow_view(
                    &self.graph,
                    entry.as_ref(),
                    &FlowOptions {
                        filters: filters(&query, defaults),
                        lane_granularity: granularity,
                        max_depth: query.usize("max_depth", 5)?,
                        max_steps: query.usize("max_steps", 120)?,
                        max_nodes: query.usize("max_nodes", 80)?,
                        max_visited: query.usize("max_visited", 5_000)?,
                        collapse_same_lane: query.flag("collapse_same_lane"),
                        collapse_fanout_over: query.usize("collapse_fanout_over", 25)?,
                    },
                );
                Ok(ApiResponse::json(200, view))
            }
            ("GET", "/api/view/domain") => {
                let defaults = FilterOptions {
                    hide_tests: true,
                    ..FilterOptions::default()
                };
                let view = domain_model_view(
                    &self.graph,
                    &DomainOptions {
                        filters: filters(&query, defaults),
                        scope: query
                            .get("scope")
                            .map(str::trim)
                            .filter(|scope| !scope.is_empty())
                            .map(str::to_string),
                        limit: query.usize("limit", 80)?,
                        hide_isolated: query.flag_or("hide_isolated", true),
                        hide_scaffolding: query.flag_or("hide_scaffolding", true),
                        include_signature_refs: query.flag("include_signature_refs"),
                    },
                );
                Ok(ApiResponse::json(200, view))
            }
            ("GET", "/api/view/contributing") => {
                let src = query.required("src")?;
                let dst = query.required("dst")?;
                let links = contributing_links_for_endpoints(
                    &self.graph,
                    src,
                    dst,
                    query.usize("limit", 100)?.clamp(1, 500),
                );
                Ok(ApiResponse::json(
                    200,
                    json!({"src": src, "dst": dst, "links": links}),
                ))
            }
            ("GET", "/api/view/butterfly") => {
                let target = query
                    .get("target")
                    .filter(|target| !target.is_empty())
                    .map(|target| self.resolve(target))
                    .transpose()?;
                let defaults = FilterOptions {
                    relations: vec![Relation::Calls],
                    ..FilterOptions::default()
                };
                let view = butterfly_view(
                    &self.graph,
                    target.as_ref(),
                    &ButterflyOptions {
                        filters: filters(&query, defaults),
                        hops_in: query.usize("hops_in", 1)?.min(3),
                        hops_out: query.usize("hops_out", 1)?.min(3),
                        limit: query.usize("limit", 50)?.clamp(1, 500),
                        type_model_only: query.flag("type_only"),
                        ..ButterflyOptions::default()
                    },
                );
                Ok(ApiResponse::json(200, view))
            }
            ("GET", "/api/view/path") => {
                let from = self.resolve(query.required("from")?)?;
                let to = self.resolve(query.required("to")?)?;
                let view = trace_paths(
                    &self.graph,
                    &from,
                    &to,
                    &query.relations(vec![Relation::Calls]),
                    &QueryOptions {
                        depth: query.usize("depth", 4)?.clamp(1, 4),
                        limit: query.usize("limit", 50)?.clamp(1, 200),
                        ..QueryOptions::default()
                    },
                );
                Ok(ApiResponse::json(200, view))
            }
            ("GET", "/api/view/dsm") => {
                let granularity = match query.get("granularity").unwrap_or("group") {
                    "group" => DsmGranularity::Group,
                    "file" => DsmGranularity::File,
                    _ => return Err(ApiError::new(400, "granularity 仅支持 group/file")),
                };
                let view = dsm_view(
                    &self.graph,
                    &DsmOptions {
                        filters: filters(&query, FilterOptions::default()),
                        granularity,
                        limit: query.usize("limit", 1_000)?.clamp(1, 2_000),
                    },
                );
                Ok(ApiResponse::json(200, view))
            }
            ("GET", "/api/view/treemap") => {
                let view = treemap_view(
                    &self.graph,
                    &self.graph_file,
                    &TreemapOptions {
                        filters: filters(&query, FilterOptions::default()),
                        ..TreemapOptions::default()
                    },
                );
                Ok(ApiResponse::json(200, view))
            }
            ("GET", "/api/overlay/audit") => Ok(ApiResponse::json(
                200,
                audit_overlay(&self.graph, &self.graph_file, &self.manifest),
            )),
            ("POST", "/api/overlay/impact") => {
                let value: Value = serde_json::from_str(body)
                    .map_err(|error| ApiError::new(400, format!("JSON 无效: {error}")))?;
                let values = value
                    .get("targets")
                    .and_then(Value::as_array)
                    .ok_or_else(|| ApiError::new(400, "缺少 targets 字符串数组"))?;
                let mut targets = Vec::new();
                for value in values {
                    let target = value
                        .as_str()
                        .ok_or_else(|| ApiError::new(400, "targets 必须是字符串数组"))?;
                    match self.resolve(target) {
                        Ok(target) => targets.push(target),
                        // git diff 常含未纳入索引的文件；这些文件没有图内波及面。
                        Err(_) if target.starts_with("file:") => continue,
                        Err(error) => return Err(error),
                    }
                }
                let depth = value
                    .get("depth")
                    .and_then(Value::as_u64)
                    .map(|value| value as usize)
                    .unwrap_or(3);
                let limit = value
                    .get("limit")
                    .and_then(Value::as_u64)
                    .map(|value| value as usize)
                    .unwrap_or(50);
                Ok(ApiResponse::json(
                    200,
                    impact_overlay(&self.graph, &targets, depth, limit),
                ))
            }
            ("GET", "/api/git-diff") => Ok(ApiResponse::json(200, self.git_diff())),
            ("GET", "/api/source") => self.source(&query),
            _ => Err(ApiError::new(404, "未知 API 或方法")),
        }
    }

    fn resolve(&self, value: &str) -> Result<String, ApiError> {
        resolve_target(&self.graph, value).map_err(|error| ApiError::new(400, error.to_string()))
    }

    fn source(&self, query: &Query) -> Result<ApiResponse, ApiError> {
        let file = query.required("file")?.replace('\\', "/");
        let relative = safe_relative(&file)?;
        let candidate = self.root.join(&relative);
        let canonical = fs::canonicalize(&candidate).map_err(|error| {
            let status = if error.kind() == std::io::ErrorKind::NotFound {
                404
            } else {
                400
            };
            ApiError::new(status, format!("源码路径无效: {error}"))
        })?;
        if !canonical.starts_with(&self.root) || !canonical.is_file() {
            return Err(ApiError::new(403, "源码路径逃逸工作区或不是文件"));
        }
        let bytes = fs::read(&canonical)
            .map_err(|error| ApiError::new(400, format!("源码读取失败: {error}")))?;
        let text = String::from_utf8_lossy(&bytes);
        let all_lines: Vec<&str> = text.lines().collect();
        let start = query.usize("start", 1)?.max(1);
        let default_end = start.saturating_add(MAX_SOURCE_WINDOW_LINES - 1);
        let requested_end = query.usize("end", default_end)?;
        if requested_end < start {
            return Err(ApiError::new(400, "end 不能小于 start"));
        }
        let end = requested_end.min(default_end);
        let first_index = start.saturating_sub(1).min(all_lines.len());
        let end_index = end.min(all_lines.len()).max(first_index);
        let lines: Vec<Value> = all_lines[first_index..end_index]
            .iter()
            .enumerate()
            .map(|(index, text)| json!({"number": first_index + index + 1, "text": text}))
            .collect();
        let actual_end = if lines.is_empty() {
            first_index
        } else {
            first_index + lines.len()
        };
        let joined = all_lines[first_index..end_index].join("\n");
        Ok(ApiResponse::json(
            200,
            json!({
                "file": relative.to_string_lossy().replace('\\', "/"),
                "start": start,
                "end": actual_end,
                "total_lines": all_lines.len(),
                "truncated": actual_end < all_lines.len(),
                "lines": lines,
                "text": joined,
            }),
        ))
    }

    fn git_diff(&self) -> Value {
        let output = Command::new("git")
            .arg("-C")
            .arg(display_path(&self.root))
            .args(["diff", "--name-only", "-z"])
            .output();
        let Ok(output) = output else {
            return json!({"files": [], "available": false});
        };
        if !output.status.success() {
            return json!({"files": [], "available": false});
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut files: Vec<String> = text
            .split('\0')
            .filter(|file| !file.is_empty())
            .map(|file| file.replace('\\', "/"))
            .collect();
        files.sort();
        files.dedup();
        json!({"files": files, "available": true})
    }

    fn static_resource(&self, target: &str) -> Result<ApiResponse, ApiError> {
        let Some(root) = &self.static_dir else {
            return Ok(ApiResponse::bytes(
                200,
                "text/html; charset=utf-8".into(),
                br#"<!doctype html><meta charset="utf-8"><title>codegraph</title><main><h1>codegraph Bridge</h1><p>API ready. Build web/ or pass --dev-ui.</p></main>"#.to_vec(),
            ));
        };
        let raw_path = target.split_once('?').map_or(target, |(path, _)| path);
        let decoded = percent_decode(raw_path)?;
        let trimmed = decoded.trim_start_matches('/');
        let requested = if trimmed.is_empty() {
            "index.html"
        } else {
            trimmed
        };
        let relative = safe_relative(requested)?;
        let mut path = root.join(&relative);
        if !path.is_file() && path.extension().is_none() {
            path = root.join("index.html");
        }
        let canonical =
            fs::canonicalize(&path).map_err(|_| ApiError::new(404, "静态资源不存在"))?;
        if !canonical.starts_with(root) || !canonical.is_file() {
            return Err(ApiError::new(403, "静态资源路径逃逸"));
        }
        let body = fs::read(&canonical)
            .map_err(|error| ApiError::new(500, format!("静态资源读取失败: {error}")))?;
        Ok(ApiResponse::bytes(200, mime(&canonical).to_string(), body))
    }
}

fn filters(query: &Query, mut defaults: FilterOptions) -> FilterOptions {
    if query.get("hide_tests").is_some() {
        defaults.hide_tests = query.flag("hide_tests");
    }
    if query.get("extracted_only").is_some() {
        defaults.extracted_only = query.flag("extracted_only");
    }
    defaults.relations = query.relations(defaults.relations);
    defaults
}

fn safe_relative(file: &str) -> Result<PathBuf, ApiError> {
    if file.is_empty()
        || file.starts_with('/')
        || Path::new(file).is_absolute()
        || file.as_bytes().get(1) == Some(&b':')
    {
        return Err(ApiError::new(403, "路径必须是工作区内的相对路径"));
    }
    let mut relative = PathBuf::new();
    for component in Path::new(file).components() {
        match component {
            Component::Normal(part) => relative.push(part),
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => {
                return Err(ApiError::new(403, "路径包含逃逸或绝对前缀"));
            }
        }
    }
    Ok(relative)
}

fn percent_decode(value: &str) -> Result<String, ApiError> {
    let bytes = value.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                output.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = |byte| (byte as char).to_digit(16);
                let Some(high) = hex(bytes[index + 1]) else {
                    return Err(ApiError::new(400, "URL 百分号编码无效"));
                };
                let Some(low) = hex(bytes[index + 2]) else {
                    return Err(ApiError::new(400, "URL 百分号编码无效"));
                };
                output.push(((high << 4) | low) as u8);
                index += 3;
            }
            b'%' => return Err(ApiError::new(400, "URL 百分号编码无效")),
            byte => {
                output.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(output).map_err(|_| ApiError::new(400, "URL 编码不是 UTF-8"))
}

fn mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
    {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "wasm" => "application/wasm",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};

    use codegraph_core::{
        Confidence, Edge, Graph, GraphFile, IndexManifest, LanguageCoverage, Node, NodeKind,
        Relation, UnresolvedRef,
    };
    use tempfile::TempDir;

    use super::*;

    fn fixture() -> (TempDir, Bridge) {
        let dir = tempfile::tempdir().unwrap();
        let main = "crates/a/src/main.rs";
        let lib = "crates/b/src/lib.rs";
        fs::create_dir_all(dir.path().join("crates/a/src")).unwrap();
        fs::create_dir_all(dir.path().join("crates/b/src")).unwrap();
        let mut main_source = "fn main() {\n    run();\n}\n".to_string();
        for index in 0..2050 {
            main_source.push_str(&format!("// line {index}\n"));
        }
        fs::write(dir.path().join(main), main_source).unwrap();
        fs::write(dir.path().join(lib), "pub fn run() {}\n").unwrap();

        let mut graph = Graph::new();
        graph.add_node(Node::file_with_meta(main, 2053, Some("rust")));
        graph.add_node(Node::file_with_meta(lib, 1, Some("rust")));
        for (id, label, file, line) in [
            ("crates/a/src/main.rs::main", "main", main, 1),
            ("crates/b/src/lib.rs::run", "run", lib, 1),
        ] {
            graph.add_node(Node {
                id: id.into(),
                label: label.into(),
                kind: NodeKind::Function,
                file: file.into(),
                line,
                end_line: line + 1,
                signature: Some(format!("fn {label}()")),
                language: Some("rust".into()),
            });
            graph.add_edge(Edge {
                src: format!("file:{file}"),
                dst: id.into(),
                relation: Relation::Contains,
                confidence: Confidence::Extracted,
                file: Some(file.into()),
                line,
            });
        }
        graph.add_edge(Edge {
            src: "crates/a/src/main.rs::main".into(),
            dst: "crates/b/src/lib.rs::run".into(),
            relation: Relation::Calls,
            confidence: Confidence::Extracted,
            file: Some(main.into()),
            line: 2,
        });
        for (name, line) in [("Order", 3), ("Item", 7)] {
            graph.add_node(Node {
                id: format!("{lib}::{name}"),
                label: name.into(),
                kind: NodeKind::Struct,
                file: lib.into(),
                line,
                end_line: line + 2,
                signature: Some(format!("pub struct {name}")),
                language: Some("rust".into()),
            });
        }
        graph.add_edge(Edge {
            src: format!("{lib}::Order"),
            dst: format!("{lib}::Item"),
            relation: Relation::HasField,
            confidence: Confidence::Extracted,
            file: Some(lib.into()),
            line: 4,
        });
        let unresolved = UnresolvedRef {
            src: "crates/a/src/main.rs::main".into(),
            relation: Relation::Calls,
            name: "missing".into(),
            qualifier: String::new(),
            file: main.into(),
            line: 3,
        };
        let root = fs::canonicalize(dir.path()).unwrap();
        let graph_file = GraphFile::from_parts(&graph, &display_path(&root), vec![unresolved]);
        let mut manifest = IndexManifest::new(&root, "rust");
        manifest.coverage.insert(
            "rust".into(),
            LanguageCoverage {
                files: 2,
                extracted: 2,
            },
        );
        manifest.coverage.insert(
            "ruby".into(),
            LanguageCoverage {
                files: 1,
                extracted: 0,
            },
        );
        let bridge = Bridge::from_parts(graph_file, manifest, None).unwrap();
        (dir, bridge)
    }

    fn decode_chunked(mut raw: &str) -> String {
        let mut out = String::new();
        loop {
            let (size_line, rest) = raw.split_once("\r\n").expect("chunk size 行");
            let hex_size = size_line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(hex_size, 16).expect("合法十六进制 chunk 长度");
            if size == 0 {
                break;
            }
            let (chunk, after_chunk) = rest.split_at(size);
            out.push_str(chunk);
            raw = after_chunk.strip_prefix("\r\n").expect("chunk 结尾 CRLF");
        }
        out
    }

    fn request(address: SocketAddr, method: &str, path: &str, body: &str) -> (u16, Value) {
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        stream.flush().unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let (head, raw_body) = raw.split_once("\r\n\r\n").expect("HTTP 响应分节");
        let status = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|status| status.parse().ok())
            .expect("HTTP 状态");
        let is_chunked = head.lines().any(|line| {
            line.split_once(':').is_some_and(|(k, v)| {
                k.trim().eq_ignore_ascii_case("transfer-encoding")
                    && v.to_ascii_lowercase().contains("chunked")
            })
        });
        let decoded = if is_chunked {
            decode_chunked(raw_body)
        } else {
            raw_body.to_string()
        };
        (status, serde_json::from_str(&decoded).expect("JSON 响应"))
    }

    #[test]
    fn all_fourteen_endpoints_serve_real_graph_data() {
        let (_dir, bridge) = fixture();
        let server = bridge.spawn(0).unwrap();
        let address = server.local_addr();
        let requests = [
            ("GET", "/api/status", ""),
            ("GET", "/api/search?q=run&limit=10", ""),
            ("GET", "/api/view/arch?expanded=&reduce=false", ""),
            (
                "GET",
                "/api/view/contributing?src=crates/a&dst=crates/b&limit=10",
                "",
            ),
            (
                "GET",
                "/api/view/butterfly?target=main&hops_in=0&hops_out=1",
                "",
            ),
            (
                "GET",
                "/api/view/path?from=main&to=run&depth=2&limit=10",
                "",
            ),
            ("GET", "/api/view/dsm?hide_tests=false", ""),
            ("GET", "/api/view/treemap", ""),
            ("GET", "/api/overlay/audit", ""),
            (
                "POST",
                "/api/overlay/impact",
                "{\"targets\":[\"run\",\"file:unindexed.txt\"],\"depth\":2,\"limit\":20}",
            ),
            ("GET", "/api/git-diff", ""),
            (
                "GET",
                "/api/source?file=crates/a/src/main.rs&start=1&end=3000",
                "",
            ),
            ("GET", "/api/view/flow?granularity=group", ""),
            ("GET", "/api/view/domain?scope=crates/b&hide_isolated=1", ""),
        ];
        let mut responses = Vec::new();
        for (method, path, body) in requests {
            let (status, value) = request(address, method, path, body);
            assert_eq!(status, 200, "{method} {path}: {value}");
            responses.push(value);
        }
        let (status, unindexed) = request(
            address,
            "POST",
            "/api/overlay/impact",
            "{\"targets\":[\"file:unindexed.txt\"],\"depth\":2,\"limit\":20}",
        );
        assert_eq!(status, 200);
        assert_eq!(unindexed["nodes"].as_array().map(Vec::len), Some(0));
        assert_eq!(responses[0]["state"], "ready");
        assert!(responses[0]["coverage"]["rust"].is_object());
        assert_eq!(responses[1]["hits"][0]["label"], "run");
        assert!(
            responses[2]["nodes"]
                .as_array()
                .is_some_and(|nodes| !nodes.is_empty())
        );
        assert_eq!(responses[3]["links"][0]["line"], 2);
        assert!(
            responses[4]["nodes"]
                .as_array()
                .is_some_and(|nodes| !nodes.is_empty())
        );
        assert_eq!(responses[5]["reachable"], true);
        assert_eq!(responses[5]["edges"][0]["file"], "crates/a/src/main.rs");
        assert!(!responses[6]["items"].as_array().unwrap().is_empty());
        assert!(!responses[7]["roots"].as_array().unwrap().is_empty());
        assert_eq!(responses[8]["coverage"]["ruby"]["extracted"], 0);
        assert!(!responses[9]["nodes"].as_array().unwrap().is_empty());
        assert_eq!(responses[10]["available"], false);
        assert_eq!(responses[11]["lines"].as_array().unwrap().len(), 2000);
        assert_eq!(responses[11]["truncated"], true);
        assert_eq!(responses[12]["candidates"][0]["label"], "main");
        assert_eq!(responses[12]["entry"], Value::Null);
        assert_eq!(responses[13]["fallback_from_references"], false);
        assert_eq!(responses[13]["edges"][0]["kind"], "has_field");

        let (flow_status, flow) = request(
            address,
            "GET",
            "/api/view/flow?entry=main&granularity=file&max_depth=4",
            "",
        );
        assert_eq!(flow_status, 200);
        assert_eq!(flow["entry"]["label"], "main");
        assert_eq!(flow["steps"][0]["line"], 2);
        assert_eq!(flow["steps"][0]["cross_lane"], true);

        let (tail_status, tail) = request(
            address,
            "GET",
            "/api/source?file=crates/a/src/main.rs&start=2001&end=3000",
            "",
        );
        assert_eq!(tail_status, 200);
        assert_eq!(tail["lines"].as_array().unwrap().len(), 53);
        assert_eq!(tail["truncated"], false);
        assert_eq!(tail["total_lines"], 2053);
    }

    #[test]
    fn source_rejects_traversal_absolute_and_external_symlink() {
        let (_dir, bridge) = fixture();
        let root = bridge.root().to_path_buf();
        let server = bridge.spawn(0).unwrap();
        let address = server.local_addr();
        for path in [
            "/api/source?file=../../Windows/win.ini",
            "/api/source?file=%2Fetc%2Fpasswd",
            "/api/source?file=C:%2FWindows%2Fwin.ini",
        ] {
            let (status, _) = request(address, "GET", path, "");
            assert!(matches!(status, 400 | 403), "{path} 返回 {status}");
        }

        let outside = tempfile::tempdir().unwrap();
        let outside_file = outside.path().join("secret.rs");
        fs::write(&outside_file, "fn secret() {}\n").unwrap();
        let link = root.join("crates/a/src/link.rs");
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&outside_file, &link);
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&outside_file, &link);
        if linked.is_ok() {
            let (status, _) = request(address, "GET", "/api/source?file=crates/a/src/link.rs", "");
            assert_eq!(status, 403);
        }
    }
}
