//! 纯计算视图投影:架构、蝴蝶流、DSM、Treemap 与诊断叠加层。
//!
//! 本文件包含共享的 [`FilterOptions`]、[`ViewRecipe`]、[`group_of`] 与模块重导出;
//! 路径视图直接复用 [`crate::query::trace_paths`]。所有输出 Vec 都显式稳定排序,
//! 不让 `HashMap`/`HashSet` 的迭代顺序泄露到 JSON。

use serde::{Deserialize, Serialize};

use crate::graph::{Confidence, Edge, Graph, Node, Relation};

mod arch;
mod butterfly;
mod domain;
mod dsm;
mod flow;
mod overlay;
mod topology;
mod treemap;

pub use arch::{
    ArchEdge, ArchNode, ArchNodeKind, ArchOptions, ArchitectureView, architecture_view,
    contributing_links, contributing_links_for_endpoints,
};
pub use butterfly::{ButterflyOptions, ButterflyView, butterfly_view};
pub use domain::{
    DomainContainer, DomainEdge, DomainEdgeKind, DomainModelView, DomainOptions, DomainRole,
    DomainTypeNode, domain_model_view,
};
pub use dsm::{DsmCell, DsmCycleBlock, DsmGranularity, DsmItem, DsmOptions, DsmView, dsm_view};
pub use flow::{
    EntryCandidate, EntryFlowView, EntryKind, FlowEdgeKind, FlowLane, FlowLaneGranularity,
    FlowNode, FlowOptions, FlowStep, discover_entry_points, entry_flow_view,
};
pub use overlay::{
    AuditOverlay, AuditSymbol, ImpactNode, ImpactOverlay, audit_overlay, impact_overlay,
};
pub use treemap::{TreemapNode, TreemapNodeKind, TreemapOptions, TreemapView, treemap_view};

/// 视图共用的降噪与边过滤器。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilterOptions {
    /// 隐藏由路径启发式识别出的测试文件与符号。
    pub hide_tests: bool,
    /// 只保留 AST 直接抽取的边，丢弃 `INFERRED`。
    pub extracted_only: bool,
    /// 允许的依赖关系；空数组表示全部非归属关系。
    pub relations: Vec<Relation>,
}

impl Default for FilterOptions {
    fn default() -> Self {
        Self {
            hide_tests: false,
            extracted_only: false,
            relations: vec![
                Relation::Calls,
                Relation::References,
                Relation::HasField,
                Relation::Imports,
                Relation::Implements,
                Relation::Inherits,
                Relation::Uses,
            ],
        }
    }
}

impl FilterOptions {
    pub(crate) fn allows_node(&self, node: &Node) -> bool {
        !self.hide_tests || !node.is_test_heuristic()
    }

    pub(crate) fn allows_edge(&self, edge: &Edge) -> bool {
        !matches!(edge.relation, Relation::Contains | Relation::Defines)
            && (!self.extracted_only || edge.confidence == Confidence::Extracted)
            && (self.relations.is_empty() || self.relations.contains(&edge.relation))
    }
}

/// 可序列化的视图类型；配方只保存语义状态，不保存屏幕坐标。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    /// 分层架构。
    #[default]
    Architecture,
    /// 业务入口执行流。
    Flow,
    /// 全局领域类型与关系。
    Domain,
    /// 焦点蝴蝶流。
    Butterfly,
    /// 两点路径。
    Path,
    /// 依赖结构矩阵。
    Dsm,
    /// 文件指标 Treemap。
    Treemap,
}

/// 可复制到 URL 或 MCP Apps 的语义视图配方。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewRecipe {
    /// 当前视图。
    pub view: ViewKind,
    /// 蝴蝶流焦点。
    pub focus: Option<String>,
    /// 路径起终点。
    pub from: Option<String>,
    /// 路径终点。
    pub to: Option<String>,
    /// 展开的容器路径。
    pub expanded_containers: Vec<String>,
    /// 共用过滤器。
    pub filters: FilterOptions,
    /// 是否隐藏传递冗余边。
    pub reduce: bool,
    /// 是否展开跨容器文件级细线。
    pub expand_cross_edges: bool,
    /// 执行流泳道粒度。
    pub flow_granularity: FlowLaneGranularity,
    /// 执行流最大调用深度。
    pub flow_depth: usize,
    /// 是否折叠同泳道内部辅助调用。
    pub collapse_same_lane: bool,
    /// 领域模型作用域。
    pub domain_scope: Option<String>,
    /// 是否隐藏领域脚手架类型。
    pub hide_scaffolding: bool,
    /// 是否只显示类型/trait 模型。
    pub type_model_only: bool,
    /// Audit Lens 开关。
    pub audit: bool,
    /// Blast Radius 开关。
    pub impact: bool,
}

impl Default for ViewRecipe {
    fn default() -> Self {
        Self {
            view: ViewKind::Architecture,
            focus: None,
            from: None,
            to: None,
            expanded_containers: Vec::new(),
            filters: FilterOptions::default(),
            reduce: false,
            expand_cross_edges: false,
            flow_granularity: FlowLaneGranularity::Group,
            flow_depth: 5,
            collapse_same_lane: false,
            domain_scope: None,
            hide_scaffolding: true,
            type_model_only: false,
            audit: false,
            impact: false,
        }
    }
}

impl ViewRecipe {
    /// 归一化顺序，保证同一语义配方序列化一致。
    pub fn normalize(&mut self) {
        self.expanded_containers.sort();
        self.expanded_containers.dedup();
        self.filters
            .relations
            .sort_by_key(|relation| relation.as_str());
        self.filters.relations.dedup();
    }
}

/// 文件所属的稳定顶层分组。
pub fn group_of(file: &str) -> String {
    let normalized = file.replace('\\', "/");
    let path = normalized
        .strip_prefix("file:")
        .or_else(|| normalized.strip_prefix("dir:"))
        .unwrap_or(normalized.as_str());
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    match parts.as_slice() {
        ["crates", name, ..] => format!("crates/{name}"),
        ["plugins", name, ..] => format!("plugins/{name}"),
        [first, _, ..] => (*first).to_string(),
        _ => "(root)".to_string(),
    }
}

pub(crate) fn canonical_graph(graph: &Graph) -> Graph {
    let mut nodes: Vec<Node> = graph.nodes().cloned().collect();
    nodes.sort_by(|left, right| left.id.cmp(&right.id));
    let mut edges = graph.edges().to_vec();
    edges.sort_by(|left, right| {
        left.src
            .cmp(&right.src)
            .then_with(|| left.dst.cmp(&right.dst))
            .then_with(|| left.relation.as_str().cmp(right.relation.as_str()))
            .then_with(|| left.file.cmp(&right.file))
            .then_with(|| left.line.cmp(&right.line))
            .then_with(|| left.confidence.cmp(&right.confidence))
    });
    Graph::from_parts(nodes, edges)
}

pub(crate) fn label_of_group(group: &str) -> String {
    group
        .rsplit('/')
        .next()
        .filter(|label| !label.is_empty())
        .unwrap_or(group)
        .to_string()
}

#[cfg(test)]
mod tests;
