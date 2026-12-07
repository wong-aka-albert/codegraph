//! `codegraph mcp --watch` 的热刷新看守。
//!
//! 本文件包含:
//! - [`is_ignored_watch_path`] —过滤监听噪声(`.git`/`.codegraph`/`target` 等与临时文件);
//! - [`spawn_watcher`] —后台看守入口:优先原生 OS 文件事件 + 静默防抖,不可用则退回轮询;
//! - [`native_watch`] —基于 `notify` 的 `ReadDirectoryChangesW` / `inotify` / `FSEvents` 循环;
//! - [`poll_watch`] —固定间隔轮询的降级路径(也是原生监听的兜底);
//! - [`rebuild_if_stale`] —确认真的过期后增量重建并让图服务热换图。
//!
//! 边界:本文件只做"发现变化 → 调 `crate::run_index` → 让图服务热换图"的编排,
//! 索引与图算法都在 `codegraph-core`;所有日志走 stderr,stdout 留给 MCP 协议帧。
//! `notify` 只允许出现在本 crate,绝不进入 `codegraph-core` / `codegraph-mcp` / `codegraph-viz-web`。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use codegraph_core::{IndexManifest, IndexOptions, detect_stale};
use codegraph_mcp::GraphService;
use notify::{RecursiveMode, Watcher};

/// 防抖窗口上限:持续输出(例如构建日志)不能无限推迟重建。
const MAX_DEBOUNCE: Duration = Duration::from_secs(10);

/// 监听时要忽略的目录组件(索引产物、依赖目录与构建输出都只会自己触发自己)。
const IGNORED_COMPONENTS: [&str; 6] = [
    ".git",
    ".codegraph",
    "target",
    "node_modules",
    "dist",
    "build",
];

/// 这个路径变化是否值得触发重建。
///
/// 忽略 `.git`/`.codegraph`/`target`/`node_modules`/`dist`/`build` 目录,以及以
/// `.tmp` / `~` 结尾的临时文件——否则索引自己原子写 `.codegraph/graph.json.tmp`
/// 会反过来触发看守,形成死循环。
pub(crate) fn is_ignored_watch_path(root: &Path, path: &Path) -> bool {
    let normalized = relative_watch_path(root, path);
    if normalized.is_empty() {
        return false;
    }
    if normalized.ends_with(".tmp") || normalized.ends_with('~') {
        return true;
    }
    normalized
        .split('/')
        .any(|component| IGNORED_COMPONENTS.contains(&component))
}

/// 把事件路径裁成相对 `root` 的形式。
///
/// 只做字面 `strip_prefix` 不够稳:Windows 的 `\\?\` verbatim 前缀、盘符大小写差异
/// 与混合斜杠都会让它失配,退回整条绝对路径后又可能被上层祖先目录里的
/// `build`/`dist`/`target` 误伤。这里先字面裁,失败再按归一化字符串裁;
/// 仍然裁不动(事件来自 root 之外)就返回空串——未知路径按"有关"处理,宁可多重建一次。
fn relative_watch_path(root: &Path, path: &Path) -> String {
    if let Ok(relative) = path.strip_prefix(root) {
        return relative.to_string_lossy().replace('\\', "/");
    }
    let root_text = normalize_for_compare(root);
    let path_text = normalize_for_compare(path);
    match path_text.strip_prefix(&root_text) {
        Some(rest) => rest.trim_start_matches('/').to_string(),
        None => String::new(),
    }
}

/// 比较用的路径形态:去掉 verbatim 前缀、统一 `/`、去尾斜杠,Windows 下忽略大小写。
fn normalize_for_compare(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let text = text
        .strip_prefix("//?/")
        .unwrap_or(text.as_str())
        .to_string();
    let text = text.trim_end_matches('/').to_string();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

/// 一条文件事件里是否有需要理会的变化。
fn event_is_relevant(root: &Path, event: &notify::Event) -> bool {
    // 没有路径的事件(某些平台的重命名/属性事件)按"有关"处理,宁可多重建一次。
    event.paths.is_empty()
        || event
            .paths
            .iter()
            .any(|path| !is_ignored_watch_path(root, path))
}

/// 启动后台看守:源码变了就增量重建并让 MCP server 热换图,失败保留旧图。
///
/// `debounce_secs` 是静默窗口:最后一处改动之后再等这么久才重建,避免一次保存
/// 触发多次索引。原生监听不可用(受限容器没有 inotify 配额等)时打印一条 stderr
/// 警告并退回同间隔轮询,**绝不阻断 `codegraph mcp` 启动**。
pub(crate) fn spawn_watcher(
    root: PathBuf,
    graph_path: PathBuf,
    debounce_secs: u64,
    service: Arc<GraphService>,
    options: IndexOptions,
) {
    // notify 报的是真实路径;先把 root 规范成同一形态,避免 `\\?\` / 盘符大小写失配。
    let root = std::fs::canonicalize(&root).unwrap_or(root);
    std::thread::spawn(move || {
        let debounce = Duration::from_secs(debounce_secs.max(1));
        if !native_watch(&root, &graph_path, debounce, &service, &options) {
            eprintln!(
                "codegraph-mcp: 改用 {}s 轮询看守(原生文件事件不可用)",
                debounce.as_secs()
            );
            poll_watch(&root, &graph_path, debounce, &service, &options);
        }
    });
}

/// 原生文件事件看守;返回 `false` 表示初始化失败(调用方退回轮询)。
fn native_watch(
    root: &Path,
    graph_path: &Path,
    debounce: Duration,
    service: &Arc<GraphService>,
    options: &IndexOptions,
) -> bool {
    let (sender, receiver) = std::sync::mpsc::channel();
    let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event {
            // 接收端消失说明 server 已结束,忽略发送失败。
            let _ = sender.send(event);
        }
    });
    let mut watcher = match watcher {
        Ok(watcher) => watcher,
        Err(error) => {
            eprintln!("codegraph-mcp: 无法创建文件监听: {error}");
            return false;
        }
    };
    if let Err(error) = watcher.watch(root, RecursiveMode::Recursive) {
        eprintln!(
            "codegraph-mcp: 无法监听 {}: {error}",
            crate::display_path(root)
        );
        return false;
    }
    loop {
        // 1. 阻塞等第一条有效事件;忽略索引自身产物与临时文件。
        match receiver.recv() {
            Ok(event) => {
                if !event_is_relevant(root, &event) {
                    continue;
                }
            }
            // 发送端消失(看守/进程结束)。
            Err(_) => return true,
        }
        // 2. 静默防抖:窗口内继续吞事件并顺延截止时刻,但整体封顶。
        let cap = Instant::now() + MAX_DEBOUNCE;
        let mut deadline = (Instant::now() + debounce).min(cap);
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            match receiver.recv_timeout(deadline - now) {
                Ok(event) => {
                    if event_is_relevant(root, &event) {
                        deadline = (Instant::now() + debounce).min(cap);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return true,
            }
        }
        // 3. 窗口到期后再确认真的过期:外部写入又撤销时不该白重建一次。
        rebuild_if_stale(root, graph_path, service, options);
    }
}

/// 降级路径:固定间隔轮询文件时间戳。
fn poll_watch(
    root: &Path,
    graph_path: &Path,
    interval: Duration,
    service: &Arc<GraphService>,
    options: &IndexOptions,
) {
    loop {
        std::thread::sleep(interval);
        rebuild_if_stale(root, graph_path, service, options);
    }
}

/// 源码确实比索引新时重建并热换图;任何失败都只告警,保留旧图继续服务。
fn rebuild_if_stale(
    root: &Path,
    graph_path: &Path,
    service: &Arc<GraphService>,
    options: &IndexOptions,
) {
    let manifest_path = graph_path.with_file_name("manifest.json");
    let stale = IndexManifest::load(&manifest_path)
        .ok()
        .and_then(|manifest| detect_stale(root, options, &manifest).ok());
    let Some(stale) = stale else {
        return;
    };
    if !stale.is_stale() {
        return;
    }
    match crate::run_index(root, graph_path, options, false) {
        Ok(result) => {
            eprintln!(
                "codegraph-mcp: 源码变化,已重建({} 变更 / {} 删除),{} 节点 {} 边",
                stale.changed,
                stale.removed,
                result.graph.node_count(),
                result.graph.edge_count()
            );
            if let Err(error) = service.reload() {
                eprintln!("codegraph-mcp: 重载失败,保留旧图: {error}");
            }
        }
        Err(error) => eprintln!("codegraph-mcp: 重建失败,保留旧图: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignored_watch_paths_skip_git_codegraph_and_target() {
        let root = Path::new("/repo");
        for ignored in [
            "/repo/.git/index",
            "/repo/.codegraph/graph.json.tmp",
            "/repo/target/debug/foo",
            "/repo/node_modules/pkg/index.js",
            "/repo/web/dist/app.js",
            "/repo/build/out.o",
            "/repo/src/lib.rs~",
        ] {
            assert!(
                is_ignored_watch_path(root, Path::new(ignored)),
                "{ignored} 应被忽略"
            );
        }
        for kept in [
            "/repo/src/lib.rs",
            "/repo/crates/a/src/main.rs",
            "/repo/README.md",
        ] {
            assert!(
                !is_ignored_watch_path(root, Path::new(kept)),
                "{kept} 不应被忽略"
            );
        }
        // 反斜杠路径同样归一化(Windows 事件给的是 `\`)。
        assert!(is_ignored_watch_path(
            Path::new("/repo"),
            Path::new("/repo\\target\\debug\\foo")
        ));
    }

    #[test]
    fn watch_path_normalization_survives_verbatim_prefix_and_foreign_roots() {
        // verbatim 前缀 + 反斜杠:与平台无关(Windows 下还有盘符大小写差异)。
        let root = Path::new("C:/dir");
        assert!(is_ignored_watch_path(
            root,
            Path::new("\\\\?\\C:\\dir\\target\\debug\\a.exe")
        ));
        assert!(!is_ignored_watch_path(
            root,
            Path::new("\\\\?\\C:\\dir\\src\\lib.rs")
        ));
        // 同一路径的两种斜杠写法都能裁到相对形式。
        assert!(is_ignored_watch_path(
            root,
            Path::new("C:\\dir\\.git\\index")
        ));
        assert!(!is_ignored_watch_path(root, Path::new("C:/dir/src/lib.rs")));
        // root 之外的路径不能被祖先目录名误伤(否则整棵工作区会被忽略)。
        assert!(!is_ignored_watch_path(
            Path::new("/repo"),
            Path::new("/other/build/x.rs")
        ));
        // root 本身(root 变化事件)不算忽略。
        assert!(!is_ignored_watch_path(root, root));
    }

    /// 起一个已索引的临时工作区,返回 `(目录, 图服务, 索引选项)`。
    fn indexed_workspace() -> (tempfile::TempDir, Arc<GraphService>, IndexOptions) {
        let dir = tempfile::tempdir().expect("临时目录");
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join("src")).expect("创建 src");
        std::fs::write(root.join("src/lib.rs"), "pub fn initial() {}\n").expect("写入初版");
        let graph_path = root.join(".codegraph/graph.json");
        std::fs::create_dir_all(graph_path.parent().expect("目录")).expect("创建 .codegraph");
        let options = IndexOptions::default();
        crate::run_index(&root, &graph_path, &options, true).expect("初版索引");
        let service = Arc::new(GraphService::open(&graph_path).expect("打开图"));
        (dir, service, options)
    }

    #[test]
    fn watcher_debounce_rebuilds_and_reloads_on_source_edit() {
        let (dir, service, options) = indexed_workspace();
        let root = dir.path().to_path_buf();
        let graph_path = root.join(".codegraph/graph.json");
        assert!(
            service
                .graph()
                .is_ok_and(|graph| graph.nodes().any(|node| node.label == "initial")),
            "初版索引应包含 initial"
        );

        spawn_watcher(
            root.clone(),
            graph_path,
            1,
            service.clone(),
            options.clone(),
        );
        // 先等看守线程把 watch 注册进 OS,再改文件:否则首条事件会落在注册之前。
        std::thread::sleep(Duration::from_millis(600));
        let edited = "pub fn initial() {}\n\npub fn newly_watched() {}\n";
        std::fs::write(root.join("src/lib.rs"), edited).expect("追加函数");

        // 原生监听正常时通常 1~2 秒;降级轮询也能在 8 秒内完成。
        let mut reloaded = false;
        for round in 0..80 {
            std::thread::sleep(Duration::from_millis(100));
            if service
                .graph()
                .is_ok_and(|graph| graph.nodes().any(|node| node.label == "newly_watched"))
            {
                reloaded = true;
                break;
            }
            // 首条事件若因注册时序丢失,补一次同内容写入(改 mtime)重试。
            if round == 30 {
                std::fs::write(root.join("src/lib.rs"), edited).expect("重试写入");
            }
        }
        assert!(reloaded, "源码变化后应防抖重建并热换图");
    }
}
