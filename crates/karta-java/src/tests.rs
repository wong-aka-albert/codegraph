//! Java 解析器的夹具测试:节点 ID、导入边、确定的关系与未解析引用。
//!
//! 每个用例都是"一段源码 → 断言节点/边集合",不依赖文件系统。

use karta_core::{Extractor, FileFragment, Language, NodeKind, Relation, SourceFile};

use crate::JavaExtractor;
use crate::paths::java_import_candidates;

/// 解析一段源码。
fn fragment(path: &str, source: &str) -> FileFragment {
    JavaExtractor::new()
        .extract(&SourceFile {
            path,
            source,
            language: Language::Java,
        })
        .expect("解析失败")
}

fn ids(fragment: &FileFragment) -> Vec<String> {
    let mut ids: Vec<String> = fragment.nodes.iter().map(|node| node.id.clone()).collect();
    ids.sort();
    ids
}

fn node_kind(fragment: &FileFragment, id: &str, kind: NodeKind) -> bool {
    fragment
        .nodes
        .iter()
        .any(|node| node.id == id && node.kind == kind)
}

fn has_edge(fragment: &FileFragment, src: &str, relation: Relation, dst: &str) -> bool {
    fragment
        .edges
        .iter()
        .any(|edge| edge.src == src && edge.relation == relation && edge.dst == dst)
}

fn has_unresolved(fragment: &FileFragment, name: &str, qualifier: &str) -> bool {
    fragment
        .unresolved
        .iter()
        .any(|reference| reference.name == name && reference.qualifier == qualifier)
}

#[test]
fn java_package_and_items() {
    let source = r#"
package com.example.app;

import com.example.util.Helper;

public class Service {
    public Service() {}

    public int bump(int value) {
        Helper.run();
        return value + 1;
    }
}

interface Task { void go(); }
enum Mode { FAST, SLOW }
record Pair(int left, int right) {}
"#;
    let fragment = fragment("src/main/java/com/example/app/Service.java", source);
    assert_eq!(
        ids(&fragment),
        vec![
            "src/main/java/com/example/app/Service.java::Mode",
            "src/main/java/com/example/app/Service.java::Pair",
            "src/main/java/com/example/app/Service.java::Service",
            "src/main/java/com/example/app/Service.java::Service::Service",
            "src/main/java/com/example/app/Service.java::Service::bump",
            "src/main/java/com/example/app/Service.java::Task",
            "src/main/java/com/example/app/Service.java::Task::go",
        ]
    );
    assert!(
        fragment
            .edges
            .iter()
            .any(|edge| edge.dst == "file:src/main/java/com/example/util/Helper.java"),
        "import 要落到 Helper.java: {:?}",
        fragment.edges
    );
    // 同包隐式导入(目录级)
    assert!(
        fragment
            .edges
            .iter()
            .any(|edge| edge.dst == "file:src/main/java/com/example/app/"),
        "package 要落成同包目录导入: {:?}",
        fragment.edges
    );
    // `Helper.run()` 是类型限定调用,同文件找不到 → 留给链接阶段
    assert!(
        has_unresolved(&fragment, "run", "Helper"),
        "应留下 Helper.run 的未解析引用: {:?}",
        fragment.unresolved
    );
}

#[test]
fn java_class_and_record_fields_are_has_field() {
    let source = r#"
class Item {}
class User {}
class Order { List<Item> items; User owner; }
record Pair(User user, Item item) {}
"#;
    let fragment = fragment("src/Model.java", source);
    for (src, dst) in [
        ("src/Model.java::Order", "src/Model.java::Item"),
        ("src/Model.java::Order", "src/Model.java::User"),
        ("src/Model.java::Pair", "src/Model.java::Item"),
        ("src/Model.java::Pair", "src/Model.java::User"),
    ] {
        assert!(
            has_edge(&fragment, src, Relation::HasField, dst),
            "{src} -> {dst}"
        );
    }
    assert!(
        fragment
            .unresolved
            .iter()
            .all(|reference| reference.name != "List")
    );
}

#[test]
fn java_imports_try_source_roots() {
    let (files, dirs) = java_import_candidates("com.example.Store");
    assert_eq!(
        files,
        vec![
            "com/example/Store.java".to_string(),
            "src/main/java/com/example/Store.java".to_string(),
            "src/test/java/com/example/Store.java".to_string(),
            "src/com/example/Store.java".to_string(),
        ]
    );
    assert!(dirs.is_empty());
}

#[test]
fn java_wildcards_become_directories() {
    let (files, dirs) = java_import_candidates("com.example.*");
    assert_eq!(
        dirs,
        vec![
            "com/example/".to_string(),
            "src/main/java/com/example/".to_string(),
            "src/test/java/com/example/".to_string(),
            "src/com/example/".to_string(),
        ]
    );
    assert!(files.is_empty());
}

/// 首字母大写的 receiver 才当类型限定;小写 receiver 类型未知就丢。
#[test]
fn java_type_qualified_calls_and_unknown_receivers() {
    let source = r#"
class Service {
    void bump() {}
}

class Caller {
    void bump() {}

    void run(Service service) {
        Helper.run();
        store.save();
        bump();
        this.bump();
        service.bump();
    }
}
"#;
    let fragment = fragment("src/Calls.java", source);
    let caller = "src/Calls.java::Caller::run";
    // 无 receiver / `this.`:在本文件作用域链里解析。
    assert!(has_edge(
        &fragment,
        caller,
        Relation::Calls,
        "src/Calls.java::Caller::bump"
    ));
    // 参数类型已知(`Service service`)→ 按类型收窄到 `Service::bump`。
    assert!(has_edge(
        &fragment,
        caller,
        Relation::Calls,
        "src/Calls.java::Service::bump"
    ));
    // `Helper.run()`:类型限定,同文件没有 `Helper` → 交给链接阶段。
    assert!(
        has_unresolved(&fragment, "run", "Helper"),
        "{:?}",
        fragment.unresolved
    );
    // `store.save()`:receiver 是小写标识符,类型未知,名字对上也不能算调用。
    assert!(
        fragment
            .unresolved
            .iter()
            .all(|reference| reference.name != "save"),
        "小写 receiver 不该留下引用: {:?}",
        fragment.unresolved
    );
}

/// `extends` → `inherits`,`implements` → `implements`;`@interface` 是类型条目。
#[test]
fn java_extends_implements_and_annotation_types() {
    let source = r#"
class Base {}
interface Reader {}
interface Writer extends Reader {}

@interface Marker { String value(); }

class Impl extends Base implements Reader, Writer {
    private Base base;
}
"#;
    let fragment = fragment("src/Heritage.java", source);
    let impl_id = "src/Heritage.java::Impl";
    assert!(has_edge(
        &fragment,
        impl_id,
        Relation::Inherits,
        "src/Heritage.java::Base"
    ));
    assert!(has_edge(
        &fragment,
        impl_id,
        Relation::Implements,
        "src/Heritage.java::Reader"
    ));
    assert!(has_edge(
        &fragment,
        impl_id,
        Relation::Implements,
        "src/Heritage.java::Writer"
    ));
    assert!(has_edge(
        &fragment,
        impl_id,
        Relation::HasField,
        "src/Heritage.java::Base"
    ));
    assert!(node_kind(
        &fragment,
        "src/Heritage.java::Marker",
        NodeKind::Trait
    ));
    // 与拆分前口径一致:`interface ... extends ...` 走 `extends_interfaces`,
    // 不落 `inherits` 边(只有 class 的 `extends`/`implements` 子句参与)。
    assert!(!has_edge(
        &fragment,
        "src/Heritage.java::Writer",
        Relation::Inherits,
        "src/Heritage.java::Reader"
    ));
}

/// record component 是字段,紧凑构造是方法,`new Pair(...)` 是指向类型的引用。
#[test]
fn java_record_compact_constructor_and_factory() {
    let source = r#"
class Item {}

record Pair(Item left, Item right) {
    static Pair of(Item left, Item right) {
        return new Pair(left, right);
    }

    Pair {
        if (left == null) {
            throw new IllegalStateException("left");
        }
    }
}
"#;
    let fragment = fragment("src/Pair.java", source);
    assert_eq!(
        ids(&fragment),
        vec![
            "src/Pair.java::Item",
            "src/Pair.java::Pair",
            "src/Pair.java::Pair::Pair",
            "src/Pair.java::Pair::of",
        ]
    );
    assert!(node_kind(
        &fragment,
        "src/Pair.java::Pair::Pair",
        NodeKind::Method
    ));
    assert!(has_edge(
        &fragment,
        "src/Pair.java::Pair",
        Relation::HasField,
        "src/Pair.java::Item"
    ));
    assert!(has_edge(
        &fragment,
        "src/Pair.java::Pair::of",
        Relation::References,
        "src/Pair.java::Pair"
    ));
}
