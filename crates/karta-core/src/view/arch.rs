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
    /// 展开该容器一层时新增的直接子节点数（直接子目录数 + 直属文件数）；文件节点为 0。
    pub direct_child_count: usize,
    /// 把该节点当作目录作用域时使用的**真实**目录前缀；文件节点为空串。
    ///
    /// `path` 是投影后的逻辑路径（顶层分组会省略 `src/` 源码根，以便 `expanded_containers`
    /// 与 URL 保持稳定），而 `ArchOptions::scope` / `DsmOptions::scope` 认的是磁盘上的真实
    /// 目录前缀。两者必须分开回传，否则点「进入此目录」会得到一个空视图。
    pub scope_path: String,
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
    /// 按需展开的容器路径（分组或目录）。
    pub expanded_containers: Vec<String>,
    /// 是否直接移除传递冗余边。
    pub reduce: bool,
    /// 是否把跨容器关系展开到具体文件；默认收敛到容器边界。
    pub expand_cross_edges: bool,
    /// 可选作用域目录前缀（如 `"src"` 或 `"src/api"`）；给出时只投影该目录内部并以其下一级子目录为顶层节点。
    pub scope: Option<String>,
}

/// 分层架构视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchitectureView {
    /// 主图节点；不含孤立外围目录。
    pub nodes: Vec<ArchNode>,
    /// 聚合边。
    pub edges: Vec<ArchEdge>,
    /// 既无跨组边也无内部依赖边的目录，独立停靠展示。
    pub isolated_groups: Vec<ArchNode>,
    /// 实际展开的容器（忽略图中不存在的路径）。
    pub expanded_containers: Vec<String>,
    /// 回显归一化后的作用域前缀（无作用域时省略）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// 文件级依赖及原始证据；包导入展开后仍保留最初那条 import。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DependencyLink {
    pub(crate) src_file: String,
    pub(crate) dst_file: String,
    pub(crate) evidence: PathEdge,
}

/// 文件在视图中的落位：顶层容器与目录链。
struct Placement {
    /// 顶层容器路径；`None` 表示作用域直属文件。
    container: Option<String>,
    /// 从容器根到直属父目录的目录链（`dir:` 节点的完整路径）。
    chain: Vec<String>,
}

/// 单个目录容器的汇总统计与直接子项。
#[derive(Default)]
struct DirEntry {
    /// 父级：容器路径或上级目录路径（逻辑路径）。
    parent: String,
    /// 该目录的真实磁盘前缀（逻辑路径可能省略了 `src/` 源码根）。
    real_path: String,
    /// 目录链上的层数（容器直属目录为 1）。
    depth: usize,
    /// 直接子目录路径。
    child_dirs: OrderedSet<String>,
    /// 直属文件路径。
    files: OrderedSet<String>,
    file_count: usize,
    symbol_count: usize,
    loc: u64,
    is_test: bool,
}

/// 一个顶层容器的目录模型。
#[derive(Default)]
struct TreeModel {
    dirs: OrderedMap<String, DirEntry>,
    /// 容器直属子目录。
    root_dirs: OrderedSet<String>,
    /// 容器直属文件路径。
    root_files: OrderedSet<String>,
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

/// 归一化目录作用域：修剪空白、`\\` 转 `/`、去掉首尾 `/`；空串或 `"."` 视为无作用域。
pub(crate) fn normalize_scope(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim().replace('\\', "/");
    let trimmed = raw.trim_matches('/');
    if trimmed.is_empty() || trimmed == "." {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// 文件是否落在指定目录作用域内；`scope == None` 时全部命中。
pub(crate) fn file_in_scope(file: &str, scope: Option<&str>) -> bool {
    match scope {
        None => true,
        Some(prefix) => {
            file == prefix
                || file
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('/'))
        }
    }
}

/// 文件所属的顶层容器；`None` 表示作用域直属文件（直接产出顶层文件节点）。
fn container_for_file(file: &str, scope: Option<&str>) -> Option<String> {
    let Some(scope) = scope else {
        return Some(group_of(file));
    };
    let relative = relative_in_group(scope, file);
    relative
        .split_once('/')
        .map(|(segment, _)| format!("{scope}/{segment}"))
}

/// 投影分层架构图：统一逐级一层展开，支持目录作用域与 `dir:` 端点证据。
pub fn architecture_view(graph: &Graph, options: &ArchOptions) -> ArchitectureView {
    let scope = normalize_scope(options.scope.as_deref());
    let scope_ref = scope.as_deref();
    let links: Vec<DependencyLink> = dependency_links(graph, &options.filters)
        .into_iter()
        .filter(|link| {
            file_in_scope(&link.src_file, scope_ref) && file_in_scope(&link.dst_file, scope_ref)
        })
        .collect();
    let symbol_counts = symbol_counts(graph, &options.filters);

    let mut files_by_container: OrderedMap<String, Vec<Node>> = OrderedMap::new();
    let mut direct_files: Vec<Node> = Vec::new();
    for node in graph
        .nodes()
        .filter(|node| node.kind == NodeKind::File && options.filters.allows_node(node))
    {
        if !file_in_scope(&node.file, scope_ref) {
            continue;
        }
        match container_for_file(&node.file, scope_ref) {
            Some(container) => files_by_container
                .entry(container)
                .or_default()
                .push(node.clone()),
            None => direct_files.push(node.clone()),
        }
    }
    for files in files_by_container.values_mut() {
        files.sort_by(|left, right| left.id.cmp(&right.id));
    }
    direct_files.sort_by(|left, right| left.id.cmp(&right.id));

    let mut trees: OrderedMap<String, TreeModel> = OrderedMap::new();
    let mut placements: OrderedMap<String, Placement> = OrderedMap::new();
    for (container, files) in &files_by_container {
        let (model, chains) = build_tree(container, files, &symbol_counts, scope.is_some());
        for (file, chain) in chains {
            placements.insert(
                file,
                Placement {
                    container: Some(container.clone()),
                    chain,
                },
            );
        }
        trees.insert(container.clone(), model);
    }
    for file in &direct_files {
        placements.insert(
            file.file.clone(),
            Placement {
                container: None,
                chain: Vec::new(),
            },
        );
    }

    let mut root_adjacency: OrderedMap<String, OrderedSet<String>> = files_by_container
        .keys()
        .map(|container| (format!("group:{container}"), OrderedSet::new()))
        .chain(
            direct_files
                .iter()
                .map(|file| (file.id.clone(), OrderedSet::new())),
        )
        .collect();
    // 只和自己内部有依赖的容器也算联网：单 crate 仓库（全部代码都在 `src/` 下）
    // 若按「零外部连边」判定就会整仓进 isolated_groups，首屏只剩一块空白。
    let mut internal: OrderedSet<String> = OrderedSet::new();
    for link in &links {
        let (Some(src), Some(dst)) = (
            placements.get(&link.src_file),
            placements.get(&link.dst_file),
        ) else {
            continue;
        };
        let src_root = root_endpoint(&link.src_file, src);
        let dst_root = root_endpoint(&link.dst_file, dst);
        if src_root == dst_root {
            internal.insert(src_root);
        } else {
            root_adjacency.entry(src_root).or_default().insert(dst_root);
        }
    }
    let root_topology = Topology::build(&root_adjacency);
    let mut connected: OrderedSet<String> = root_adjacency
        .iter()
        .filter(|(_, targets)| !targets.is_empty())
        .map(|(root, _)| root.clone())
        .collect();
    for targets in root_adjacency.values() {
        connected.extend(targets.iter().cloned());
    }
    connected.extend(internal);

    let expanded_set: OrderedSet<String> = options
        .expanded_containers
        .iter()
        .filter_map(|raw| normalize_scope(Some(raw)))
        .collect();

    let mut nodes: Vec<ArchNode> = Vec::new();
    let mut isolated_groups: Vec<ArchNode> = Vec::new();
    let mut actually_expanded: Vec<String> = Vec::new();
    for (container, files) in &files_by_container {
        let Some(model) = trees.get(container) else {
            continue;
        };
        let root = format!("group:{container}");
        let mut node = container_node(container, files, &symbol_counts, model);
        if !connected.contains(&root) {
            node.expanded = false;
            isolated_groups.push(node);
            continue;
        }
        node.expanded = expanded_set.contains(container);
        let is_expanded = node.expanded;
        nodes.push(node);
        if is_expanded {
            actually_expanded.push(container.clone());
            emit_children(
                &mut nodes,
                &mut actually_expanded,
                container,
                &root,
                model,
                files,
                &expanded_set,
                &symbol_counts,
            );
        }
    }
    actually_expanded.sort();
    actually_expanded.dedup();
    for file in &direct_files {
        nodes.push(file_node(file, None, &symbol_counts));
    }

    let mut topology_adjacency: OrderedMap<String, OrderedSet<String>> = nodes
        .iter()
        .chain(isolated_groups.iter())
        .map(|node| (node.id.clone(), OrderedSet::new()))
        .collect();
    let mut projected: OrderedMap<(String, String), EdgeAccumulator> = OrderedMap::new();
    for link in &links {
        let (Some(src), Some(dst)) = (
            placements.get(&link.src_file),
            placements.get(&link.dst_file),
        ) else {
            continue;
        };
        let src_root = root_endpoint(&link.src_file, src);
        let dst_root = root_endpoint(&link.dst_file, dst);
        let file_level = src_root == dst_root
            || options.expand_cross_edges
            || (container_expanded(src, &expanded_set) && container_expanded(dst, &expanded_set));
        let (src_endpoint, dst_endpoint) = if file_level {
            (
                visible_endpoint(&link.src_file, src, &expanded_set),
                visible_endpoint(&link.dst_file, dst, &expanded_set),
            )
        } else {
            (src_root, dst_root)
        };
        if src_endpoint == dst_endpoint {
            continue;
        }
        // 纯 `mod x;` 声明不参与拓扑，否则 Rust 模块树会自己成环。
        if !is_pure_module_declaration(link) {
            topology_adjacency
                .entry(src_endpoint.clone())
                .or_default()
                .insert(dst_endpoint.clone());
        }
        projected
            .entry((src_endpoint, dst_endpoint))
            .or_default()
            .add(link.evidence.clone());
    }

    let topology = Topology::build(&topology_adjacency);
    let mut edges = Vec::new();
    for ((src, dst), mut accumulator) in projected {
        let cycle = topology.is_feedback_cycle(&src, &dst);
        let redundant = topology.is_transitive_redundant(&src, &dst);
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

    for node in nodes.iter_mut().chain(isolated_groups.iter_mut()) {
        let has_topology_edge = topology_adjacency
            .get(&node.id)
            .is_some_and(|targets| !targets.is_empty())
            || topology_adjacency
                .values()
                .any(|targets| targets.contains(&node.id));
        let source = if node.kind == ArchNodeKind::Group && node.expanded && !has_topology_edge {
            &root_topology
        } else {
            &topology
        };
        node.scc_id = source.component(&node.id);
        node.topo_layer = source.layer(&node.id);
        node.has_cycle = source.has_cycle(&node.id);
    }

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

    nodes.sort_by(|left, right| {
        left.topo_layer
            .cmp(&right.topo_layer)
            .then_with(|| left.kind.cmp(&right.kind))
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.id.cmp(&right.id))
    });
    isolated_groups.sort_by(|left, right| left.path.cmp(&right.path));

    ArchitectureView {
        nodes,
        edges,
        isolated_groups,
        expanded_containers: actually_expanded,
        scope,
    }
}

/// 构建一个容器的目录模型与文件目录链。
fn build_tree(
    container: &str,
    files: &[Node],
    symbol_counts: &OrderedMap<String, usize>,
    scoped: bool,
) -> (TreeModel, OrderedMap<String, Vec<String>>) {
    let mut model = TreeModel::default();
    let mut chains: OrderedMap<String, Vec<String>> = OrderedMap::new();
    for file in files {
        let real_relative = relative_in_group(container, &file.file);
        let logical_relative = if scoped {
            real_relative
        } else {
            projected_relative(container, &file.file)
        };
        let base = if container == "(root)" { "" } else { container };
        let chain = directory_chain(base, logical_relative);
        let real_chain = directory_chain(base, real_relative);
        accumulate_dirs(
            &mut model,
            container,
            file,
            &chain,
            &real_chain,
            symbol_counts,
        );
        chains.insert(file.file.clone(), chain);
    }
    (model, chains)
}

/// 目录段列表 → 逐级累计的路径（`src/a/b.rs` → `["…/src", "…/src/a"]`）。
fn directory_chain(base: &str, relative: &str) -> Vec<String> {
    let parts: Vec<&str> = relative
        .rsplit_once('/')
        .map(|(directory, _)| {
            directory
                .split('/')
                .filter(|part| !part.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let mut current = base.to_string();
    let mut chain: Vec<String> = Vec::with_capacity(parts.len());
    for part in parts {
        current = if current.is_empty() {
            part.to_string()
        } else {
            format!("{current}/{part}")
        };
        chain.push(current.clone());
    }
    chain
}

/// 累计目录统计与直接子项关系。
///
/// `chain` 是逻辑路径（用于 `dir:` ID 与 `expanded_containers`），`real_chain` 是磁盘上的
/// 真实路径（用于 `scope`）。二者只差前导的 `src/` 源码根，因此从最深端一一对应。
fn accumulate_dirs(
    model: &mut TreeModel,
    container: &str,
    file: &Node,
    chain: &[String],
    real_chain: &[String],
    symbol_counts: &OrderedMap<String, usize>,
) {
    let symbols = symbol_counts.get(&file.file).copied().unwrap_or(0);
    let loc = u64::from(file.end_line);
    let mut parent = container.to_string();
    let offset = real_chain.len().saturating_sub(chain.len());
    for (index, path) in chain.iter().enumerate() {
        let real_path = real_chain.get(offset + index).unwrap_or(path).clone();
        let entry = model.dirs.entry(path.clone()).or_insert_with(|| DirEntry {
            parent: parent.clone(),
            real_path,
            depth: index + 1,
            ..DirEntry::default()
        });
        entry.file_count += 1;
        entry.symbol_count += symbols;
        entry.loc += loc;
        entry.is_test |= file.is_test_heuristic();
        if index + 1 == chain.len() {
            entry.files.insert(file.file.clone());
        }
        parent = path.clone();
    }
    match chain.split_first() {
        Some((first, _)) => {
            model.root_dirs.insert(first.clone());
            for pair in chain.windows(2) {
                if let Some(entry) = model.dirs.get_mut(&pair[0]) {
                    entry.child_dirs.insert(pair[1].clone());
                }
            }
        }
        None => {
            model.root_files.insert(file.file.clone());
        }
    }
}

/// 产出容器一层子项：直属文件与一级子目录，只有已展开的子目录才继续下钻。
#[allow(clippy::too_many_arguments)]
fn emit_children(
    nodes: &mut Vec<ArchNode>,
    actually_expanded: &mut Vec<String>,
    container: &str,
    parent_id: &str,
    model: &TreeModel,
    files: &[Node],
    expanded_set: &OrderedSet<String>,
    symbol_counts: &OrderedMap<String, usize>,
) {
    let by_path: OrderedMap<&str, &Node> = files
        .iter()
        .map(|file| (file.file.as_str(), file))
        .collect();
    for path in &model.root_files {
        if let Some(file) = by_path.get(path.as_str()) {
            nodes.push(file_node(file, Some(parent_id.to_string()), symbol_counts));
        }
    }
    let mut ordered: Vec<(&String, &DirEntry)> = model.dirs.iter().collect();
    ordered.sort_by(|(left, left_dir), (right, right_dir)| {
        left_dir
            .depth
            .cmp(&right_dir.depth)
            .then_with(|| left.cmp(right))
    });
    let mut visible: OrderedSet<String> = OrderedSet::new();
    for (path, entry) in ordered {
        let parent_ready = if entry.parent == container {
            true
        } else {
            visible.contains(&entry.parent) && expanded_set.contains(&entry.parent)
        };
        if !parent_ready {
            continue;
        }
        let expanded = expanded_set.contains(path);
        let parent = if entry.parent == container {
            parent_id.to_string()
        } else {
            format!("dir:{}", entry.parent)
        };
        nodes.push(directory_node(path, entry, parent, expanded, model));
        visible.insert(path.clone());
        if expanded {
            actually_expanded.push(path.clone());
            for file_path in &entry.files {
                if let Some(file) = by_path.get(file_path.as_str()) {
                    nodes.push(file_node(file, Some(format!("dir:{path}")), symbol_counts));
                }
            }
        }
    }
}

/// 容器（分组）节点。
fn container_node(
    container: &str,
    files: &[Node],
    symbol_counts: &OrderedMap<String, usize>,
    model: &TreeModel,
) -> ArchNode {
    ArchNode {
        id: format!("group:{container}"),
        label: label_of_group(container),
        path: container.to_string(),
        kind: ArchNodeKind::Group,
        parent: None,
        expanded: false,
        file_count: files.len(),
        directory_count: model.dirs.len(),
        direct_child_count: model.root_dirs.len() + model.root_files.len(),
        scope_path: if container == "(root)" {
            String::new()
        } else {
            container.to_string()
        },
        symbol_count: files
            .iter()
            .map(|file| symbol_counts.get(&file.file).copied().unwrap_or(0))
            .sum(),
        loc: files.iter().map(|file| u64::from(file.end_line)).sum(),
        scc_id: None,
        topo_layer: 0,
        has_cycle: false,
        in_degree: 0,
        out_degree: 0,
        is_test: !files.is_empty() && files.iter().all(|file| file.is_test_heuristic()),
        file: None,
    }
}

/// 目录节点。
fn directory_node(
    path: &str,
    entry: &DirEntry,
    parent: String,
    expanded: bool,
    model: &TreeModel,
) -> ArchNode {
    ArchNode {
        id: format!("dir:{path}"),
        label: path
            .rsplit('/')
            .next()
            .filter(|label| !label.is_empty())
            .unwrap_or(path)
            .to_string(),
        path: path.to_string(),
        kind: ArchNodeKind::Directory,
        parent: Some(parent),
        expanded,
        file_count: entry.file_count,
        directory_count: descendant_dir_count(model, path),
        direct_child_count: entry.child_dirs.len() + entry.files.len(),
        scope_path: entry.real_path.clone(),
        symbol_count: entry.symbol_count,
        loc: entry.loc,
        scc_id: None,
        topo_layer: 0,
        has_cycle: false,
        in_degree: 0,
        out_degree: 0,
        is_test: entry.is_test,
        file: None,
    }
}

/// 文件节点。
fn file_node(
    file: &Node,
    parent: Option<String>,
    symbol_counts: &OrderedMap<String, usize>,
) -> ArchNode {
    ArchNode {
        id: file.id.clone(),
        label: file.label.clone(),
        path: file.file.clone(),
        kind: ArchNodeKind::File,
        parent,
        expanded: false,
        file_count: 1,
        directory_count: 0,
        direct_child_count: 0,
        scope_path: String::new(),
        symbol_count: symbol_counts.get(&file.file).copied().unwrap_or(0),
        loc: u64::from(file.end_line),
        scc_id: None,
        topo_layer: 0,
        has_cycle: false,
        in_degree: 0,
        out_degree: 0,
        is_test: file.is_test_heuristic(),
        file: Some(file.file.clone()),
    }
}

/// 目录下的后代目录总数（不含自己）。
fn descendant_dir_count(model: &TreeModel, path: &str) -> usize {
    let prefix = format!("{path}/");
    model
        .dirs
        .keys()
        .filter(|candidate| candidate.starts_with(&prefix))
        .count()
}

/// 文件的顶层根端点：分组停 `group:`，作用域直属文件保留 `file:`。
fn root_endpoint(file: &str, placement: &Placement) -> String {
    match &placement.container {
        Some(container) => format!("group:{container}"),
        None => format!("file:{file}"),
    }
}

/// 容器是否已展开（作用域直属文件没有展开概念）。
fn container_expanded(placement: &Placement, expanded: &OrderedSet<String>) -> bool {
    placement
        .container
        .as_ref()
        .is_some_and(|container| expanded.contains(container))
}

/// 文件到当前可见显示端点的映射：沿目录链找第一个未展开的祖先。
fn visible_endpoint(file: &str, placement: &Placement, expanded: &OrderedSet<String>) -> String {
    let Some(container) = &placement.container else {
        return format!("file:{file}");
    };
    if !expanded.contains(container) {
        return format!("group:{container}");
    }
    for directory in &placement.chain {
        if !expanded.contains(directory) {
            return format!("dir:{directory}");
        }
    }
    format!("file:{file}")
}

/// 证据查询端点。
#[derive(Clone, Copy)]
enum EndpointTarget<'a> {
    Group(&'a str),
    Dir(&'a str),
    File(&'a str),
}

fn parse_endpoint(endpoint: &str) -> EndpointTarget<'_> {
    if let Some(group) = endpoint.strip_prefix("group:") {
        EndpointTarget::Group(group)
    } else if let Some(dir) = endpoint.strip_prefix("dir:") {
        EndpointTarget::Dir(dir)
    } else if let Some(file) = endpoint.strip_prefix("file:") {
        EndpointTarget::File(file)
    } else {
        EndpointTarget::Group(endpoint)
    }
}

fn matches_endpoint(file_path: &str, target: EndpointTarget<'_>) -> bool {
    match target {
        EndpointTarget::Group(group) => {
            group_of(file_path) == group || file_in_scope(file_path, Some(group))
        }
        EndpointTarget::Dir(directory) => {
            if file_in_scope(file_path, Some(directory)) {
                return true;
            }
            let group = group_of(file_path);
            let projected = format!("{group}/{}", projected_relative(&group, file_path));
            file_in_scope(&projected, Some(directory))
        }
        EndpointTarget::File(file) => file_path == file,
    }
}

/// 查询两个分组之间精确的原始参与边，包含调用文件与行号。
pub fn contributing_links(
    graph: &Graph,
    src_group: &str,
    dst_group: &str,
    limit: usize,
) -> Vec<PathEdge> {
    contributing_links_for_endpoints(
        graph,
        &format!("group:{src_group}"),
        &format!("group:{dst_group}"),
        limit,
    )
}

/// 查询两个显示端点之间的证据；支持 `group:` / `dir:` / `file:` 三种前缀。
pub fn contributing_links_for_endpoints(
    graph: &Graph,
    src: &str,
    dst: &str,
    limit: usize,
) -> Vec<PathEdge> {
    let src_target = parse_endpoint(src);
    let dst_target = parse_endpoint(dst);
    let mut links: Vec<PathEdge> = dependency_links(graph, &FilterOptions::default())
        .into_iter()
        .filter(|link| {
            matches_endpoint(&link.src_file, src_target)
                && matches_endpoint(&link.dst_file, dst_target)
        })
        .map(|link| link.evidence)
        .collect();
    links.sort_by(compare_evidence);
    links.dedup();
    links.truncate(limit.clamp(1, 500));
    links
}

/// 纯模块声明边：父模块声明它的直接子模块或子文件（`mod x;`）。
///
/// 这种边只是把文件「挂进」模块树，不是设计上的依赖方向。它不进拓扑（否则每个目录
/// 都会因为 `mod x;` + `use crate::x` 连成一个假环），只在画布上按显示边处理。
///
/// 覆盖三种模块树形态：
/// - 目录入口 `mod.rs` / `lib.rs` / `main.rs` → 子项解析到**同目录**；
/// - Rust 2018+ 同级入口 `<stem>.rs` → 子项解析到 `<stem>/`（本仓 `src/tools.rs` → `src/tools/views.rs`）；
/// - 仓库根目录下的入口文件（路径里没有 `/`）→ 子项解析到根目录。
///
/// 只对 `Imports` 生效：父文件里真实使用子文件（`Calls`/`References`/`HasField`…）时
/// 仍然算拓扑边，真环不会被漏掉。
pub(crate) fn is_pure_module_declaration(link: &DependencyLink) -> bool {
    if link.evidence.relation != Relation::Imports {
        return false;
    }
    let Some((dir, entry)) = split_dir_entry(&link.src_file) else {
        return false;
    };
    let prefix = match entry {
        "mod.rs" | "lib.rs" | "main.rs" => dir.to_string(),
        _ => match entry.strip_suffix(".rs") {
            Some(stem) if !stem.is_empty() => {
                if dir.is_empty() {
                    stem.to_string()
                } else {
                    format!("{dir}/{stem}")
                }
            }
            _ => return false,
        },
    };
    let relative = if prefix.is_empty() {
        link.dst_file.as_str()
    } else {
        let Some(rest) = link.dst_file.strip_prefix(&prefix) else {
            return false;
        };
        let Some(rest) = rest.strip_prefix('/') else {
            return false;
        };
        rest
    };
    if relative.is_empty() {
        return false;
    }
    let direct_file = !relative.contains('/') && relative.ends_with(".rs");
    let direct_module = relative
        .strip_suffix("/mod.rs")
        .is_some_and(|child| !child.is_empty() && !child.contains('/'));
    direct_file || direct_module
}

/// `a/b/c.rs` → (`a/b`, `c.rs`)；根目录文件 → (``, `c.rs`)。
fn split_dir_entry(path: &str) -> Option<(&str, &str)> {
    if path.is_empty() {
        return None;
    }
    match path.rsplit_once('/') {
        Some((dir, entry)) if !entry.is_empty() => Some((dir, entry)),
        Some(_) => None,
        None => Some(("", path)),
    }
}

/// 文件相对于所属容器的逻辑路径(不含容器前缀)。
pub(crate) fn relative_in_group<'a>(group: &str, file: &'a str) -> &'a str {
    file.strip_prefix(group)
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(file)
}

fn projected_relative<'a>(group: &str, file: &'a str) -> &'a str {
    let relative = relative_in_group(group, file);
    relative.strip_prefix("src/").unwrap_or(relative)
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
