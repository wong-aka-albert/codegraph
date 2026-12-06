//! `codegraph-core`:宿主无关的代码图引擎。
//!
//! 本文件包含:
//! - 模块导出与公共类型重导出;
//! - 引擎版本常量与错误约定;
//! - 依赖方向声明:本 crate 不依赖 MCP、CLI、异步运行时或任何宿主产品。
//!
//! 边界:
//! - 图模型与查询是纯数据操作,不做终端输出;
//! - 文件发现、索引落盘只在 [`index`]/[`store`] 内发生;
//! - 解析器通过 [`extract::Extractor`] 注入,核心不绑定具体语言实现;
//! - 跨文件名字解析只在 [`link`] 里发生(唯一才落边,多义丢弃)。

#![forbid(unsafe_code)]

pub mod audit;
pub mod error;
pub mod extract;
pub mod graph;
#[cfg(feature = "fs")]
pub mod index;
pub mod link;
pub mod manifest;
pub mod query;
pub mod store;
pub mod view;

#[cfg(feature = "fs")]
pub use audit::audit;
pub use audit::{AuditCounts, AuditIssue, AuditOptions, AuditReport, EdgeEvidence};
pub use error::{CodeGraphError, Result};
pub use extract::{
    Extractor, ExtractorRegistry, FileFragment, Language, SourceFile, UnresolvedRef,
};
pub use graph::{Confidence, Edge, Graph, GraphStats, Node, NodeId, NodeKind, Relation};
#[cfg(feature = "fs")]
pub use index::{
    CancelToken, IndexCache, IndexOptions, IndexResult, ScanOutcome, build_index,
    build_index_cached, detect_stale, scan_files,
};
pub use link::{LinkStats, Linker, link_into};
pub use manifest::{
    EXTRACTOR_VERSION, FileStamp, IndexManifest, IndexState, IndexStats, IndexStatus,
    LanguageCoverage, LinkSummary, StaleReport,
};
pub use query::{
    CallSite, CodeMap, CodeMapEntry, CodeMapGroup, ContextNode, ContextSide, CycleGroup,
    DEFAULT_IMPACT_RELATIONS, Impact, ImpactFile, PathEdge, PathSubgraph, QueryOptions,
    ResolveError, SymbolContext, SymbolHit, SymbolQuery, callees, callers, code_map, impact,
    impact_many, import_cycles, resolve_target, search, symbol_context, trace_paths,
};
pub use store::{GraphFile, SCHEMA_VERSION, display_path};
pub use view::{
    ArchEdge, ArchNode, ArchNodeKind, ArchOptions, ArchitectureView, AuditOverlay, AuditSymbol,
    ButterflyOptions, ButterflyView, DomainContainer, DomainEdge, DomainEdgeKind, DomainModelView,
    DomainOptions, DomainRole, DomainTypeNode, DsmCell, DsmCycleBlock, DsmGranularity, DsmItem,
    DsmOptions, DsmView, EntryCandidate, EntryFlowView, EntryKind, FilterOptions, FlowEdgeKind,
    FlowLane, FlowLaneGranularity, FlowNode, FlowOptions, FlowStep, ImpactNode, ImpactOverlay,
    TreemapNode, TreemapNodeKind, TreemapOptions, TreemapView, ViewKind, ViewRecipe,
    architecture_view, audit_overlay, butterfly_view, contributing_links,
    contributing_links_for_endpoints, discover_entry_points, domain_model_view, dsm_view,
    entry_flow_view, group_of, impact_overlay, treemap_view,
};
