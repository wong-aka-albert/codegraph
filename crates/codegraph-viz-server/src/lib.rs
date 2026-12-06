//! 本地只读 HTTP Bridge:图状态、十四类 API、静态资源与源码安全读取。
//!
//! [`Bridge`] 只持有已加载的图、清单和规范化根路径；路由计算在 `api`，同步
//! `tiny_http` 运行在 `server`。服务仅绑定 IPv4 回环地址，不执行被索引仓库代码。

#![forbid(unsafe_code)]

mod api;
mod server;

use std::fs;
use std::path::{Path, PathBuf};

use codegraph_core::{CodeGraphError, Graph, GraphFile, IndexManifest, display_path};
use thiserror::Error;

pub use api::ApiResponse;
pub use server::ServerHandle;

/// Bridge 启动或运行错误。
#[derive(Debug, Error)]
pub enum BridgeError {
    /// 图、清单或源码 I/O。
    #[error(transparent)]
    Core(#[from] CodeGraphError),
    /// 工作区与静态资源 I/O。
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// HTTP 服务错误。
    #[error("HTTP 服务失败: {0}")]
    Http(String),
}

/// 已加载的只读工作区。
pub struct Bridge {
    pub(crate) graph_file: GraphFile,
    pub(crate) graph: Graph,
    pub(crate) manifest: IndexManifest,
    pub(crate) root: PathBuf,
    pub(crate) static_dir: Option<PathBuf>,
}

impl Bridge {
    /// 从图文件打开 Bridge；缺清单时使用空清单，不让旧图无法浏览。
    pub fn open(graph_path: &Path, dev_ui: Option<PathBuf>) -> Result<Self, BridgeError> {
        let graph_file = GraphFile::load(graph_path)?;
        let inferred_root = graph_path
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let root = if graph_file.root.is_empty() {
            inferred_root
        } else {
            PathBuf::from(&graph_file.root)
        };
        let root = fs::canonicalize(root)?;
        let manifest = IndexManifest::load(&graph_path.with_file_name("manifest.json"))
            .unwrap_or_else(|_| IndexManifest::new(&root, "unknown"));
        let static_dir = dev_ui.or_else(|| {
            let dist = root.join("web/dist");
            dist.is_dir().then_some(dist)
        });
        Self::from_parts(graph_file, manifest, static_dir)
    }

    /// 从已有产物构造（嵌入与测试使用）。
    pub fn from_parts(
        mut graph_file: GraphFile,
        manifest: IndexManifest,
        static_dir: Option<PathBuf>,
    ) -> Result<Self, BridgeError> {
        let root = fs::canonicalize(&graph_file.root)?;
        let graph = graph_file.to_graph()?;
        graph_file.root = display_path(&root);
        let static_dir = static_dir
            .map(fs::canonicalize)
            .transpose()?
            .filter(|path| path.is_dir());
        Ok(Self {
            graph_file,
            graph,
            manifest,
            root,
            static_dir,
        })
    }

    /// 工作区规范根路径。
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 仅绑定 `127.0.0.1`；`port=0` 自动选择空闲端口并阻塞服务。
    pub fn serve(self, port: u16) -> Result<(), BridgeError> {
        server::serve(self, port)
    }

    /// 在后台线程启动；调用方可用 [`ServerHandle::wait`] 阻塞或让 Drop 关闭。
    pub fn spawn(self, port: u16) -> Result<ServerHandle, BridgeError> {
        server::spawn(self, port)
    }
}
