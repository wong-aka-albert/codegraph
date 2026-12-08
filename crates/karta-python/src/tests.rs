//! Python 解析器的夹具测试:节点 ID、导入边、未解析引用。
//!
//! 每个用例都是「一段源码 → 断言节点/边集合」,不依赖文件系统。
//! 迁移自 `karta-langs`(拆分前的通用引擎),断言口径保持不变。

use karta_core::{Extractor, FileFragment, Language, Relation, SourceFile};

use crate::PythonExtractor;
use crate::paths::dotted_candidates;

/// 解析一段源码。
fn fragment(path: &str, source: &str) -> FileFragment {
    PythonExtractor::new()
        .extract(&SourceFile {
            path,
            source,
            language: Language::Python,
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
    let fragment = fragment("pkg/store.py", source);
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
    let fragment = fragment("pkg/model.py", source);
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

#[test]
fn python_dotted_modules() {
    assert_eq!(
        dotted_candidates("pkg/app.py", "pkg.util", 0),
        vec![
            "pkg/util.py".to_string(),
            "pkg/util/__init__.py".to_string()
        ]
    );
    assert_eq!(
        dotted_candidates("pkg/sub/app.py", "util", 1),
        vec![
            "pkg/sub/util.py".to_string(),
            "pkg/sub/util/__init__.py".to_string()
        ]
    );
    assert_eq!(
        dotted_candidates("pkg/sub/app.py", "util", 2),
        vec![
            "pkg/util.py".to_string(),
            "pkg/util/__init__.py".to_string()
        ]
    );
    assert_eq!(dotted_candidates("app.py", "os", 0).len(), 2);
}
