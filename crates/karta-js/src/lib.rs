//! `karta-js`:JavaScript / TypeScript 的 tree-sitter 解析器(独立 provider crate)。
//!
//! 本文件包含:
//! - [`JsExtractor`] / [`TsExtractor`] —[`Extractor`] 的 JS 与 TS 实现;
//! - [`extractors`] —宿主注册用的两个解析器;
//! - 语法选择:`.tsx` 用 TSX grammar,其余 TS 用 TypeScript grammar。
//!
//! 解析纪律与 ID/作用域/消歧规则由 [`karta_core::FragmentBuilder`] 提供,
//! 本 crate 只负责 JS/TS 自己的 AST 判断与导入路径策略。

#![forbid(unsafe_code)]

mod builtins;
mod paths;
mod walk;

#[cfg(test)]
mod tests;

use karta_core::{Extractor, FileFragment, Language, Result, SourceFile};

/// JavaScript(`.js`/`.jsx`/`.mjs`/`.cjs`)解析器。
#[derive(Debug, Default, Clone, Copy)]
pub struct JsExtractor;

impl JsExtractor {
    /// 新建解析器。
    pub fn new() -> Self {
        Self
    }
}

impl Extractor for JsExtractor {
    fn language(&self) -> Language {
        Language::JavaScript
    }

    fn extract(&self, file: &SourceFile<'_>) -> Result<FileFragment> {
        let tree = karta_treesitter::parse(
            tree_sitter_javascript::LANGUAGE.into(),
            file.path,
            file.source,
        )?;
        Ok(walk::extract(
            walk::Mode::JavaScript,
            file.path,
            file.source,
            &tree,
        ))
    }
}

/// TypeScript(`.ts`/`.tsx`)解析器。
#[derive(Debug, Default, Clone, Copy)]
pub struct TsExtractor;

impl TsExtractor {
    /// 新建解析器。
    pub fn new() -> Self {
        Self
    }
}

impl Extractor for TsExtractor {
    fn language(&self) -> Language {
        Language::TypeScript
    }

    fn extract(&self, file: &SourceFile<'_>) -> Result<FileFragment> {
        let grammar = if file.path.ends_with(".tsx") {
            tree_sitter_typescript::LANGUAGE_TSX.into()
        } else {
            tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
        };
        let tree = karta_treesitter::parse(grammar, file.path, file.source)?;
        Ok(walk::extract(
            walk::Mode::TypeScript,
            file.path,
            file.source,
            &tree,
        ))
    }
}

/// 宿主注册用:JS 与 TS 两个解析器。
pub fn extractors() -> Vec<Box<dyn Extractor>> {
    vec![Box::new(JsExtractor::new()), Box::new(TsExtractor::new())]
}
