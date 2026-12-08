//! 路径与命名的 Java 约定:点分导入 → 源码根候选文件 / 包目录。
//!
//! 本文件只有 [`java_import_candidates`] 一件事:把 `import a.b.C;`、`import a.b.*;`
//! 与 `package a.b;` 映射成工作区相对路径候选。
//!
//! 纪律:
//! - 纯字符串运算,解析器零 I/O——"候选是否存在"由 `karta_core::index` 合并边时丢弃;
//! - 候选按常见 Maven/Gradle 源码根给出(`""`、`src/main/java`、`src/test/java`、`src`),
//!   多给的候选若不存在自然消失;
//! - 通配符与同包导入给的是**目录**(尾斜杠 `file:a/b/`),由索引归一化成 `dir:` 节点。

/// `import`/`package` 说明符 → `(文件候选, 目录候选)`。
///
/// - 具体类型导入(`com.example.Store`)→ `com/example/Store.java` 等四种源码根下的文件;
/// - 通配导入(`com.example.*`),或包声明(`package com.example;`)由调用方补 `.*` →
///   `com/example/` 等四种源码根下的目录;
/// - 空说明符 → 空候选。
pub(crate) fn java_import_candidates(specifier: &str) -> (Vec<String>, Vec<String>) {
    const ROOTS: [&str; 4] = ["", "src/main/java", "src/test/java", "src"];
    let segments: Vec<&str> = specifier
        .split('.')
        .map(str::trim)
        .filter(|segment| !segment.is_empty() && *segment != "*")
        .collect();
    if segments.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let wildcard = specifier.trim_end().ends_with('*');
    let relative = segments.join("/");
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for root in ROOTS {
        let prefix = if root.is_empty() {
            String::new()
        } else {
            format!("{root}/")
        };
        if wildcard {
            dirs.push(format!("{prefix}{relative}/"));
        } else {
            files.push(format!("{prefix}{relative}.java"));
        }
    }
    (files, dirs)
}
