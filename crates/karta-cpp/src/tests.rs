//! C/C++ 解析器的夹具测试:节点 ID、确定的边、未解析引用、`#include` 候选。
//!
//! 每个用例都是「一段源码 → 断言节点/边集合」,不依赖文件系统。
//! 这些用例迁自拆分前的 `karta-langs`,断言口径未放宽:迁移只换了调用入口。

use karta_core::{Extractor, FileFragment, Language, NodeKind, Relation, SourceFile};

use crate::CppExtractor;
use crate::paths::include_candidates;

/// 解析一段 C++ 源码。
fn fragment(path: &str, source: &str) -> FileFragment {
    CppExtractor::new()
        .extract(&SourceFile {
            path,
            source,
            language: Language::Cpp,
        })
        .expect("解析失败")
}

fn node_ids(fragment: &FileFragment) -> Vec<String> {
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

fn has_import(fragment: &FileFragment, dst: &str) -> bool {
    fragment.edges.iter().any(|edge| {
        edge.relation == Relation::Imports && edge.src.starts_with("file:") && edge.dst == dst
    })
}

fn kind_of(fragment: &FileFragment, id: &str) -> NodeKind {
    fragment
        .nodes
        .iter()
        .find(|node| node.id == id)
        .unwrap_or_else(|| panic!("缺少节点 {id};实际有 {:?}", node_ids(fragment)))
        .kind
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
    let fragment = fragment("src/engine.cpp", source);
    let mut ids = node_ids(&fragment);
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
            .any(|edge| edge.dst == "file:src/util.h"),
        "`#include \"util.h\"` 要落成候选文件导入: {:?}",
        fragment.edges
    );
}

#[test]
fn cpp_field_templates_and_pointers_are_unwrapped() {
    let source = r#"
class Item {};
class User {};
class Order { std::vector<Item> items; User* owner; };
"#;
    let fragment = fragment("src/model.cpp", source);
    for target in ["src/model.cpp::Item", "src/model.cpp::User"] {
        assert!(
            has_edge(
                &fragment,
                "src/model.cpp::Order",
                Relation::HasField,
                target
            ),
            "缺少 Order → {target}: edges={:?}, unresolved={:?}",
            fragment.edges,
            fragment.unresolved
        );
    }
    assert!(
        fragment
            .unresolved
            .iter()
            .all(|reference| !reference.name.starts_with("vector")),
        "`std::vector` 的内建名不该留下引用: {:?}",
        fragment.unresolved
    );
}

#[test]
fn cpp_includes() {
    assert_eq!(
        include_candidates("src/engine/core.cpp", "util.h"),
        vec![
            "src/engine/util.cc".to_string(),
            "src/engine/util.cpp".to_string(),
            "src/engine/util.cxx".to_string(),
            "src/engine/util.h".to_string(),
            "util.cc".to_string(),
            "util.cpp".to_string(),
            "util.cxx".to_string(),
            "util.h".to_string(),
        ]
    );
    assert!(include_candidates("src/a.cpp", "<vector>").is_empty());
}

#[test]
fn qualified_definitions_become_methods() {
    let source = r#"
namespace app {

class Widget {
 public:
  Widget();
  void draw();
};

Widget::Widget() {}

void Widget::draw() {}

}

void Outer::Inner::run() {}
"#;
    let fragment = fragment("src/widget.cpp", source);
    assert_eq!(
        node_ids(&fragment),
        vec![
            "src/widget.cpp::Outer::Inner::run",
            "src/widget.cpp::app",
            "src/widget.cpp::app::Widget",
            "src/widget.cpp::app::Widget::Widget",
            "src/widget.cpp::app::Widget::draw",
        ]
    );
    // 限定定义(`Widget::draw`)与非限定定义在同一作用域里都算方法。
    for id in [
        "src/widget.cpp::app::Widget::Widget",
        "src/widget.cpp::app::Widget::draw",
        "src/widget.cpp::Outer::Inner::run",
    ] {
        assert_eq!(kind_of(&fragment, id), NodeKind::Method, "{id}");
    }
}

#[test]
fn typedef_using_and_anonymous_types() {
    let source = r#"
typedef struct {
  int x;
  int y;
} Point;

typedef union { int as_int; float as_float; } Value;

enum Color { Red, Green };

enum class Mode { Fast, Slow };

using Callback = void (*)(int);

struct Outer { struct { int inner; } nested; };
"#;
    let fragment = fragment("src/types.h", source);
    assert_eq!(
        node_ids(&fragment),
        vec![
            "src/types.h::Callback",
            "src/types.h::Color",
            "src/types.h::Mode",
            "src/types.h::Outer",
            "src/types.h::Point",
            "src/types.h::Value",
        ]
    );
    assert_eq!(kind_of(&fragment, "src/types.h::Color"), NodeKind::Enum);
    assert_eq!(kind_of(&fragment, "src/types.h::Mode"), NodeKind::Enum);
    assert_eq!(kind_of(&fragment, "src/types.h::Outer"), NodeKind::Struct);
    for alias in ["Point", "Value", "Callback"] {
        assert_eq!(
            kind_of(&fragment, &format!("src/types.h::{alias}")),
            NodeKind::TypeAlias,
            "{alias}"
        );
    }
}

#[test]
fn system_includes_do_not_create_import_edges() {
    let source = r#"
#include <vector>
#include <string>
#include "local.h"

int main() { return 0; }
"#;
    let fragment = fragment("src/app/main.cpp", source);
    let imports: Vec<&str> = fragment
        .edges
        .iter()
        .filter(|edge| edge.relation == Relation::Imports)
        .map(|edge| edge.dst.as_str())
        .collect();
    assert!(
        imports.iter().all(|dst| !dst.contains("vector")),
        "系统头不产生导入边: {imports:?}"
    );
    assert!(has_import(&fragment, "file:src/app/local.h"), "{imports:?}");
    assert!(has_import(&fragment, "file:src/app/local.cpp"));
    // 相对引用方目录之外的候选(工作区根)同样给出,不存在的由索引丢弃。
    assert!(has_import(&fragment, "file:local.h"));
}

#[test]
fn signatures_are_single_line_and_truncated() {
    let source = r#"
void overlong(int alpha_one, int beta_two, int gamma_three, int delta_four,
              int epsilon_five, int zeta_six, int eta_seven, int theta_eight,
              int iota_nine, int kappa_ten, int lambda_eleven) {
}

int short_one(int value) { return value; }
"#;
    let fragment = fragment("src/sig.cpp", source);
    let overlong = fragment
        .nodes
        .iter()
        .find(|node| node.label == "overlong")
        .expect("overlong 节点");
    let signature = overlong.signature.as_deref().expect("应有签名");
    assert!(signature.starts_with("void overlong("), "{signature}");
    assert!(signature.ends_with("..."), "超长签名要截断: {signature}");
    assert_eq!(signature.chars().count(), 160 + 3, "{signature}");
    assert!(!signature.contains('\n'), "签名必须是单行: {signature}");

    let short = fragment
        .nodes
        .iter()
        .find(|node| node.label == "short_one")
        .expect("short_one 节点");
    assert_eq!(
        short.signature.as_deref(),
        Some("int short_one(int value)"),
        "不带 body 的签名口径:首个 `{{` 前收口"
    );
}

#[test]
fn calls_resolve_in_file_and_leave_unresolved() {
    let source = r#"
int helper() { return 1; }

int main() {
  helper();
  missing();
  app::helper();
  return 0;
}
"#;
    let fragment = fragment("src/main.cpp", source);
    assert!(
        has_edge(
            &fragment,
            "src/main.cpp::main",
            Relation::Calls,
            "src/main.cpp::helper"
        ),
        "同文件调用要落 EXTRACTED 边: {:?}",
        fragment.edges
    );
    let unresolved: Vec<(&str, &str)> = fragment
        .unresolved
        .iter()
        .filter(|reference| reference.relation == Relation::Calls)
        .map(|reference| (reference.name.as_str(), reference.qualifier.as_str()))
        .collect();
    assert!(
        unresolved.contains(&("missing", "")),
        "跨文件目标只留名字: {unresolved:?}"
    );
    assert!(
        unresolved.contains(&("helper", "app")),
        "限定调用要带限定路径: {unresolved:?}"
    );
}

#[test]
fn member_calls_with_unknown_receiver_are_dropped() {
    let source = r#"
class Engine {
 public:
  void start() {}
};

int main() {
  Engine engine;
  engine.start();
  pointer->missing();
  this->start();
  return 0;
}
"#;
    let fragment = fragment("src/engine.cpp", source);
    let calls: Vec<(&str, &str, u32)> = fragment
        .edges
        .iter()
        .filter(|edge| edge.relation == Relation::Calls)
        .map(|edge| (edge.src.as_str(), edge.dst.as_str(), edge.line))
        .collect();
    // `engine.start()` / `pointer->missing()`:receiver 类型不明,连未解析引用都不记。
    // `this->start()`:本作用域调用,同文件里叫 `start` 的只有 `Engine::start`,落边。
    assert_eq!(
        calls,
        vec![("src/engine.cpp::main", "src/engine.cpp::Engine::start", 11)],
        "{calls:?}"
    );
    assert!(
        fragment.unresolved.is_empty(),
        "类型不明的成员调用不该留引用: {:?}",
        fragment.unresolved
    );
}
