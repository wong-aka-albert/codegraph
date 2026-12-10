//! 代码库指标 Treemap 的路径树、单子目录压缩与文件度量聚合。

use std::collections::HashSet;

use crate::ordered::OrderedMap;

use serde::{Deserialize, Serialize};

use super::arch::{dependency_links, symbol_counts};
use super::{FilterOptions, group_of};
use crate::graph::{Graph, NodeKind};
use crate::query::PathEdge;
use crate::store::GraphFile;

/// Treemap 节点种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreemapNodeKind {
    /// 目录（可能已压缩多层单链）。
    Directory,
    /// 文件叶子。
    File,
}

/// Treemap 树节点；目录指标为所有后代的和。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreemapNode {
    /// 稳定视图 ID。
    pub id: String,
    /// 展示标签（压缩目录可含 `/`）。
    pub label: String,
    /// 完整相对路径。
    pub path: String,
    /// 目录或文件。
    pub kind: TreemapNodeKind,
    /// 子节点，按路径排序。
    pub children: Vec<TreemapNode>,
    /// 真实 LOC。
    pub loc: u64,
    /// 符号数。
    pub symbol_count: usize,
    /// 跨顶层分组的引用耦合数。
    pub cross_coupling: usize,
    /// 未解析引用数。
    pub unresolved_count: usize,
    /// 没有非归属边的符号数。
    pub isolated_symbol_count: usize,
    /// 文件叶子的源码路径。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// Treemap 投影选项。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TreemapOptions {
    /// 文件、符号与边过滤器。
    pub filters: FilterOptions,
    /// 最大文件叶子数。
    pub max_files: usize,
}

impl Default for TreemapOptions {
    fn default() -> Self {
        Self {
            filters: FilterOptions::default(),
            max_files: 20_000,
        }
    }
}

/// Canvas Treemap 的输入森林。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreemapView {
    /// 顶层节点。
    pub roots: Vec<TreemapNode>,
    /// 本次包含的文件数。
    pub total_files: usize,
    /// 总 LOC。
    pub total_loc: u64,
    /// 是否达到文件预算。
    pub truncated: bool,
}

#[derive(Default, Clone, Copy)]
struct FileMetrics {
    loc: u64,
    symbols: usize,
    coupling: usize,
    unresolved: usize,
    isolated: usize,
}

struct MutableNode {
    label: String,
    path: String,
    file: Option<FileMetrics>,
    children: OrderedMap<String, MutableNode>,
}

impl MutableNode {
    fn new(label: String, path: String) -> Self {
        Self {
            label,
            path,
            file: None,
            children: OrderedMap::new(),
        }
    }
}

/// 计算文件指标树；不执行布局，不依赖 Canvas 或图形库。
pub fn treemap_view(
    graph: &Graph,
    graph_file: &GraphFile,
    options: &TreemapOptions,
) -> TreemapView {
    let mut files: Vec<_> = graph
        .nodes()
        .filter(|node| node.kind == NodeKind::File && options.filters.allows_node(node))
        .collect();
    files.sort_by(|left, right| left.file.cmp(&right.file));
    let limit = options.max_files.clamp(1, 20_000);
    let truncated = files.len() > limit;
    files.truncate(limit);
    let selected: HashSet<&str> = files.iter().map(|node| node.file.as_str()).collect();
    let symbols = symbol_counts(graph, &options.filters);
    let coupling = cross_coupling(graph, options);
    let mut unresolved = OrderedMap::new();
    // 盲区口径用 `dropped`(链接输出:没连上的),不是 `unresolved`(输入:含已解析)。
    for reference in &graph_file.dropped {
        if selected.contains(reference.file.as_str()) {
            *unresolved.entry(reference.file.clone()).or_insert(0) += 1;
        }
    }
    let isolated = isolated_symbols(graph, options, &selected);

    let mut root = MutableNode::new(String::new(), String::new());
    for file in &files {
        let metrics = FileMetrics {
            loc: u64::from(file.end_line),
            symbols: symbols.get(&file.file).copied().unwrap_or(0),
            coupling: coupling.get(&file.file).copied().unwrap_or(0),
            unresolved: unresolved.get(&file.file).copied().unwrap_or(0),
            isolated: isolated.get(&file.file).copied().unwrap_or(0),
        };
        let mut current = &mut root;
        let mut path = String::new();
        for part in file.file.split('/').filter(|part| !part.is_empty()) {
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(part);
            current = current
                .children
                .entry(part.to_string())
                .or_insert_with(|| MutableNode::new(part.to_string(), path.clone()));
        }
        if file.file.is_empty() {
            root.file = Some(metrics);
        } else {
            current.file = Some(metrics);
        }
    }
    let mut roots: Vec<TreemapNode> = root.children.into_values().map(freeze_node).collect();
    roots.sort_by(|left, right| left.path.cmp(&right.path));
    TreemapView {
        roots,
        total_files: files.len(),
        total_loc: files.iter().map(|file| u64::from(file.end_line)).sum(),
        truncated,
    }
}

fn cross_coupling(graph: &Graph, options: &TreemapOptions) -> OrderedMap<String, usize> {
    let mut counts = OrderedMap::new();
    let mut seen: HashSet<(String, String, PathEdge)> = HashSet::new();
    for link in dependency_links(graph, &options.filters) {
        if group_of(&link.src_file) == group_of(&link.dst_file)
            || !seen.insert((
                link.src_file.clone(),
                link.dst_file.clone(),
                link.evidence.clone(),
            ))
        {
            continue;
        }
        *counts.entry(link.src_file).or_insert(0) += 1;
        *counts.entry(link.dst_file).or_insert(0) += 1;
    }
    counts
}

fn isolated_symbols(
    graph: &Graph,
    options: &TreemapOptions,
    selected: &HashSet<&str>,
) -> OrderedMap<String, usize> {
    let linked: HashSet<&str> = graph
        .edges()
        .iter()
        .filter(|edge| options.filters.allows_edge(edge))
        .flat_map(|edge| [edge.src.as_str(), edge.dst.as_str()])
        .collect();
    let mut counts = OrderedMap::new();
    for node in graph.nodes().filter(|node| {
        node.kind != NodeKind::File
            && selected.contains(node.file.as_str())
            && options.filters.allows_node(node)
            && !linked.contains(node.id.as_str())
    }) {
        *counts.entry(node.file.clone()).or_insert(0) += 1;
    }
    counts
}

fn freeze_node(mut node: MutableNode) -> TreemapNode {
    // 只压缩 directory → directory 单链，保留文件叶子自己的身份与点击目标。
    while node.file.is_none() && node.children.len() == 1 {
        let Some((_, child)) = node.children.pop_first() else {
            break;
        };
        if child.file.is_some() {
            node.children.insert(child.label.clone(), child);
            break;
        }
        node.label = if node.label.is_empty() {
            child.label
        } else {
            format!("{}/{}", node.label, child.label)
        };
        node.path = child.path;
        node.children = child.children;
    }
    let own = node.file.unwrap_or_default();
    let mut children: Vec<TreemapNode> = node.children.into_values().map(freeze_node).collect();
    children.sort_by(|left, right| left.path.cmp(&right.path));
    let (kind, file, id) = if node.file.is_some() {
        (
            TreemapNodeKind::File,
            Some(node.path.clone()),
            format!("file:{}", node.path),
        )
    } else {
        (
            TreemapNodeKind::Directory,
            None,
            format!("dir:{}", node.path),
        )
    };
    let mut result = TreemapNode {
        id,
        label: node.label,
        path: node.path,
        kind,
        children,
        loc: own.loc,
        symbol_count: own.symbols,
        cross_coupling: own.coupling,
        unresolved_count: own.unresolved,
        isolated_symbol_count: own.isolated,
        file,
    };
    for child in &result.children {
        result.loc += child.loc;
        result.symbol_count += child.symbol_count;
        result.cross_coupling += child.cross_coupling;
        result.unresolved_count += child.unresolved_count;
        result.isolated_symbol_count += child.isolated_symbol_count;
    }
    result
}
