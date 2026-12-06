//! 图审计:把边拿回源码核对,给出可重复的精度指标。
//!
//! 本文件包含:
//! - [`AuditOptions`] —核对哪些关系、抽样上限、行文本容差;
//! - [`EdgeEvidence`] —一条边的身份证据(抽取事实 / 唯一名 / 限定路径 / 导入);
//! - [`AuditCounts`]/[`AuditIssue`]/[`AuditReport`] —计数、问题清单与汇总;
//! - [`audit`] —遍历边、读源码、给结论。
//!
//! 两个指标,口径分开写清楚:
//! - **位置精度**:边的 `file:line` 附近真的出现了目标名(对着源码核对,与解析器
//!   实现无关,是独立真值);
//! - **身份可解释率**:`INFERRED` 边必须能用"名字全图唯一 / 调用点写了限定路径 /
//!   调用方 import 了目标文件"之一解释;解释不了就是链接阶段越权猜了。
//!
//! 本模块只读源码,不改图、不打印(输出由 CLI 负责)。

use std::collections::BTreeMap;
#[cfg(feature = "fs")]
use std::collections::HashMap;
#[cfg(feature = "fs")]
use std::fs;
#[cfg(feature = "fs")]
use std::path::Path;

use crate::graph::Relation;
#[cfg(feature = "fs")]
use crate::graph::{Confidence, Edge, Graph, NodeKind};
use serde::{Deserialize, Serialize};

/// 审计选项。
#[derive(Debug, Clone)]
pub struct AuditOptions {
    /// 核对哪些关系。
    pub relations: Vec<Relation>,
    /// 最多核对多少条边;0 = 全部。
    pub max_edges: usize,
    /// 行文本容差:调用可能换行,允许从记录行往下多看几行。
    pub line_window: u32,
}

impl Default for AuditOptions {
    fn default() -> Self {
        Self {
            relations: vec![
                Relation::Calls,
                Relation::References,
                Relation::HasField,
                Relation::Implements,
                Relation::Inherits,
            ],
            max_edges: 0,
            line_window: 2,
        }
    }
}

/// 一条边的身份证据。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdgeEvidence {
    /// AST 直接看到(同文件事实),不需要额外证据。
    Extracted,
    /// 目标名在全图唯一。
    UniqueName,
    /// 调用点写了限定路径(`Type::name` / `mod::name`)。
    Qualified,
    /// 调用方文件 import 了目标文件。
    Imported,
    /// 以上都不成立:链接阶段越权了。
    Unexplained,
}

impl EdgeEvidence {
    /// 展示短名。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Extracted => "extracted",
            Self::UniqueName => "unique_name",
            Self::Qualified => "qualified",
            Self::Imported => "imported",
            Self::Unexplained => "unexplained",
        }
    }
}

/// 按"能不能当目标"分桶的名字计数。
#[cfg(feature = "fs")]
struct LabelCounts<'a> {
    /// 自由函数(链接阶段对无限定调用只认这一种)。
    functions: HashMap<(&'a str, &'a str), usize>,
    /// 调用目标(function + method,限定调用才可能是 method)。
    calls: HashMap<(&'a str, &'a str), usize>,
    /// 引用目标(类型类)。
    types: HashMap<(&'a str, &'a str), usize>,
    /// 实现/继承目标(只有 trait 能当)。
    traits: HashMap<(&'a str, &'a str), usize>,
}

/// 分组计数。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditCounts {
    /// 核对了多少条。
    pub checked: usize,
    /// 位置对上了多少条。
    pub located: usize,
    /// 身份解释得通多少条。
    pub explained: usize,
}

/// 一条没通过核对的边(最多保留前 [`MAX_ISSUES`] 条)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditIssue {
    /// 边起点。
    pub src: String,
    /// 边终点。
    pub dst: String,
    /// 关系。
    pub relation: Relation,
    /// 记录的文件。
    pub file: String,
    /// 记录的行。
    pub line: u32,
    /// 失败原因。
    pub reason: String,
}

/// 报告里最多保留多少条问题。
pub const MAX_ISSUES: usize = 50;

/// 审计报告。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditReport {
    /// 核对的边数。
    pub checked: usize,
    /// 位置对上的边数。
    pub located: usize,
    /// 身份解释得通的边数。
    pub explained: usize,
    /// 按关系分组的计数。
    pub by_relation: BTreeMap<String, AuditCounts>,
    /// 按证据分组的计数。
    pub by_evidence: BTreeMap<String, usize>,
    /// 问题清单(截断到 [`MAX_ISSUES`])。
    pub issues: Vec<AuditIssue>,
    /// 读不到源码的文件。
    pub unreadable: Vec<String>,
}

impl AuditReport {
    /// 位置精度:0 条边时按 1.0 处理(空图不该被判失败)。
    pub fn location_precision(&self) -> f64 {
        ratio(self.located, self.checked)
    }

    /// 身份可解释率。
    pub fn explained_ratio(&self) -> f64 {
        ratio(self.explained, self.checked)
    }
}

fn ratio(part: usize, total: usize) -> f64 {
    if total == 0 {
        1.0
    } else {
        part as f64 / total as f64
    }
}

/// 审计一张图。
#[cfg(feature = "fs")]
pub fn audit(graph: &Graph, root: &Path, options: &AuditOptions) -> AuditReport {
    let mut report = AuditReport::default();

    // 名字唯一性要按"能不能当这个关系的目标"来数:调用只可能落到 function/method,
    // 引用只可能落到类型。否则一个叫 `send` 的方法会让所有同名函数调用被误判为不可解释。
    // 计数按 (语言, 名字) 分桶:链接阶段本来就做语言隔离(Rust 的 `size` 不会连到
    // 打包 JS 里同名的 `size`),审计口径必须一致,否则合法边会被误判成"无法解释"。
    let mut function_labels: HashMap<(&str, &str), usize> = HashMap::new();
    let mut trait_labels: HashMap<(&str, &str), usize> = HashMap::new();
    let mut call_labels: HashMap<(&str, &str), usize> = HashMap::new();
    let mut type_labels: HashMap<(&str, &str), usize> = HashMap::new();
    for node in graph.nodes() {
        let key = (node.language.as_deref().unwrap_or(""), node.label.as_str());
        match node.kind {
            NodeKind::Function | NodeKind::Method => {
                *call_labels.entry(key).or_default() += 1;
                if node.kind == NodeKind::Function {
                    *function_labels.entry(key).or_default() += 1;
                }
            }
            NodeKind::Trait => {
                *trait_labels.entry(key).or_default() += 1;
                *type_labels.entry(key).or_default() += 1;
            }
            NodeKind::Struct
            | NodeKind::Enum
            | NodeKind::TypeAlias
            | NodeKind::Module
            | NodeKind::Const
            | NodeKind::Static
            | NodeKind::Macro => {
                *type_labels.entry(key).or_default() += 1;
            }
            _ => {}
        }
    }
    let label_counts = LabelCounts {
        functions: function_labels,
        calls: call_labels,
        types: type_labels,
        traits: trait_labels,
    };
    // 文件 → 它 import 了哪些文件/包(调用方 import 收缩是链接阶段用到的证据)。
    // Java/Go 的导入指向包节点 `dir:<path>`,这里同时记下来,判定时按目录前缀匹配。
    let mut imports: HashMap<&str, Imports<'_>> = HashMap::new();
    for edge in graph.edges() {
        if edge.relation != Relation::Imports {
            continue;
        }
        let Some(file) = edge.file.as_deref() else {
            continue;
        };
        let entry = imports.entry(file).or_default();
        if let Some(target) = edge.dst.strip_prefix("dir:") {
            entry.directories.push(target);
        } else if let Some(target) = edge.dst.strip_prefix("file:") {
            entry.files.push(target);
        }
    }

    let mut contents: HashMap<&str, Option<Vec<String>>> = HashMap::new();
    let mut budget = if options.max_edges == 0 {
        usize::MAX
    } else {
        options.max_edges
    };

    for edge in graph.edges() {
        if budget == 0 {
            break;
        }
        if !options.relations.contains(&edge.relation) {
            continue;
        }
        let Some(file) = edge.file.as_deref() else {
            continue;
        };
        let lines = contents
            .entry(file)
            .or_insert_with(|| read_lines(root, file));
        let Some(lines) = lines else {
            if !report.unreadable.iter().any(|seen| seen == file) {
                report.unreadable.push(file.to_string());
            }
            continue;
        };

        budget -= 1;
        report.checked += 1;
        let located = locate(graph, edge, lines, options.line_window);
        let evidence = evidence(graph, &label_counts, &imports, edge, lines);
        let counts = report
            .by_relation
            .entry(edge.relation.as_str().to_string())
            .or_default();
        counts.checked += 1;
        if located {
            report.located += 1;
            counts.located += 1;
        }
        if evidence != EdgeEvidence::Unexplained {
            report.explained += 1;
            counts.explained += 1;
        }
        *report
            .by_evidence
            .entry(evidence.as_str().to_string())
            .or_default() += 1;

        if (!located || evidence == EdgeEvidence::Unexplained) && report.issues.len() < MAX_ISSUES {
            let reason = if !located {
                format!("{}:{} 附近没有出现目标名", file, edge.line)
            } else {
                "目标身份无法用唯一名/限定路径/导入解释".to_string()
            };
            report.issues.push(AuditIssue {
                src: edge.src.clone(),
                dst: edge.dst.clone(),
                relation: edge.relation,
                file: file.to_string(),
                line: edge.line,
                reason,
            });
        }
    }

    report
}

/// 记录行附近是否真的出现了目标名。
#[cfg(feature = "fs")]
fn locate(graph: &Graph, edge: &Edge, lines: &[String], line_window: u32) -> bool {
    let Some(dst) = graph.node(&edge.dst) else {
        return false;
    };
    if edge.line == 0 {
        return false;
    }
    let start = edge.line as usize;
    let end = (start + line_window as usize).min(lines.len());
    (start..=end)
        .filter_map(|line| lines.get(line - 1))
        .any(|text| text.contains(dst.label.as_str()))
}

/// 身份证据:抽取事实 → 唯一名 → 限定路径 → 导入。
/// 一个文件导入的目标:具体文件 + 包目录。
#[derive(Default)]
#[cfg(feature = "fs")]
struct Imports<'a> {
    files: Vec<&'a str>,
    directories: Vec<&'a str>,
}

#[cfg(feature = "fs")]
impl Imports<'_> {
    fn covers(&self, file: &str) -> bool {
        self.files.contains(&file)
            || self.directories.iter().any(|directory| {
                file.strip_prefix(*directory)
                    .is_some_and(|rest| rest.starts_with('/'))
            })
    }
}

#[cfg(feature = "fs")]
fn evidence<'a>(
    graph: &Graph,
    label_counts: &LabelCounts<'a>,
    imports: &HashMap<&'a str, Imports<'a>>,
    edge: &Edge,
    lines: &[String],
) -> EdgeEvidence {
    if edge.confidence == Confidence::Extracted {
        return EdgeEvidence::Extracted;
    }
    let Some(dst) = graph.node(&edge.dst) else {
        return EdgeEvidence::Unexplained;
    };
    let language = graph
        .node(&edge.src)
        .and_then(|node| node.language.as_deref())
        .unwrap_or("");
    let counts = |map: &HashMap<(&str, &str), usize>| {
        map.get(&(language, dst.label.as_str()))
            .copied()
            .unwrap_or(0)
    };
    let unique = match edge.relation {
        // 和链接阶段同一口径:无限定调用只可能是自由函数,限定调用才可能是方法。
        // 实现/继承只可能落到 trait:别被同名的 struct/enum 拖累。
        Relation::Implements | Relation::Inherits => counts(&label_counts.traits) == 1,
        Relation::Calls => counts(&label_counts.functions) == 1 || counts(&label_counts.calls) == 1,
        _ => counts(&label_counts.types) == 1,
    };
    if unique {
        return EdgeEvidence::UniqueName;
    }
    // 作用域尾段(`Agent::run` 里的 `Agent`)出现在调用行上 → 调用点写了限定路径。
    if let Some(scope) = scope_tail(&dst.id, &dst.file)
        && local_line(edge, lines).is_some_and(|text| text.contains(scope))
    {
        return EdgeEvidence::Qualified;
    }
    if let Some(file) = edge.file.as_deref() {
        if imports
            .get(file)
            .is_some_and(|targets| targets.covers(&dst.file))
        {
            return EdgeEvidence::Imported;
        }
        // 同包(Go/Java 同目录)或同 crate(Rust):链接阶段也是这么收窄的。
        let caller_language = graph
            .nodes()
            .filter(|node| node.file == file)
            .find_map(|node| node.language.as_deref());
        if crate::graph::same_scope(file, &dst.file, caller_language, dst.language.as_deref()) {
            return EdgeEvidence::Imported;
        }
    }
    EdgeEvidence::Unexplained
}

/// 记录行本身(不扩散到 window),用于判断调用点写法。
#[cfg(feature = "fs")]
fn local_line<'a>(edge: &Edge, lines: &'a [String]) -> Option<&'a str> {
    let index = usize::try_from(edge.line).ok()?.checked_sub(1)?;
    lines.get(index).map(String::as_str)
}

/// 节点 ID 的作用域尾段:`a.rs::Agent::run` → `Agent`。
#[cfg(feature = "fs")]
fn scope_tail<'a>(id: &'a str, file: &str) -> Option<&'a str> {
    let scope = id.strip_prefix(file)?.strip_prefix("::")?;
    let (parent, _) = scope.rsplit_once("::")?;
    parent.rsplit("::").next()
}

/// 读源码行;读不到返回 `None`(跨平台路径、非 UTF-8、越界路径都算读不到)。
///
/// 图文件是外部输入,`..` 逃逸一律不读(§13 路径边界)。
#[cfg(feature = "fs")]
fn read_lines(root: &Path, file: &str) -> Option<Vec<String>> {
    if file.split('/').any(|segment| segment == "..") || file.starts_with('/') {
        return None;
    }
    let text = fs::read_to_string(root.join(file)).ok()?;
    Some(text.lines().map(str::to_string).collect())
}

#[cfg(all(test, feature = "fs"))]
mod tests {
    use super::*;
    use crate::graph::{Edge, Node, NodeKind};
    use std::fs;

    fn node(id: &str, kind: NodeKind, file: &str, line: u32) -> Node {
        Node {
            id: id.to_string(),
            label: id.rsplit("::").next().unwrap_or(id).to_string(),
            kind,
            file: file.to_string(),
            line,
            end_line: line,
            signature: None,
            language: Some("rust".into()),
        }
    }

    fn call_edge(src: &str, dst: &str, confidence: Confidence, file: &str, line: u32) -> Edge {
        Edge {
            src: src.to_string(),
            dst: dst.to_string(),
            relation: Relation::Calls,
            confidence,
            file: Some(file.to_string()),
            line,
        }
    }

    fn workspace() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(
            dir.path().join("src/a.rs"),
            "fn caller() {\n    helper();\n}\n",
        )
        .unwrap();
        fs::write(dir.path().join("src/b.rs"), "fn helper() {}\n").unwrap();
        dir
    }

    #[test]
    fn located_edges_report_full_location_precision() {
        let dir = workspace();
        let graph = Graph::from_parts(
            vec![
                Node::file("src/a.rs"),
                Node::file("src/b.rs"),
                node("src/a.rs::caller", NodeKind::Function, "src/a.rs", 1),
                node("src/b.rs::helper", NodeKind::Function, "src/b.rs", 1),
            ],
            vec![call_edge(
                "src/a.rs::caller",
                "src/b.rs::helper",
                Confidence::Extracted,
                "src/a.rs",
                2,
            )],
        );
        let report = audit(&graph, dir.path(), &AuditOptions::default());
        assert_eq!(report.checked, 1);
        assert_eq!(report.located, 1);
        assert_eq!(report.location_precision(), 1.0);
        assert_eq!(
            report.by_evidence.get("extracted"),
            Some(&1),
            "EXTRACTED 不需要额外证据"
        );
        assert!(report.issues.is_empty());
    }

    #[test]
    fn wrong_line_is_reported_with_reason() {
        let dir = workspace();
        let graph = Graph::from_parts(
            vec![
                Node::file("src/a.rs"),
                Node::file("src/b.rs"),
                node("src/a.rs::caller", NodeKind::Function, "src/a.rs", 1),
                node("src/b.rs::helper", NodeKind::Function, "src/b.rs", 1),
            ],
            vec![call_edge(
                "src/a.rs::caller",
                "src/b.rs::helper",
                Confidence::Extracted,
                "src/a.rs",
                1,
            )],
        );
        let report = audit(&graph, dir.path(), &AuditOptions::default());
        assert_eq!(report.located, 1, "第 1 行是函数定义,允许 window 内命中");
        assert!(report.issues.is_empty());

        // window=0 时同一行必须命中,否则报问题。
        let strict = AuditOptions {
            line_window: 0,
            ..Default::default()
        };
        let report = audit(&graph, dir.path(), &strict);
        assert_eq!(report.located, 0);
        assert_eq!(report.issues.len(), 1);
        assert!(report.issues[0].reason.contains("没有出现目标名"));
    }

    #[test]
    fn inferred_edge_needs_evidence() {
        let dir = workspace();
        let graph = Graph::from_parts(
            vec![
                Node::file("src/a.rs"),
                Node::file("src/b.rs"),
                node("src/a.rs::caller", NodeKind::Function, "src/a.rs", 1),
                node("src/b.rs::helper", NodeKind::Function, "src/b.rs", 1),
                node("src/b.rs::other", NodeKind::Function, "src/b.rs", 5),
            ],
            vec![call_edge(
                "src/a.rs::caller",
                "src/b.rs::helper",
                Confidence::Inferred,
                "src/a.rs",
                2,
            )],
        );
        // helper 全图唯一 → unique_name
        let report = audit(&graph, dir.path(), &AuditOptions::default());
        assert_eq!(report.by_evidence.get("unique_name"), Some(&1));
        assert_eq!(report.explained, 1);

        // 跨 crate、名字又不唯一、也没有导入 → 无法解释。
        // (同一 crate 内不需要 import,Rust 侧算可达;这里故意跨 crate。)
        let mut graph = graph;
        graph.add_node(node(
            "crates/other/src/lib.rs::helper",
            NodeKind::Function,
            "crates/other/src/lib.rs",
            7,
        ));
        graph.add_node(node(
            "crates/other/src/lib.rs::caller",
            NodeKind::Function,
            "crates/other/src/lib.rs",
            9,
        ));
        fs::create_dir_all(dir.path().join("crates/other/src")).unwrap();
        fs::write(
            dir.path().join("crates/other/src/lib.rs"),
            "fn caller() {
    helper();
}
",
        )
        .unwrap();
        graph.add_edge(call_edge(
            "crates/other/src/lib.rs::caller",
            "src/b.rs::helper",
            Confidence::Inferred,
            "crates/other/src/lib.rs",
            2,
        ));
        let report = audit(&graph, dir.path(), &AuditOptions::default());
        // 同 crate 那条算 imported(同 crate 不需要 import),跨 crate 那条才无法解释。
        assert_eq!(report.by_evidence.get("imported"), Some(&1));
        assert_eq!(report.by_evidence.get("unexplained"), Some(&1));
        assert_eq!(report.explained, 1);
        assert_eq!(report.issues.len(), 1);
        assert!(
            report.issues[0].reason.contains("无法用唯一名"),
            "reason={:?}",
            report.issues
        );
    }

    #[test]
    fn missing_source_is_not_counted() {
        let dir = workspace();
        let graph = Graph::from_parts(
            vec![
                Node::file("src/a.rs"),
                node("src/a.rs::caller", NodeKind::Function, "src/a.rs", 1),
                node("src/a.rs::gone", NodeKind::Function, "src/a.rs", 1),
            ],
            vec![call_edge(
                "src/a.rs::caller",
                "src/a.rs::gone",
                Confidence::Extracted,
                "src/missing.rs",
                3,
            )],
        );
        let report = audit(&graph, dir.path(), &AuditOptions::default());
        assert_eq!(report.checked, 0, "读不到源码的边不算核对过");
        assert_eq!(report.unreadable, vec!["src/missing.rs".to_string()]);
        assert_eq!(report.location_precision(), 1.0);
    }

    #[test]
    fn path_traversal_is_not_read() {
        let dir = workspace();
        let graph = Graph::from_parts(
            vec![
                Node::file("src/a.rs"),
                node("src/a.rs::caller", NodeKind::Function, "src/a.rs", 1),
                node("src/a.rs::gone", NodeKind::Function, "src/a.rs", 1),
            ],
            vec![call_edge(
                "src/a.rs::caller",
                "src/a.rs::gone",
                Confidence::Extracted,
                "../outside.rs",
                1,
            )],
        );
        let report = audit(&graph, dir.path(), &AuditOptions::default());
        assert_eq!(report.checked, 0);
        assert_eq!(report.unreadable, vec!["../outside.rs".to_string()]);
    }

    #[test]
    fn max_edges_limits_the_audit() {
        let dir = workspace();
        let graph = Graph::from_parts(
            vec![
                Node::file("src/a.rs"),
                node("src/a.rs::caller", NodeKind::Function, "src/a.rs", 1),
                node("src/a.rs::one", NodeKind::Function, "src/a.rs", 1),
                node("src/a.rs::two", NodeKind::Function, "src/a.rs", 1),
            ],
            vec![
                call_edge(
                    "src/a.rs::caller",
                    "src/a.rs::one",
                    Confidence::Extracted,
                    "src/a.rs",
                    2,
                ),
                call_edge(
                    "src/a.rs::caller",
                    "src/a.rs::two",
                    Confidence::Extracted,
                    "src/a.rs",
                    2,
                ),
            ],
        );
        let options = AuditOptions {
            max_edges: 1,
            ..Default::default()
        };
        assert_eq!(audit(&graph, dir.path(), &options).checked, 1);
    }

    #[test]
    fn has_field_is_audited_with_type_identity_rules() {
        let dir = workspace();
        fs::write(
            dir.path().join("src/model.rs"),
            "struct Order {\n    items: Vec<Item>,\n}\nstruct Item;\n",
        )
        .unwrap();
        let graph = Graph::from_parts(
            vec![
                Node::file("src/model.rs"),
                node("src/model.rs::Order", NodeKind::Struct, "src/model.rs", 1),
                node("src/model.rs::Item", NodeKind::Struct, "src/model.rs", 4),
            ],
            vec![Edge {
                src: "src/model.rs::Order".into(),
                dst: "src/model.rs::Item".into(),
                relation: Relation::HasField,
                confidence: Confidence::Inferred,
                file: Some("src/model.rs".into()),
                line: 2,
            }],
        );
        let report = audit(&graph, dir.path(), &AuditOptions::default());
        assert_eq!(report.checked, 1);
        assert_eq!(report.located, 1);
        assert_eq!(report.explained, 1);
        assert_eq!(report.by_evidence.get("unique_name"), Some(&1));
        assert_eq!(report.by_relation["has_field"].checked, 1);
    }
}
