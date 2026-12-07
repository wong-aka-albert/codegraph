//! `codegraph.arch.toml` 解析与查找(仅 `fs` 特性,不进 WASM 依赖树)。
//!
//! 本文件包含:
//! - [`parse_arch_spec`] —TOML 文本 → [`ArchSpec`],统一归一化并做结构校验;
//! - [`load_arch_spec`] —从磁盘读取并解析(错误带路径上下文);
//! - [`find_arch_spec`] —在工作区根查找规则文件,不存在返回 `None`(零配置不是错误)。
//!
//! `toml` 只在本模块使用:核心的聚类/反射/导出算法完全不依赖它,
//! `codegraph-viz-web` 以 `default-features = false` 编译,因此 WASM 包体里没有 TOML。

use std::path::{Path, PathBuf};

use crate::error::{CodeGraphError, Result};
use crate::view::{ARCH_SPEC_FILE, ArchSpec};

/// 解析一份 `codegraph.arch.toml` 文本。
///
/// 口径:
/// - TOML 语法错误、字段类型错误 → [`CodeGraphError::Config`];
/// - 关系 token 统一小写并去重排序(同一份配置总是产生逐字节一致的输出);
/// - 结构性问题(版本/重复 id/未知模块/未知关系)一次性全部报出,不静默忽略。
pub fn parse_arch_spec(text: &str) -> Result<ArchSpec> {
    let mut spec: ArchSpec = toml::from_str(text)
        .map_err(|error| CodeGraphError::Config(format!("{ARCH_SPEC_FILE} 解析失败: {error}")))?;
    spec.normalize();
    let problems = spec.validate();
    if !problems.is_empty() {
        return Err(CodeGraphError::Config(format!(
            "{ARCH_SPEC_FILE} 配置无效: {}",
            problems.join("; ")
        )));
    }
    Ok(spec)
}

/// 读取并解析规则文件。
pub fn load_arch_spec(path: &Path) -> Result<ArchSpec> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        CodeGraphError::Config(format!("读取 {} 失败: {error}", path.display()))
    })?;
    parse_arch_spec(&text)
}

/// 在工作区根查找 `codegraph.arch.toml`;不存在返回 `None`。
pub fn find_arch_spec(root: &Path) -> Option<PathBuf> {
    let candidate = root.join(ARCH_SPEC_FILE);
    candidate.is_file().then_some(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"
version = 1
mode = "allowlist"

[[modules]]
id = "core"
label = "核心"
include = ["crates/core/**"]
exclude = ["**/tests/**"]

[[modules]]
id = "web"
include = ["web/src/**"]

[[allow]]
from = "web"
to = "core"
relations = ["Imports", "Calls"]
"#;

    #[test]
    fn parses_and_normalizes_relations() {
        let spec = parse_arch_spec(VALID).expect("合法配置");
        assert_eq!(spec.modules.len(), 2);
        assert_eq!(spec.allow.len(), 1);
        // 关系名统一小写并排序。
        assert_eq!(spec.allow[0].relations, vec!["calls", "imports"]);
        assert_eq!(
            spec.module_of("web/src/App.tsx").map(|m| m.id.as_str()),
            Some("web")
        );
        assert!(spec.module_of("crates/core/tests/it.rs").is_none());
    }

    #[test]
    fn rejects_unknown_module_and_relation() {
        let broken = r#"
version = 1
[[modules]]
id = "core"
include = ["crates/core/**"]
[[allow]]
from = "core"
to = "ghost"
relations = ["teleport"]
"#;
        let error = parse_arch_spec(broken).expect_err("应失败");
        let message = error.to_string();
        assert!(message.contains("ghost"), "{message}");
        assert!(message.contains("teleport"), "{message}");
    }

    #[test]
    fn rejects_syntax_errors_without_panicking() {
        let error = parse_arch_spec("version = [").expect_err("语法错误");
        assert!(error.to_string().contains("解析失败"));
    }

    #[test]
    fn missing_spec_is_not_an_error() {
        let directory = tempfile::tempdir().expect("临时目录");
        assert!(find_arch_spec(directory.path()).is_none());
    }
}
