//! `karta-python`:Python 的 tree-sitter 解析器(独立 provider crate)。
//!
//! 本文件包含:
//! - [`PythonExtractor`] —[`Extractor`] 的 Python 实现;
//! - 测试模块声明。
//!
//! 解析纪律与 ID/作用域/消歧规则由 [`karta_core::FragmentBuilder`] 提供,
//! 本 crate 只负责 Python 自己的 AST 判断与导入路径策略。

#![forbid(unsafe_code)]

mod builtins;
mod paths;
mod walk;

#[cfg(test)]
mod tests;

use karta_core::{Extractor, FileFragment, Language, Result, SourceFile};

/// Python 解析器。
#[derive(Debug, Default, Clone, Copy)]
pub struct PythonExtractor;

impl PythonExtractor {
    /// 新建解析器。
    pub fn new() -> Self {
        Self
    }
}

impl Extractor for PythonExtractor {
    fn language(&self) -> Language {
        Language::Python
    }

    fn extract(&self, file: &SourceFile<'_>) -> Result<FileFragment> {
        let tree =
            karta_treesitter::parse(tree_sitter_python::LANGUAGE.into(), file.path, file.source)?;
        Ok(walk::extract(file.path, file.source, &tree))
    }
}
