//! 各语言的夹具测试:节点 ID、导入边、未解析引用。

use codegraph_core::{Extractor, Language, Relation, SourceFile};

use crate::TreeSitterExtractor;

fn fragment(language: Language, path: &str, source: &str) -> codegraph_core::FileFragment {
    TreeSitterExtractor::for_language(language)
        .expect("没有该语言的解析器")
        .extract(&SourceFile {
            path,
            source,
            language,
        })
        .expect("抽取失败")
}

fn ids(fragment: &codegraph_core::FileFragment) -> Vec<String> {
    let mut ids: Vec<String> = fragment.nodes.iter().map(|node| node.id.clone()).collect();
    ids.sort();
    ids
}

fn has_edge(
    fragment: &codegraph_core::FileFragment,
    src: &str,
    relation: Relation,
    dst: &str,
) -> bool {
    fragment
        .edges
        .iter()
        .any(|edge| edge.src == src && edge.relation == relation && edge.dst == dst)
}

#[test]
fn javascript_items_and_calls() {
    let source = r#"
import { helper } from "./util";

export class Store {
  constructor() { this.count = 0; }
  bump() { helper(); }
}

function helper2() {}

const arrow = () => { helper2(); };
"#;
    let fragment = fragment(Language::JavaScript, "web/src/store.js", source);
    assert_eq!(
        ids(&fragment),
        vec![
            "web/src/store.js::Store",
            "web/src/store.js::Store::bump",
            "web/src/store.js::Store::constructor",
            "web/src/store.js::arrow",
            "web/src/store.js::helper2",
        ]
    );
    assert!(
        fragment
            .edges
            .iter()
            .any(|edge| edge.dst == "file:web/src/util.js")
    );
}

#[test]
fn typescript_interfaces_and_types() {
    let source = r#"
export interface Options { retries: number }
export type Mode = "fast" | "slow";
export enum Level { Low, High }
class Worker {
  run(options: Options): void {}
}
"#;
    let fragment = fragment(Language::TypeScript, "web/src/worker.ts", source);
    assert_eq!(
        ids(&fragment),
        vec![
            "web/src/worker.ts::Level",
            "web/src/worker.ts::Mode",
            "web/src/worker.ts::Options",
            "web/src/worker.ts::Worker",
            "web/src/worker.ts::Worker::run",
        ]
    );
}

#[test]
fn python_classes_functions_and_imports() {
    let source = r#"
from . import util
from pkg.mod import Thing

class Store:
    def bump(self):
        util.helper()

def run():
    pass
"#;
    let fragment = fragment(Language::Python, "pkg/store.py", source);
    assert_eq!(
        ids(&fragment),
        vec![
            "pkg/store.py::Store",
            "pkg/store.py::Store::bump",
            "pkg/store.py::run",
        ]
    );
    assert!(
        fragment
            .edges
            .iter()
            .any(|edge| edge.dst == "file:pkg/mod.py")
    );
}

#[test]
fn cpp_functions_classes_and_includes() {
    let source = r#"
#include "util.h"

namespace engine {

class Engine {
 public:
  void start();
};

void Engine::start() {}

int helper(int value) { return value; }

}

int main() { return 0; }
"#;
    let fragment = fragment(Language::Cpp, "src/engine.cpp", source);
    let mut ids = ids(&fragment);
    ids.retain(|id| !id.ends_with("::engine"));
    assert!(
        ids.contains(&"src/engine.cpp::engine::Engine".to_string()),
        "{ids:?}"
    );
    assert!(
        ids.contains(&"src/engine.cpp::engine::Engine::start".to_string()),
        "{ids:?}"
    );
    assert!(
        ids.contains(&"src/engine.cpp::engine::helper".to_string()),
        "{ids:?}"
    );
    assert!(ids.contains(&"src/engine.cpp::main".to_string()), "{ids:?}");
    assert!(
        fragment
            .edges
            .iter()
            .any(|edge| edge.dst == "file:src/util.h")
    );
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
    let fragment = fragment(
        Language::Java,
        "src/main/java/com/example/app/Service.java",
        source,
    );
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
        fragment
            .unresolved
            .iter()
            .any(|reference| reference.name == "run" && reference.qualifier == "Helper"),
        "应留下 Helper.run 的未解析引用: {:?}",
        fragment.unresolved
    );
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
    let fragment = fragment(Language::Go, "pkg/util/util.go", source);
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
    let fragment = fragment(Language::Go, "pkg/util/util.go", source);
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
fn tsx_extracts_jsx_calls_interface_trait_implements_and_signatures() {
    let source = r#"
export interface Options {
  retries: number;
}

export class Worker implements Options {
  retries = 3;
  run(options: Options): string {
    return "ok";
  }
}

export function Panel(props: Options) {
  return (
    <div>
      <Badge />
      <Header title="hi">text</Header>
    </div>
  );
}

function Badge() {
  return <span>ok</span>;
}
"#;
    let fragment = fragment(Language::TypeScript, "web/src/Panel.tsx", source);
    let options = fragment
        .nodes
        .iter()
        .find(|node| node.label == "Options")
        .expect("Options interface");
    assert_eq!(options.kind, codegraph_core::NodeKind::Trait);
    assert!(
        options
            .signature
            .as_deref()
            .is_some_and(|sig| sig.contains("interface Options"))
    );

    let panel = fragment
        .nodes
        .iter()
        .find(|node| node.label == "Panel")
        .expect("Panel fn");
    assert!(
        panel
            .signature
            .as_deref()
            .is_some_and(|sig| sig.contains("function Panel(props: Options)"))
    );

    assert!(
        fragment.edges.iter().any(|edge| {
            edge.src == "web/src/Panel.tsx::Worker"
                && edge.dst == "web/src/Panel.tsx::Options"
                && edge.relation == Relation::Implements
        }),
        "class implements interface 应生成 Implements 边: {:?}",
        fragment.edges
    );
    assert!(
        fragment.edges.iter().any(|edge| {
            edge.src == "web/src/Panel.tsx::Panel"
                && edge.dst == "web/src/Panel.tsx::Badge"
                && edge.relation == Relation::Calls
        }),
        "同文件 JSX 组件 <Badge /> 应生成 Calls 边: {:?}",
        fragment.edges
    );
    assert!(
        fragment
            .unresolved
            .iter()
            .any(|reference| reference.src == "web/src/Panel.tsx::Panel"
                && reference.name == "Header"
                && reference.relation == Relation::Calls),
        "跨文件 JSX 组件 <Header /> 应记录未解析调用: {:?}",
        fragment.unresolved
    );
    assert!(
        !fragment
            .unresolved
            .iter()
            .any(|reference| reference.name == "div" || reference.name == "span"),
        "小写 HTML 标签不应记为组件调用: {:?}",
        fragment.unresolved
    );
}

#[test]
fn typescript_fields_and_parameter_properties_are_has_field() {
    let source = r#"
interface Item {}
interface User {}
interface Store {}
interface Ignored {}
class Order {
  items: ReadonlyArray<Item>;
  owner?: Promise<User>;
  constructor(private readonly store: Store, plain: Ignored) {}
}
interface OrderView { order: Order }
"#;
    let fragment = fragment(Language::TypeScript, "web/model.ts", source);
    for (src, dst) in [
        ("web/model.ts::Order", "web/model.ts::Item"),
        ("web/model.ts::Order", "web/model.ts::User"),
        ("web/model.ts::Order", "web/model.ts::Store"),
        ("web/model.ts::OrderView", "web/model.ts::Order"),
    ] {
        assert!(
            has_edge(&fragment, src, Relation::HasField, dst),
            "{src} -> {dst}"
        );
        assert!(!has_edge(&fragment, src, Relation::References, dst));
    }
    assert!(!has_edge(
        &fragment,
        "web/model.ts::Order",
        Relation::HasField,
        "web/model.ts::Ignored"
    ));
    assert!(
        fragment
            .unresolved
            .iter()
            .all(|reference| { !matches!(reference.name.as_str(), "ReadonlyArray" | "Promise") })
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
    let fragment = fragment(Language::Go, "pkg/model.go", source);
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
fn java_class_and_record_fields_are_has_field() {
    let source = r#"
class Item {}
class User {}
class Order { List<Item> items; User owner; }
record Pair(User user, Item item) {}
"#;
    let fragment = fragment(Language::Java, "src/Model.java", source);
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
fn cpp_field_templates_and_pointers_are_unwrapped() {
    let source = r#"
class Item {};
class User {};
class Order { std::vector<Item> items; User* owner; };
"#;
    let fragment = fragment(Language::Cpp, "src/model.cpp", source);
    for target in ["src/model.cpp::Item", "src/model.cpp::User"] {
        assert!(has_edge(
            &fragment,
            "src/model.cpp::Order",
            Relation::HasField,
            target
        ));
    }
    assert!(
        fragment
            .unresolved
            .iter()
            .all(|reference| !reference.name.starts_with("vector"))
    );
}

#[test]
fn python_annotated_class_and_init_fields_are_has_field() {
    let source = r#"
class Item: pass
class User: pass
class Store: pass
class Order:
    items: list[Item]
    def __init__(self, user: User):
        self.owner: User = user
        self.store = Store()
"#;
    let fragment = fragment(Language::Python, "pkg/model.py", source);
    for target in ["pkg/model.py::Item", "pkg/model.py::User"] {
        assert!(
            has_edge(&fragment, "pkg/model.py::Order", Relation::HasField, target),
            "缺少 {target}: edges={:?}, unresolved={:?}",
            fragment.edges,
            fragment.unresolved
        );
    }
    assert!(!has_edge(
        &fragment,
        "pkg/model.py::Order",
        Relation::HasField,
        "pkg/model.py::Store"
    ));
    assert!(
        fragment
            .unresolved
            .iter()
            .all(|reference| reference.name != "list")
    );
}
