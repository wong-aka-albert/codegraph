//! `codegraph` 命令行入口。
//!
//! 本文件包含:
//! - [`Cli`]/[`Command`] —子命令定义;
//! - [`run`] —索引、导入、查询、终端查看、启动 MCP server;
//! - 终端格式化函数(只在本 crate 打印;核心/MCP 层不打印)。
//!
//! 子命令:
//! - `index <path>`:扫描代码文件、用内置 Rust 解析器抽取符号/调用/导入并落盘
//!   (默认增量:未变文件复用上次分片,`--full` 强制全量);
//! - `import <input>`:导入通用 `{nodes, links}` 图;
//! - `query <text>` / `callers <symbol>` / `callees <symbol>` / `impact <target>`;
//! - `cycles` / `stats` / `status` / `verify`;
//! - `export`:把任一视图导出成 Mermaid / D2 / LikeC4,并同步 Markdown 围栏;
//! - `viz`:开窗口把图显示成关系图(crate / file / symbol 三层);
//! - `mcp`:stdio MCP server(stdout 只写协议帧)。

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use codegraph_core::{
    ARCH_SPEC_FILE, ArchInitOptions, AuditOptions, CallSite, ClusterOptions,
    DEFAULT_IMPACT_RELATIONS, ExtractorRegistry, FilterOptions, Graph, GraphFile, Impact,
    IndexCache, IndexManifest, IndexOptions, IndexResult, QueryOptions, ReflexionOptions,
    SymbolQuery, arch_init_draft, audit, callees, callers, detect_stale, display_path,
    find_arch_spec, impact_many, import_cycles, load_arch_spec, reflexion_view, resolve_target,
    search,
};
use codegraph_mcp::{GraphService, McpServer, Toolset};
use codegraph_rust::RustExtractor;
use codegraph_viz_server::Bridge;

mod export_cmd;

/// codegraph:给 AI coding agent 的确定性代码图服务。
#[derive(Debug, Parser)]
#[command(name = "codegraph", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// 扫描工作区,构建图与索引清单。
    Index {
        /// 工作区根(缺省当前目录)。
        #[arg(default_value = ".")]
        path: PathBuf,
        /// 图输出路径(缺省 `<path>/.codegraph/graph.json`)。
        #[arg(long)]
        out: Option<PathBuf>,
        /// 最多发现的文件数。
        #[arg(long, default_value_t = 20_000)]
        max_files: usize,
        /// 忽略上次的图,全量重建(默认按文件戳增量)。
        #[arg(long)]
        full: bool,
        /// 并行解析线程数;0 = 按 CPU 数自动,1 = 串行。
        #[arg(long, default_value_t = 0)]
        threads: usize,
        /// 额外排除的路径模式(gitignore 语法,可重复),如 `--exclude 'docs/theme/*.js'`。
        #[arg(long = "exclude", value_name = "PATTERN")]
        exclude: Vec<String>,
        /// 保留本该被默认规则剪掉的目录(目录名或相对路径,可重复)。
        #[arg(long = "include", value_name = "DIR")]
        include: Vec<String>,
        /// 不读 `.gitignore`(默认读;`.codegraphignore` 仍然生效)。
        #[arg(long)]
        no_gitignore: bool,
    },
    /// 导入通用 `{nodes, links}` 图(外部分析器产物)。
    Import {
        /// 输入 JSON 文件。
        input: PathBuf,
        /// 输出图文件。
        #[arg(long)]
        out: PathBuf,
        /// 覆盖根路径(缺省用输入里的 root)。
        #[arg(long)]
        root: Option<String>,
    },
    /// 按名字/路径查找符号。
    Query {
        /// 查询串。
        text: String,
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
        /// 最多返回条数。
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// 列出调用者(反向 calls)。
    Callers {
        /// 符号名、节点 ID 或路径。
        symbol: String,
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
        /// 最大深度(1..=4)。
        #[arg(long, default_value_t = 1)]
        depth: usize,
        /// 最多返回条数。
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// 列出被调用者(正向 calls)。
    Callees {
        /// 符号名、节点 ID 或路径。
        symbol: String,
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
        /// 最大深度(1..=4)。
        #[arg(long, default_value_t = 1)]
        depth: usize,
        /// 最多返回条数。
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// 评估改动一个或多个目标的波及面。
    Impact {
        /// 符号名、节点 ID 或文件路径;可以给多个(比如这次改过的几个文件)。
        #[arg(num_args(1..))]
        targets: Vec<String>,
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
        /// 最大深度(1..=4)。
        #[arg(long, default_value_t = 2)]
        depth: usize,
        /// 最多返回条数。
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// 检测文件级循环导入。
    Cycles {
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
        /// 最多返回组数。
        #[arg(long, default_value_t = 20)]
        max: usize,
    },
    /// 打印图统计。
    Stats {
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
    },
    /// 紧凑的仓库地图:按 crate/顶层目录分组,列文件数与最相关符号。
    CodeMap {
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
        /// 近似 token 预算;越大分组/符号越多。
        #[arg(long, default_value_t = 1_200)]
        budget: usize,
    },
    /// 找出导入环(文件级;包级语言按 `contains` 展开)。
    ImportCycles {
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
        /// 最多输出多少个环。
        #[arg(long, default_value_t = 20)]
        max: usize,
    },
    /// 打印索引/图状态。
    Status {
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
    },
    /// 把图里的边拿回源码核对,给出位置精度与身份可解释率。
    Verify {
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
        /// 源码根(缺省用图文件里记录的 root)。
        #[arg(long)]
        root: Option<PathBuf>,
        /// 位置精度低于该值时以失败退出(0..=1)。
        #[arg(long, default_value_t = 0.95)]
        min_precision: f64,
        /// 最多核对多少条边(0 = 全部)。
        #[arg(long, default_value_t = 0)]
        limit: usize,
    },
    /// 启动 MCP stdio server(stdout 只写协议)。
    Mcp {
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
        /// 源码根(缺省从图文件路径推断 `<root>/.codegraph/graph.json`)。
        #[arg(long)]
        root: Option<PathBuf>,
        /// 启动时先跑一次增量索引,保证图是新的。
        #[arg(long)]
        auto_index: bool,
        /// 每隔 N 秒检查源码是否变化,变了就增量重建并热换图。
        #[arg(long, value_name = "SECS")]
        watch: Option<u64>,
        /// 额外排除的路径模式(gitignore 语法,可重复);自动索引与看守都用它。
        #[arg(long = "exclude", value_name = "PATTERN")]
        exclude: Vec<String>,
        /// 保留本该被默认规则剪掉的目录(目录名或相对路径,可重复)。
        #[arg(long = "include", value_name = "DIR")]
        include: Vec<String>,
        /// 不读 `.gitignore`。
        #[arg(long)]
        no_gitignore: bool,
        /// 向模型暴露的工具档位:`core`(默认 9 个高正交工具)或 `full`(全量 19 个)。
        #[arg(long, value_enum, default_value_t = McpToolset::Core)]
        toolset: McpToolset,
    },
    /// 架构治理:`codegraph.arch.toml` 四态校验与草案生成。
    Arch {
        #[command(subcommand)]
        command: ArchCommand,
    },
    /// 把视图导出成 Mermaid / D2 / LikeC4;或同步 Markdown 里的 codegraph 围栏。
    Export(Box<export_cmd::ExportCli>),
    /// 启动只读本地 Bridge 并打开 Web 工作台。
    Viz {
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
        /// 监听 127.0.0.1 的端口；0 = 自动选择空闲端口。
        #[arg(long, default_value_t = 0)]
        port: u16,
        /// 不自动打开浏览器。
        #[arg(long)]
        no_open: bool,
        /// 只读托管指定前端构建目录（默认尝试 <root>/web/dist）。
        #[arg(long, value_name = "DIR")]
        dev_ui: Option<PathBuf>,
    },
}

/// `codegraph mcp --toolset` 的档位。
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum McpToolset {
    /// 9 个高频正交工具(推荐默认,压缩首轮 Schema 上下文)。
    Core,
    /// 全量 19 个工具。
    Full,
}

impl From<McpToolset> for Toolset {
    fn from(value: McpToolset) -> Self {
        match value {
            McpToolset::Core => Toolset::Core,
            McpToolset::Full => Toolset::Full,
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("codegraph: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    match Cli::parse().command {
        Command::Index {
            path,
            out,
            max_files,
            full,
            threads,
            exclude,
            include,
            no_gitignore,
        } => index(
            &path,
            out,
            max_files,
            full,
            threads,
            &ScanOptions {
                exclude,
                include,
                no_gitignore,
            },
        ),
        Command::Import { input, out, root } => import(&input, &out, root.as_deref()),
        Command::Query { text, graph, limit } => query(&graph, &text, limit),
        Command::Callers {
            symbol,
            graph,
            depth,
            limit,
        } => walk(&graph, &symbol, depth, limit, true),
        Command::Callees {
            symbol,
            graph,
            depth,
            limit,
        } => walk(&graph, &symbol, depth, limit, false),
        Command::Impact {
            targets,
            graph,
            depth,
            limit,
        } => impact_cmd(&graph, &targets, depth, limit),
        Command::Cycles { graph, max } => cycles(&graph, max),
        Command::Stats { graph } => stats(&graph),
        Command::CodeMap { graph, budget } => code_map_cmd(&graph, budget),
        Command::ImportCycles { graph, max } => import_cycles_cmd(&graph, max),
        Command::Status { graph } => status(&graph),
        Command::Verify {
            graph,
            root,
            min_precision,
            limit,
        } => verify(&graph, root, min_precision, limit),
        Command::Mcp {
            graph,
            root,
            auto_index,
            watch,
            exclude,
            include,
            no_gitignore,
            toolset,
        } => mcp(
            &graph,
            root,
            auto_index,
            watch,
            ScanOptions {
                exclude,
                include,
                no_gitignore,
            },
            toolset.into(),
        ),
        Command::Viz {
            graph,
            port,
            no_open,
            dev_ui,
        } => viz(&graph, port, no_open, dev_ui),
        Command::Arch { command } => arch(command),
        Command::Export(args) => export_cmd::run(args.into_args()),
    }
}

/// `arch` 子命令。
#[derive(Debug, Subcommand)]
enum ArchCommand {
    /// 校验架构规则:存在 Divergent(或开启 --fail-on-unmapped 且有未归档文件)时返回非 0。
    Check {
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
        /// 规则文件(缺省在工作区根查找 codegraph.arch.toml)。
        #[arg(long, value_name = "FILE")]
        config: Option<PathBuf>,
        /// 存在未归档文件时也失败(CI 收紧口径)。
        #[arg(long)]
        fail_on_unmapped: bool,
        /// 输出完整 JSON(含证据与模块明细)。
        #[arg(long)]
        json: bool,
    },
    /// 基于当前依赖图生成 codegraph.arch.toml 草案(确定性,不覆盖已有文件)。
    Init {
        /// 图文件。
        #[arg(long, default_value = ".codegraph/graph.json")]
        graph: PathBuf,
        /// 输出文件。
        #[arg(long, default_value = "codegraph.arch.toml")]
        out: PathBuf,
        /// 聚类分辨率 γ(0.4..=2.5)。
        #[arg(long, default_value_t = 1.0)]
        resolution: f64,
        /// 最小域文件数。
        #[arg(long, default_value_t = 2)]
        min_cluster_size: usize,
        /// 最多生成多少个模块。
        #[arg(long, default_value_t = 40)]
        max_modules: usize,
        /// 最多生成多少条 [[allow]]。
        #[arg(long, default_value_t = 400)]
        max_rules: usize,
        /// 覆盖已存在的文件。
        #[arg(long)]
        force: bool,
        /// 打印到 stdout,不写文件。
        #[arg(long)]
        stdout: bool,
    },
    /// 把规则文件解析成 ArchSpec JSON(离线 WASM 工作台用 `?archspec=` 加载)。
    Spec {
        /// 规则文件(缺省在工作区根查找 codegraph.arch.toml)。
        #[arg(long, value_name = "FILE")]
        config: Option<PathBuf>,
        /// 查找规则文件的工作区根。
        #[arg(long, default_value = ".")]
        root: PathBuf,
        /// 输出文件(缺省打印到 stdout)。
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

/// 解析规则文件并输出 ArchSpec JSON。
///
/// TOML 只在宿主层解析;离线 WASM 工作台拿这份 JSON 调 `VizEngine::reflexion`。
fn arch_spec(
    config: &Option<PathBuf>,
    root: &std::path::Path,
    out: Option<&std::path::Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    let path = match config {
        Some(path) => path.clone(),
        None => find_arch_spec(root).ok_or_else(|| {
            format!(
                "没找到 {ARCH_SPEC_FILE}(在 {} 下);用 --config <file> 指定",
                display_path(root)
            )
        })?,
    };
    let spec = load_arch_spec(&path)?;
    // `ArchSpec` 只实现 Deserialize(输入型),这里按 WASM 绑定需要的字段显式序列化。
    let modules: Vec<serde_json::Value> = spec
        .modules
        .iter()
        .map(|module| {
            serde_json::json!({
                "id": module.id,
                "label": module.label,
                "include": module.include,
                "exclude": module.exclude,
            })
        })
        .collect();
    let rules = |rules: &[codegraph_core::ArchRule]| -> Vec<serde_json::Value> {
        rules
            .iter()
            .map(|rule| {
                serde_json::json!({
                    "from": rule.from,
                    "to": rule.to,
                    "relations": rule.relations,
                    "reason": rule.reason,
                })
            })
            .collect()
    };
    let json = serde_json::to_string_pretty(&serde_json::json!({
        "version": spec.version,
        "mode": if matches!(spec.mode, codegraph_core::ArchMode::Denylist) { "denylist" } else { "allowlist" },
        "modules": modules,
        "allow": rules(&spec.allow),
        "forbid": rules(&spec.forbid),
    }))?;
    match out {
        Some(path) => {
            std::fs::write(path, json.as_bytes())?;
            println!(
                "已写出 ArchSpec JSON → {}({} 模块 / {} allow / {} forbid)",
                display_path(path),
                spec.modules.len(),
                spec.allow.len(),
                spec.forbid.len()
            );
        }
        None => println!("{json}"),
    }
    Ok(())
}

/// `codegraph arch` 入口。
fn arch(command: ArchCommand) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        ArchCommand::Check {
            graph,
            config,
            fail_on_unmapped,
            json,
        } => arch_check(&graph, config.as_deref(), fail_on_unmapped, json),
        ArchCommand::Spec { config, root, out } => arch_spec(&config, &root, out.as_deref()),
        ArchCommand::Init {
            graph,
            out,
            resolution,
            min_cluster_size,
            max_modules,
            max_rules,
            force,
            stdout,
        } => arch_init(
            &graph,
            &out,
            ArchInitOptions {
                cluster: ClusterOptions {
                    filters: FilterOptions {
                        hide_tests: true,
                        ..FilterOptions::default()
                    },
                    resolution,
                    min_cluster_size,
                    ..ClusterOptions::default()
                },
                max_modules,
                max_rules,
            },
            force,
            stdout,
        ),
    }
}

/// 四态校验;违规时以 `Err` 结束进程(CI 红线)。
fn arch_check(
    graph_path: &std::path::Path,
    config: Option<&std::path::Path>,
    fail_on_unmapped: bool,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let graph = GraphFile::load(graph_path)?.to_graph()?;
    let config_path = match config {
        Some(path) => path.to_path_buf(),
        None => find_arch_spec(std::path::Path::new(".")).ok_or_else(|| {
            format!("当前目录没有 {ARCH_SPEC_FILE};先运行 `codegraph arch init` 生成草案")
        })?,
    };
    let spec = load_arch_spec(&config_path)?;
    let view = reflexion_view(&graph, &spec, &ReflexionOptions::default());
    if json {
        println!("{}", serde_json::to_string_pretty(&view)?);
    } else {
        println!(
            "架构反射 {} ({}): 模块 {} · 文件 {} · 一致 {} · 违规 {} · 缺失 {} · 未归档 {}",
            display_path(&config_path),
            match spec.mode {
                codegraph_core::ArchMode::Allowlist => "allowlist",
                codegraph_core::ArchMode::Denylist => "denylist",
            },
            view.summary.module_count,
            view.summary.file_count,
            view.summary.convergent_count,
            view.summary.divergent_count,
            view.summary.absent_count,
            view.summary.unmapped_files,
        );
        for edge in view
            .edges
            .iter()
            .filter(|edge| edge.state == codegraph_core::ReflexionState::Divergent)
        {
            println!(
                "  ✗ {} → {}  [{}]  {} 条引用",
                edge.src,
                edge.dst,
                edge.reason.as_deref().unwrap_or("违规"),
                edge.ref_count
            );
            for sample in edge.sample_callsites.iter().take(3) {
                println!(
                    "      {}:{}  [{}]",
                    sample.file.as_deref().unwrap_or("?"),
                    sample.line,
                    sample.relation.as_str()
                );
            }
        }
        for rule in &view.absent_rules {
            println!("  ! 缺失规则 {} → {}(代码里没有这条边)", rule.from, rule.to);
        }
        for file in view.unmapped_files.iter().take(10) {
            println!("  ! 未归档 {}  ({})", file.file, file.group);
        }
        for warning in &view.warnings {
            println!("  · {warning}");
        }
    }
    if view.summary.divergent_count > 0 {
        return Err(format!(
            "架构违规:{} 条 Divergent 跨模块依赖(见上文明细)",
            view.summary.divergent_count
        )
        .into());
    }
    if fail_on_unmapped && view.summary.unmapped_files > 0 {
        return Err(format!(
            "{} 个文件未归档到任何 [[modules]]",
            view.summary.unmapped_files
        )
        .into());
    }
    Ok(())
}

/// 生成草案;默认不覆盖已有规则文件。
fn arch_init(
    graph_path: &std::path::Path,
    out: &std::path::Path,
    options: ArchInitOptions,
    force: bool,
    stdout: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let graph = GraphFile::load(graph_path)?.to_graph()?;
    let draft = arch_init_draft(&graph, &options);
    if stdout {
        println!("{draft}");
        return Ok(());
    }
    if out.exists() && !force {
        return Err(format!("{} 已存在;确认要覆盖时加 --force", display_path(out)).into());
    }
    let temporary = out.with_extension("toml.tmp");
    std::fs::write(&temporary, draft.as_bytes())?;
    std::fs::rename(&temporary, out)?;
    println!(
        "已生成 {}({} 行,{} 个模块);下一步: `codegraph arch check`",
        display_path(out),
        draft.lines().count(),
        draft.matches("[[modules]]").count()
    );
    Ok(())
}

/// 打开只读本地 Web 工作台。
fn viz(
    graph: &std::path::Path,
    port: u16,
    no_open: bool,
    dev_ui: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let server = Bridge::open(graph, dev_ui)?.spawn(port)?;
    let url = server.url();
    println!("codegraph 工作台: {url}（仅监听 127.0.0.1，只读）");
    if !no_open {
        open_browser(&url)?;
    }
    server.wait()?;
    Ok(())
}

fn open_browser(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("rundll32");
        command.args(["url.dll,FileProtocolHandler", url]);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg(url);
        command
    };
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(url);
        command
    };
    command.spawn().map(|_| ())
}

/// 用户可配的扫描开关:`index` 与 `mcp --auto-index/--watch` 共用同一份。
///
/// 分出来的理由:MCP 侧也会跑索引(启动时一次 + 看守里多次),两条路径必须用
/// **同一份**排除配置,否则 CLI 建出来的图和 MCP 重建出来的图会不一样。
#[derive(Debug, Clone, Default)]
struct ScanOptions {
    exclude: Vec<String>,
    include: Vec<String>,
    no_gitignore: bool,
}

impl ScanOptions {
    /// 作用到索引选项上。
    fn apply(&self, options: &mut IndexOptions) {
        options.exclude_patterns = self.exclude.clone();
        options.include_dirs = self.include.clone();
        if self.no_gitignore {
            options.respect_gitignore = false;
        }
    }
}

fn index(
    path: &std::path::Path,
    out: Option<PathBuf>,
    max_files: usize,
    full: bool,
    threads: usize,
    scan: &ScanOptions,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut options = IndexOptions {
        max_files,
        threads,
        ..Default::default()
    };
    scan.apply(&mut options);
    let out = out.unwrap_or_else(|| path.join(".codegraph").join("graph.json"));
    // 默认增量:复用上次图文件里未变文件的分片;`--full` 强制全量重建。
    let result = run_index(path, &out, &options, full)?;

    let stats = result.manifest.stats;
    println!(
        "索引完成: {} 文件(重解析 {}, 复用 {}, 删除 {}, 失败 {}), {} 节点, {} 边 -> {}",
        stats.files,
        stats.parsed,
        stats.reused,
        stats.removed,
        stats.failed,
        result.graph.node_count(),
        result.graph.edge_count(),
        display_path(&out)
    );
    println!(
        "链接: {} 条 INFERRED 边,丢弃 {} 条多义引用 / {} 条无候选引用",
        result.manifest.link.resolved, result.manifest.link.ambiguous, result.manifest.link.missing
    );
    if !result.manifest.pruned_dirs.is_empty() {
        let shown: Vec<&str> = result
            .manifest
            .pruned_dirs
            .iter()
            .take(8)
            .map(String::as_str)
            .collect();
        let more = result
            .manifest
            .pruned_dirs
            .len()
            .saturating_sub(shown.len());
        println!(
            "跳过目录: {}{}(去掉这些目录的原因见 status.pruned_dirs;要保留用 --include)",
            shown.join(", "),
            if more > 0 {
                format!(" … 等 {} 个", result.manifest.pruned_dirs.len())
            } else {
                String::new()
            }
        );
    }
    for warning in &result.manifest.warnings {
        eprintln!("warning: {warning}");
    }
    Ok(())
}

/// 宿主注册解析器的地方:语言 provider 由这里注入 core,核心不认具体语法。
fn registry() -> ExtractorRegistry {
    let mut registry = ExtractorRegistry::new();
    registry.register(Box::new(RustExtractor::new()));
    for extractor in codegraph_langs::extractors() {
        registry.register(extractor);
    }
    registry
}

/// `verify`:边的位置与身份核对。
fn verify(
    graph_path: &std::path::Path,
    root: Option<PathBuf>,
    min_precision: f64,
    limit: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let file = GraphFile::load(graph_path)?;
    let graph = file.to_graph()?;
    let root = root.unwrap_or_else(|| PathBuf::from(&file.root));
    if file.root.is_empty() && root.as_os_str().is_empty() {
        return Err("图文件没有记录 root,请用 --root 指定源码根".into());
    }
    let options = AuditOptions {
        max_edges: limit,
        ..Default::default()
    };
    let report = audit(&graph, &root, &options);

    println!("审计: {} 条边(根 {})", report.checked, display_path(&root));
    println!(
        "位置精度: {:.1}% ({}/{})",
        report.location_precision() * 100.0,
        report.located,
        report.checked
    );
    println!(
        "身份可解释: {:.1}% ({}/{})",
        report.explained_ratio() * 100.0,
        report.explained,
        report.checked
    );
    let relations: Vec<String> = report
        .by_relation
        .iter()
        .map(|(relation, counts)| format!("{relation} {}/{}", counts.located, counts.checked))
        .collect();
    if !relations.is_empty() {
        println!("按关系: {}", relations.join(", "));
    }
    let evidence: Vec<String> = report
        .by_evidence
        .iter()
        .map(|(kind, count)| format!("{kind} {count}"))
        .collect();
    if !evidence.is_empty() {
        println!("证据: {}", evidence.join(", "));
    }
    if !report.unreadable.is_empty() {
        eprintln!(
            "warning: {} 个文件读不到,相关边未核对: {}",
            report.unreadable.len(),
            report.unreadable.join(", ")
        );
    }
    for issue in &report.issues {
        eprintln!(
            "issue: [{}] {} -> {} ({})",
            issue.relation.as_str(),
            issue.src,
            issue.dst,
            issue.reason
        );
    }
    if report.location_precision() < min_precision {
        return Err(format!(
            "位置精度 {:.1}% 低于阈值 {:.1}%",
            report.location_precision() * 100.0,
            min_precision * 100.0
        )
        .into());
    }
    Ok(())
}

fn import(
    input: &std::path::Path,
    out: &std::path::Path,
    root: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(input)?;
    let value: serde_json::Value = serde_json::from_str(&text)?;
    let mut file = GraphFile::import_node_link(&value)?;
    if let Some(root) = root {
        file.root = root.to_string();
    }
    file.save_atomic(out)?;
    println!(
        "导入完成: {} 节点, {} 边 -> {}",
        file.nodes.len(),
        file.edges.len(),
        display_path(out)
    );
    for warning in &file.warnings {
        eprintln!("warning: {warning}");
    }
    Ok(())
}

fn query(
    graph_path: &std::path::Path,
    text: &str,
    limit: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let graph = load_graph(graph_path)?;
    let hits = search(
        &graph,
        &SymbolQuery {
            text: text.to_string(),
            kind: None,
            limit,
        },
    );
    if hits.is_empty() {
        println!("没有匹配的符号");
        return Ok(());
    }
    print_hits(&hits);
    Ok(())
}

fn walk(
    graph_path: &std::path::Path,
    symbol: &str,
    depth: usize,
    limit: usize,
    reverse: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let graph = load_graph(graph_path)?;
    let target = resolve(&graph, symbol)?;
    let options = QueryOptions {
        depth,
        limit,
        ..Default::default()
    };
    let sites = if reverse {
        callers(&graph, &target, &options)
    } else {
        callees(&graph, &target, &options)
    };
    print_sites(&sites, limit);
    Ok(())
}

fn impact_cmd(
    graph_path: &std::path::Path,
    targets: &[String],
    depth: usize,
    limit: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let graph = load_graph(graph_path)?;
    let mut nodes = Vec::with_capacity(targets.len());
    for target in targets {
        nodes.push(resolve(&graph, target)?);
    }
    let result = impact_many(
        &graph,
        &nodes,
        DEFAULT_IMPACT_RELATIONS,
        &QueryOptions {
            depth,
            limit,
            ..Default::default()
        },
    );
    print_impact(&result, limit);
    Ok(())
}

fn cycles(graph_path: &std::path::Path, max: usize) -> Result<(), Box<dyn std::error::Error>> {
    let graph = load_graph(graph_path)?;
    let cycles = import_cycles(&graph, max);
    if cycles.is_empty() {
        println!("没有检测到文件级循环导入");
        return Ok(());
    }
    for cycle in cycles {
        println!("- {}", cycle.files.join(" , "));
    }
    Ok(())
}

fn stats(graph_path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let graph = load_graph(graph_path)?;
    println!("{}", serde_json::to_string_pretty(&graph.stats())?);
    Ok(())
}

fn code_map_cmd(
    graph_path: &std::path::Path,
    budget: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let graph = load_graph(graph_path)?;
    let map = codegraph_core::query::code_map(&graph, budget);
    println!("{}", map.render());
    Ok(())
}

fn import_cycles_cmd(
    graph_path: &std::path::Path,
    max: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let graph = load_graph(graph_path)?;
    let cycles = codegraph_core::query::import_cycles(&graph, max);
    if cycles.is_empty() {
        println!("(没有导入环)");
        return Ok(());
    }
    for cycle in &cycles {
        println!("环({} 个文件):", cycle.files.len());
        for file in &cycle.files {
            println!("  {file}");
        }
    }
    Ok(())
}

fn status(graph_path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let service = GraphService::open(graph_path)?;
    println!("{}", serde_json::to_string_pretty(&service.status())?);
    Ok(())
}

fn mcp(
    graph_path: &std::path::Path,
    root: Option<PathBuf>,
    auto_index: bool,
    watch: Option<u64>,
    scan: ScanOptions,
    toolset: Toolset,
) -> Result<(), Box<dyn std::error::Error>> {
    let root = root.or_else(|| infer_root(graph_path));
    let mut options = IndexOptions::default();
    scan.apply(&mut options);

    if let Some(root) = &root
        && auto_index
    {
        match run_index(root, graph_path, &options, false) {
            Ok(result) => eprintln!(
                "codegraph-mcp: 已增量索引 {} 文件(重解析 {})",
                result.manifest.stats.files, result.manifest.stats.parsed
            ),
            Err(error) => eprintln!("codegraph-mcp: 索引失败,继续用现有图: {error}"),
        }
    }

    let service = Arc::new(GraphService::open(graph_path)?);
    eprintln!(
        "codegraph-mcp: graph={} state={:?} stale={:?} toolset={:?}",
        display_path(graph_path),
        service.status().index.state,
        service
            .status()
            .index
            .stale
            .map(|stale| stale.changed + stale.removed),
        toolset
    );

    if let (Some(root), Some(interval)) = (root, watch) {
        spawn_watcher(
            root,
            graph_path.to_path_buf(),
            interval,
            service.clone(),
            options.clone(),
        );
    }

    McpServer::with_toolset(service, toolset).run_stdio()?;
    Ok(())
}

/// 从图文件路径推断源码根:认 `<root>/.codegraph/graph.json`,否则用父目录。
fn infer_root(graph_path: &std::path::Path) -> Option<PathBuf> {
    let parent = graph_path.parent()?;
    if parent.file_name().is_some_and(|name| name == ".codegraph") {
        let root = parent.parent().unwrap_or(std::path::Path::new(""));
        return Some(if root.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            root.to_path_buf()
        });
    }
    Some(if parent.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        parent.to_path_buf()
    })
}

/// 后台看守:源码变了就增量重建并让 server 热换图;失败保留旧图。
fn spawn_watcher(
    root: PathBuf,
    graph_path: PathBuf,
    seconds: u64,
    service: Arc<GraphService>,
    options: IndexOptions,
) {
    std::thread::spawn(move || {
        let interval = std::time::Duration::from_secs(seconds.max(1));
        loop {
            std::thread::sleep(interval);
            let manifest_path = graph_path.with_file_name("manifest.json");
            let stale = IndexManifest::load(&manifest_path)
                .ok()
                .and_then(|manifest| detect_stale(&root, &options, &manifest).ok());
            let Some(stale) = stale else {
                continue;
            };
            if !stale.is_stale() {
                continue;
            }
            match run_index(&root, &graph_path, &options, false) {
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
    });
}

/// 真正干活的部分:增量构建 + 原子落盘;不打印(调用方决定怎么汇报)。
fn run_index(
    root: &std::path::Path,
    out: &std::path::Path,
    options: &IndexOptions,
    full: bool,
) -> Result<IndexResult, Box<dyn std::error::Error>> {
    let registry = registry();
    let manifest_path = out.with_file_name("manifest.json");
    let cache = if full {
        IndexCache::default()
    } else {
        IndexCache::load(out, &manifest_path)
    };
    // 统一入口:契约/制品提取器由 codegraph-artifacts 注册(CLI 与 MCP 共用)。
    let result = codegraph_artifacts::build_index_cached(root, options, &registry, &cache)?;
    let display = display_path(&std::fs::canonicalize(root)?);
    GraphFile::from_parts(&result.graph, &display, result.unresolved.clone()).save_atomic(out)?;
    result.manifest.save_atomic(&manifest_path)?;
    Ok(result)
}

fn load_graph(path: &std::path::Path) -> Result<Graph, Box<dyn std::error::Error>> {
    let file = GraphFile::load(path)?;
    Ok(file.to_graph()?)
}

fn resolve(graph: &Graph, value: &str) -> Result<String, Box<dyn std::error::Error>> {
    resolve_target(graph, value).map_err(|error| Box::new(error) as Box<dyn std::error::Error>)
}

fn print_hits(hits: &[codegraph_core::SymbolHit]) {
    for hit in hits {
        let signature = hit.signature.as_deref().unwrap_or("");
        println!(
            "{:>4}  {:<10} {:<32} {}:{}  {}",
            hit.score,
            hit.kind.as_str(),
            hit.label,
            hit.file,
            hit.line,
            signature
        );
    }
}

fn print_sites(sites: &[CallSite], limit: usize) {
    if sites.is_empty() {
        println!("(没有匹配的调用点)");
        return;
    }
    for site in sites {
        let call = match (&site.call_file, site.call_line) {
            (Some(file), line) if line > 0 => format!("{file}:{line}"),
            (Some(file), _) => file.clone(),
            (None, _) => "?".into(),
        };
        println!(
            "{:<28} {}:{}  (call {}, depth {}, {})",
            site.label,
            site.node_file,
            site.node_line,
            call,
            site.depth,
            site.relation.as_str()
        );
    }
    // 被 limit 截断时必须说清楚,否则"只有 30 个调用点"就是假结论。
    if sites.len() >= limit {
        println!("(已到上限 {limit} 条,可能还有更多;加大 --limit 再看)");
    }
}

fn print_impact(result: &Impact, limit: usize) {
    if result.targets.len() > 1 {
        println!("targets ({}):", result.targets.len());
        for target in &result.targets {
            println!("  {target}");
        }
    } else {
        println!("target: {}", result.target);
    }
    if result.files.is_empty() {
        println!("(没有受影响文件)");
        return;
    }
    println!("受影响文件 ({}):", result.files.len());
    for file in &result.files {
        println!("  {} ({} sites)", file.file, file.sites);
    }
    print_sites(&result.sites, limit);
    if result.truncated {
        println!("(结果已截断;缩小范围或降低 depth)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_index_registers_contract_and_data_artifacts() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::create_dir_all(dir.path().join("proto")).expect("创建目录");
        std::fs::write(
            dir.path().join("proto/routes.proto"),
            "package demo;\nservice Api {\n  rpc Ping (Req) returns (Resp);\n}\n",
        )
        .expect("写入 proto");
        std::fs::create_dir_all(dir.path().join("db")).expect("创建目录");
        std::fs::write(
            dir.path().join("db/init.sql"),
            "CREATE TABLE users (id BIGINT PRIMARY KEY, org_id BIGINT);\n",
        )
        .expect("写入 sql");
        let out = dir.path().join(".codegraph/graph.json");
        std::fs::create_dir_all(out.parent().expect("父目录")).expect("创建输出目录");
        let result = run_index(dir.path(), &out, &IndexOptions::default(), false).expect("索引");
        assert!(
            result.manifest.extractor.contains("artifact:contracts")
                && result.manifest.extractor.contains("artifact:data"),
            "增量口径必须登记契约与数据提取器: {}",
            result.manifest.extractor
        );
        assert!(
            result.graph.node("table:users").is_some(),
            "CLI 索引应产出 SQL 表定义"
        );
        assert!(
            result.graph.node("endpoint:rpc:demo.Api/Ping").is_some(),
            "CLI 索引应产出 proto 端点"
        );
        // 落盘后重新加载也必须能看到契约节点(宿主查询走的是同一条路)。
        let graph = load_graph(&out).expect("加载图");
        assert!(graph.node("endpoint:rpc:demo.Api/Ping").is_some());
    }
}
