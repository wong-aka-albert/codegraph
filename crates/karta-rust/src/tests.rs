//! Rust 解析器的夹具测试:节点 ID、确定的边、未解析引用。
//!
//! 每个用例都是"一段源码 → 断言节点/边集合",不依赖文件系统。

use karta_core::UnresolvedRef;
use karta_core::{
    Confidence, Extractor, FileFragment, Language, Node, NodeKind, Relation, SourceFile,
};

use crate::RustExtractor;

/// 解析一段源码。
fn fragment(path: &str, source: &str) -> FileFragment {
    RustExtractor::new()
        .extract(&SourceFile {
            path,
            source,
            language: Language::Rust,
        })
        .expect("解析失败")
}

fn node_ids(fragment: &FileFragment) -> Vec<String> {
    let mut ids: Vec<String> = fragment.nodes.iter().map(|node| node.id.clone()).collect();
    ids.sort();
    ids
}

fn node<'a>(fragment: &'a FileFragment, id: &str) -> &'a Node {
    fragment
        .nodes
        .iter()
        .find(|node| node.id == id)
        .unwrap_or_else(|| panic!("缺少节点 {id};实际有 {:?}", node_ids(fragment)))
}

fn has_edge(fragment: &FileFragment, src: &str, relation: Relation, dst: &str) -> bool {
    fragment
        .edges
        .iter()
        .any(|edge| edge.src == src && edge.relation == relation && edge.dst == dst)
}

fn call_targets(fragment: &FileFragment, src: &str) -> Vec<String> {
    let mut targets: Vec<String> = fragment
        .edges
        .iter()
        .filter(|edge| edge.src == src && edge.relation == Relation::Calls)
        .map(|edge| edge.dst.clone())
        .collect();
    targets.sort();
    targets
}

fn unresolved<'a>(fragment: &'a FileFragment, name: &str) -> Vec<&'a UnresolvedRef> {
    fragment
        .unresolved
        .iter()
        .filter(|reference| reference.name == name)
        .collect()
}

#[test]
fn collects_items_with_stable_ids() {
    let source = r#"
mod parser {
    pub fn parse() {}
    struct Token;
}
struct Agent { name: String }
enum Mode { Fast, Slow }
trait Store {
    fn get(&self) -> u32;
    fn put(&mut self, value: u32);
}
type Callback = fn(u32) -> u32;
const LIMIT: usize = 4;
static NAME: &str = "x";
macro_rules! noop { () => {} }
fn run() { parser::parse(); }
impl Agent { fn new() {} }
"#;
    let fragment = fragment("src/lib.rs", source);
    assert_eq!(
        node_ids(&fragment),
        vec![
            "src/lib.rs::Agent",
            "src/lib.rs::Agent::new",
            "src/lib.rs::Callback",
            "src/lib.rs::LIMIT",
            "src/lib.rs::Mode",
            "src/lib.rs::NAME",
            "src/lib.rs::Store",
            "src/lib.rs::Store::get",
            "src/lib.rs::Store::put",
            "src/lib.rs::noop",
            "src/lib.rs::parser",
            "src/lib.rs::parser::Token",
            "src/lib.rs::parser::parse",
            "src/lib.rs::run",
        ]
    );
    assert_eq!(node(&fragment, "src/lib.rs::Agent").kind, NodeKind::Struct);
    assert_eq!(
        node(&fragment, "src/lib.rs::Agent::new").kind,
        NodeKind::Method
    );
    assert_eq!(node(&fragment, "src/lib.rs::parser").kind, NodeKind::Module);
    assert_eq!(
        node(&fragment, "src/lib.rs::parser::parse").kind,
        NodeKind::Function
    );
    assert_eq!(
        node(&fragment, "src/lib.rs::Store::get").kind,
        NodeKind::Method
    );
    assert_eq!(
        node(&fragment, "src/lib.rs::Callback").kind,
        NodeKind::TypeAlias
    );
    assert_eq!(node(&fragment, "src/lib.rs::LIMIT").kind, NodeKind::Const);
    assert_eq!(node(&fragment, "src/lib.rs::NAME").kind, NodeKind::Static);
    assert_eq!(node(&fragment, "src/lib.rs::noop").kind, NodeKind::Macro);
    assert_eq!(
        node(&fragment, "src/lib.rs::Agent").language.as_deref(),
        Some("rust")
    );
}

#[test]
fn contains_edges_follow_lexical_ownership() {
    let source = r#"
mod outer {
    fn inner() {}
}
struct Store;
impl Store {
    fn get(&self) {}
}
"#;
    let fragment = fragment("src/lib.rs", source);
    assert!(has_edge(
        &fragment,
        "file:src/lib.rs",
        Relation::Contains,
        "src/lib.rs::outer"
    ));
    assert!(has_edge(
        &fragment,
        "src/lib.rs::outer",
        Relation::Contains,
        "src/lib.rs::outer::inner"
    ));
    // 方法挂在类型节点下,而不是文件节点下(impl 块不单独建节点)。
    assert!(has_edge(
        &fragment,
        "src/lib.rs::Store",
        Relation::Contains,
        "src/lib.rs::Store::get"
    ));
    assert!(!has_edge(
        &fragment,
        "file:src/lib.rs",
        Relation::Contains,
        "src/lib.rs::Store::get"
    ));
}

#[test]
fn same_file_call_is_extracted_with_line() {
    let source = "fn helper() {}\n\nfn main() {\n    helper();\n}\n";
    let fragment = fragment("src/lib.rs", source);
    assert_eq!(
        call_targets(&fragment, "src/lib.rs::main"),
        ["src/lib.rs::helper"]
    );
    let edge = fragment
        .edges
        .iter()
        .find(|edge| edge.relation == Relation::Calls)
        .expect("缺少 calls 边");
    assert_eq!(edge.confidence, Confidence::Extracted);
    assert_eq!(edge.line, 4);
    assert_eq!(edge.file.as_deref(), Some("src/lib.rs"));
}

#[test]
fn qualified_call_resolves_module_scope() {
    let source = "mod a {\n    pub fn run() {}\n}\nmod b {\n    pub fn run() {}\n}\nfn main() {\n    a::run();\n}\n";
    let fragment = fragment("src/lib.rs", source);
    assert_eq!(
        call_targets(&fragment, "src/lib.rs::main"),
        ["src/lib.rs::a::run"]
    );
    assert!(fragment.unresolved.is_empty());
}

#[test]
fn ambiguous_same_file_call_is_left_unresolved() {
    let source = "mod a {\n    pub fn run() {}\n}\nmod b {\n    pub fn run() {}\n}\nfn main() {\n    run();\n}\n";
    let fragment = fragment("src/lib.rs", source);
    assert!(call_targets(&fragment, "src/lib.rs::main").is_empty());
    let references = unresolved(&fragment, "run");
    assert_eq!(references.len(), 1);
    assert_eq!(references[0].relation, Relation::Calls);
    assert_eq!(references[0].line, 8);
    assert_eq!(references[0].src, "src/lib.rs::main");
}

#[test]
fn method_call_on_unknown_receiver_is_dropped() {
    let source = "fn main() {\n    let value = 1;\n    value.consume();\n}\n";
    let fragment = fragment("src/lib.rs", source);
    assert!(fragment.unresolved.is_empty(), "方法调用不做跨文件推断");
    assert!(
        fragment
            .edges
            .iter()
            .all(|edge| edge.relation != Relation::Calls)
    );
}

#[test]
fn method_call_on_untyped_receiver_is_not_matched_by_name() {
    // 真实缺陷回归:`str` 的 `.fmt()` 曾被当成同文件 `ColorWhen::fmt` 的调用。
    let source = r#"
struct ColorWhen;
impl std::fmt::Display for ColorWhen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.name();
        name.fmt(f)
    }
}
impl ColorWhen {
    fn name(&self) -> &str {
        "always"
    }
}
"#;
    let fragment = fragment("src/lib.rs", source);
    assert_eq!(
        call_targets(&fragment, "src/lib.rs::ColorWhen::fmt"),
        ["src/lib.rs::ColorWhen::name"],
        "self 方法调用要落边,但 name.fmt(f) 不能连到 fmt 自己"
    );
}

#[test]
fn typed_receiver_resolves_method_call() {
    let source = "struct Store;
impl Store {
    fn bump(&mut self) {}
}
fn run(store: &mut Store) {
    store.bump();
}
";
    let fragment = fragment("src/lib.rs", source);
    assert_eq!(
        call_targets(&fragment, "src/lib.rs::run"),
        ["src/lib.rs::Store::bump"]
    );
}

#[test]
fn call_line_points_at_the_callee_name() {
    let source = "fn helper() {}
fn caller() {
    let value = 1;
    value
        .to_string()
        .len();
    helper();
}
";
    let fragment = fragment("src/lib.rs", source);
    let edge = fragment
        .edges
        .iter()
        .find(|edge| edge.relation == Relation::Calls)
        .expect("缺少 calls 边");
    assert_eq!(edge.dst, "src/lib.rs::helper");
    assert_eq!(edge.line, 7, "行号指向被调用的名字所在行");
}

#[test]
fn chained_receiver_with_known_type_uses_callee_line() {
    // 多行链式调用:行号落在 `.helper()` 那一行,而不是链的起点。
    let source = "struct Store;
impl Store {
    fn helper(&self) -> u32 {
        1
    }
}
fn run(store: &Store) {
    let value = store
        .helper();
    let _ = value;
}
";
    let fragment = fragment("src/lib.rs", source);
    let edge = fragment
        .edges
        .iter()
        .find(|edge| edge.relation == Relation::Calls)
        .expect("缺少 calls 边");
    assert_eq!(edge.dst, "src/lib.rs::Store::helper");
    assert_eq!(edge.line, 9);
}

#[test]
fn call_to_local_binding_is_not_an_edge() {
    let source =
        "fn helper() {}\nfn main() {\n    let helper = |value: u32| value;\n    helper(1);\n}\n";
    let fragment = fragment("src/lib.rs", source);
    assert!(
        call_targets(&fragment, "src/lib.rs::main").is_empty(),
        "局部变量调用不能连到同名函数"
    );
}

#[test]
fn use_and_mod_declarations_become_file_imports() {
    let source = "mod agent;\nuse crate::store::Store;\n";
    let fragment = fragment("src/lib.rs", source);
    let mut imports: Vec<String> = fragment
        .edges
        .iter()
        .filter(|edge| edge.relation == Relation::Imports)
        .map(|edge| edge.dst.clone())
        .collect();
    imports.sort();
    assert_eq!(
        imports,
        vec![
            "file:src/agent.rs",
            "file:src/agent/mod.rs",
            "file:src/store.rs",
            "file:src/store/Store.rs",
            "file:src/store/Store/mod.rs",
            "file:src/store/mod.rs",
        ]
    );
    let edge = fragment
        .edges
        .iter()
        .find(|edge| edge.dst == "file:src/store.rs")
        .expect("缺少 store 导入边");
    assert_eq!(edge.confidence, Confidence::Extracted);
    assert_eq!(edge.line, 2);
}

#[test]
fn cross_crate_use_points_at_the_dependency_module() {
    let source = "use serde::Deserialize;\nuse bevy_ecs::system::Query;\nuse bevy_ecs::Plugin;\n";
    let fragment = fragment("crates/bevy_app/src/lib.rs", source);
    let mut imports: Vec<String> = fragment
        .edges
        .iter()
        .filter(|edge| edge.relation == Relation::Imports)
        .map(|edge| edge.dst.clone())
        .collect();
    imports.sort();
    // `bevy_ecs::system::Query`:依赖由 `system.rs` 承载,**不再**额外补 crate 根边
    // (crate 根边会把 7 行的 lib.rs 刷成假枢纽,文件级环/DSM 一起被污染)。
    for expected in [
        "file:crates/bevy_ecs/src/system.rs",
        "file:crates/bevy_ecs/src/system/mod.rs",
        "file:crates/serde/src/lib.rs",
    ] {
        assert!(
            imports.iter().any(|import| import == expected),
            "缺少候选 {expected}:{imports:?}"
        );
    }
    // 但"根上的条目"(`bevy_ecs::Plugin`,路径里只有 1 段)必须保留 crate 根边:
    // 那是唯一能表达"依赖这个 crate"的候选。
    assert!(
        imports
            .iter()
            .any(|import| import == "file:crates/bevy_ecs/src/lib.rs"),
        "根上的条目必须保留 crate 根边:{imports:?}"
    );
    assert!(
        imports.iter().all(|import| {
            let path = import.strip_prefix("file:").unwrap_or(import);
            path.starts_with("crates/")
                || path.starts_with("src/")
                || path.starts_with("bevy_ecs/")
                || path.starts_with("bevy-ecs/")
                || path.starts_with("serde/")
        }),
        "跨 crate 候选不能落到别的目录:{imports:?}"
    );
}

#[test]
fn pub_use_reexports_become_file_imports() {
    // `pub use` 的 use_declaration 第一个具名子节点是 visibility_modifier,
    // 按 named_child(0) 取路径会把整条 re-export 静默吞掉——既没有边,也没有
    // unresolved 记录。re-export 是 crate 拆分后最常见的写法,漏了就整条
    // crate 依赖在图上消失。
    let source = "pub use crate::store::Store;\npub use serde::Serialize as Ser;\n";
    let fragment = fragment("src/lib.rs", source);
    let mut imports: Vec<String> = fragment
        .edges
        .iter()
        .filter(|edge| edge.relation == Relation::Imports)
        .map(|edge| edge.dst.clone())
        .collect();
    imports.sort();
    assert!(
        imports.iter().any(|import| import == "file:src/store.rs"),
        "`pub use` 没有产生导入边:{imports:?}"
    );
    let line = fragment
        .edges
        .iter()
        .filter(|edge| edge.relation == Relation::Imports)
        .map(|edge| edge.line)
        .min();
    assert_eq!(line, Some(1), "导入边要记在 `pub use` 那一行");
}

#[test]
fn hyphenated_crate_directories_are_candidates() {
    // 包名带连字符时 `use` 里写的是下划线,目录名是连字符:
    // 只按下划线找会一条边都落不下来。
    let source = "use karta_core::graph::Graph;\n";
    let fragment = fragment("crates/karta-rust/src/walk.rs", source);
    let mut imports: Vec<String> = fragment
        .edges
        .iter()
        .filter(|edge| edge.relation == Relation::Imports)
        .map(|edge| edge.dst.clone())
        .collect();
    imports.sort();
    for expected in [
        "file:crates/karta-core/src/graph.rs",
        "file:crates/karta-core/src/graph/mod.rs",
    ] {
        assert!(
            imports.iter().any(|import| import == expected),
            "缺少候选 {expected}:{imports:?}"
        );
    }
    // 带模块段的跨 crate `use` 不再额外产出 crate 根边(见 paths 的约定)。
    assert!(
        !imports
            .iter()
            .any(|import| import == "file:crates/karta-core/src/lib.rs"),
        "不该再有 crate 根边:{imports:?}"
    );
}

#[test]
fn implements_edge_for_local_trait() {
    let source = "trait Store {}\nstruct Agent;\nimpl Store for Agent {}\n";
    let fragment = fragment("src/lib.rs", source);
    assert!(
        has_edge(
            &fragment,
            "src/lib.rs::Agent",
            Relation::Implements,
            "src/lib.rs::Store"
        ),
        "本地 trait 的实现关系应落成 EXTRACTED 边"
    );
}

#[test]
fn external_trait_impl_is_left_unresolved() {
    let source = "struct Agent;\nimpl std::fmt::Display for Agent {}\n";
    let fragment = fragment("src/lib.rs", source);
    let references = unresolved(&fragment, "Display");
    assert_eq!(references.len(), 1);
    assert_eq!(references[0].relation, Relation::Implements);
    assert_eq!(references[0].src, "src/lib.rs::Agent");
}

#[test]
fn supertrait_becomes_inherits_edge() {
    let source = "trait Base {}\ntrait Store: Base {}\n";
    let fragment = fragment("src/lib.rs", source);
    assert!(has_edge(
        &fragment,
        "src/lib.rs::Store",
        Relation::Inherits,
        "src/lib.rs::Base"
    ));
}

#[test]
fn field_types_are_has_field_and_signature_types_stay_references() {
    let source = "struct Config;\nstruct Service {\n    config: Config,\n}\nfn build(config: Config) -> Config {\n    config\n}\n";
    let fragment = fragment("src/lib.rs", source);
    assert!(has_edge(
        &fragment,
        "src/lib.rs::Service",
        Relation::HasField,
        "src/lib.rs::Config"
    ));
    assert!(!has_edge(
        &fragment,
        "src/lib.rs::Service",
        Relation::References,
        "src/lib.rs::Config"
    ));
    assert!(has_edge(
        &fragment,
        "src/lib.rs::build",
        Relation::References,
        "src/lib.rs::Config"
    ));
}

#[test]
fn builtin_types_are_filtered_unless_defined_here() {
    let filtered = fragment(
        "src/lib.rs",
        "fn send(value: String) -> Vec<String> { Vec::new() }\n",
    );
    assert!(
        filtered
            .edges
            .iter()
            .all(|edge| edge.relation != Relation::References),
        "标准库类型不该占度数"
    );

    // 本文件定义了同名类型时,引用必须保留(定义感知的过滤)。
    let defined = fragment("src/lib.rs", "struct String;\nfn send(value: String) {}\n");
    assert!(has_edge(
        &defined,
        "src/lib.rs::send",
        Relation::References,
        "src/lib.rs::String"
    ));
}

#[test]
fn cross_file_targets_are_left_unresolved() {
    let source = "fn main() {\n    external_helper();\n    crate::other::Thing::build();\n}\n";
    let fragment = fragment("src/lib.rs", source);
    let calls: Vec<&UnresolvedRef> = fragment
        .unresolved
        .iter()
        .filter(|reference| reference.relation == Relation::Calls)
        .collect();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].name, "external_helper");
    assert!(calls[0].qualifier.is_empty());
    assert_eq!(calls[1].name, "build");
    assert_eq!(calls[1].qualifier, "crate::other::Thing");
}

#[test]
fn signature_is_one_line_and_positions_are_one_based() {
    let source = "\n\nfn run(\n    value: u32,\n) -> u32 {\n    value\n}\n";
    let fragment = fragment("src/lib.rs", source);
    let run = node(&fragment, "src/lib.rs::run");
    assert_eq!(run.line, 3);
    assert_eq!(run.end_line, 7);
    assert_eq!(
        run.signature.as_deref(),
        Some("fn run( value: u32, ) -> u32")
    );
}

#[test]
fn enum_variant_field_types_become_has_field() {
    let source = "struct Config;\nenum Mode {\n    Fast,\n    Custom(Config),\n    Named { config: Config },\n}\n";
    let fragment = fragment("src/lib.rs", source);
    let count = fragment
        .edges
        .iter()
        .filter(|edge| edge.src == "src/lib.rs::Mode" && edge.relation == Relation::HasField)
        .count();
    assert_eq!(count, 2, "元组字段与命名字段都要有字段组合边");
    assert!(
        fragment
            .edges
            .iter()
            .filter(|edge| edge.src == "src/lib.rs::Mode")
            .all(|edge| edge.relation != Relation::References)
    );
}

#[test]
fn field_generics_are_unwrapped_without_container_noise() {
    let fragment = fragment(
        "src/lib.rs",
        "struct Item;\nstruct User;\nstruct Order {\n    items: Vec<Arc<Item>>,\n    owner: Option<RwLock<User>>,\n    marker: PhantomData<Item>,\n}\n",
    );
    for target in ["src/lib.rs::Item", "src/lib.rs::User"] {
        assert!(has_edge(
            &fragment,
            "src/lib.rs::Order",
            Relation::HasField,
            target
        ));
    }
    assert!(unresolved(&fragment, "Vec").is_empty());
    assert!(unresolved(&fragment, "Arc").is_empty());
    assert!(unresolved(&fragment, "Option").is_empty());
    assert!(unresolved(&fragment, "RwLock").is_empty());
    assert!(unresolved(&fragment, "PhantomData").is_empty());
}

#[test]
fn nested_module_paths_resolve_inline_modules() {
    let source = "mod store {\n    pub struct Entry;\n    impl Entry {\n        pub fn new() -> Self { Entry }\n    }\n}\nfn main() {\n    let entry = store::Entry::new();\n    drop(entry);\n}\n";
    let fragment = fragment("src/lib.rs", source);
    assert_eq!(
        call_targets(&fragment, "src/lib.rs::main"),
        ["src/lib.rs::store::Entry::new"]
    );
}

#[test]
fn parse_errors_do_not_panic() {
    // 编辑到一半的源码也要能出节点(tree-sitter 容错)。
    let fragment = fragment("src/lib.rs", "struct Half;\nfn broken( {\n");
    assert!(
        fragment
            .nodes
            .iter()
            .any(|node| node.id == "src/lib.rs::Half")
    );
}

#[test]
fn associated_call_does_not_fall_back_to_enclosing_type() {
    // 回归:`Cell::new()` 在 `impl App` 里,曾被解析成外层的 `App::new`。
    let source = r#"
struct App;
struct Cell;

impl App {
    fn new() -> Self { App }

    fn build() -> Cell {
        Cell::new()
    }
}

impl Cell {
    fn new() -> Self { Cell }
}
"#;
    let fragment = fragment("src/app.rs", source);
    let edges: Vec<(String, String)> = fragment
        .edges
        .iter()
        .filter(|edge| edge.relation == Relation::Calls)
        .map(|edge| (edge.src.clone(), edge.dst.clone()))
        .collect();
    assert_eq!(
        edges,
        vec![(
            "src/app.rs::App::build".to_string(),
            "src/app.rs::Cell::new".to_string()
        )],
        "`Cell::new()` 只能连到 Cell::new"
    );
}

#[test]
fn unknown_type_qualified_call_stays_unresolved() {
    // 本文件没有 `TextSystem`,不同名的类型不能被猜成本文件的同名方法。
    let source = r#"
struct App;

impl App {
    fn new() -> Self { App }

    fn build() {
        let _ = TextSystem::new();
    }
}
"#;
    let fragment = fragment("src/app.rs", source);
    assert!(
        fragment
            .edges
            .iter()
            .all(|edge| edge.relation != Relation::Calls),
        "不该凭空连边: {:?}",
        fragment.edges
    );
    let unresolved: Vec<(&str, &str)> = fragment
        .unresolved
        .iter()
        .map(|reference| (reference.name.as_str(), reference.qualifier.as_str()))
        .collect();
    assert_eq!(unresolved, vec![("new", "TextSystem")]);
}
