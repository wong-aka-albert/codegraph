//! 依赖结构矩阵(DSM):SCC 分块、三角化排序与稀疏单元格。

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::{Deserialize, Serialize};

use super::arch::{ArchNodeKind, DependencyLink, dependency_links, symbol_counts};
use super::topology::Topology;
use super::{FilterOptions, group_of, label_of_group};
use crate::graph::{Graph, Node, NodeKind};
use crate::query::PathEdge;

/// DSM 的聚合粒度。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DsmGranularity {
    /// 顶层分组。
    #[default]
    Group,
    /// 文件。
    File,
}

/// DSM 投影选项。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DsmOptions {
    /// 降噪与关系过滤。
    pub filters: FilterOptions,
    /// 分组或文件矩阵。
    pub granularity: DsmGranularity,
    /// 最大行列数（1–2,000）。
    pub limit: usize,
}

impl Default for DsmOptions {
    fn default() -> Self {
        Self {
            filters: FilterOptions::default(),
            granularity: DsmGranularity::Group,
            limit: 1_000,
        }
    }
}

/// 矩阵行/列共享的有序项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DsmItem {
    /// 视图节点 ID。
    pub id: String,
    /// 短名。
    pub label: String,
    /// 分组或文件路径。
    pub path: String,
    /// 节点种类。
    pub kind: ArchNodeKind,
    /// 文件与符号统计。
    pub file_count: usize,
    /// 符号数。
    pub symbol_count: usize,
    /// LOC 汇总。
    pub loc: u64,
    /// SCC 编号。
    pub scc_id: Option<usize>,
    /// 缩点拓扑层。
    pub topo_layer: usize,
    /// 是否属于循环块。
    pub is_cycle: bool,
}

/// 稀疏矩阵单元格。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DsmCell {
    /// 起点项下标（行）。
    pub row: usize,
    /// 终点项下标（列）。
    pub column: usize,
    /// 去重后的引用数。
    pub count: usize,
    /// 是否位于循环 SCC 内。
    pub is_cycle: bool,
    /// 是否落在右上三角；非环依赖正常应全在左下。
    pub in_upper_triangle: bool,
    /// 最多 10 条精确引用证据。
    pub sample_callsites: Vec<PathEdge>,
}

/// 主对角线上的循环块，`end` 为开区间。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DsmCycleBlock {
    /// SCC 编号。
    pub scc_id: usize,
    /// 起始下标。
    pub start: usize,
    /// 结束下标（不含）。
    pub end: usize,
    /// 块内节点 ID。
    pub items: Vec<String>,
}

/// 虚拟化 DSM 所需的全部稀疏数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DsmView {
    /// 三角化后的行列项。
    pub items: Vec<DsmItem>,
    /// 非零单元格，按 row/column 排序。
    pub cells: Vec<DsmCell>,
    /// 对角线循环块。
    pub cycle_blocks: Vec<DsmCycleBlock>,
    /// 是否达到行列数上限。
    pub truncated: bool,
}

#[derive(Default)]
struct CellAccumulator {
    seen: HashSet<PathEdge>,
    count: usize,
    samples: Vec<PathEdge>,
}

/// 计算三角化 DSM；缩点拓扑反转后，无环 src→dst 全落在左下三角。
pub fn dsm_view(graph: &Graph, options: &DsmOptions) -> DsmView {
    let filters = &options.filters;
    let links = dependency_links(graph, filters);
    let symbol_counts = symbol_counts(graph, filters);
    let files: Vec<Node> = graph
        .nodes()
        .filter(|node| node.kind == NodeKind::File && filters.allows_node(node))
        .cloned()
        .collect();
    let limit = options.limit.clamp(1, 2_000);
    let (mut items, selected_files, truncated) = match options.granularity {
        DsmGranularity::Group => group_items(&files, &symbol_counts, limit),
        DsmGranularity::File => file_items(files, &symbol_counts, limit),
    };
    let selected_items: BTreeSet<String> = items.iter().map(|item| item.id.clone()).collect();
    let mut adjacency: BTreeMap<String, BTreeSet<String>> = items
        .iter()
        .map(|item| (item.id.clone(), BTreeSet::new()))
        .collect();
    let mut cells: BTreeMap<(String, String), CellAccumulator> = BTreeMap::new();
    for link in links {
        let Some((src, dst)) = projected_pair(&link, options.granularity, &selected_files) else {
            continue;
        };
        if src == dst || !selected_items.contains(&src) || !selected_items.contains(&dst) {
            continue;
        }
        adjacency
            .entry(src.clone())
            .or_default()
            .insert(dst.clone());
        let accumulator = cells.entry((src, dst)).or_default();
        if accumulator.seen.insert(link.evidence.clone()) {
            accumulator.count += 1;
            accumulator.samples.push(link.evidence);
        }
    }

    let topology = Topology::build(&adjacency);
    let mut ordered_ids = Vec::with_capacity(items.len());
    let mut cycle_blocks = Vec::new();
    for component_index in topology.order.iter().rev() {
        let Some(members) = topology.components.get(*component_index) else {
            continue;
        };
        let start = ordered_ids.len();
        ordered_ids.extend(members.iter().cloned());
        if members.first().is_some_and(|id| topology.has_cycle(id)) {
            cycle_blocks.push(DsmCycleBlock {
                scc_id: *component_index,
                start,
                end: ordered_ids.len(),
                items: members.clone(),
            });
        }
    }
    let present: BTreeSet<String> = ordered_ids.iter().cloned().collect();
    ordered_ids.extend(
        items
            .iter()
            .map(|item| item.id.clone())
            .filter(|id| !present.contains(id)),
    );
    let positions: BTreeMap<String, usize> = ordered_ids
        .iter()
        .enumerate()
        .map(|(index, id)| (id.clone(), index))
        .collect();
    for item in &mut items {
        item.scc_id = topology.component(&item.id);
        item.topo_layer = topology.layer(&item.id);
        item.is_cycle = topology.has_cycle(&item.id);
    }
    items.sort_by_key(|item| positions.get(&item.id).copied().unwrap_or(usize::MAX));

    let mut sparse_cells: Vec<DsmCell> = cells
        .into_iter()
        .filter_map(|((src, dst), mut accumulator)| {
            let row = positions.get(&src).copied()?;
            let column = positions.get(&dst).copied()?;
            accumulator.samples.sort_by(super::arch::compare_evidence);
            accumulator.samples.dedup();
            accumulator.samples.truncate(10);
            Some(DsmCell {
                row,
                column,
                count: accumulator.count,
                is_cycle: topology.is_feedback_cycle(&src, &dst),
                in_upper_triangle: row < column,
                sample_callsites: accumulator.samples,
            })
        })
        .collect();
    sparse_cells.sort_by(|left, right| {
        left.row
            .cmp(&right.row)
            .then_with(|| left.column.cmp(&right.column))
    });
    DsmView {
        items,
        cells: sparse_cells,
        cycle_blocks,
        truncated,
    }
}

fn group_items(
    files: &[Node],
    symbol_counts: &BTreeMap<String, usize>,
    limit: usize,
) -> (Vec<DsmItem>, BTreeSet<String>, bool) {
    let mut grouped: BTreeMap<String, Vec<&Node>> = BTreeMap::new();
    for file in files {
        grouped.entry(group_of(&file.file)).or_default().push(file);
    }
    let truncated = grouped.len() > limit;
    let selected_files: BTreeSet<String> = grouped
        .iter()
        .take(limit)
        .flat_map(|(_, files)| files.iter().map(|file| file.file.clone()))
        .collect();
    let items = grouped
        .into_iter()
        .take(limit)
        .map(|(group, files)| DsmItem {
            id: format!("group:{group}"),
            label: label_of_group(&group),
            path: group.clone(),
            kind: ArchNodeKind::Group,
            file_count: files.len(),
            symbol_count: files
                .iter()
                .map(|file| symbol_counts.get(&file.file).copied().unwrap_or(0))
                .sum(),
            loc: files.iter().map(|file| u64::from(file.end_line)).sum(),
            scc_id: None,
            topo_layer: 0,
            is_cycle: false,
        })
        .collect();
    (items, selected_files, truncated)
}

fn file_items(
    mut files: Vec<Node>,
    symbol_counts: &BTreeMap<String, usize>,
    limit: usize,
) -> (Vec<DsmItem>, BTreeSet<String>, bool) {
    files.sort_by(|left, right| left.file.cmp(&right.file));
    let truncated = files.len() > limit;
    files.truncate(limit);
    let selected_files = files.iter().map(|file| file.file.clone()).collect();
    let items = files
        .into_iter()
        .map(|file| DsmItem {
            id: file.id.clone(),
            label: file.label.clone(),
            path: file.file.clone(),
            kind: ArchNodeKind::File,
            file_count: 1,
            symbol_count: symbol_counts.get(&file.file).copied().unwrap_or(0),
            loc: u64::from(file.end_line),
            scc_id: None,
            topo_layer: 0,
            is_cycle: false,
        })
        .collect();
    (items, selected_files, truncated)
}

fn projected_pair(
    link: &DependencyLink,
    granularity: DsmGranularity,
    selected_files: &BTreeSet<String>,
) -> Option<(String, String)> {
    if !selected_files.contains(&link.src_file) || !selected_files.contains(&link.dst_file) {
        return None;
    }
    Some(match granularity {
        DsmGranularity::Group => (
            format!("group:{}", group_of(&link.src_file)),
            format!("group:{}", group_of(&link.dst_file)),
        ),
        DsmGranularity::File => (
            format!("file:{}", link.src_file),
            format!("file:{}", link.dst_file),
        ),
    })
}
