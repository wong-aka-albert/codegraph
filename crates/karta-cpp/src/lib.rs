//! `karta-cpp`:C/C++ 的 tree-sitter 解析器(独立 provider crate)。
//!
//! 本文件包含:
//! - [`CppExtractor`] —[`Extractor`] 的 C/C++ 实现;
//! - 模块装配:`walk`(AST 遍历)、`paths`(`#include` → 候选文件)、`builtins`(内建名表);
//! - 测试模块声明。
//!
//! 解析纪律与 ID/作用域/消歧规则由 [`karta_core::FragmentBuilder`] 提供,
//! 本 crate 只负责 C/C++ 自己的 AST 判断与导入路径策略。

#![forbid(unsafe_code)]

mod builtins;
mod paths;
mod walk;

#[cfg(test)]
mod tests;

use karta_core::{Extractor, FileFragment, Language, Result, SourceFile};

/// C/C++ 解析器。
#[derive(Debug, Default, Clone, Copy)]
pub struct CppExtractor;

impl CppExtractor {
    /// 新建解析器。
    pub fn new() -> Self {
        Self
    }
}

impl Extractor for CppExtractor {
    fn language(&self) -> Language {
        Language::Cpp
    }

    fn extract(&self, file: &SourceFile<'_>) -> Result<FileFragment> {
        let tree =
            karta_treesitter::parse(tree_sitter_cpp::LANGUAGE.into(), file.path, file.source)?;
        Ok(walk::extract(file.path, file.source, &tree))
    }
}
