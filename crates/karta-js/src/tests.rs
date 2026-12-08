//! JS/TS 解析器的夹具测试:节点 ID、导入边、签名口径、未解析引用。
//!
//! 每个用例都是「一段源码 → 断言节点/边集合」,不依赖文件系统。

use karta_core::{Extractor, FileFragment, Language, NodeKind, Relation, SourceFile};

use crate::paths::relative_candidates;
use crate::{JsExtractor, TsExtractor};

/// 解析一段源码。
fn fragment(language: Language, path: &str, source: &str) -> FileFragment {
    let file = SourceFile {
        path,
        source,
        language,
    };
    match language {
        Language::TypeScript => TsExtractor::new().extract(&file),
        _ => JsExtractor::new().extract(&file),
    }
    .expect("抽取失败")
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
    assert!(
        fragment
            .nodes
            .iter()
            .all(|node| node.language.as_deref() == Some("javascript")),
        "JS 节点的 language tag 必须是 javascript"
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
    let kinds: Vec<NodeKind> = fragment.nodes.iter().map(|node| node.kind).collect();
    assert!(kinds.contains(&NodeKind::Trait), "interface 是 Trait");
    assert!(kinds.contains(&NodeKind::TypeAlias), "type 是 TypeAlias");
    assert!(kinds.contains(&NodeKind::Enum), "enum 是 Enum");
    assert!(
        fragment
            .nodes
            .iter()
            .all(|node| node.language.as_deref() == Some("typescript")),
        "TS 节点的 language tag 必须是 typescript"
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
    assert_eq!(options.kind, NodeKind::Trait);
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
        has_edge(
            &fragment,
            "web/src/Panel.tsx::Worker",
            Relation::Implements,
            "web/src/Panel.tsx::Options"
        ),
        "class implements interface 应生成 Implements 边: {:?}",
        fragment.edges
    );
    assert!(
        has_edge(
            &fragment,
            "web/src/Panel.tsx::Panel",
            Relation::Calls,
            "web/src/Panel.tsx::Badge"
        ),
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
fn relative_specifiers_expand_like_bundlers() {
    assert_eq!(
        relative_candidates("web/src/app.js", "./util", &["js", "ts"], &["index"]),
        vec![
            "web/src/util".to_string(),
            "web/src/util.js".to_string(),
            "web/src/util.ts".to_string(),
            "web/src/util/index.js".to_string(),
            "web/src/util/index.ts".to_string(),
        ]
    );
    assert_eq!(
        relative_candidates("web/src/app/x.js", "../y", &["js"], &["index"]),
        vec![
            "web/src/y".to_string(),
            "web/src/y.js".to_string(),
            "web/src/y/index.js".to_string(),
        ]
    );
}

#[test]
fn bare_specifiers_are_external() {
    assert!(relative_candidates("src/a.js", "react", &["js"], &["index"]).is_empty());
}
