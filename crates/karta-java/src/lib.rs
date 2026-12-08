//! `karta-java`:Java 的 tree-sitter 解析器(独立 provider crate)。
//!
//! 本文件包含:
//! - [`JavaExtractor`] —[`Extractor`] 的 Java 实现;
//! - 模块声明:`walk`(AST 遍历)、`paths`(导入候选)、`builtins`(JDK 名字过滤)、`tests`。
//!
//! 解析纪律与 ID/作用域/消歧规则由 [`karta_core::FragmentBuilder`] 提供,
//! 本 crate 只负责 Java 自己的 AST 判断与导入路径策略。

#![forbid(unsafe_code)]

mod builtins;
mod paths;
mod walk;

#[cfg(test)]
mod tests;

use karta_core::{Extractor, FileFragment, Language, Result, SourceFile};

/// Java 解析器。
#[derive(Debug, Default, Clone, Copy)]
pub struct JavaExtractor;

impl JavaExtractor {
    /// 新建解析器。
    pub fn new() -> Self {
        Self
    }
}

impl Extractor for JavaExtractor {
    fn language(&self) -> Language {
        Language::Java
    }

    fn extract(&self, file: &SourceFile<'_>) -> Result<FileFragment> {
        let tree =
            karta_treesitter::parse(tree_sitter_java::LANGUAGE.into(), file.path, file.source)?;
        Ok(walk::extract(file.path, file.source, &tree))
    }
}
