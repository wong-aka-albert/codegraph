//! 路径与命名的语言约定:模块路径 → 候选文件、内建类型过滤、文本归一化。
//!
//! 本文件包含:
//! - [`crate_root`] —由文件路径推断 crate 根目录;
//! - [`module_files`] —`use crate::a::b` → 候选 `.rs` 文件(不含文件系统探测);
//! - [`mod_files`] —`mod foo;` → 候选子模块文件;
//! - [`is_builtin_type`] —标准库/prelude 类型过滤表(定义感知的过滤在调用处);
//! - [`type_name`] —从类型语法节点取展示名;
//! - [`signature_text`] —函数签名的一行摘要。
//!
//! 所有函数都是纯字符串运算:解析器不碰 I/O,"文件是否存在"由索引在合并边时
//! 丢弃(见 `codegraph_core::index`)。
//! 候选文件按 Rust 模块约定给出(`a/b.rs` 与 `a/b/mod.rs`),不做大小写转换。

/// 目录分隔符统一用 `/`。
fn parent_dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// 由文件路径推断 crate 根目录:仓库相对路径。
///
/// `crates/x/src/agent.rs` → `crates/x/src`;`src/main.rs` → `src`;
/// 仓库根的 `lib.rs` → ""(空串表示工作区根)。
pub(crate) fn crate_root(file: &str) -> Option<&str> {
    if let Some(index) = file.rfind("/src/") {
        return Some(&file[..index + "/src".len()]);
    }
    if file.starts_with("src/") {
        return Some("src");
    }
    let name = file.rsplit('/').next().unwrap_or(file);
    if matches!(name, "lib.rs" | "main.rs") {
        return Some(parent_dir(file));
    }
    None
}

/// `use` 路径 → 候选模块文件。
///
/// `caller` 是引用方文件;`segments` 是 `use` 路径的全部段;
/// `parent_is_candidate` 表示"最后一段可能是条目,它的容器也可能是被导入的模块"
/// (`use crate::a::b::C` 里 `b` 是模块),通配导入(`::*`)时为 `false`。
/// 返回空表示这是外部 crate(`use serde::...`),不产生导入边。
///
/// 单文件视野下无法知道哪个候选真的存在,多给的候选若不存在会被索引丢弃。
pub(crate) fn module_files(
    caller: &str,
    segments: &[&str],
    parent_is_candidate: bool,
) -> Vec<String> {
    let mut segments: Vec<&str> = segments.to_vec();
    let base = match segments.first().copied() {
        Some("crate") => {
            segments.remove(0);
            match crate_root(caller) {
                Some(root) => root,
                None => return Vec::new(),
            }
        }
        Some("self") => {
            segments.remove(0);
            parent_dir(caller)
        }
        Some("super") => {
            let mut base = parent_dir(caller);
            while segments.first().is_some_and(|segment| *segment == "super") {
                segments.remove(0);
                base = parent_dir(base);
            }
            base
        }
        // 跨 crate:`use bevy_ecs::system::Query` 的首段是另一个 crate 的 crate 名。
        // 解析器拿不到仓库布局,只能把常见布局下的 crate 根都当候选;
        // 不存在的候选会在索引合并边时被丢掉,所以这里多给不会产生错边。
        Some(name) if !name.is_empty() => {
            let mut rest: Vec<&str> = segments[1..].to_vec();
            rest.retain(|segment| !segment.is_empty() && *segment != "*");
            let mut candidates = Vec::new();
            for root in cross_crate_roots(name) {
                // crate 根:跨 crate 的 `use` 至少说明"依赖这个 crate"。
                candidates.extend(module_candidates(&root, &[]));
                candidates.extend(module_candidates(&root, &rest));
                if parent_is_candidate && rest.len() > 1 {
                    candidates.extend(module_candidates(&root, &rest[..rest.len() - 1]));
                }
            }
            candidates.sort();
            candidates.dedup();
            candidates.retain(|candidate| candidate != caller);
            return candidates;
        }
        _ => return Vec::new(),
    };
    segments.retain(|segment| !segment.is_empty() && *segment != "*");

    let mut candidates = Vec::new();
    if segments.is_empty() {
        candidates.extend(module_candidates(base, &[]));
    } else {
        candidates.extend(module_candidates(base, &segments));
        if parent_is_candidate && segments.len() > 1 {
            candidates.extend(module_candidates(base, &segments[..segments.len() - 1]));
        }
    }
    candidates.sort();
    candidates.dedup();
    candidates.retain(|candidate| candidate != caller);
    candidates
}

/// 跨 crate 引用时,crate 名对应的几种常见仓库布局。
///
/// 候选不存在就由索引丢掉,所以宁可把布局列全。
///
/// 包名里的 `-` 在 `use` 里写成 `_`(`codegraph-core` → `codegraph_core`),
/// 两种拼法都要给:只按 `use` 里的写法找,带连字符的 crate 目录永远匹配不上。
fn cross_crate_roots(name: &str) -> Vec<String> {
    let hyphenated = name.replace('_', "-");
    let mut roots = Vec::new();
    for name in [name, hyphenated.as_str()] {
        roots.extend([
            format!("crates/{name}/src"),
            format!("{name}/src"),
            format!("src/{name}"),
            format!("crates/{name}"),
            name.to_string(),
        ]);
    }
    roots.sort();
    roots.dedup();
    roots
}

/// `mod foo;` → 同目录下的候选子模块文件。
pub(crate) fn mod_files(caller: &str, name: &str) -> Vec<String> {
    let mut files = module_candidates(parent_dir(caller), &[name]);
    files.sort();
    files.dedup();
    files.retain(|file| file != caller);
    files
}

/// 把一个模块路径段列表展开成候选文件(`.rs` 与 `mod.rs`)。
fn module_candidates(base: &str, segments: &[&str]) -> Vec<String> {
    if segments.is_empty() {
        return if base.is_empty() {
            vec!["lib.rs".into(), "main.rs".into()]
        } else {
            vec![format!("{base}/lib.rs"), format!("{base}/main.rs")]
        };
    }
    let mut path = base.to_string();
    for segment in segments {
        if !path.is_empty() {
            path.push('/');
        }
        path.push_str(segment);
    }
    vec![format!("{path}.rs"), format!("{path}/mod.rs")]
}

/// 标准库/prelude 类型过滤表。
///
/// 过滤必须定义感知:本文件定义了同名类型时调用方要保留引用(见 `walker`)。
pub(crate) fn is_builtin_type(name: &str) -> bool {
    matches!(
        name,
        "String"
            | "str"
            | "Vec"
            | "VecDeque"
            | "BinaryHeap"
            | "LinkedList"
            | "Option"
            | "Result"
            | "Box"
            | "Rc"
            | "Arc"
            | "Weak"
            | "RefCell"
            | "Cell"
            | "Mutex"
            | "RwLock"
            | "HashMap"
            | "HashSet"
            | "BTreeMap"
            | "BTreeSet"
            | "Cow"
            | "PhantomData"
            | "Path"
            | "PathBuf"
            | "OsStr"
            | "OsString"
            | "CString"
            | "CStr"
            | "Pin"
            | "Duration"
            | "Instant"
            | "SystemTime"
            | "Ordering"
            | "Iterator"
            | "IntoIterator"
            | "Future"
            | "Range"
            | "Self"
            | "bool"
            | "char"
            | "usize"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "f32"
            | "f64"
    )
}

/// 类型语法节点 → 展示名(剥掉泛型实参和模块路径,只留最后一段)。
pub(crate) fn type_name(node: tree_sitter::Node<'_>, source: &str) -> Option<String> {
    match node.kind() {
        "type_identifier" | "primitive_type" | "identifier" => {
            Some(node.utf8_text(source.as_bytes()).ok()?.to_string())
        }
        "generic_type" => type_name(node.child_by_field_name("type")?, source),
        "reference_type" => type_name(node.child_by_field_name("type")?, source),
        "scoped_type_identifier" => {
            let last = node.child_by_field_name("name")?;
            Some(last.utf8_text(source.as_bytes()).ok()?.to_string())
        }
        _ => None,
    }
}

/// 函数签名的一行摘要:参数表 + 返回类型,去掉函数体与多余空白。
pub(crate) fn signature_text(node: tree_sitter::Node<'_>, source: &str) -> Option<String> {
    let end = node
        .child_by_field_name("body")
        .map_or(node.end_byte(), |body| body.start_byte());
    let raw = source.get(node.start_byte()..end)?;
    let mut text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    text = text.trim_end_matches('{').trim().to_string();
    if text.is_empty() {
        return None;
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infers_crate_root_from_file_path() {
        assert_eq!(crate_root("crates/x/src/agent.rs"), Some("crates/x/src"));
        assert_eq!(crate_root("crates/x/src/lib.rs"), Some("crates/x/src"));
        assert_eq!(crate_root("src/main.rs"), Some("src"));
        assert_eq!(crate_root("lib.rs"), Some(""));
        assert_eq!(crate_root("README.md"), None);
    }

    #[test]
    fn maps_use_paths_to_module_candidates() {
        assert_eq!(
            module_files("crates/x/src/a.rs", &["crate", "agent", "Agent"], true),
            vec![
                "crates/x/src/agent.rs".to_string(),
                "crates/x/src/agent/Agent.rs".to_string(),
                "crates/x/src/agent/Agent/mod.rs".to_string(),
                "crates/x/src/agent/mod.rs".to_string(),
            ]
        );
    }

    #[test]
    fn resolves_self_and_super_paths() {
        assert_eq!(
            module_files("src/a/b.rs", &["self", "c"], true),
            vec!["src/a/c.rs".to_string(), "src/a/c/mod.rs".to_string()]
        );
        assert_eq!(
            module_files("src/a/b.rs", &["super", "d"], true),
            vec!["src/d.rs".to_string(), "src/d/mod.rs".to_string()]
        );
        assert_eq!(
            module_files("src/a/b/c.rs", &["super", "super", "e"], true),
            vec!["src/e.rs".to_string(), "src/e/mod.rs".to_string()]
        );
    }

    #[test]
    fn external_crates_only_produce_workspace_candidates() {
        // 外部 crate 名会被当成"可能的 workspace crate",给出各种布局下的候选;
        // 候选文件不存在,由索引丢弃。这里确认候选都落在这几种布局里。
        let candidates = module_files("src/lib.rs", &["serde", "Deserialize"], true);
        assert!(
            candidates
                .iter()
                .all(|candidate| candidate.starts_with("crates/serde/")
                    || candidate.starts_with("serde/")
                    || candidate.starts_with("src/serde/")),
            "跨 crate 候选不能跑到别的目录:{candidates:?}"
        );
        assert!(candidates.contains(&"crates/serde/src/lib.rs".to_string()));
        // `crate::` 在没有 crate 根的文件里仍然解析不出来。
        assert!(module_files("README.md", &["crate", "x"], true).is_empty());
    }

    #[test]
    fn mod_declaration_points_at_sibling_files() {
        assert_eq!(
            mod_files("src/a.rs", "b"),
            vec!["src/b.rs".to_string(), "src/b/mod.rs".to_string()]
        );
    }

    #[test]
    fn crate_root_use_selects_root_files() {
        assert_eq!(
            module_files("src/lib.rs", &["crate", "Foo"], true),
            vec!["src/Foo.rs".to_string(), "src/Foo/mod.rs".to_string()]
        );
        assert_eq!(
            module_files("src/lib.rs", &["crate"], true),
            vec!["src/main.rs".to_string()],
            "crate 根导入落到 lib.rs/main.rs,自身文件不算依赖"
        );
    }

    #[test]
    fn wildcard_use_targets_the_module_itself() {
        assert_eq!(
            module_files("src/a.rs", &["crate", "store", "*"], false),
            vec!["src/store.rs".to_string(), "src/store/mod.rs".to_string()]
        );
    }

    #[test]
    fn nested_module_paths_do_not_leak_to_crate_root() {
        // `use crate::Foo` 不能因为"容器是 crate 根"就多出一条指向 lib.rs 的边。
        assert!(!module_files("src/a.rs", &["crate", "Foo"], true).contains(&"src/lib.rs".into()));
    }
}
