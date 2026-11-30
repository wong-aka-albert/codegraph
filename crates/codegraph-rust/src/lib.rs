//! `codegraph-rust`:Rust 语言的 tree-sitter 解析器(provider crate)。
//!
//! 本文件包含:
//! - [`RustExtractor`] —[`Extractor`] 的 Rust 实现;
//! - 解析器生命周期(按文件创建,不持有全局可变状态);
//! - 测试模块声明。
//!
//! 位置:`codegraph-core` 只定义 [`Extractor`] 接口,不绑定任何语法;本 crate 是
//! "parser provider" 层,依赖 core + tree-sitter,由宿主(CLI/MCP)在启动时注册进
//! [`codegraph_core::ExtractorRegistry`]。
//!
//! 抽取范围(v1,见 `docs/design.md` §6.2):
//! - 节点:`fn`/方法、`struct`/`enum`/`trait`/`type`/`const`/`static`/`macro_rules!`、内联 `mod`;
//! - `EXTRACTED` 边:`contains`、同文件 `calls`、同文件类型 `references`、`implements`、`inherits`、
//!   文件级 `imports`;
//! - 跨文件目标只记名字([`codegraph_core::UnresolvedRef`]),由图合并后的链接阶段
//!   落成 `INFERRED` 边;多义一律丢弃。
//!
//! 不做:宏展开、trait 动态派发、泛型实例化、条件编译求值、跨 crate re-export 链。

#![forbid(unsafe_code)]

mod paths;
mod walk;

#[cfg(test)]
mod tests;

use codegraph_core::{CodeGraphError, Extractor, FileFragment, Language, Result, SourceFile};
use tree_sitter::Parser;

/// Rust 解析器。
///
/// 无状态:每个文件新建一个 tree-sitter `Parser`,不缓存、不并发共享语法树。
#[derive(Debug, Default, Clone, Copy)]
pub struct RustExtractor;

impl RustExtractor {
    /// 新建解析器。
    pub fn new() -> Self {
        Self
    }
}

impl Extractor for RustExtractor {
    fn language(&self) -> Language {
        Language::Rust
    }

    fn extract(&self, file: &SourceFile<'_>) -> Result<FileFragment> {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .map_err(|error| {
                CodeGraphError::Unsupported(format!("Rust 语法加载失败: {error:?}"))
            })?;
        let Some(tree) = parser.parse(file.source, None) else {
            return Err(CodeGraphError::Unsupported(format!(
                "{}: tree-sitter 无法解析(源码为空或超出限制)",
                file.path
            )));
        };
        Ok(walk::extract(file.path, file.source, &tree))
    }
}
