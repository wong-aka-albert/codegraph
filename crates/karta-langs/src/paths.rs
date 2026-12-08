//! 导入路径 → 候选文件(所有函数都是纯字符串运算,不碰 I/O)。
//!
//! 本文件包含:
//! - [`dir_of`] —工作区相对路径的目录部分;
//! - [`relative_candidates`] —`./x`、`../y`、`"a.h"` 这类相对说明符;
//! - [`dotted_candidates`] —Python 的点分模块(`a.b.c`、`.rel`);
//! - [`strip_quotes`] —去掉字符串字面量的引号。
//!
//! 候选不存在时由索引统一丢弃,所以这里可以宽容地多给几个(`x`、`x.js`、`x/index.js`)。

/// 目录部分(无目录返回空串)。
pub(crate) fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// 去掉字符串字面量的引号。
pub(crate) fn strip_quotes(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .or_else(|| {
            text.strip_prefix('\'')
                .and_then(|rest| rest.strip_suffix('\''))
        })
        .unwrap_or(text)
}

/// 相对说明符 → 候选文件。
///
/// `./util` 在 `src/app/main.js` 里解析成 `src/app/util`,再按 `extensions` 与
/// `indexes` 展开。不以 `.` 开头的说明符(裸模块名)返回空——那是第三方包。
pub(crate) fn relative_candidates(
    caller: &str,
    specifier: &str,
    extensions: &[&str],
    indexes: &[&str],
) -> Vec<String> {
    let specifier = strip_quotes(specifier);
    if !(specifier.starts_with("./") || specifier.starts_with("../")) {
        return Vec::new();
    }
    let mut base = dir_of(caller).to_string();
    for segment in specifier.split('/') {
        match segment {
            "." => {}
            ".." => {
                base = dir_of(&base).to_string();
            }
            "" => {}
            other => {
                if !base.is_empty() {
                    base.push('/');
                }
                base.push_str(other);
            }
        }
    }
    let mut candidates = vec![base.clone()];
    for extension in extensions {
        candidates.push(format!("{base}.{extension}"));
    }
    // TypeScript ESM 习惯写 `./x.js` 指代 `x.ts`;两条都给,不存在的会被索引丢掉。
    for extension in ["js", "jsx", "mjs", "cjs"] {
        if let Some(stem) = base.strip_suffix(&format!(".{extension}")) {
            for replacement in ["ts", "tsx"] {
                candidates.push(format!("{stem}.{replacement}"));
            }
        }
    }
    for index in indexes {
        for extension in extensions {
            candidates.push(format!("{base}/{index}.{extension}"));
        }
    }
    candidates.sort();
    candidates.dedup();
    candidates.retain(|candidate| !candidate.is_empty() && candidate != caller);
    candidates
}

/// C++ 的 `#include "x.h"`:相对引用方文件所在目录。
///
/// 头文件通常只有声明,定义在同名 `.cpp` 里。所以除了头文件本身,还给出**同名实现
/// 文件**的候选:这样"调用 → 头文件 → 实现"这条 C++ 的常规路径能被链接阶段收窄,
/// 否则同名函数在多语言仓库里会直接判为多义。
pub(crate) fn include_candidates(caller: &str, specifier: &str) -> Vec<String> {
    let specifier = strip_quotes(specifier);
    if specifier.is_empty() || specifier.starts_with('<') {
        return Vec::new();
    }
    let mut bases = vec![specifier.to_string()];
    let dir = dir_of(caller);
    if !dir.is_empty() {
        bases.push(format!("{dir}/{specifier}"));
    }
    let mut candidates = bases.clone();
    for base in &bases {
        for (header, implementation) in [
            (".h", ".cpp"),
            (".h", ".cc"),
            (".h", ".cxx"),
            (".hpp", ".cpp"),
            (".hpp", ".cc"),
            (".hh", ".cpp"),
            (".hxx", ".cpp"),
        ] {
            if let Some(stem) = base.strip_suffix(header) {
                candidates.push(format!("{stem}{implementation}"));
            }
        }
    }
    candidates.sort();
    candidates.dedup();
    candidates.retain(|candidate| candidate != caller);
    candidates
}

/// Python 点分模块 → 候选文件。
///
/// `relative_dots` 是 `from .` 里点的个数(0 = 绝对导入):每个点向上退一级目录。
/// `a.b` 会展开成 `a/b.py` 与 `a/b/__init__.py`。
pub(crate) fn dotted_candidates(caller: &str, module: &str, relative_dots: usize) -> Vec<String> {
    let module = module.trim();
    // 绝对导入从工作区根算;相对导入从文件所在目录(再加 `..`)算。
    let mut base = if relative_dots == 0 {
        String::new()
    } else {
        dir_of(caller).to_string()
    };
    for _ in 0..relative_dots.saturating_sub(1) {
        base = dir_of(&base).to_string();
    }
    let mut path = base.clone();
    if !module.is_empty() {
        for segment in module.split('.').filter(|segment| !segment.is_empty()) {
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(segment);
        }
    }
    let mut candidates = if path.is_empty() {
        Vec::new()
    } else {
        vec![format!("{path}.py"), format!("{path}/__init__.py")]
    };
    // `from . import a`:模块自己是包,叶子在下面。
    if module.is_empty() && !base.is_empty() {
        candidates.push(format!("{base}/__init__.py"));
    }
    candidates.sort();
    candidates.dedup();
    candidates.retain(|candidate| !candidate.is_empty() && candidate != caller);
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(dotted_candidates("app.py", "os", 0).len() == 2);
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
}

/// Java 的 `import a.b.C;` / `import a.b.*;`。
///
/// 返回 `(文件候选, 目录候选)`:前者用于具体类型导入,后者用于通配符与同包。
/// 源码根按常见约定给几种(裸路径、`src/main/java`、`src/test/java`、`src`),
/// 不存在的候选由索引阶段丢弃。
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

/// Go 的 `import "example.com/mod/pkg/util"` → 目录候选(按后缀,越长越精确)。
///
/// 模块前缀(`example.com/mod`)只有读 `go.mod` 才知道,解析器不碰 I/O,所以把后缀
/// 全部给出来:`mod/pkg/util/`、`pkg/util/`、`util/`;不存在的由索引阶段丢掉。
pub(crate) fn go_import_dirs(specifier: &str) -> Vec<String> {
    let specifier = strip_quotes(specifier);
    let segments: Vec<&str> = specifier
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    // 单段且不带域名 = 标准库(`fmt`、`os`):不可能落到本仓库的目录。
    if segments.len() <= 1 && !segments.first().is_some_and(|first| first.contains('.')) {
        return Vec::new();
    }
    let mut dirs = Vec::new();
    for start in 0..segments.len() {
        let joined = segments[start..].join("/");
        dirs.push(format!("{joined}/"));
    }
    dirs
}

#[cfg(test)]
mod import_tests {
    use super::*;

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

    #[test]
    fn go_imports_become_directory_suffixes() {
        assert_eq!(
            go_import_dirs(r#""example.com/mod/pkg/util""#),
            vec![
                "example.com/mod/pkg/util/".to_string(),
                "mod/pkg/util/".to_string(),
                "pkg/util/".to_string(),
                "util/".to_string(),
            ]
        );
        assert!(go_import_dirs(r#""fmt""#).is_empty());
    }
}
