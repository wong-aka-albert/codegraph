//! 纯计算 WASM 接口：内存图、查询与视图投影。
//!
//! [`VizEngine`] 接收图与可选清单 JSON，不读磁盘、不启动窗口、不依赖 Bevy；
//! 所有返回字符串都是 JSON，由 TypeScript `JSON.parse` 解码。

#![forbid(unsafe_code)]

use std::path::Path;

use codegraph_core::{
    DomainOptions, FlowOptions, Graph, GraphFile, IndexManifest, IndexStatus, NodeKind,
    QueryOptions, Relation, SymbolQuery, architecture_view, audit_overlay, butterfly_view,
    contributing_links_for_endpoints, domain_model_view, dsm_view, entry_flow_view, impact_overlay,
    resolve_target, search, symbol_context, trace_paths, treemap_view,
};
use serde::de::DeserializeOwned;
use wasm_bindgen::prelude::*;

/// 一份纯内存图的可复用查询引擎。
#[wasm_bindgen]
pub struct VizEngine {
    graph_file: GraphFile,
    graph: Graph,
    manifest: IndexManifest,
}

#[wasm_bindgen]
impl VizEngine {
    /// 加载 `graph.json` 与可选 `manifest.json`。
    #[wasm_bindgen(constructor)]
    pub fn new(graph_json: &str, manifest_json: Option<String>) -> Result<VizEngine, JsValue> {
        let graph_file: GraphFile = serde_json::from_str(graph_json).map_err(js_error)?;
        let manifest = manifest_json
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .map(serde_json::from_str)
            .transpose()
            .map_err(js_error)?
            .unwrap_or_else(|| IndexManifest::empty(Path::new(&graph_file.root), "unknown"));
        let graph = graph_file.to_graph().map_err(js_error)?;
        Ok(Self {
            graph_file,
            graph,
            manifest,
        })
    }

    /// 状态与覆盖度。
    pub fn status(&self) -> Result<String, JsValue> {
        to_json(IndexStatus::from_parts(&self.graph, Some(&self.manifest)))
    }

    /// 符号搜索。
    pub fn search(
        &self,
        query: &str,
        kind: Option<String>,
        limit: usize,
    ) -> Result<String, JsValue> {
        let kind = kind
            .as_deref()
            .filter(|kind| !kind.is_empty())
            .map(NodeKind::from_token);
        if kind == Some(NodeKind::Unknown) {
            return Err(JsValue::from_str("未知节点 kind"));
        }
        to_json(
            serde_json::json!({"hits": search(&self.graph, &SymbolQuery {
                text: query.to_string(),
                kind,
                limit: limit.clamp(1, 100),
            })}),
        )
    }

    /// 分层架构图。
    pub fn arch(&self, options_json: &str) -> Result<String, JsValue> {
        to_json(architecture_view(
            &self.graph,
            &parse_or_default(options_json)?,
        ))
    }

    /// 业务入口执行流；入口经统一 resolve 消歧。
    pub fn flow(&self, entry: Option<String>, options_json: &str) -> Result<String, JsValue> {
        let entry = entry
            .as_deref()
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(|entry| resolve_target(&self.graph, entry).map_err(js_error))
            .transpose()?;
        if let Some(entry) = &entry
            && self
                .graph
                .node(entry)
                .is_some_and(|node| !matches!(node.kind, NodeKind::Function | NodeKind::Method))
        {
            return Err(JsValue::from_str("entry 必须是函数或方法"));
        }
        let options: FlowOptions = parse_or_default(options_json)?;
        to_json(entry_flow_view(&self.graph, entry.as_ref(), &options))
    }

    /// 全局或指定作用域的领域模型。
    pub fn domain(&self, options_json: &str) -> Result<String, JsValue> {
        let options: DomainOptions = parse_or_default(options_json)?;
        to_json(domain_model_view(&self.graph, &options))
    }

    /// 跨分组 Contributing Links。
    pub fn contributing(&self, src: &str, dst: &str, limit: usize) -> Result<String, JsValue> {
        to_json(serde_json::json!({
            "src": src,
            "dst": dst,
            "links": contributing_links_for_endpoints(&self.graph, src, dst, limit.clamp(1, 500)),
        }))
    }

    /// 焦点蝴蝶流。
    pub fn butterfly(&self, target: Option<String>, options_json: &str) -> Result<String, JsValue> {
        let target = target
            .as_deref()
            .filter(|target| !target.is_empty())
            .map(|target| resolve_target(&self.graph, target).map_err(js_error))
            .transpose()?;
        to_json(butterfly_view(
            &self.graph,
            target.as_ref(),
            &parse_or_default(options_json)?,
        ))
    }

    /// 两点路径子图。
    pub fn path(
        &self,
        from: &str,
        to: &str,
        depth: usize,
        limit: usize,
        relations_json: &str,
    ) -> Result<String, JsValue> {
        let from = resolve_target(&self.graph, from).map_err(js_error)?;
        let to = resolve_target(&self.graph, to).map_err(js_error)?;
        let relations: Vec<Relation> = if relations_json.trim().is_empty() {
            vec![Relation::Calls]
        } else {
            serde_json::from_str(relations_json).map_err(js_error)?
        };
        to_json(trace_paths(
            &self.graph,
            &from,
            &to,
            &relations,
            &QueryOptions {
                depth: depth.clamp(1, 4),
                limit: limit.clamp(1, 200),
                ..QueryOptions::default()
            },
        ))
    }

    /// DSM 矩阵。
    pub fn dsm(&self, options_json: &str) -> Result<String, JsValue> {
        to_json(dsm_view(&self.graph, &parse_or_default(options_json)?))
    }

    /// 文件指标 Treemap。
    pub fn treemap(&self, options_json: &str) -> Result<String, JsValue> {
        to_json(treemap_view(
            &self.graph,
            &self.graph_file,
            &parse_or_default(options_json)?,
        ))
    }

    /// Audit Lens；纯 WASM 模式不读取源码，只返回图内覆盖与诊断事实。
    pub fn audit(&self) -> Result<String, JsValue> {
        to_json(audit_overlay(&self.graph, &self.graph_file, &self.manifest))
    }

    /// Blast Radius。
    pub fn impact(
        &self,
        targets_json: &str,
        depth: usize,
        limit: usize,
    ) -> Result<String, JsValue> {
        let targets: Vec<String> = serde_json::from_str(targets_json).map_err(js_error)?;
        let mut resolved = Vec::new();
        for target in targets {
            resolved.push(resolve_target(&self.graph, &target).map_err(js_error)?);
        }
        to_json(impact_overlay(&self.graph, &resolved, depth, limit))
    }

    /// 单个符号的三栏上下文。
    pub fn context(
        &self,
        target: &str,
        hops_in: usize,
        hops_out: usize,
        limit: usize,
    ) -> Result<String, JsValue> {
        let target = resolve_target(&self.graph, target).map_err(js_error)?;
        to_json(symbol_context(
            &self.graph,
            &target,
            hops_in,
            hops_out,
            &QueryOptions {
                depth: hops_in.max(hops_out).max(1),
                limit,
                ..QueryOptions::default()
            },
        ))
    }
}

fn parse_or_default<T: DeserializeOwned + Default>(text: &str) -> Result<T, JsValue> {
    if text.trim().is_empty() {
        Ok(T::default())
    } else {
        serde_json::from_str(text).map_err(js_error)
    }
}

fn to_json<T: serde::Serialize>(value: T) -> Result<String, JsValue> {
    serde_json::to_string(&value).map_err(js_error)
}

fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_projects_in_memory_graph() {
        let graph = Graph::new();
        let file = GraphFile::from_graph(&graph, "");
        let engine = VizEngine::new(
            &serde_json::to_string(&file).unwrap(),
            Some(serde_json::to_string(&IndexManifest::empty(Path::new(""), "none")).unwrap()),
        )
        .unwrap();
        let arch: serde_json::Value = serde_json::from_str(&engine.arch("").unwrap()).unwrap();
        assert!(arch["nodes"].is_array());
        let status: serde_json::Value = serde_json::from_str(&engine.status().unwrap()).unwrap();
        assert_eq!(status["state"], "ready");
    }

    #[test]
    fn engine_projects_flow_and_domain_without_host_services() {
        use codegraph_core::{Confidence, Edge, Node};

        let mut graph = Graph::new();
        for (id, label, kind, line) in [
            ("src/main.rs::main", "main", NodeKind::Function, 1),
            ("src/lib.rs::run", "run", NodeKind::Function, 1),
            ("src/lib.rs::Order", "Order", NodeKind::Struct, 3),
            ("src/lib.rs::Item", "Item", NodeKind::Struct, 7),
        ] {
            graph.add_node(Node {
                id: id.into(),
                label: label.into(),
                kind,
                file: id.split("::").next().unwrap_or_default().into(),
                line,
                end_line: line + 1,
                signature: Some(format!("pub {label}")),
                language: Some("rust".into()),
            });
        }
        for (src, dst, relation) in [
            ("src/main.rs::main", "src/lib.rs::run", Relation::Calls),
            ("src/lib.rs::Order", "src/lib.rs::Item", Relation::HasField),
        ] {
            graph.add_edge(Edge {
                src: src.into(),
                dst: dst.into(),
                relation,
                confidence: Confidence::Extracted,
                file: Some(src.split("::").next().unwrap_or_default().into()),
                line: 2,
            });
        }
        let file = GraphFile::from_graph(&graph, "");
        let engine = VizEngine::new(&serde_json::to_string(&file).unwrap(), None).unwrap();
        let candidates: serde_json::Value =
            serde_json::from_str(&engine.flow(None, "").unwrap()).unwrap();
        assert_eq!(candidates["candidates"][0]["label"], "main");
        let flow: serde_json::Value = serde_json::from_str(
            &engine
                .flow(Some("main".into()), "{\"max_depth\":4}")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(flow["steps"][0]["dst"], "src/lib.rs::run");
        let domain: serde_json::Value = serde_json::from_str(&engine.domain("").unwrap()).unwrap();
        assert_eq!(domain["edges"][0]["kind"], "has_field");
        assert_eq!(domain["fallback_from_references"], false);
    }
}
