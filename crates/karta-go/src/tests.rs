//! Go 解析器的夹具测试:节点 ID、确定的边、未解析引用与导入候选。
//!
//! 每个用例都是「一段源码 → 断言节点/边集合」,不依赖文件系统。

use karta_core::{Extractor, FileFragment, Language, Relation, SourceFile};

use crate::GoExtractor;
use crate::paths::import_dirs;

/// 解析一段源码。
fn fragment(path: &str, source: &str) -> FileFragment {
    GoExtractor::new()
        .extract(&SourceFile {
            path,
            source,
            language: Language::Go,
        })
        .expect("解析失败")
}

fn ids(fragment: &FileFragment) -> Vec<String> {
    let mut ids: Vec<String> = fragment.nodes.iter().map(|node| node.id.clone()).collect();
    ids.sort();
    ids
}

fn has_edge(fragment: &FileFragment, src: &str, relation: Relation, dst: &str) -> bool {
    fragment
        .edges
        .iter()
        .any(|edge| edge.src == src && edge.relation == relation && edge.dst == dst)
}

#[test]
fn go_external_selectors_do_not_become_local_calls() {
    // 实测 gitea 上的两类误连:`fmt.Errorf(...)` 连到本仓 `Errorf`,
    // `w.Header().Set(...)`(receiver 是调用结果)连到本仓 `Set`。
    let source = r#"
package util

func Save() error {
	return fmt.Errorf("boom")
}

func Header(w http.ResponseWriter) {
	w.Header().Set("Content-Length", "1")
}
"#;
    let fragment = fragment("pkg/util/util.go", source);
    assert!(
        fragment
            .edges
            .iter()
            .all(|edge| edge.relation != Relation::Calls),
        "external 选择子不该落成本地调用: {:?}",
        fragment
            .edges
            .iter()
            .filter(|edge| edge.relation == Relation::Calls)
            .collect::<Vec<_>>()
    );
    let unresolved: Vec<&str> = fragment
        .unresolved
        .iter()
        .filter(|reference| reference.name == "Set")
        .map(|reference| reference.name.as_str())
        .collect();
    assert!(
        unresolved.is_empty(),
        "reciver 是调用结果时连引用都不该记: {unresolved:?}"
    );
}

#[test]
fn go_package_scope_and_methods() {
    let source = r#"
package util

import "example.com/mod/store"

type Cache struct {
	Count int
}

type Reader interface {
	Read() int
}

func New() *Cache {
	return &Cache{}
}

func (c *Cache) Bump() int {
	return c.Count
}

func Helper() {
	store.Save()
}
"#;
    let fragment = fragment("pkg/util/util.go", source);
    assert_eq!(
        ids(&fragment),
        vec![
            "pkg/util/util.go::util::Cache",
            "pkg/util/util.go::util::Cache::Bump",
            "pkg/util/util.go::util::Helper",
            "pkg/util/util.go::util::New",
            "pkg/util/util.go::util::Reader",
        ]
    );
    assert!(
        fragment.edges.iter().any(|edge| edge.dst == "file:store/"),
        "import 要落成包目录: {:?}",
        fragment.edges
    );
    assert!(
        fragment
            .unresolved
            .iter()
            .any(|reference| reference.name == "Save" && reference.qualifier == "store"),
        "包限定调用要带包名: {:?}",
        fragment.unresolved
    );
}

#[test]
fn go_struct_fields_and_embedded_types_are_has_field() {
    let source = r#"
package model
type Item struct{}
type User struct{}
type Order struct {
    Items []Item
    Owner *User
    Item
    Count int
}
"#;
    let fragment = fragment("pkg/model.go", source);
    for target in ["Item", "User"] {
        let dst = format!("pkg/model.go::model::{target}");
        assert!(has_edge(
            &fragment,
            "pkg/model.go::model::Order",
            Relation::HasField,
            &dst
        ));
    }
    assert!(
        fragment
            .unresolved
            .iter()
            .all(|reference| reference.name != "int")
    );
}

#[test]
fn go_imports_become_directory_suffixes() {
    assert_eq!(
        import_dirs(r#""example.com/mod/pkg/util""#),
        vec![
            "example.com/mod/pkg/util/".to_string(),
            "mod/pkg/util/".to_string(),
            "pkg/util/".to_string(),
            "util/".to_string(),
        ]
    );
    assert!(import_dirs(r#""fmt""#).is_empty());
}

#[test]
fn go_typed_locals_narrow_method_calls_but_short_vars_do_not() {
    let source = r#"
package app

type App struct{}

func (a *App) Handle() {}

func Run() {
	var typed App
	typed.Handle()

	other := &App{}
	other.Handle()
}
"#;
    let fragment = fragment("pkg/app/app.go", source);
    assert!(
        has_edge(
            &fragment,
            "pkg/app/app.go::app::Run",
            Relation::Calls,
            "pkg/app/app.go::app::App::Handle"
        ),
        "`var typed App` 的显式类型标注要收窄成 App::Handle: {:?}",
        fragment.edges
    );
    let unresolved: Vec<(&str, &str)> = fragment
        .unresolved
        .iter()
        .map(|reference| (reference.name.as_str(), reference.qualifier.as_str()))
        .collect();
    assert_eq!(
        unresolved,
        vec![("Handle", "other")],
        "复合字面量 `other := &App{{}}` 不推类型:只留名字,不落边"
    );
}
