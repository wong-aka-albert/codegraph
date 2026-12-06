//! 链接阶段:把解析器留下的未解析引用落成 `INFERRED` 边。
//!
//! 本文件包含:
//! - [`LinkStats`] —解析结果计数(落边 / 多义丢弃 / 无候选);
//! - [`Linker`] —按名字索引候选节点,单条引用的解析;
//! - [`link_into`] —批量解析入口,把 [`UnresolvedRef`] 变成带 `INFERRED` 的边。
//!
//! 解析顺序(每一步都必须唯一,否则进入下一步):
//! 1. 名字命中且节点种类相容的候选只有一个 → 落边;
//! 2. 有限定路径时,用限定路径的最后一段收窄候选;
//! 3. 用调用方文件 `imports` 边指向的文件收窄候选;
//! 4. 仍然多义 → **丢弃并计数**,绝不按"第一个匹配"或"度数最高"猜。
//!
//! 本模块不知道任何语言语法:它只认"名字 + 限定路径 + 文件级导入"这三样东西,
//! 语言相关性留在各语言解析器里。

use std::collections::HashMap;

use crate::extract::UnresolvedRef;
use crate::graph::{Graph, NodeId, NodeKind, Relation, same_scope};

/// 链接结果计数。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LinkStats {
    /// 落成边的引用数。
    pub resolved: usize,
    /// 多义(有候选但不唯一)被丢弃的引用数。
    pub ambiguous: usize,
    /// 没有任何候选被丢弃的引用数。
    pub missing: usize,
}

impl LinkStats {
    /// 被丢弃的引用总数。
    pub fn dropped(&self) -> usize {
        self.ambiguous + self.missing
    }
}

/// 一个候选:构造时把解析要用的字段一次取好。
///
/// 为什么不在 `resolve` 里现查图:一条引用要反复判断候选的种类/文件/语言,
/// 每次 `graph.node()` 再加"按文件找语言"的全图扫描会让链接阶段变成平方级
/// (实测 1.9k 文件的 Rust 仓库要 17 s)。
#[derive(Debug, Clone)]
struct Candidate {
    id: NodeId,
    kind: NodeKind,
    file: String,
    language: Option<String>,
}

/// 按名字索引候选节点的解析器。
///
/// 候选表在构造时按节点 ID 排序,保证同一张图上的解析结果稳定。
#[derive(Debug, Default, Clone)]
pub struct Linker {
    /// 展示名 → 候选(按 ID 排序)。
    by_label: HashMap<String, Vec<Candidate>>,
    /// 文件 → 语言(文件节点没有语言,取该文件里符号节点上的语言)。
    file_languages: HashMap<String, Option<String>>,
}

impl Linker {
    /// 从已有图(节点已全部加入)构造候选表;文件节点不参与。
    pub fn new(graph: &Graph) -> Self {
        let mut by_label: HashMap<String, Vec<Candidate>> = HashMap::new();
        let mut file_languages: HashMap<String, Option<String>> = HashMap::new();
        for node in graph.nodes() {
            if node.kind == NodeKind::File {
                continue;
            }
            if node.language.is_some() {
                file_languages
                    .entry(node.file.clone())
                    .or_insert_with(|| node.language.clone());
            }
            by_label
                .entry(node.label.clone())
                .or_default()
                .push(Candidate {
                    id: node.id.clone(),
                    kind: node.kind,
                    file: node.file.clone(),
                    language: node.language.clone(),
                });
        }
        for candidates in by_label.values_mut() {
            candidates.sort_by(|left, right| left.id.cmp(&right.id));
        }
        Self {
            by_label,
            file_languages,
        }
    }

    /// 解析一条引用:唯一命中返回目标 ID,否则返回 `None` 并计入统计。
    pub fn resolve(
        &self,
        graph: &Graph,
        reference: &UnresolvedRef,
        stats: &mut LinkStats,
    ) -> Option<NodeId> {
        let Some(candidates) = self.by_label.get(&reference.name) else {
            stats.missing += 1;
            return None;
        };
        let caller_language = self
            .file_languages
            .get(&reference.file)
            .and_then(|language| language.clone());
        let mut matches: Vec<&Candidate> = candidates
            .iter()
            .filter(|candidate| {
                accepts(
                    reference.relation,
                    candidate.kind,
                    !reference.qualifier.is_empty(),
                )
                // 语言隔离:Go 的 `time.Duration` 不该连到 TS 里同名的 `Duration`。
                && language_compatible(caller_language.as_deref(), candidate.language.as_deref())
            })
            .collect();
        if matches.is_empty() {
            stats.missing += 1;
            return None;
        }
        // 无限定调用:名字唯一即可(语料里最常见的自由函数调用)。
        if matches.len() == 1 && reference.qualifier.is_empty() {
            stats.resolved += 1;
            return Some(matches[0].id.clone());
        }

        let imported = imported_files(graph, &reference.file);

        // 限定调用先按作用域尾段收窄,再要求"够得着";够不着的说明是外部同名类型,
        // 宁可丢边也不猜(`w.Write()` 之于 `io.Writer`)。
        if !reference.qualifier.is_empty() {
            match narrow_by_qualifier(
                &matches,
                &reference.qualifier,
                &reference.file,
                caller_language.as_deref(),
                &imported,
            ) {
                Narrowed::Matched(narrowed) => matches = narrowed,
                Narrowed::Unreachable => {
                    stats.ambiguous += 1;
                    return None;
                }
                Narrowed::NoMatch => {
                    // 尾段对不上任何作用域。此时**只允许靠导入关系确认**,并且限定段
                    // 必须就是那个文件自己的模块名:`paths::go_import_dirs` 里的 `paths`
                    // 对应 `src/paths.rs`(模块不是类型,不在作用域里)。
                    // 只要"被 import 覆盖"不够——`fmt::Errorf` 的文件也 import 了别的
                    // 有 `Errorf` 的文件,那会连错。
                    let narrowed: Vec<&Candidate> = matches
                        .iter()
                        .copied()
                        .filter(|candidate| {
                            imported.covers(&candidate.file)
                                && file_module_matches(&candidate.file, &reference.qualifier)
                        })
                        .collect();
                    if narrowed.len() == 1 {
                        stats.resolved += 1;
                        return Some(narrowed[0].id.clone());
                    }
                    stats.ambiguous += 1;
                    return None;
                }
            }
            if matches.len() == 1 {
                stats.resolved += 1;
                return Some(matches[0].id.clone());
            }
        }

        if imported.is_usable() {
            let narrowed: Vec<&Candidate> = matches
                .iter()
                .copied()
                .filter(|candidate| imported.covers(&candidate.file))
                .collect();
            if !narrowed.is_empty() {
                matches = narrowed;
            }
        }
        if matches.len() == 1 {
            stats.resolved += 1;
            return Some(matches[0].id.clone());
        }
        stats.ambiguous += 1;
        None
    }
}

/// 批量解析:把引用落成边并加入图。
///
/// 端点不存在的引用(例如引用了没被索引的文件)计为 `missing`,不入图。
pub fn link_into(graph: &mut Graph, references: &[UnresolvedRef]) -> LinkStats {
    let linker = Linker::new(graph);
    let mut stats = LinkStats::default();
    for reference in references {
        if graph.node(&reference.src).is_none() {
            stats.missing += 1;
            continue;
        }
        if let Some(dst) = linker.resolve(graph, reference, &mut stats)
            && dst != reference.src
        {
            graph.add_edge(reference.into_edge(dst));
        }
    }
    stats
}

/// 两个符号是否可能有关系:语言不同就不可能(跨语言 FFI 不建模)。
///
/// 只有一边有语言(外部导入的节点)时放行,保持宽容。
fn language_compatible(caller: Option<&str>, target: Option<&str>) -> bool {
    match (caller, target) {
        (Some(caller), Some(target)) => caller == target,
        _ => true,
    }
}

/// 关系与目标节点种类是否相容;不相容说明是另一个实体的同名符号。
///
/// `qualified` 表示引用带了限定路径:只有 `Type::name(...)` 这种写法才可能是关联
/// 函数/方法;不带限定的 `name()` 只可能是自由函数(方法调用需要 receiver)。
fn accepts(relation: Relation, kind: NodeKind, qualified: bool) -> bool {
    match relation {
        Relation::Calls => match kind {
            NodeKind::Function => true,
            NodeKind::Method => qualified,
            _ => false,
        },
        Relation::References => matches!(
            kind,
            NodeKind::Struct
                | NodeKind::Enum
                | NodeKind::Trait
                | NodeKind::TypeAlias
                | NodeKind::Module
                | NodeKind::Const
                | NodeKind::Static
                | NodeKind::Macro
        ),
        Relation::HasField => matches!(
            kind,
            NodeKind::Struct | NodeKind::Enum | NodeKind::Trait | NodeKind::TypeAlias
        ),
        Relation::Implements | Relation::Inherits => kind == NodeKind::Trait,
        _ => true,
    }
}

/// 用限定路径的最后一段去匹配候选的作用域末尾(忽略 `crate`/`self`/`super`/`Self`)。
///
/// **可达性**:光名字对上不足以落边。`w.Write()` 里的 `w` 是 `io.Writer`(外部接口),
/// 本地可能正好有个 `Writer` 类型带 `Write` 方法——按名字猜就会连错。所以候选必须
/// 在"调用方够得着"的地方:同文件、同包/同 crate,或者被调用方 import 了。
/// 一个都够不着说明这个类型来自没被索引的外部包,丢弃。
fn narrow_by_qualifier<'a>(
    matches: &[&'a Candidate],
    qualifier: &str,
    caller: &str,
    caller_language: Option<&str>,
    imported: &Imported<'_>,
) -> Narrowed<'a> {
    let mut segments: Vec<&str> = qualifier
        .split("::")
        .map(str::trim)
        .filter(|segment| !matches!(*segment, "" | "crate" | "self" | "super" | "Self"))
        .collect();
    let Some(last) = segments.pop() else {
        return Narrowed::NoMatch;
    };
    let narrowed: Vec<&'a Candidate> = matches
        .iter()
        .copied()
        .filter(|candidate| {
            scope_tail(&candidate.id, &candidate.file).is_some_and(|tail| tail == last)
        })
        .collect();
    if narrowed.is_empty() {
        return Narrowed::NoMatch;
    }
    let reachable: Vec<&'a Candidate> = narrowed
        .iter()
        .copied()
        .filter(|candidate| {
            imported.covers(&candidate.file)
                || same_scope(
                    caller,
                    &candidate.file,
                    caller_language,
                    candidate.language.as_deref(),
                )
        })
        .collect();
    if reachable.is_empty() {
        return Narrowed::Unreachable;
    }
    Narrowed::Matched(reachable)
}

/// 限定名收窄的结果。
enum Narrowed<'a> {
    /// 收窄后的候选(非空)。
    Matched(Vec<&'a Candidate>),
    /// 没有候选的作用域尾段是这个名字:限定名可能是模块路径,交给下一步。
    NoMatch,
    /// 有同名作用域,但调用方够不着:说明是外部同名类型。
    Unreachable,
}

/// 取节点 ID 的作用域最后一段:`a.rs::Agent::run` → `Agent`;自由函数无作用域。
fn scope_tail<'a>(id: &'a str, file: &str) -> Option<&'a str> {
    let scope = id.strip_prefix(file)?.strip_prefix("::")?;
    let (parent, _) = scope.rsplit_once("::")?;
    parent.rsplit("::").next()
}

/// 调用方文件导入的东西:具体文件 + 包目录。
///
/// Java/Go 的导入是包级的(见 `add_edge_or_prune`),所以"导入"既可能是文件,也可能是
/// 一个目录前缀;收窄时两者都算被导入。
struct Imported<'a> {
    files: Vec<&'a str>,
    directories: Vec<&'a str>,
}

impl Imported<'_> {
    fn is_usable(&self) -> bool {
        !self.files.is_empty() || !self.directories.is_empty()
    }

    /// 某个文件是否属于"被导入"的范围。
    fn covers(&self, file: &str) -> bool {
        self.files.contains(&file)
            || self.directories.iter().any(|directory| {
                file.strip_prefix(directory)
                    .is_some_and(|rest| rest.starts_with('/'))
            })
    }
}

/// 文件自己的模块名是不是这个限定段:`src/paths.rs` → `paths`,
/// `src/paths/mod.rs` → `paths`,`models/db/log.go` → `db` 或 `log`。
///
/// 只看最后两段(文件名、所在目录):模块路径不会再往深处套。
fn file_module_matches(file: &str, qualifier: &str) -> bool {
    let name = qualifier.rsplit("::").next().unwrap_or(qualifier);
    if name.is_empty() {
        return false;
    }
    let stem = file.rsplit_once('.').map_or(file, |(head, _)| head);
    let mut parts: Vec<&str> = stem.split('/').collect();
    // `mod.rs` / `index.ts`:模块名取所在目录。
    if matches!(parts.last(), Some(&"mod") | Some(&"index")) {
        parts.pop();
    }
    parts.iter().rev().take(2).any(|part| *part == name)
}

fn imported_files<'a>(graph: &'a Graph, file: &str) -> Imported<'a> {
    let mut files: Vec<&str> = Vec::new();
    let mut directories: Vec<&str> = Vec::new();
    for edge in graph.out_edges(&format!("file:{file}")) {
        if edge.relation != Relation::Imports {
            continue;
        }
        if let Some(target) = edge.dst.strip_prefix("dir:") {
            directories.push(target);
        } else if let Some(target) = edge.dst.strip_prefix("file:") {
            files.push(target);
        }
    }
    files.sort_unstable();
    files.dedup();
    directories.sort_unstable();
    directories.dedup();
    Imported { files, directories }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Confidence, Edge, Node};

    fn symbol(id: &str, kind: NodeKind, file: &str, line: u32) -> Node {
        symbol_in(id, kind, file, line, "rust")
    }

    fn symbol_in(id: &str, kind: NodeKind, file: &str, line: u32, language: &str) -> Node {
        Node {
            id: id.to_string(),
            label: id.rsplit("::").next().unwrap_or(id).to_string(),
            kind,
            file: file.to_string(),
            line,
            end_line: line,
            signature: None,
            language: Some(language.to_string()),
        }
    }

    fn call(src: &str, name: &str, qualifier: &str, file: &str) -> UnresolvedRef {
        UnresolvedRef {
            src: src.to_string(),
            relation: Relation::Calls,
            name: name.to_string(),
            qualifier: qualifier.to_string(),
            file: file.to_string(),
            line: 7,
        }
    }

    fn base_graph() -> Graph {
        Graph::from_parts(
            vec![
                Node::file("src/a.rs"),
                Node::file("src/b.rs"),
                Node::file("src/c.rs"),
                symbol("src/a.rs::caller", NodeKind::Function, "src/a.rs", 1),
                symbol("src/a.rs::shared", NodeKind::Function, "src/a.rs", 3),
                symbol("src/b.rs::helper", NodeKind::Function, "src/b.rs", 5),
            ],
            Vec::new(),
        )
    }

    #[test]
    fn unique_name_becomes_inferred_edge() {
        let mut graph = base_graph();
        let stats = link_into(
            &mut graph,
            &[call("src/a.rs::caller", "helper", "", "src/a.rs")],
        );
        assert_eq!(
            stats,
            LinkStats {
                resolved: 1,
                ..Default::default()
            }
        );
        let edge = graph
            .out_edges("src/a.rs::caller")
            .find(|edge| edge.relation == Relation::Calls)
            .expect("inferred edge");
        assert_eq!(edge.dst, "src/b.rs::helper");
        assert_eq!(edge.confidence, Confidence::Inferred);
        assert_eq!(edge.line, 7);
    }

    #[test]
    fn ambiguous_without_import_is_dropped() {
        let mut graph = base_graph();
        graph.add_node(symbol(
            "src/c.rs::helper",
            NodeKind::Function,
            "src/c.rs",
            9,
        ));
        let stats = link_into(
            &mut graph,
            &[call("src/a.rs::caller", "helper", "", "src/a.rs")],
        );
        assert_eq!(
            stats,
            LinkStats {
                ambiguous: 1,
                ..Default::default()
            }
        );
        assert_eq!(graph.out_edges("src/a.rs::caller").count(), 0);
    }

    #[test]
    fn import_narrows_ambiguous_name() {
        let mut graph = base_graph();
        graph.add_node(symbol(
            "src/c.rs::helper",
            NodeKind::Function,
            "src/c.rs",
            9,
        ));
        graph.add_edge(Edge {
            src: "file:src/a.rs".into(),
            dst: "file:src/c.rs".into(),
            relation: Relation::Imports,
            confidence: Confidence::Extracted,
            file: Some("src/a.rs".into()),
            line: 2,
        });
        let stats = link_into(
            &mut graph,
            &[call("src/a.rs::caller", "helper", "", "src/a.rs")],
        );
        assert_eq!(stats.resolved, 1);
        let targets: Vec<&str> = graph
            .out_edges("src/a.rs::caller")
            .map(|edge| edge.dst.as_str())
            .collect();
        assert_eq!(targets, ["src/c.rs::helper"]);
    }

    #[test]
    fn qualifier_narrows_ambiguous_name() {
        let mut graph = base_graph();
        graph.add_node(symbol(
            "src/c.rs::Agent::helper",
            NodeKind::Method,
            "src/c.rs",
            9,
        ));
        graph.add_edge(Edge {
            src: "file:src/a.rs".into(),
            dst: "file:src/c.rs".into(),
            relation: Relation::Imports,
            confidence: Confidence::Extracted,
            file: Some("src/a.rs".into()),
            line: 1,
        });
        let reference = call("src/a.rs::caller", "helper", "crate::c::Agent", "src/a.rs");
        let stats = link_into(&mut graph, &[reference]);
        assert_eq!(stats.resolved, 1);
        let targets: Vec<&str> = graph
            .out_edges("src/a.rs::caller")
            .map(|edge| edge.dst.as_str())
            .collect();
        assert_eq!(targets, ["src/c.rs::Agent::helper"]);
    }

    #[test]
    fn qualifier_from_external_type_is_dropped() {
        // `w.Write()` 里的 `w` 是外部接口 `io.Writer`:本地恰好有个 Writer.Write,
        // 但那不是它的实现。够不着(不同目录、没被导入)就不能落边。
        let mut graph = Graph::new();
        graph.add_node(symbol(
            "cmd/hook.go::cmd::write",
            NodeKind::Function,
            "cmd/hook.go",
            3,
        ));
        graph.add_node(symbol(
            "modules/zstd/zstd.go::zstd::Writer::Write",
            NodeKind::Method,
            "modules/zstd/zstd.go",
            9,
        ));
        let reference = call("cmd/hook.go::cmd::write", "Write", "Writer", "cmd/hook.go");
        let stats = link_into(&mut graph, &[reference]);
        assert_eq!(stats.resolved, 0, "猜出来的边比缺边更糟");
        assert!(graph.out_edges("cmd/hook.go::cmd::write").next().is_none());
    }

    #[test]
    fn cross_language_name_match_is_rejected() {
        // Go 的 `time.Duration` 不该连到 TS 里同名的 `Duration`(实测 gitea 上出现过)。
        let mut graph = Graph::new();
        graph.add_node(symbol_in(
            "pkg/app/x.go::app::run",
            NodeKind::Function,
            "pkg/app/x.go",
            3,
            "go",
        ));
        graph.add_node(symbol_in(
            "web/src/time.ts::Duration",
            NodeKind::TypeAlias,
            "web/src/time.ts",
            9,
            "typescript",
        ));
        let reference = call("pkg/app/x.go::app::run", "Duration", "", "pkg/app/x.go");
        let stats = link_into(&mut graph, &[reference]);
        assert_eq!(stats.resolved, 0, "跨语言同名不是同一个符号");
        assert!(graph.out_edges("pkg/app/x.go::app::run").next().is_none());
    }

    #[test]
    fn external_package_call_is_dropped() {
        // `fmt.Errorf(...)`:本仓没有 `fmt` 包,不能连到本仓同名的 `Errorf`。
        let mut graph = Graph::new();
        graph.add_node(symbol_in(
            "models/log.go::models::save",
            NodeKind::Function,
            "models/log.go",
            3,
            "go",
        ));
        graph.add_node(symbol_in(
            "models/log.go::models::Errorf",
            NodeKind::Function,
            "models/log.go",
            20,
            "go",
        ));
        graph.add_node(symbol_in(
            "models/db/log.go::db::Errorf",
            NodeKind::Function,
            "models/db/log.go",
            11,
            "go",
        ));
        graph.add_edge(Edge {
            src: "file:models/log.go".into(),
            dst: "file:models/db/log.go".into(),
            relation: Relation::Imports,
            confidence: Confidence::Extracted,
            file: Some("models/log.go".into()),
            line: 1,
        });
        let reference = call(
            "models/log.go::models::save",
            "Errorf",
            "fmt",
            "models/log.go",
        );
        let stats = link_into(&mut graph, &[reference]);
        assert_eq!(stats.resolved, 0, "外部包的同名函数不是本仓的");
        assert!(
            graph
                .out_edges("models/log.go::models::save")
                .next()
                .is_none()
        );
    }

    #[test]
    fn same_package_qualifier_resolves() {
        // Go/Java 的同包类型不需要 import:同目录即够得着。
        let mut graph = Graph::new();
        graph.add_node(symbol_in(
            "pkg/app/x.go::app::run",
            NodeKind::Function,
            "pkg/app/x.go",
            3,
            "go",
        ));
        graph.add_node(symbol_in(
            "pkg/app/store.go::app::Store::Save",
            NodeKind::Method,
            "pkg/app/store.go",
            9,
            "go",
        ));
        let reference = call("pkg/app/x.go::app::run", "Save", "Store", "pkg/app/x.go");
        let stats = link_into(&mut graph, &[reference]);
        assert_eq!(stats.resolved, 1);
        let targets: Vec<&str> = graph
            .out_edges("pkg/app/x.go::app::run")
            .map(|edge| edge.dst.as_str())
            .collect();
        assert_eq!(targets, ["pkg/app/store.go::app::Store::Save"]);
    }

    #[test]
    fn package_import_narrows_to_its_files() {
        // Java/Go 的导入指向包节点 `dir:<path>`:收窄时按目录前缀算。
        let mut graph = Graph::new();
        graph.add_node(Node::file("cmd/hook.go"));
        graph.add_node(Node::file("modules/zstd/zstd.go"));
        graph.add_node(Node::file("modules/other/other.go"));
        graph.add_node(symbol(
            "cmd/hook.go::cmd::write",
            NodeKind::Function,
            "cmd/hook.go",
            3,
        ));
        graph.add_node(symbol(
            "modules/zstd/zstd.go::zstd::Encode",
            NodeKind::Function,
            "modules/zstd/zstd.go",
            9,
        ));
        graph.add_node(symbol(
            "modules/other/other.go::other::Encode",
            NodeKind::Function,
            "modules/other/other.go",
            9,
        ));
        graph.add_edge(Edge {
            src: "file:cmd/hook.go".into(),
            dst: "dir:modules/zstd".into(),
            relation: Relation::Imports,
            confidence: Confidence::Extracted,
            file: Some("cmd/hook.go".into()),
            line: 1,
        });
        let stats = link_into(
            &mut graph,
            &[call("cmd/hook.go::cmd::write", "Encode", "", "cmd/hook.go")],
        );
        assert_eq!(stats.resolved, 1);
        let targets: Vec<&str> = graph
            .out_edges("cmd/hook.go::cmd::write")
            .map(|edge| edge.dst.as_str())
            .collect();
        assert_eq!(targets, ["modules/zstd/zstd.go::zstd::Encode"]);
    }

    #[test]
    fn package_import_makes_qualified_call_reachable() {
        let mut graph = Graph::new();
        graph.add_node(Node::file("pkg/app/app.go"));
        graph.add_node(Node::file("pkg/util/util.go"));
        graph.add_node(symbol_in(
            "pkg/app/app.go::app::Run",
            NodeKind::Function,
            "pkg/app/app.go",
            5,
            "go",
        ));
        graph.add_node(symbol_in(
            "pkg/util/util.go::util::Helper",
            NodeKind::Function,
            "pkg/util/util.go",
            3,
            "go",
        ));
        graph.add_node(Node {
            id: "dir:pkg/util".into(),
            label: "util".into(),
            kind: NodeKind::Module,
            file: "pkg/util/".into(),
            line: 0,
            end_line: 0,
            signature: None,
            language: None,
        });
        graph.add_edge(Edge {
            src: "file:pkg/app/app.go".into(),
            dst: "dir:pkg/util".into(),
            relation: Relation::Imports,
            confidence: Confidence::Extracted,
            file: Some("pkg/app/app.go".into()),
            line: 3,
        });
        let reference = call(
            "pkg/app/app.go::app::Run",
            "Helper",
            "util",
            "pkg/app/app.go",
        );
        let stats = link_into(&mut graph, &[reference]);
        assert_eq!(
            stats,
            LinkStats {
                resolved: 1,
                ..Default::default()
            }
        );
    }

    #[test]
    fn kind_mismatch_is_not_a_candidate() {
        let mut graph = base_graph();
        graph.add_node(symbol("src/c.rs::helper", NodeKind::Struct, "src/c.rs", 9));
        // 调用只认 function/method,结构体同名不算候选。
        let stats = link_into(
            &mut graph,
            &[call("src/a.rs::caller", "helper", "", "src/a.rs")],
        );
        assert_eq!(stats.resolved, 1, "结构体同名不应抢走调用候选");
    }

    #[test]
    fn missing_target_is_counted_and_ignored() {
        let mut graph = base_graph();
        let stats = link_into(
            &mut graph,
            &[call("src/a.rs::caller", "nowhere", "", "src/a.rs")],
        );
        assert_eq!(
            stats,
            LinkStats {
                missing: 1,
                ..Default::default()
            }
        );
        assert_eq!(graph.edge_count(), 0);
    }

    #[test]
    fn unknown_source_is_counted() {
        let mut graph = base_graph();
        let stats = link_into(
            &mut graph,
            &[call("src/a.rs::ghost", "helper", "", "src/a.rs")],
        );
        assert_eq!(stats.missing, 1);
        assert_eq!(graph.edge_count(), 0);
    }

    #[test]
    fn unqualified_call_never_matches_a_method() {
        // 只有方法叫 helper:无限定的 `helper()` 不可能是它的调用。
        let mut graph = Graph::from_parts(
            vec![
                Node::file("src/a.rs"),
                Node::file("src/c.rs"),
                symbol("src/a.rs::caller", NodeKind::Function, "src/a.rs", 1),
                symbol("src/c.rs::Agent::helper", NodeKind::Method, "src/c.rs", 9),
            ],
            Vec::new(),
        );
        let stats = link_into(
            &mut graph,
            &[call("src/a.rs::caller", "helper", "", "src/a.rs")],
        );
        assert_eq!(
            stats,
            LinkStats {
                missing: 1,
                ..Default::default()
            }
        );
        assert_eq!(graph.out_edges("src/a.rs::caller").count(), 0);
    }

    #[test]
    fn qualified_call_may_match_a_method() {
        let mut graph = base_graph();
        graph.add_node(symbol(
            "src/c.rs::Agent::helper",
            NodeKind::Method,
            "src/c.rs",
            9,
        ));
        // 真实 Rust 里要先 `use c::Agent;` 才写得出 `Agent::helper()`。
        graph.add_edge(Edge {
            src: "file:src/a.rs".into(),
            dst: "file:src/c.rs".into(),
            relation: Relation::Imports,
            confidence: Confidence::Extracted,
            file: Some("src/a.rs".into()),
            line: 1,
        });
        let reference = call("src/a.rs::caller", "helper", "crate::c::Agent", "src/a.rs");
        let stats = link_into(&mut graph, &[reference]);
        assert_eq!(stats.resolved, 1);
    }

    #[test]
    fn bare_module_qualifier_resolves_through_imports() {
        let mut graph = base_graph();
        // `paths` 是模块名,不是类型:作用域尾段对不上,只能靠 `use crate::paths;` 的边确认。
        graph.add_node(symbol(
            "src/paths.rs::dir_of",
            NodeKind::Function,
            "src/paths.rs",
            4,
        ));
        graph.add_edge(Edge {
            src: "file:src/a.rs".into(),
            dst: "file:src/paths.rs".into(),
            relation: Relation::Imports,
            confidence: Confidence::Extracted,
            file: Some("src/a.rs".into()),
            line: 1,
        });
        let reference = call("src/a.rs::caller", "dir_of", "paths", "src/a.rs");
        let stats = link_into(&mut graph, &[reference]);
        assert_eq!(stats.resolved, 1);
    }

    #[test]
    fn bare_module_qualifier_without_import_stays_unlinked() {
        let mut graph = base_graph();
        graph.add_node(symbol(
            "src/paths.rs::dir_of",
            NodeKind::Function,
            "src/paths.rs",
            4,
        ));
        // 没有 imports 边就等于是外部模块(`fmt::write`),按名字连就是猜。
        let reference = call("src/a.rs::caller", "dir_of", "fmt", "src/a.rs");
        let stats = link_into(&mut graph, &[reference]);
        assert_eq!(stats.resolved, 0);
        assert_eq!(stats.ambiguous, 1);
    }

    #[test]
    fn reference_relation_prefers_type_kinds() {
        let mut graph = base_graph();
        graph.add_node(symbol("src/c.rs::Agent", NodeKind::Struct, "src/c.rs", 4));
        let reference = UnresolvedRef {
            relation: Relation::References,
            ..call("src/a.rs::caller", "Agent", "", "src/a.rs")
        };
        let stats = link_into(&mut graph, &[reference]);
        assert_eq!(stats.resolved, 1);
        assert_eq!(
            graph
                .out_edges("src/a.rs::caller")
                .next()
                .map(|edge| edge.relation),
            Some(Relation::References)
        );
    }

    #[test]
    fn has_field_only_links_unique_types_and_drops_ambiguity() {
        let mut graph = base_graph();
        graph.add_node(symbol("src/a.rs::Order", NodeKind::Struct, "src/a.rs", 2));
        graph.add_node(symbol("src/b.rs::Item", NodeKind::Struct, "src/b.rs", 4));
        graph.add_node(symbol("src/c.rs::Item", NodeKind::Function, "src/c.rs", 8));
        let reference = UnresolvedRef {
            relation: Relation::HasField,
            ..call("src/a.rs::Order", "Item", "", "src/a.rs")
        };
        let stats = link_into(&mut graph, std::slice::from_ref(&reference));
        assert_eq!(stats.resolved, 1, "同名函数不能参与字段类型链接");
        let edge = graph
            .out_edges("src/a.rs::Order")
            .find(|edge| edge.relation == Relation::HasField)
            .expect("字段组合边");
        assert_eq!(edge.dst, "src/b.rs::Item");

        graph.add_node(symbol("src/c.rs::Item", NodeKind::Struct, "src/c.rs", 12));
        let stats = link_into(&mut graph, &[reference]);
        assert_eq!(stats.ambiguous, 1, "多个类型候选必须丢弃");
        assert_eq!(
            graph
                .out_edges("src/a.rs::Order")
                .filter(|edge| edge.relation == Relation::HasField)
                .count(),
            1,
            "多义重试不能新增猜测边"
        );
    }
}
