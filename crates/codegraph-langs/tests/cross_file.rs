//! 端到端:多种语言在同一个工作区里索引 + 链接。
//!
//! 覆盖:相对导入 → 文件级 `imports` 边、跨文件调用的 `INFERRED` 解析、多语言覆盖度。

use std::fs;

use codegraph_core::{
    Confidence, ExtractorRegistry, Graph, IndexCache, IndexOptions, IndexResult, Relation,
    build_index_cached,
};
use codegraph_langs::TreeSitterExtractor;

fn workspace() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("临时目录");
    let files: &[(&str, &str)] = &[
        (
            "web/app.js",
            "import { helper } from \"./util\";\n\nexport function main() {\n  return helper(1);\n}\n",
        ),
        (
            "web/util.js",
            "export function helper(value) {\n  return value + 1;\n}\n",
        ),
        (
            "web/app.ts",
            "import { Store } from \"./store\";\n\nexport function boot(): Store {\n  return new Store();\n}\n",
        ),
        ("web/store.ts", "export class Store {\n  size = 0;\n}\n"),
        (
            "pkg/app.py",
            "from pkg.util import helper\n\ndef run():\n    return helper()\n",
        ),
        ("pkg/util.py", "def helper():\n    return 1\n"),
        ("pkg/__init__.py", ""),
        (
            "src/engine.cpp",
            "#include \"util.h\"\n\nint main() {\n  return helper(2);\n}\n",
        ),
        ("src/util.h", "int helper(int value);\n"),
        (
            "src/main/java/com/example/util/Helper.java",
            "package com.example.util;\n\npublic class Helper {\n    public static void run() {}\n}\n",
        ),
        (
            "src/main/java/com/example/app/Service.java",
            "package com.example.app;\n\nimport com.example.util.Helper;\n\npublic class Service {\n    public void handle() {\n        Helper.run();\n    }\n}\n",
        ),
        (
            "pkg/util/util.go",
            "package util\n\nfunc Helper() int {\n\treturn 1\n}\n",
        ),
        (
            "pkg/util/other.go",
            "package util\n\nfunc Wrap() int {\n\treturn Helper()\n}\n",
        ),
        (
            "pkg/app/app.go",
            "package app\n\nimport \"example.com/mod/pkg/util\"\n\nfunc Run() int {\n\treturn util.Helper()\n}\n",
        ),
        (
            "src/util.cpp",
            "int helper(int value) {\n  return value * 2;\n}\n",
        ),
    ];
    for (path, source) in files {
        let full = dir.path().join(path);
        fs::create_dir_all(full.parent().expect("父目录")).expect("建目录");
        fs::write(&full, source).expect("写文件");
    }
    dir
}

fn registry() -> ExtractorRegistry {
    let mut registry = ExtractorRegistry::new();
    for extractor in TreeSitterExtractor::all() {
        registry.register(Box::new(extractor));
    }
    registry
}

fn index(dir: &std::path::Path) -> IndexResult {
    build_index_cached(
        dir,
        &IndexOptions::default(),
        &registry(),
        &IndexCache::default(),
    )
    .expect("索引失败")
}

fn targets(graph: &Graph, src: &str, relation: Relation) -> Vec<String> {
    let mut targets: Vec<String> = graph
        .out_edges(src)
        .filter(|edge| edge.relation == relation)
        .map(|edge| edge.dst.clone())
        .collect();
    targets.sort();
    targets.dedup();
    targets
}

#[test]
fn cross_file_calls_resolve_in_every_language() {
    let dir = workspace();
    let result = index(dir.path());
    let graph = &result.graph;

    assert_eq!(
        targets(graph, "web/app.js::main", Relation::Calls),
        ["web/util.js::helper"],
        "JS: 跨文件调用要落 INFERRED 边"
    );
    assert_eq!(
        targets(graph, "pkg/app.py::run", Relation::Calls),
        ["pkg/util.py::helper"],
        "Python: 跨文件调用要落 INFERRED 边"
    );
    assert_eq!(
        targets(graph, "src/engine.cpp::main", Relation::Calls),
        ["src/util.cpp::helper"],
        "C++: 跨文件调用要落 INFERRED 边"
    );
    assert_eq!(
        targets(graph, "web/app.ts::boot", Relation::References),
        ["web/store.ts::Store"],
        "TS: `new Store()` 是指向类型的引用"
    );
    assert_eq!(
        targets(
            graph,
            "src/main/java/com/example/app/Service.java::Service::handle",
            Relation::Calls
        ),
        ["src/main/java/com/example/util/Helper.java::Helper::run"],
        "Java: import 收窄后的跨文件调用"
    );
    assert_eq!(
        targets(graph, "pkg/app/app.go::app::Run", Relation::Calls),
        ["pkg/util/util.go::util::Helper"],
        "Go: 包限定调用"
    );
    assert_eq!(
        targets(graph, "pkg/util/other.go::util::Wrap", Relation::Calls),
        ["pkg/util/util.go::util::Helper"],
        "Go: 同包跨文件调用"
    );
    let edge = graph
        .out_edges("web/app.js::main")
        .find(|edge| edge.relation == Relation::Calls)
        .expect("缺少 calls 边");
    assert_eq!(edge.confidence, Confidence::Inferred);
    assert!(graph.validate().is_empty(), "图必须自洽");
}

#[test]
fn imports_edges_point_at_sibling_files() {
    let dir = workspace();
    let result = index(dir.path());
    let graph = &result.graph;

    assert!(
        targets(graph, "file:web/app.js", Relation::Imports).contains(&"file:web/util.js".into())
    );
    assert!(
        targets(graph, "file:pkg/app.py", Relation::Imports).contains(&"file:pkg/util.py".into())
    );
    assert!(
        targets(graph, "file:src/engine.cpp", Relation::Imports)
            .contains(&"file:src/util.h".into())
    );
    assert!(
        targets(
            graph,
            "file:src/main/java/com/example/app/Service.java",
            Relation::Imports
        )
        .contains(&"file:src/main/java/com/example/util/Helper.java".into()),
        "Java import 要落到具体文件"
    );
    assert!(
        targets(graph, "file:pkg/app/app.go", Relation::Imports).contains(&"dir:pkg/util".into()),
        "Go 包导入要落成包节点(文件由包节点 contains)"
    );
    assert!(
        targets(graph, "dir:pkg/util", Relation::Contains)
            .contains(&"file:pkg/util/util.go".into()),
        "包节点要 contains 包内文件"
    );
}

#[test]
fn coverage_reports_every_language() {
    let dir = workspace();
    let result = index(dir.path());
    let coverage = &result.manifest.coverage;
    for language in ["javascript", "typescript", "python", "cpp", "java", "go"] {
        let entry = coverage
            .get(language)
            .unwrap_or_else(|| panic!("缺少 {language} 的覆盖度: {coverage:?}"));
        assert!(entry.files > 0, "{language} 应有文件");
        assert_eq!(entry.extracted, entry.files, "{language} 应全部抽取");
    }
}

#[test]
fn incremental_rebuild_matches_full_for_mixed_languages() {
    let dir = workspace();
    let first = index(dir.path());
    fs::write(
        dir.path().join("pkg/util.py"),
        "def helper():\n    return 2\n\ndef extra():\n    return 3\n",
    )
    .expect("改写");
    let root = codegraph_core::display_path(&fs::canonicalize(dir.path()).expect("canonicalize"));
    let cache = IndexCache {
        graph: Some(codegraph_core::GraphFile::from_parts(
            &first.graph,
            &root,
            first.unresolved.clone(),
        )),
        manifest: Some(first.manifest.clone()),
        warnings: Vec::new(),
    };
    let incremental = build_index_cached(dir.path(), &IndexOptions::default(), &registry(), &cache)
        .expect("增量索引");
    assert_eq!(incremental.manifest.stats.parsed, 1);
    let full = index(dir.path());
    assert_eq!(incremental.graph.node_count(), full.graph.node_count());
    assert_eq!(
        targets(&incremental.graph, "pkg/app.py::run", Relation::Calls),
        targets(&full.graph, "pkg/app.py::run", Relation::Calls)
    );
}
