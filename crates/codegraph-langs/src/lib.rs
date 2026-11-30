//! `codegraph-langs`:JavaScript / TypeScript / Python / C++ / Java / Go 的 tree-sitter 解析器。
//!
//! 本文件包含:
//! - [`TreeSitterExtractor`] —由 [`LangSpec`] 驱动的 [`Extractor`] 实现;
//! - [`extractors`] —宿主注册用的四个解析器;
//! - 语法选择(`.ts` 与 `.tsx` 用不同 grammar)。
//!
//! 复用 `codegraph-rust` 已经验证过的纪律:只落单文件能确定的事实,跨文件目标记
//! [`codegraph_core::UnresolvedRef`] 交给链接阶段;receiver 类型未知的方法调用直接丢,
//! 不猜。语言差异全部在 `specs` 里,遍历逻辑只有一份。

#![forbid(unsafe_code)]

mod paths;
pub mod spec;
mod specs;
mod walk;

#[cfg(test)]
mod tests;

use codegraph_core::{CodeGraphError, Extractor, FileFragment, Language, Result, SourceFile};
use tree_sitter::{Language as TsLanguage, Parser};

use spec::LangSpec;

/// 由语言描述驱动的解析器。
#[derive(Debug)]
pub struct TreeSitterExtractor {
    spec: &'static LangSpec,
}

impl TreeSitterExtractor {
    /// 按 spec 构造。
    pub fn new(spec: &'static LangSpec) -> Self {
        Self { spec }
    }

    /// 按语言构造(找不到返回 `None`)。
    pub fn for_language(language: Language) -> Option<Self> {
        specs::all()
            .iter()
            .find(|spec| spec.language == language)
            .map(|spec| Self::new(spec))
    }

    /// 全部语言解析器。
    pub fn all() -> Vec<Self> {
        specs::all().iter().map(|spec| Self::new(spec)).collect()
    }

    /// 语言标识(诊断用)。
    pub fn tag(&self) -> &'static str {
        self.spec.tag
    }
}

impl Extractor for TreeSitterExtractor {
    fn language(&self) -> Language {
        self.spec.language
    }

    fn extract(&self, file: &SourceFile<'_>) -> Result<FileFragment> {
        let grammar = grammar_for(self.spec.language, file.path);
        let mut parser = Parser::new();
        parser
            .set_language(&grammar)
            .map_err(|error| CodeGraphError::Unsupported(format!("语法加载失败: {error:?}")))?;
        let Some(tree) = parser.parse(file.source, None) else {
            return Err(CodeGraphError::Unsupported(format!(
                "{}: tree-sitter 无法解析",
                file.path
            )));
        };
        Ok(walk::extract(self.spec, file.path, file.source, &tree))
    }
}

/// 宿主注册用:JS / TS / Python / C++ / Java / Go。
pub fn extractors() -> Vec<Box<dyn Extractor>> {
    specs::all()
        .iter()
        .map(|spec| Box::new(TreeSitterExtractor::new(spec)) as Box<dyn Extractor>)
        .collect()
}

/// 选择语法:`.tsx` 用 TSX,其余按语言。
fn grammar_for(language: Language, path: &str) -> TsLanguage {
    match language {
        Language::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
        Language::TypeScript => {
            if path.ends_with(".tsx") {
                tree_sitter_typescript::LANGUAGE_TSX.into()
            } else {
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
            }
        }
        Language::Python => tree_sitter_python::LANGUAGE.into(),
        Language::Cpp => tree_sitter_cpp::LANGUAGE.into(),
        Language::Java => tree_sitter_java::LANGUAGE.into(),
        Language::Go => tree_sitter_go::LANGUAGE.into(),
        _ => tree_sitter_javascript::LANGUAGE.into(),
    }
}
