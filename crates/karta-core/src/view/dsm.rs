//! 依赖结构矩阵(DSM):SCC 分块、三角化排序与稀疏单元格。

use std::collections::HashSet;

use crate::ordered::{OrderedMap, OrderedSet};

use serde::{Deserialize, Serialize};

use super::arch::{
    ArchNodeKind, DependencyLink, dependency_links, file_in_scope, is_pure_module_declaration,
    normalize_scope, relative_in_group, symbol_counts,
};
use super::topology::Topology;
use super::{FilterOptions, group_of, label_of_group};
use crate::graph::{Graph, Node, NodeKind};
use crate::query::PathEdge;

/// DSM 矩阵安全上限(稀疏单元格 + Canvas 2D 虚拟视口可流畅支撑 20,000 行/列)。
pub const DSM_MAX_LIMIT: usize = 20_000;

/// DSM 的聚合粒度。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DsmGranularity {
    /// 顶层分组(或当前 `scope` 下的直接子模块)。
    #[default]
    Group,
    /// 目录/子模块粒度。
    Directory,
    /// 文件。
    File,
}

/// DSM 投影选项。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DsmOptions {
    /// 降噪与关系过滤。
    pub filters: FilterOptions,
    /// 分组、目录或文件矩阵。
    pub granularity: DsmGranularity,
    /// 最大行列数;`0` 表示全部(受 [`DSM_MAX_LIMIT`] 封顶)。
    pub limit: usize,
    /// 可选作用域目录前缀(如 `"src"` 或 `"src/api"`);给出时仅矩阵化该目录内部依赖。
    pub scope: Option<String>,
}

impl Default for DsmOptions {
    fn default() -> Self {
        Self {
            filters: FilterOptions::default(),
            granularity: DsmGranularity::Group,
            limit: 0,
            scope: None,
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
    /// 分组、目录或文件路径。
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
    /// 起点项下标(行)。
    pub row: usize,
    /// 终点项下标(列)。
    pub column: usize,
    /// 去重后的引用数。
    pub count: usize,
    /// 是否位于循环 SCC 内。
    pub is_cycle: bool,
    /// 是否落在右上三角;非环依赖正常应全在左下。
    pub in_upper_triangle: bool,
    /// 最多 10 条精确引用证据。
    pub sample_callsites: Vec<PathEdge>,
}

/// 主对角线上的循环块,`end` 为开区间。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DsmCycleBlock {
    /// SCC 编号。
    pub scc_id: usize,
    /// 起始下标。
    pub start: usize,
    /// 结束下标(不含)。
    pub end: usize,
    /// 块内节点 ID。
    pub items: Vec<String>,
}

/// 虚拟化 DSM 所需的全部稀疏数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DsmView {
    /// 三角化后的行列项。
    pub items: Vec<DsmItem>,
    /// 非零单元格,按 row/column 排序。
    pub cells: Vec<DsmCell>,
    /// 对角线循环块。
    pub cycle_blocks: Vec<DsmCycleBlock>,
    /// 是否达到行列数上限。
    pub truncated: bool,
    /// 截断前的分组/文件总数(用于诚实地写出「已显示 N / 总数」)。
    #[serde(default)]
    pub total_items: usize,
    /// 回显归一化后的作用域目录前缀(无作用域时省略)。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

#[derive(Default)]
struct CellAccumulator {
    seen: HashSet<PathEdge>,
    count: usize,
    samples: Vec<PathEdge>,
    /// 这一格是否存在参与拓扑(非纯模块声明)的边。
    ///
    /// 纯 `mod x;` 边留在矩阵里是为了能看见它,但它不参与 SCC:依赖方可能因此排在
    /// 被依赖方之后,格子落到 row < column。若拿它去判"上三角违例",就会给一条
    /// 模块声明画红色告警 —— 那是假警报,不是设计问题。
    has_topology_edge: bool,
}

/// 一行/一列的分桶累计,`file_to_item` 与它是唯一真值来源。
struct Bucket {
    id: String,
    label: String,
    path: String,
    kind: ArchNodeKind,
    file_count: usize,
    symbol_count: usize,
    loc: u64,
    degree: usize,
}

/// 计算三角化 DSM;缩点拓扑反转后,无环 src→dst 全落在左下三角。
pub fn dsm_view(graph: &Graph, options: &DsmOptions) -> DsmView {
    let filters = &options.filters;
    let scope = normalize_scope(options.scope.as_deref());
    let scope_ref = scope.as_deref();
    let links: Vec<DependencyLink> = dependency_links(graph, filters)
        .into_iter()
        .filter(|link| {
            file_in_scope(&link.src_file, scope_ref) && file_in_scope(&link.dst_file, scope_ref)
        })
        .collect();
    let symbol_counts = symbol_counts(graph, filters);
    let files: Vec<Node> = graph
        .nodes()
        .filter(|node| node.kind == NodeKind::File && filters.allows_node(node))
        .filter(|node| file_in_scope(&node.file, scope_ref))
        .cloned()
        .collect();
    let limit = if options.limit == 0 {
        DSM_MAX_LIMIT
    } else {
        options.limit.clamp(1, DSM_MAX_LIMIT)
    };
    // 截断时优先保留耦合最重的行/列:按路径字典序切前 N 会让大仓库的矩阵
    // 只剩"文件名靠前"的那一段,看起来像项目真的没有别的依赖。
    let degree = link_degree(&links);
    let (mut buckets, file_to_item) = buckets(
        &files,
        &symbol_counts,
        &degree,
        options.granularity,
        scope_ref,
    );
    let total_items = buckets.len();
    let truncated = total_items > limit;
    buckets.sort_by(|left, right| {
        right
            .degree
            .cmp(&left.degree)
            .then_with(|| left.path.cmp(&right.path))
    });
    buckets.truncate(limit);
    let mut items: Vec<DsmItem> = buckets
        .into_iter()
        .map(|bucket| DsmItem {
            id: bucket.id,
            label: bucket.label,
            path: bucket.path,
            kind: bucket.kind,
            file_count: bucket.file_count,
            symbol_count: bucket.symbol_count,
            loc: bucket.loc,
            scc_id: None,
            topo_layer: 0,
            is_cycle: false,
        })
        .collect();
    let selected_items: OrderedSet<String> = items.iter().map(|item| item.id.clone()).collect();
    // `adjacency` 只喂拓扑(环判定);矩阵格子另算——纯模块声明边在矩阵里照常显示,
    // 但不参与 SCC,否则 `mod.rs` 声明一遍就能把整个目录连成一个假环。
    let mut adjacency: OrderedMap<String, OrderedSet<String>> = items
        .iter()
        .map(|item| (item.id.clone(), OrderedSet::new()))
        .collect();
    let mut cells: OrderedMap<(String, String), CellAccumulator> = OrderedMap::new();
    for link in links {
        let (Some(src), Some(dst)) = (
            file_to_item.get(&link.src_file),
            file_to_item.get(&link.dst_file),
        ) else {
            continue;
        };
        if src == dst || !selected_items.contains(src) || !selected_items.contains(dst) {
            continue;
        }
        let pure_declaration = is_pure_module_declaration(&link);
        if !pure_declaration {
            adjacency
                .entry(src.clone())
                .or_default()
                .insert(dst.clone());
        }
        let accumulator = cells.entry((src.clone(), dst.clone())).or_default();
        if !pure_declaration {
            accumulator.has_topology_edge = true;
        }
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
    let present: OrderedSet<String> = ordered_ids.iter().cloned().collect();
    ordered_ids.extend(
        items
            .iter()
            .map(|item| item.id.clone())
            .filter(|id| !present.contains(id)),
    );
    let positions: OrderedMap<String, usize> = ordered_ids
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

    // 大矩阵逐格只留少量样本:计数与环标记精度不变,JSON 体积与首屏可交互性显著改善。
    let sample_cap = if items.len() > 1_000 { 3 } else { 10 };
    let mut sparse_cells: Vec<DsmCell> = cells
        .into_iter()
        .filter_map(|((src, dst), mut accumulator)| {
            let row = positions.get(&src).copied()?;
            let column = positions.get(&dst).copied()?;
            accumulator.samples.sort_by(super::arch::compare_evidence);
            accumulator.samples.dedup();
            accumulator.samples.truncate(sample_cap);
            Some(DsmCell {
                row,
                column,
                count: accumulator.count,
                is_cycle: topology.is_feedback_cycle(&src, &dst),
                // 纯模块声明边不参与拓扑,它的行列先后没有语义,不能算违例。
                in_upper_triangle: row < column && accumulator.has_topology_edge,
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
        total_items,
        scope,
    }
}

/// 文件参与的去重引用条数(出边 + 入边);仅用于稳定排序,不进入序列化结果。
fn link_degree(links: &[DependencyLink]) -> OrderedMap<String, usize> {
    let mut degree: OrderedMap<String, usize> = OrderedMap::new();
    for link in links {
        *degree.entry(link.src_file.clone()).or_default() += 1;
        *degree.entry(link.dst_file.clone()).or_default() += 1;
    }
    degree
}

/// 按粒度(与作用域)把文件分桶;返回分桶累计与「文件 → 行/列 ID」映射。
fn buckets(
    files: &[Node],
    symbol_counts: &OrderedMap<String, usize>,
    degree: &OrderedMap<String, usize>,
    granularity: DsmGranularity,
    scope: Option<&str>,
) -> (Vec<Bucket>, OrderedMap<String, String>) {
    let mut by_id: OrderedMap<String, Bucket> = OrderedMap::new();
    let mut file_to_item: OrderedMap<String, String> = OrderedMap::new();
    for file in files {
        let (id, kind, path, label) = bucket_of(file, granularity, scope);
        let bucket = by_id.entry(id.clone()).or_insert_with(|| Bucket {
            id: id.clone(),
            label,
            path,
            kind,
            file_count: 0,
            symbol_count: 0,
            loc: 0,
            degree: 0,
        });
        bucket.file_count += 1;
        bucket.symbol_count += symbol_counts.get(&file.file).copied().unwrap_or(0);
        bucket.loc += u64::from(file.end_line);
        bucket.degree += degree.get(&file.file).copied().unwrap_or(0);
        file_to_item.insert(file.file.clone(), id);
    }
    (by_id.into_values().collect(), file_to_item)
}

/// 单个文件落到哪一行/列。
///
/// - `File` 粒度无论是否有作用域均直接展开为文件项;
/// - `Group`/`Directory` 在有作用域时:作用域直接下一级子目录成 `dir:{scope}/{child}`,
///   作用域直属文件成 `file:` 项;
/// - 无作用域时:`Group` 按 [`group_of`] 分桶,`Directory` 按直接父目录分桶。
fn bucket_of(
    file: &Node,
    granularity: DsmGranularity,
    scope: Option<&str>,
) -> (String, ArchNodeKind, String, String) {
    let path = file.file.as_str();
    if granularity == DsmGranularity::File {
        return (
            file.id.clone(),
            ArchNodeKind::File,
            path.to_string(),
            file.label.clone(),
        );
    }
    if let Some(scope) = scope {
        let relative = relative_in_group(scope, path);
        return match relative.split_once('/') {
            Some((segment, _)) => {
                let directory = format!("{scope}/{segment}");
                (
                    format!("dir:{directory}"),
                    ArchNodeKind::Directory,
                    directory,
                    segment.to_string(),
                )
            }
            None => (
                file.id.clone(),
                ArchNodeKind::File,
                path.to_string(),
                file.label.clone(),
            ),
        };
    }
    match granularity {
        DsmGranularity::Group => {
            let group = group_of(path);
            (
                format!("group:{group}"),
                ArchNodeKind::Group,
                group.clone(),
                label_of_group(&group),
            )
        }
        DsmGranularity::Directory => match path.rsplit_once('/') {
            Some((parent, _)) => (
                format!("dir:{parent}"),
                ArchNodeKind::Directory,
                parent.to_string(),
                last_segment(parent),
            ),
            None => (
                file.id.clone(),
                ArchNodeKind::File,
                path.to_string(),
                file.label.clone(),
            ),
        },
        DsmGranularity::File => unreachable!(),
    }
}

/// 路径最后一段;`(root)` 之类没有分隔符的路径原样返回。
fn last_segment(path: &str) -> String {
    path.rsplit('/')
        .next()
        .filter(|segment| !segment.is_empty())
        .unwrap_or(path)
        .to_string()
}
