//! 分层架构视图与跨分组 Contributing Links。

use std::collections::{BTreeMap, HashSet};

use crate::ordered::{OrderedMap, OrderedSet};

use serde::{Deserialize, Serialize};

use super::topology::Topology;
use super::{FilterOptions, group_of, label_of_group};
use crate::graph::{Graph, Node, NodeKind, Relation};
use crate::query::PathEdge;

/// 架构图节点种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchNodeKind {
    /// 顶层分组/复合容器。
    Group,
    /// 展开容器中的目录。
    Directory,
    /// 展开容器中的文件。
    File,
}

/// 架构图富节点。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchNode {
    /// 视图节点 ID（`group:`/`dir:`/`file:`）。
    pub id: String,
    /// 短展示名。
    pub label: String,
    /// 分组、目录或文件的语义路径。
    pub path: String,
    /// 节点种类。
    pub kind: ArchNodeKind,
    /// ELK 复合节点父 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// 容器是否展开。
    pub expanded: bool,
    /// 包含的文件数（文件节点为 1）。
    pub file_count: usize,
    /// 分组内唯一目录数，用于展开前精确计算活跃节点预算。
    pub directory_count: usize,
    /// 包含的符号数。
    pub symbol_count: usize,
    /// 包含的真实 LOC 汇总。
    pub loc: u64,
    /// 所在 SCC 的稳定编号。
    pub scc_id: Option<usize>,
    /// 缩点 DAG 的拓扑层。
    pub topo_layer: usize,
    /// 是否属于循环分量。
    pub has_cycle: bool,
    /// 唯一入/出聚合边数。
    pub in_degree: usize,
    /// 唯一出聚合边数。
    pub out_degree: usize,
    /// 测试路径启发式标志。
    pub is_test: bool,
    /// 文件节点的源码路径。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// 聚合架构边。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchEdge {
    /// 显示起点。
    pub src: String,
    /// 显示终点。
    pub dst: String,
    /// 去重后的原始引用数。
    pub ref_count: usize,
    /// 按关系分类的计数。
    pub relation_counts: BTreeMap<String, usize>,
    /// 最多 10 条可定位的原始证据。
    pub sample_callsites: Vec<PathEdge>,
    /// 是否属于 SCC 内的环边。
    pub is_feedback_cycle: bool,
    /// 缩点 DAG 上是否可由更长路径替代。
    pub is_transitive_redundant: bool,
}

/// 架构投影选项。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchOptions {
    /// 共用过滤器。
    pub filters: FilterOptions,
    /// 按需展开的分组路径。
    pub expanded_containers: Vec<String>,
    /// 是否直接移除传递冗余边。
    pub reduce: bool,
    /// 是否把跨容器关系展开到具体文件；默认收敛到容器边界。
    pub expand_cross_edges: bool,
}

/// 分层架构视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchitectureView {
    /// 主图节点；不含孤立外围目录。
    pub nodes: Vec<ArchNode>,
    /// 聚合边。
    pub edges: Vec<ArchEdge>,
    /// 零跨组连边的目录，独立停靠展示。
    pub isolated_groups: Vec<ArchNode>,
    /// 实际展开的容器（忽略图中不存在的路径）。
    pub expanded_containers: Vec<String>,
}

/// 文件级依赖及原始证据；包导入展开后仍保留最初那条 import。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DependencyLink {
    pub(crate) src_file: String,
    pub(crate) dst_file: String,
    pub(crate) evidence: PathEdge,
}

#[derive(Default)]
struct EdgeAccumulator {
    seen: HashSet<PathEdge>,
    ref_count: usize,
    relation_counts: OrderedMap<String, usize>,
    samples: Vec<PathEdge>,
}

impl EdgeAccumulator {
    fn add(&mut self, evidence: PathEdge) {
        if !self.seen.insert(evidence.clone()) {
            return;
        }
        self.ref_count += 1;
        *self
            .relation_counts
            .entry(evidence.relation.as_str().to_string())
            .or_default() += 1;
        self.samples.push(evidence);
    }
}

/// 投影分层架构图；包导入先展开，再分别计算分组与展开文件的缩点拓扑。
pub fn architecture_view(graph: &Graph, options: &ArchOptions) -> ArchitectureView {
    let links = dependency_links(graph, &options.filters);
    let symbol_counts = symbol_counts(graph, &options.filters);
    let mut files_by_group: OrderedMap<String, Vec<Node>> = OrderedMap::new();
    for node in graph
        .nodes()
        .filter(|node| node.kind == NodeKind::File && options.filters.allows_node(node))
    {
        files_by_group
            .entry(group_of(&node.file))
            .or_default()
            .push(node.clone());
    }
    for files in files_by_group.values_mut() {
        files.sort_by(|left, right| left.id.cmp(&right.id));
    }

    let mut group_adjacency: OrderedMap<String, OrderedSet<String>> = files_by_group
        .keys()
        .map(|group| (group.clone(), OrderedSet::new()))
        .collect();
    for link in &links {
        let src = group_of(&link.src_file);
        let dst = group_of(&link.dst_file);
        if src != dst {
            group_adjacency.entry(src.clone()).or_default().insert(dst);
        }
    }
    let group_topology = Topology::build(&group_adjacency);
    let mut connected: OrderedSet<String> = group_adjacency
        .iter()
        .filter(|(_, targets)| !targets.is_empty())
        .map(|(group, _)| group.clone())
        .collect();
    for targets in group_adjacency.values() {
        connected.extend(targets.iter().cloned());
    }

    let mut expanded: Vec<String> = options
        .expanded_containers
        .iter()
        .filter(|group| files_by_group.contains_key(*group) && connected.contains(*group))
        .cloned()
        .collect();
    expanded.sort();
    expanded.dedup();
    let expanded_set: OrderedSet<String> = expanded.iter().cloned().collect();
    let expanded_topology: OrderedMap<String, Topology> = expanded
        .iter()
        .map(|group| {
            let mut adjacency: OrderedMap<String, OrderedSet<String>> = files_by_group
                .get(group)
                .into_iter()
                .flatten()
                .map(|file| (file.id.clone(), OrderedSet::new()))
                .collect();
            for link in links.iter().filter(|link| {
                group_of(&link.src_file) == *group && group_of(&link.dst_file) == *group
            }) {
                if is_pure_module_declaration(link) {
                    continue;
                }
                adjacency
                    .entry(format!("file:{}", link.src_file))
                    .or_default()
                    .insert(format!("file:{}", link.dst_file));
            }
            (group.clone(), Topology::build(&adjacency))
        })
        .collect();

    let mut projected: OrderedMap<(String, String), EdgeAccumulator> = OrderedMap::new();
    for link in links {
        let (src, dst) = display_pair(
            &link.src_file,
            &link.dst_file,
            &expanded_set,
            options.expand_cross_edges,
        );
        if src == dst {
            continue;
        }
        projected.entry((src, dst)).or_default().add(link.evidence);
    }

    let mut edges = Vec::new();
    for ((src, dst), mut accumulator) in projected {
        let src_file = src.strip_prefix("file:");
        let dst_file = dst.strip_prefix("file:");
        let src_group = src
            .strip_prefix("group:")
            .map(str::to_string)
            .or_else(|| src_file.map(group_of))
            .unwrap_or_default();
        let dst_group = dst
            .strip_prefix("group:")
            .map(str::to_string)
            .or_else(|| dst_file.map(group_of))
            .unwrap_or_default();
        let internal_topology = (src_group == dst_group)
            .then(|| expanded_topology.get(&src_group))
            .flatten();
        let (cycle, redundant) = if let (Some(topology), Some(src_file), Some(dst_file)) =
            (internal_topology, src_file, dst_file)
        {
            (
                topology.is_feedback_cycle(&src, &dst),
                topology.is_transitive_redundant(
                    &format!("file:{src_file}"),
                    &format!("file:{dst_file}"),
                ),
            )
        } else {
            (
                group_topology.is_feedback_cycle(&src_group, &dst_group),
                group_topology.is_transitive_redundant(&src_group, &dst_group),
            )
        };
        if options.reduce && redundant {
            continue;
        }
        accumulator.samples.sort_by(compare_evidence);
        accumulator.samples.dedup();
        accumulator.samples.truncate(10);
        edges.push(ArchEdge {
            src,
            dst,
            ref_count: accumulator.ref_count,
            relation_counts: accumulator.relation_counts.into_iter().collect(),
            sample_callsites: accumulator.samples,
            is_feedback_cycle: cycle,
            is_transitive_redundant: redundant,
        });
    }

    let mut nodes = Vec::new();
    let mut isolated_groups = Vec::new();
    for (group, files) in &files_by_group {
        let mut node = group_node(group, files, &symbol_counts, &group_topology);
        let is_expanded = expanded_set.contains(group) && connected.contains(group);
        node.expanded = is_expanded;
        if !connected.contains(group) {
            isolated_groups.push(node);
            continue;
        }
        nodes.push(node);
        if is_expanded {
            append_expanded_nodes(
                &mut nodes,
                group,
                files,
                &symbol_counts,
                expanded_topology.get(group),
                &group_topology,
            );
        }
    }
    nodes.sort_by(|left, right| {
        left.topo_layer
            .cmp(&right.topo_layer)
            .then_with(|| left.kind.cmp(&right.kind))
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.id.cmp(&right.id))
    });
    isolated_groups.sort_by(|left, right| left.path.cmp(&right.path));

    let mut indegree: OrderedMap<&str, usize> = OrderedMap::new();
    let mut outdegree: OrderedMap<&str, usize> = OrderedMap::new();
    for edge in &edges {
        *outdegree.entry(edge.src.as_str()).or_default() += 1;
        *indegree.entry(edge.dst.as_str()).or_default() += 1;
    }
    for node in &mut nodes {
        node.in_degree = indegree.get(node.id.as_str()).copied().unwrap_or(0);
        node.out_degree = outdegree.get(node.id.as_str()).copied().unwrap_or(0);
    }

    ArchitectureView {
        nodes,
        edges,
        isolated_groups,
        expanded_containers: expanded,
    }
}

/// 查询两个分组之间精确的原始参与边，包含调用文件与行号。
pub fn contributing_links(
    graph: &Graph,
    src_group: &str,
    dst_group: &str,
    limit: usize,
) -> Vec<PathEdge> {
    contributing_filtered(graph, src_group, dst_group, None, None, limit)
}

/// 查询两个显示端点之间的证据；文件端点不会被扩大成整个分组。
pub fn contributing_links_for_endpoints(
    graph: &Graph,
    src: &str,
    dst: &str,
    limit: usize,
) -> Vec<PathEdge> {
    let (src_group, src_file) = endpoint_filter(src);
    let (dst_group, dst_file) = endpoint_filter(dst);
    contributing_filtered(graph, &src_group, &dst_group, src_file, dst_file, limit)
}

fn endpoint_filter(endpoint: &str) -> (String, Option<&str>) {
    if let Some(group) = endpoint.strip_prefix("group:") {
        (group.to_string(), None)
    } else if let Some(file) = endpoint.strip_prefix("file:") {
        (group_of(file), Some(file))
    } else {
        (endpoint.to_string(), None)
    }
}

fn contributing_filtered(
    graph: &Graph,
    src_group: &str,
    dst_group: &str,
    src_file: Option<&str>,
    dst_file: Option<&str>,
    limit: usize,
) -> Vec<PathEdge> {
    let mut links: Vec<PathEdge> = dependency_links(graph, &FilterOptions::default())
        .into_iter()
        .filter(|link| {
            group_of(&link.src_file) == src_group
                && group_of(&link.dst_file) == dst_group
                && src_file.is_none_or(|file| link.src_file == file)
                && dst_file.is_none_or(|file| link.dst_file == file)
        })
        .map(|link| link.evidence)
        .collect();
    links.sort_by(compare_evidence);
    links.dedup();
    links.truncate(limit.clamp(1, 500));
    links
}

fn display_pair(
    src_file: &str,
    dst_file: &str,
    expanded: &OrderedSet<String>,
    expand_cross: bool,
) -> (String, String) {
    let src_group = group_of(src_file);
    let dst_group = group_of(dst_file);
    let src_expanded = expanded.contains(&src_group);
    let dst_expanded = expanded.contains(&dst_group);
    let file_level = if src_group == dst_group {
        src_expanded
    } else {
        expand_cross || (src_expanded && dst_expanded)
    };
    let src = if file_level && src_expanded {
        format!("file:{src_file}")
    } else {
        format!("group:{src_group}")
    };
    let dst = if file_level && dst_expanded {
        format!("file:{dst_file}")
    } else {
        format!("group:{dst_group}")
    };
    (src, dst)
}

fn is_pure_module_declaration(link: &DependencyLink) -> bool {
    if link.evidence.relation != Relation::Imports {
        return false;
    }
    let Some((parent_dir, entry)) = link.src_file.rsplit_once('/') else {
        return false;
    };
    if !matches!(entry, "mod.rs" | "lib.rs" | "main.rs") {
        return false;
    }
    let Some(relative) = link
        .dst_file
        .strip_prefix(parent_dir)
        .and_then(|rest| rest.strip_prefix('/'))
    else {
        return false;
    };
    let direct_file = !relative.contains('/') && relative.ends_with(".rs");
    let direct_module = relative
        .strip_suffix("/mod.rs")
        .is_some_and(|child| !child.is_empty() && !child.contains('/'));
    direct_file || direct_module
}

fn relative_in_group<'a>(group: &str, file: &'a str) -> &'a str {
    file.strip_prefix(group)
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(file)
}

fn projected_relative<'a>(group: &str, file: &'a str) -> &'a str {
    let relative = relative_in_group(group, file);
    relative.strip_prefix("src/").unwrap_or(relative)
}

fn directory_count(group: &str, files: &[Node]) -> usize {
    let mut directories = OrderedSet::new();
    for file in files {
        let relative = projected_relative(group, &file.file);
        let Some((parent, _)) = relative.rsplit_once('/') else {
            continue;
        };
        let mut path = String::new();
        for part in parent.split('/').filter(|part| !part.is_empty()) {
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(part);
            directories.insert(path.clone());
        }
    }
    directories.len()
}

fn group_node(
    group: &str,
    files: &[Node],
    symbol_counts: &OrderedMap<String, usize>,
    topology: &Topology,
) -> ArchNode {
    ArchNode {
        id: format!("group:{group}"),
        label: label_of_group(group),
        path: group.to_string(),
        kind: ArchNodeKind::Group,
        parent: None,
        expanded: false,
        file_count: files.len(),
        directory_count: directory_count(group, files),
        symbol_count: files
            .iter()
            .map(|file| symbol_counts.get(&file.file).copied().unwrap_or(0))
            .sum(),
        loc: files.iter().map(|file| u64::from(file.end_line)).sum(),
        scc_id: topology.component(group),
        topo_layer: topology.layer(group),
        has_cycle: topology.has_cycle(group),
        in_degree: 0,
        out_degree: 0,
        is_test: !files.is_empty() && files.iter().all(|file| file.is_test_heuristic()),
        file: None,
    }
}

fn append_expanded_nodes(
    nodes: &mut Vec<ArchNode>,
    group: &str,
    files: &[Node],
    symbol_counts: &OrderedMap<String, usize>,
    file_topology: Option<&Topology>,
    group_topology: &Topology,
) {
    let group_id = format!("group:{group}");
    let mut directories: OrderedMap<String, ArchNode> = OrderedMap::new();
    for file in files {
        let relative = projected_relative(group, &file.file);
        let directory_parts: Vec<&str> = relative
            .rsplit_once('/')
            .map(|(directory, _)| {
                directory
                    .split('/')
                    .filter(|part| !part.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let mut parent = group_id.clone();
        let mut current_path = if group == "(root)" {
            String::new()
        } else {
            group.to_string()
        };
        let mut ancestors = Vec::new();
        for part in directory_parts {
            current_path = if current_path.is_empty() {
                part.to_string()
            } else {
                format!("{current_path}/{part}")
            };
            let id = format!("dir:{current_path}");
            ancestors.push(current_path.clone());
            directories
                .entry(current_path.clone())
                .or_insert_with(|| ArchNode {
                    id: id.clone(),
                    label: part.to_string(),
                    path: current_path.clone(),
                    kind: ArchNodeKind::Directory,
                    parent: Some(parent.clone()),
                    expanded: true,
                    file_count: 0,
                    directory_count: 0,
                    symbol_count: 0,
                    loc: 0,
                    scc_id: None,
                    topo_layer: group_topology.layer(group),
                    has_cycle: false,
                    in_degree: 0,
                    out_degree: 0,
                    is_test: false,
                    file: None,
                });
            parent = id;
        }
        let symbols = symbol_counts.get(&file.file).copied().unwrap_or(0);
        let loc = u64::from(file.end_line);
        for ancestor in ancestors {
            if let Some(directory) = directories.get_mut(&ancestor) {
                directory.file_count += 1;
                directory.symbol_count += symbols;
                directory.loc += loc;
                directory.is_test |= file.is_test_heuristic();
            }
        }
        let topology = file_topology.unwrap_or(group_topology);
        let topology_id = if file_topology.is_some() {
            file.id.as_str()
        } else {
            group
        };
        nodes.push(ArchNode {
            id: file.id.clone(),
            label: file.label.clone(),
            path: file.file.clone(),
            kind: ArchNodeKind::File,
            parent: Some(parent),
            expanded: false,
            file_count: 1,
            directory_count: 0,
            symbol_count: symbols,
            loc,
            scc_id: topology.component(topology_id),
            topo_layer: topology.layer(topology_id),
            has_cycle: topology.has_cycle(topology_id),
            in_degree: 0,
            out_degree: 0,
            is_test: file.is_test_heuristic(),
            file: Some(file.file.clone()),
        });
    }
    nodes.extend(directories.into_values());
}

pub(crate) fn symbol_counts(graph: &Graph, filters: &FilterOptions) -> OrderedMap<String, usize> {
    let mut counts = OrderedMap::new();
    for node in graph.nodes().filter(|node| {
        node.kind != NodeKind::File && !node.file.is_empty() && filters.allows_node(node)
    }) {
        *counts.entry(node.file.clone()).or_insert(0) += 1;
    }
    counts
}

/// 展开 `dir:<path>` 包节点为目录内文件，其它符号映射到其定义文件。
pub(crate) fn dependency_links(graph: &Graph, filters: &FilterOptions) -> Vec<DependencyLink> {
    let files: OrderedMap<String, &Node> = graph
        .nodes()
        .filter(|node| node.kind == NodeKind::File && filters.allows_node(node))
        .map(|node| (node.id.clone(), node))
        .collect();
    let mut package_files: OrderedMap<String, Vec<String>> = OrderedMap::new();
    for edge in graph.edges().iter().filter(|edge| {
        edge.relation == crate::graph::Relation::Contains && edge.src.starts_with("dir:")
    }) {
        if files.contains_key(&edge.dst) {
            package_files
                .entry(edge.src.clone())
                .or_default()
                .push(edge.dst.clone());
        }
    }
    for contained in package_files.values_mut() {
        contained.sort();
        contained.dedup();
    }

    let mut links = Vec::new();
    for edge in graph
        .edges()
        .iter()
        .filter(|edge| filters.allows_edge(edge))
    {
        let (Some(src_node), Some(dst_node)) = (graph.node(&edge.src), graph.node(&edge.dst))
        else {
            continue;
        };
        if !filters.allows_node(src_node) || !filters.allows_node(dst_node) {
            continue;
        }
        let sources = owner_files(src_node, &files, &package_files);
        let targets = owner_files(dst_node, &files, &package_files);
        for src_file in &sources {
            for dst_file in &targets {
                if src_file == dst_file {
                    continue;
                }
                links.push(DependencyLink {
                    src_file: src_file.clone(),
                    dst_file: dst_file.clone(),
                    evidence: PathEdge::from_edge(edge),
                });
            }
        }
    }
    links.sort_by(|left, right| {
        left.src_file
            .cmp(&right.src_file)
            .then_with(|| left.dst_file.cmp(&right.dst_file))
            .then_with(|| compare_evidence(&left.evidence, &right.evidence))
    });
    links
}

fn owner_files(
    node: &Node,
    files: &OrderedMap<String, &Node>,
    package_files: &OrderedMap<String, Vec<String>>,
) -> Vec<String> {
    if node.id.starts_with("dir:") {
        return package_files
            .get(&node.id)
            .into_iter()
            .flatten()
            .filter_map(|id| files.get(id).map(|file| file.file.clone()))
            .collect();
    }
    if let Some(file) = files.get(&node.id) {
        return vec![file.file.clone()];
    }
    let id = format!("file:{}", node.file);
    files
        .get(&id)
        .map(|file| vec![file.file.clone()])
        .unwrap_or_default()
}

pub(crate) fn compare_evidence(left: &PathEdge, right: &PathEdge) -> std::cmp::Ordering {
    left.src
        .cmp(&right.src)
        .then_with(|| left.dst.cmp(&right.dst))
        .then_with(|| left.relation.as_str().cmp(right.relation.as_str()))
        .then_with(|| left.file.cmp(&right.file))
        .then_with(|| left.line.cmp(&right.line))
        .then_with(|| left.confidence.cmp(&right.confidence))
}
