//! 制品提取器注册(CLI 与 MCP 共用同一份)。
//!
//! 本文件包含:
//! - [`registry`] —返回带 `contracts` + `data` 两个提取器的
//!   [`karta_core::ArtifactRegistry`];
//! - [`ContractExtractor`]/[`DataExtractor`] —re-export,便于宿主显式构造/测试。
//!
//! `karta-mcp` 本身不构建索引(`GraphService` 只加载图文件),但宿主在
//! `--auto-index`/嵌入式场景下重建索引时必须走同一份注册,否则增量缓存里的
//! `extractor` 口径会分叉(清单里是 `artifact:contracts,artifact:data`)。索引入口固定为
//! [`karta_artifacts::build_index_cached`](即 core 的 `*_with_artifacts` +
//! 本注册表);`karta-cli` 与 MCP 侧的集成测试都走这条入口。

use karta_core::ArtifactRegistry;

pub use karta_artifacts::{ContractExtractor, DataExtractor};

/// 当前版本支持的制品提取器集合(与 `karta-cli` 完全相同)。
pub fn registry() -> ArtifactRegistry {
    karta_artifacts::registry()
}
