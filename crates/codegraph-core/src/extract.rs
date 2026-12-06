//! 解析器接口:语言识别、单文件抽取结果与注册表。
//!
//! 本文件包含:
//! - [`Language`] —按扩展名识别的语言;
//! - [`SourceFile`] —交给解析器的单文件输入;
//! - [`UnresolvedRef`] —解析器没能就地确定目标的引用(交给链接阶段);
//! - [`FileFragment`] —单文件产出的节点/边分片 + 未解析引用;
//! - [`Extractor`] —语言解析器 trait;
//! - [`ExtractorRegistry`] —语言 → 解析器的注册表。
//!
//! 解析器只看得到单个文件,看不到整个工作区。因此接口分两段:
//! 1. 解析器产出确定的事实(节点、`contains` 等)和"我知道目标名字但不知道是哪一个"的
//!    引用([`UnresolvedRef`]);
//! 2. [`crate::link`] 在图合并后按"同名唯一 / 导入收窄"把这些引用落成 `INFERRED` 边,
//!    多义时丢弃而不是猜。
//!
//! 具体语言解析器在独立的 provider crate 里实现,核心不绑定语法。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::graph::{Confidence, Edge, Node, NodeId, Relation};

/// 支持/预留的语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// Rust。
    Rust,
    /// TypeScript(`.ts`/`.tsx`)。
    TypeScript,
    /// JavaScript(`.js`/`.jsx`/`.mjs`/`.cjs`)。
    JavaScript,
    /// Python。
    Python,
    /// Go。
    Go,
    /// C/C++(`.c`/`.h`/`.cc`/`.cpp`/`.cxx`/`.hpp`/`.hh`/`.hxx`)。
    Cpp,
    /// Java。
    Java,
    /// 其他(暂不抽取)。
    Other,
}

impl Language {
    /// 展示/配置用短名。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::TypeScript => "typescript",
            Self::JavaScript => "javascript",
            Self::Python => "python",
            Self::Go => "go",
            Self::Cpp => "cpp",
            Self::Java => "java",
            Self::Other => "other",
        }
    }

    /// 按扩展名识别;未知扩展名返回 `None`。
    pub fn from_path(path: &str) -> Option<Self> {
        let extension = path.rsplit('.').next()?.to_ascii_lowercase();
        match extension.as_str() {
            "rs" => Some(Self::Rust),
            "ts" | "tsx" => Some(Self::TypeScript),
            "js" | "jsx" | "mjs" | "cjs" => Some(Self::JavaScript),
            "py" => Some(Self::Python),
            "go" => Some(Self::Go),
            "c" | "h" | "cc" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" => Some(Self::Cpp),
            "java" => Some(Self::Java),
            _ => None,
        }
    }

    /// 认得出是代码、但还没有解析器的扩展名。
    ///
    /// 这些文件会作为**文件节点**进图,并在 `status.coverage` 里以 `extracted: 0` 出现——
    /// "没接入解析器"必须能被看见,否则 `find_symbol` 的空结果会被误读成"代码里没有"。
    pub fn code_tag(path: &str) -> Option<&'static str> {
        let extension = path.rsplit('.').next()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "php" | "phtml" => "php",
            "cs" | "csx" => "csharp",
            "rb" | "rake" | "gemspec" => "ruby",
            "swift" => "swift",
            "kt" | "kts" => "kotlin",
            "scala" | "sc" => "scala",
            "lua" => "lua",
            "dart" => "dart",
            "vue" => "vue",
            "svelte" => "svelte",
            "ex" | "exs" => "elixir",
            "erl" | "hrl" => "erlang",
            "hs" | "lhs" => "haskell",
            "ml" | "mli" => "ocaml",
            "fs" | "fsi" | "fsx" => "fsharp",
            "r" => "r",
            "jl" => "julia",
            "clj" | "cljs" | "cljc" => "clojure",
            "groovy" | "gradle" => "groovy",
            "pl" | "pm" => "perl",
            "sh" | "bash" | "zsh" => "shell",
            "ps1" | "psm1" => "powershell",
            "sql" => "sql",
            "m" | "mm" => "objc",
            "asm" | "s" => "assembly",
            "zig" => "zig",
            "nim" => "nim",
            "d" => "d",
            "proto" => "protobuf",
            "graphql" | "gql" => "graphql",
            "tf" | "tfvars" => "terraform",
            "vb" => "vbnet",
            "sol" => "solidity",
            "v" => "verilog",
            "sv" | "svh" => "systemverilog",
            "vhd" | "vhdl" => "vhdl",
            "f" | "f90" | "f95" => "fortran",
            "cob" | "cbl" => "cobol",
            "pas" => "pascal",
            "tcl" => "tcl",
            "awk" => "awk",
            "cmake" => "cmake",
            _ => return None,
        })
    }

    /// 宽容解析配置里的语言名。
    pub fn from_token(token: &str) -> Option<Self> {
        match token.trim().to_ascii_lowercase().as_str() {
            "rust" | "rs" => Some(Self::Rust),
            "typescript" | "ts" | "tsx" => Some(Self::TypeScript),
            "javascript" | "js" | "jsx" | "mjs" | "cjs" => Some(Self::JavaScript),
            "python" | "py" => Some(Self::Python),
            "go" | "golang" => Some(Self::Go),
            "cpp" | "c++" | "c" => Some(Self::Cpp),
            "java" => Some(Self::Java),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// 单文件输入。
pub struct SourceFile<'a> {
    /// 工作区相对路径,`/` 分隔。
    pub path: &'a str,
    /// 文件文本。
    pub source: &'a str,
    /// 已识别的语言。
    pub language: Language,
}

/// 单文件抽取结果。
#[derive(Debug, Default, Clone)]
pub struct FileFragment {
    /// 本文件产出的节点。
    pub nodes: Vec<Node>,
    /// 本文件产出的边(两端节点必须已在本分片或已知文件节点里;否则由索引丢弃)。
    pub edges: Vec<Edge>,
    /// 目标没能在本文件唯一确定的引用;由 [`crate::link`] 在图合并后解析。
    pub unresolved: Vec<UnresolvedRef>,
}

/// 一条"知道名字、不知道身份"的引用。
///
/// 解析器只在单文件内工作,跨文件目标只能记名字交给链接阶段。链接阶段要么落成
/// `INFERRED` 边,要么丢弃并计数;**永远不会**按"第一个匹配"猜。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UnresolvedRef {
    /// 引用方节点 ID(调用者/引用者/实现者);必须是图中已有的节点。
    pub src: NodeId,
    /// 关系种类;链接阶段只会输出 `calls`/`references`/`has_field`/`implements`/`inherits`。
    pub relation: Relation,
    /// 目标名字(路径最后一段),例如 `run`。
    pub name: String,
    /// 路径限定,例如 `crate::agent::Agent`;空 = 无限定。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub qualifier: String,
    /// 引用发生处(工作区相对路径,`/` 分隔)。
    pub file: String,
    /// 引用发生行(1 基)。
    pub line: u32,
}

impl UnresolvedRef {
    /// 按目标节点 ID 落成一条 `INFERRED` 边。
    pub fn into_edge(&self, dst: NodeId) -> Edge {
        Edge {
            src: self.src.clone(),
            dst,
            relation: self.relation,
            confidence: Confidence::Inferred,
            file: Some(self.file.clone()),
            line: self.line,
        }
    }
}

/// 语言解析器。
///
/// 实现者只负责"一段源码 → 节点/边分片";文件发现、缓存、合并、落盘都在
/// [`crate::index`] 里,解析器不碰 I/O,也不打印。
pub trait Extractor: Send + Sync {
    /// 本解析器负责的语言。
    fn language(&self) -> Language;

    /// 解析一段源码。
    fn extract(&self, file: &SourceFile<'_>) -> Result<FileFragment>;
}

/// 语言 → 解析器注册表。
#[derive(Default)]
pub struct ExtractorRegistry {
    extractors: HashMap<Language, Box<dyn Extractor>>,
}

impl ExtractorRegistry {
    /// 空注册表。
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册(同语言后注册者覆盖先注册者)。
    pub fn register(&mut self, extractor: Box<dyn Extractor>) {
        self.extractors.insert(extractor.language(), extractor);
    }

    /// 按语言取解析器。
    pub fn get(&self, language: Language) -> Option<&dyn Extractor> {
        self.extractors.get(&language).map(AsRef::as_ref)
    }

    /// 是否一个解析器都没有(v0.1 的默认状态)。
    pub fn is_empty(&self) -> bool {
        self.extractors.is_empty()
    }

    /// 已注册的语言数量。
    pub fn len(&self) -> usize {
        self.extractors.len()
    }

    /// 已注册的语言(按名字排序,供清单/状态展示)。
    pub fn languages(&self) -> Vec<Language> {
        let mut languages: Vec<Language> = self.extractors.keys().copied().collect();
        languages.sort_by_key(|language| language.as_str());
        languages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_languages_by_extension() {
        assert_eq!(Language::from_path("src/lib.rs"), Some(Language::Rust));
        assert_eq!(
            Language::from_path("web/app.tsx"),
            Some(Language::TypeScript)
        );
        assert_eq!(
            Language::from_path("web/app.mjs"),
            Some(Language::JavaScript)
        );
        assert_eq!(Language::from_path("scripts/x.py"), Some(Language::Python));
        assert_eq!(Language::from_path("cmd/main.go"), Some(Language::Go));
        assert_eq!(Language::from_path("src/engine.cpp"), Some(Language::Cpp));
        assert_eq!(Language::from_path("src/engine.hpp"), Some(Language::Cpp));
        assert_eq!(
            Language::from_path("src/main/java/a/Store.java"),
            Some(Language::Java)
        );
        assert_eq!(Language::from_path("README.md"), None);
        assert_eq!(Language::from_path("Makefile"), None);
    }

    struct Fake;

    impl Extractor for Fake {
        fn language(&self) -> Language {
            Language::Rust
        }

        fn extract(&self, _file: &SourceFile<'_>) -> Result<FileFragment> {
            Ok(FileFragment::default())
        }
    }

    #[test]
    fn registry_returns_registered_extractor() {
        let mut registry = ExtractorRegistry::new();
        assert!(registry.is_empty());
        registry.register(Box::new(Fake));
        assert_eq!(registry.len(), 1);
        assert!(registry.get(Language::Rust).is_some());
        assert!(registry.get(Language::Go).is_none());
    }
}
