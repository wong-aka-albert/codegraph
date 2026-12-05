//! 用 Bevy 把 codegraph 的图显示成一个可缩放、可拖动的窗口。
//!
//! 三层视图:
//! - [`Level::Crate`](默认):节点 = crate,边 = crate 之间的导入条数。看领域之间怎么依赖。
//! - [`Level::File`]:节点 = 文件,边 = 文件之间的导入。看某个 crate 内部怎么连。
//! - [`Level::Symbol`]:节点 = 函数/方法/类型,边 = calls/references。看具体谁调谁。
//!
//! 布局用力导向:互相导入的节点被拉近,连接多的更大。没有导入关系的文件不进文件级视图。
//!
//! 由 `codegraph viz` 子命令调用,见 [`run`]。
//!
//! 交互:鼠标悬停预览,左键锁定,WASD/方向键平移,Q/E 缩放,R 复位。

#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use bevy::input::mouse::MouseWheel;
use bevy::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::window::PrimaryWindow;
use serde::Deserialize;

/// 窗口逻辑尺寸,用来算初始缩放。
const WINDOW_SIZE: Vec2 = Vec2::new(1600.0, 1000.0);
/// 力导向迭代次数。
const ITERATIONS: usize = 420;
/// crate 少到这个数就直接摆成一圈:力导向在个位数节点上容易甩出离群点。
const SMALL_CRATE_COUNT: usize = 12;
/// 少于此值就不用分位裁包围盒(见 `quantile_bounds`)。
const QUANTILE_MIN_POINTS: usize = 60;
/// 跨 crate 边少于这么多条时才淡着画出来,否则是大仓里的毛球。
const CROSS_EDGE_VISIBLE_MAX: usize = 400;
/// 同文件符号之间的弱吸引权重:只用来把孤立小岛拉回自己文件的簇,不画。
const SAME_FILE_WEIGHT: f32 = 0.10;
/// 底部 HUD 占掉的逻辑像素高度,初始视角要避开它。
const HUD_RESERVED: f32 = 70.0;

// ---------------------------------------------------------------- 入口

/// 图里画哪一层。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Level {
    /// crate 之间怎么依赖。
    #[default]
    Crate,
    /// 文件之间怎么连。
    File,
    /// 符号之间谁调谁。
    Symbol,
}

impl Level {
    /// 命令行里的写法。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "crate" => Some(Self::Crate),
            "file" => Some(Self::File),
            "symbol" | "sym" => Some(Self::Symbol),
            _ => None,
        }
    }
}

/// 一次可视化的输入。
#[derive(Clone, Debug)]
pub struct VizOptions {
    /// 图文件路径。
    pub graph: PathBuf,
    /// 画哪一层。
    pub level: Level,
    /// 截到这张图就退出(调试用)。
    pub snapshot: Option<PathBuf>,
}

#[derive(Resource, Clone)]
struct Args {
    level: Level,
    /// 桌面端截图用;wasm 侧没有截图,所以这个字段不会被读。
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    snapshot: Option<PathBuf>,
}

#[derive(Resource)]
struct LoadedGraph(RawGraph);

/// 当前正在看的层级:窗口里按 `1/2/3` 直接切,不用重启。
#[derive(Resource, Clone, Copy)]
struct CurrentLevel(Level);

/// 打开窗口显示一张图。窗口由用户关闭后返回;给了 `snapshot` 就截完图自己退出。
///
/// 图文件先在这里读进来:读不到或解析失败就直接报错,不用等窗口起来才发现。
pub fn run(options: VizOptions) -> Result<(), String> {
    let text = std::fs::read_to_string(&options.graph)
        .map_err(|error| format!("读不到图 {}: {error}", options.graph.display()))?;
    run_json(&text, options.level, options.snapshot)
}

/// 同样开窗口,但图已经从别处拿到(内存里的 JSON 文本)。
///
/// wasm 侧没有文件系统,入口从这里进:调用方负责把图读成字符串。
pub fn run_json(graph_json: &str, level: Level, snapshot: Option<PathBuf>) -> Result<(), String> {
    let raw: RawGraph =
        serde_json::from_str(graph_json).map_err(|error| format!("图文件解析失败: {error}"))?;
    let mut app = App::new();
    app.insert_resource(Args { level, snapshot })
        .insert_resource(LoadedGraph(raw))
        .insert_resource(CurrentLevel(level))
        .insert_resource(Hover::default())
        .insert_resource(Selection::default())
        .insert_resource(Drag::default())
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "codegraph · 关系图".into(),
                // 别铺满:1600x1000 在 1080p 上会顶到任务栏,底部的 HUD 正好被遮住。
                resolution: (1280_u32, 800_u32).into(),
                // 浏览器里必须让 canvas 跟着窗口走,否则固定 1280x800 贴在左上角。
                // 桌面端这一项会被忽略。
                fit_canvas_to_parent: true,
                ..default()
            }),
            ..default()
        }))
        .add_systems(Startup, setup_world)
        .add_systems(
            Update,
            (
                switch_level,
                pan_zoom,
                wheel_zoom,
                update_hover,
                handle_pointer,
                update_detail,
                update_labels,
                draw_graph,
            ),
        );
    #[cfg(not(target_arch = "wasm32"))]
    app.add_systems(Update, snapshot_after_warmup);
    let exit = app.run();
    match exit {
        AppExit::Success => Ok(()),
        other => Err(format!("窗口异常退出: {other:?}")),
    }
}

/// 鼠标当前指到的节点。
#[derive(Resource, Default)]
struct Hover {
    node: Option<usize>,
}

/// 左键锁定的节点。
#[derive(Resource, Default)]
struct Selection {
    node: Option<usize>,
}

/// 左键拖动的状态:拖节点还是拖整张图。
#[derive(Resource, Default)]
struct Drag {
    node: Option<usize>,
    panning: bool,
    /// 按下时节点相对光标的偏移,拖动时保持不跳。
    grab: Vec2,
    last_cursor: Vec2,
}

/// 底部 HUD 那一行文本。
#[derive(Component)]
struct HudLabel;

/// 底部显示节点信息的文本。
#[derive(Component)]
struct DetailLabel;

/// 标签池里的一格:每帧挑不重叠的节点名字填进来。
#[derive(Component)]
struct LabelSlot;

/// 标签池大小:够覆盖一屏能看清的节点。
const LABEL_SLOTS: usize = 170;
/// 标签字号(屏幕像素,不随缩放变)。
const LABEL_SIZE: f32 = 12.5;

// ---------------------------------------------------------------- 数据

#[derive(Deserialize)]
struct RawGraph {
    nodes: Vec<RawNode>,
    edges: Vec<RawEdge>,
}

#[derive(Deserialize)]
struct RawNode {
    id: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    file: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    line: u32,
}

#[derive(Deserialize)]
struct RawEdge {
    src: String,
    dst: String,
    #[serde(default)]
    relation: String,
}

/// 画面上一个可点的圆点。
struct VizNode {
    /// 图上的短标签。
    label: String,
    /// 底部信息栏里的说明。
    detail: String,
    pos: Vec2,
    radius: f32,
    color: Color,
    /// 悬停命中范围,比半径大一点。
    hit: f32,
}

/// 一条线;`alpha == 0` 表示只参与布局、不画出来。
struct VizEdge {
    a: usize,
    b: usize,
    alpha: f32,
}

#[derive(Resource)]
struct Scene {
    nodes: Vec<VizNode>,
    edges: Vec<VizEdge>,
    bounds: Rect,
    title: String,
}

fn crate_of(file: &str) -> String {
    let parts: Vec<&str> = file.split('/').collect();
    match parts.first() {
        // workspace 成员的两种布局:`crates/<name>/` 与 `plugins/<name>/`,
        // 名字都在第二段上。
        Some(&"crates") if parts.len() > 1 => parts[1].to_string(),
        Some(&"plugins") if parts.len() > 1 => parts[1].to_string(),
        // 其余一律按顶层目录分组(`web/`、`deploy/`、`scripts/`…)。这样
        // "web 与后端一条边都没有"这种事实才看得见,而不是被塞进一个 `(root)` 桶
        // 里、又被 plugins 的边盖住。
        Some(first) if parts.len() > 1 => (*first).to_string(),
        _ => "(root)".to_string(),
    }
}

/// 默认内置字体没有中文,直接用系统字体。
#[cfg(not(target_arch = "wasm32"))]
fn load_cjk_font(fonts: &mut Assets<Font>) -> Handle<Font> {
    const CANDIDATES: [&str; 4] = [
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\Deng.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
    ];
    for path in CANDIDATES {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        println!("使用字体: {path}");
        return fonts.add(Font::from_bytes(bytes));
    }
    eprintln!("没找到可用的中文字体,回退内置字体");
    Handle::default()
}

/// wasm 侧读不到系统字体目录,改用构建时内嵌的一份子集(529 个汉字,128 KB)。
#[cfg(target_arch = "wasm32")]
fn load_cjk_font(fonts: &mut Assets<Font>) -> Handle<Font> {
    const EMBEDDED: &[u8] = include_bytes!("../assets/cjk.ttf");
    fonts.add(Font::from_bytes(EMBEDDED.to_vec()))
}

fn crate_color(index: usize) -> Color {
    Color::hsl((index as f32 * 137.508) % 360.0, 0.62, 0.64)
}

// ---------------------------------------------------------------- 布局

/// 力导向布局:Fruchterman-Reingold,排斥力用网格分桶加速。
///
/// `weights` 与 `edges` 一一对应:权重越大拉得越紧,0 表示不参与吸引。
fn force_layout(pos: &mut [Vec2], edges: &[(usize, usize)], weights: &[f32], area: f32) {
    let n = pos.len();
    if n == 0 {
        return;
    }
    let k = (area / n as f32).sqrt();
    let cell = k * 1.4;

    let (mut min, mut max) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
    for point in pos.iter() {
        min = min.min(*point);
        max = max.max(*point);
    }
    min -= Vec2::splat(cell * 3.0);
    max += Vec2::splat(cell * 3.0);
    let grid_w = (((max.x - min.x) / cell).ceil() as usize).max(1);
    let grid_h = (((max.y - min.y) / cell).ceil() as usize).max(1);
    let mut cells: Vec<Vec<usize>> = vec![Vec::new(); grid_w * grid_h];

    let cell_of = |p: Vec2| -> (usize, usize) {
        let x = (((p.x - min.x) / cell) as isize).clamp(0, grid_w as isize - 1) as usize;
        let y = (((p.y - min.y) / cell) as isize).clamp(0, grid_h as isize - 1) as usize;
        (x, y)
    };

    let mut disp = vec![Vec2::ZERO; n];
    for iter in 0..ITERATIONS {
        for bucket in cells.iter_mut() {
            bucket.clear();
        }
        for (idx, point) in pos.iter().enumerate() {
            let (x, y) = cell_of(*point);
            cells[y * grid_w + x].push(idx);
        }
        disp.fill(Vec2::ZERO);

        // 排斥:只看相邻 5x5 个格子。
        for idx in 0..n {
            let (cx, cy) = cell_of(pos[idx]);
            let x0 = cx.saturating_sub(2);
            let x1 = (cx + 2).min(grid_w - 1);
            let y0 = cy.saturating_sub(2);
            let y1 = (cy + 2).min(grid_h - 1);
            let mut force = Vec2::ZERO;
            for gy in y0..=y1 {
                for gx in x0..=x1 {
                    for &other in &cells[gy * grid_w + gx] {
                        if other == idx {
                            continue;
                        }
                        let delta = pos[idx] - pos[other];
                        let dist = delta.length().max(0.05);
                        force += delta / dist * (k * k / dist);
                    }
                }
            }
            disp[idx] += force;
        }

        // 吸引:边把两端拉近,权重决定拉得有多紧。
        for (edge, &weight) in edges.iter().zip(weights) {
            if weight <= 0.0 {
                continue;
            }
            let (a, b) = (edge.0, edge.1);
            let delta = pos[a] - pos[b];
            let dist = delta.length().max(0.05);
            let force = dist * dist / k * 0.85 * weight;
            let dir = delta / dist;
            disp[a] -= dir * force;
            disp[b] += dir * force;
        }

        // 弱向心力,让整张图收拢。
        for idx in 0..n {
            disp[idx] -= pos[idx] * 0.008;
        }

        let step = (42.0 * (1.0 - iter as f32 / ITERATIONS as f32)).max(1.0);
        for idx in 0..n {
            let delta = disp[idx];
            let len = delta.length();
            if len > 1e-4 {
                pos[idx] += delta / len * len.min(step);
            }
        }
    }
}

/// 居中并返回 2%/98% 分位的包围盒,免得几个离群点把整张图压成一小团。
fn center_and_bounds(pos: &mut [Vec2], padding: f32) -> Rect {
    let (q_min, q_max) = quantile_bounds(pos, 0.05);
    let offset = (q_min + q_max) / 2.0;
    for point in pos.iter_mut() {
        *point -= offset;
    }
    Rect::from_corners(
        q_min - offset - Vec2::splat(padding),
        q_max - offset + Vec2::splat(padding),
    )
}

fn quantile_bounds(pos: &[Vec2], q: f32) -> (Vec2, Vec2) {
    let mut xs: Vec<f32> = pos.iter().map(|p| p.x).collect();
    let mut ys: Vec<f32> = pos.iter().map(|p| p.y).collect();
    if xs.is_empty() {
        return (Vec2::ZERO, Vec2::ZERO);
    }
    xs.sort_by(f32::total_cmp);
    ys.sort_by(f32::total_cmp);
    // 点太少时比例分位没有意义:28 个点的 5% 就是"第 1 个点",
    // 裁掉的恰恰是真实存在的节点,它们会被顶到视野外。这种规模直接给全域。
    if xs.len() < QUANTILE_MIN_POINTS {
        let last = xs.len() - 1;
        return (Vec2::new(xs[0], ys[0]), Vec2::new(xs[last], ys[last]));
    }
    let lo = ((xs.len() as f32 * q) as usize).min(xs.len() - 1);
    let hi = ((xs.len() as f32 * (1.0 - q)) as usize).min(xs.len() - 1);
    (Vec2::new(xs[lo], ys[lo]), Vec2::new(xs[hi], ys[hi]))
}

/// 底部 HUD 文案。层级写在这里,切层时整行重写。
fn hud_text(level: Level, title: &str) -> String {
    let name = match level {
        Level::Crate => "crate 级",
        Level::File => "文件级",
        Level::Symbol => "符号级",
    };
    format!(
        "codegraph 关系图 · {name} · {title} · 1/2/3 切 crate/file/symbol · 箭头 = 依赖方向 · 拖节点/空白平移 · 滚轮缩放 · R 复位"
    )
}

// ---------------------------------------------------------------- 载入

/// 从图里抽出某一层的场景。切层级时整套重算(布局是单线程的,几百毫秒级)。
fn build_scene(raw: &RawGraph, level: Level) -> Scene {
    // 文件级节点与文件之间的 imports 边。
    let mut all_files: Vec<&RawNode> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    for node in &raw.nodes {
        if node.kind == "file" {
            index.insert(node.id.trim_start_matches("file:"), all_files.len());
            all_files.push(node);
        }
    }
    let mut file_edges: Vec<(usize, usize)> = Vec::new();
    for edge in &raw.edges {
        if edge.relation != "imports" {
            continue;
        }
        let src = edge.src.trim_start_matches("file:");
        let dst = edge.dst.trim_start_matches("file:");
        if let (Some(&a), Some(&b)) = (index.get(src), index.get(dst))
            && a != b
        {
            file_edges.push((a, b));
        }
    }
    file_edges.sort_unstable();
    file_edges.dedup();

    // crate 分组:按名字排序,颜色与顺序都稳定。
    let mut crate_names: Vec<String> = all_files.iter().map(|n| crate_of(&n.file)).collect();
    crate_names.sort();
    crate_names.dedup();
    let crate_ids: HashMap<&str, usize> = crate_names
        .iter()
        .enumerate()
        .map(|(idx, name)| (name.as_str(), idx))
        .collect();
    let file_crate: Vec<usize> = all_files
        .iter()
        .map(|node| crate_ids[crate_of(&node.file).as_str()])
        .collect();
    let mut crate_files = vec![0_usize; crate_names.len()];
    for &crate_idx in &file_crate {
        crate_files[crate_idx] += 1;
    }

    match level {
        Level::Crate => build_crate_scene(&crate_names, &crate_files, &file_crate, &file_edges),
        Level::File => build_file_scene(&crate_names, &file_crate, &all_files, &file_edges),
        Level::Symbol => build_symbol_scene(raw, &crate_names),
    }
}

fn setup_world(
    mut commands: Commands,
    args: Res<Args>,
    loaded: Res<LoadedGraph>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut fonts: ResMut<Assets<Font>>,
) {
    let font = load_cjk_font(&mut fonts);
    let scene = build_scene(&loaded.0, args.level);

    println!("{}", scene.title);
    // 窗口按逻辑像素量,DPI 缩放后跟常量 `WINDOW_SIZE` 不一定一致:
    // 用常量算初始缩放,边上的节点会被顶到视口外。
    let viewport = windows.single().map_or(WINDOW_SIZE, |window| {
        Vec2::new(window.width().max(1.0), window.height().max(1.0))
    });
    commands.spawn((Camera2d, scene.fit_camera(viewport)));

    // 标签池:每个节点都有资格出标签,每帧由 update_labels 挑不重叠的填进来。
    for _ in 0..LABEL_SLOTS {
        commands.spawn((
            LabelSlot,
            Text::new(String::new()),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                ..default()
            },
            TextFont {
                font: FontSource::Handle(font.clone()),
                font_size: FontSize::Px(LABEL_SIZE),
                ..default()
            },
            TextColor(Color::WHITE),
            Visibility::Hidden,
        ));
    }

    // 底部单行 HUD。
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(8.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        children![(
            Node {
                padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.04, 0.05, 0.07, 0.8)),
            children![(
                Text::new(hud_text(args.level, &scene.title)),
                HudLabel,
                TextFont {
                    font: FontSource::Handle(font.clone()),
                    font_size: FontSize::Px(14.0),
                    ..default()
                },
                TextColor(Color::srgba(0.86, 0.91, 1.0, 0.95)),
            )],
        )],
    ));

    commands.spawn((
        Text::new("把鼠标移到节点上"),
        DetailLabel,
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(40.0),
            left: Val::Px(14.0),
            padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.04, 0.05, 0.07, 0.75)),
        TextFont {
            font: FontSource::Handle(font),
            font_size: FontSize::Px(11.5),
            ..default()
        },
        TextColor(Color::srgba(0.8, 0.86, 0.98, 0.9)),
    ));

    commands.insert_resource(scene);
}

/// crate 级视图:节点是 crate,边是 crate 之间的导入条数。
fn build_crate_scene(
    crate_names: &[String],
    crate_files: &[usize],
    file_crate: &[usize],
    file_edges: &[(usize, usize)],
) -> Scene {
    // 双向计数:引用条数与方向都要留着,悬停时报告。
    let mut counts: HashMap<(usize, usize), u32> = HashMap::new();
    for &(a, b) in file_edges {
        let (ca, cb) = (file_crate[a], file_crate[b]);
        if ca != cb {
            *counts.entry((ca, cb)).or_default() += 1;
        }
    }
    let mut pairs: Vec<(usize, usize, u32)> =
        counts.iter().map(|(&(a, b), &n)| (a, b, n)).collect();
    pairs.sort_unstable();

    let n = crate_names.len();
    let mut pos: Vec<Vec2> = (0..n)
        .map(|idx| {
            let angle = idx as f32 / n.max(1) as f32 * std::f32::consts::TAU;
            Vec2::new(angle.cos(), angle.sin()) * 420.0
        })
        .collect();
    let layout_edges: Vec<(usize, usize)> = pairs.iter().map(|&(a, b, _)| (a, b)).collect();
    let weights: Vec<f32> = pairs
        .iter()
        .map(|&(_, _, count)| (0.6 + (count as f32).ln_1p()).min(3.2))
        .collect();
    // crate 少的时候力导向容易甩出离群点(一个孤立的 crate 被推到很远),
    // 而它会把包围盒撑大、其余节点在屏幕上缩成一点。这种规模直接摆成一圈,
    // 谁依赖谁反而更清楚。
    if n > SMALL_CRATE_COUNT {
        force_layout(&mut pos, &layout_edges, &weights, 1800.0 * 1200.0);
    }
    let bounds = center_and_bounds(&mut pos, 60.0);

    let mut out_total = vec![0_u32; n];
    let mut in_total = vec![0_u32; n];
    let mut out_crates = vec![0_u32; n];
    let mut in_crates = vec![0_u32; n];
    for &(a, b, count) in &pairs {
        out_total[a] += count;
        in_total[b] += count;
        out_crates[a] += 1;
        in_crates[b] += 1;
    }

    let mut nodes: Vec<VizNode> = Vec::with_capacity(n);
    for (idx, name) in crate_names.iter().enumerate() {
        // 面积正比于文件数,半径就按开方长。
        let radius = 2.5 + 1.4 * (crate_files[idx] as f32).sqrt();
        nodes.push(VizNode {
            label: name.clone(),
            detail: format!(
                "{name} · {} 个文件 · 依赖 {} 个分组({} 条) · 被 {} 个分组依赖({} 条)",
                crate_files[idx], out_crates[idx], out_total[idx], in_crates[idx], in_total[idx]
            ),
            pos: pos[idx],
            radius,
            color: crate_color(idx),
            hit: radius + 10.0,
        });
    }

    // 边透明度按条数分档:1 条也看得见,最多的一条最亮。
    let max_count = pairs.iter().map(|&(_, _, c)| c).max().unwrap_or(1) as f32;
    let edges: Vec<VizEdge> = pairs
        .iter()
        .map(|&(a, b, count)| VizEdge {
            a,
            b,
            alpha: 0.16 + 0.62 * (count as f32 / max_count).sqrt(),
        })
        .collect();

    let title = format!(
        "{} 个分组 · {} 条跨分组引用 · 节点大小 = 文件数",
        n,
        pairs.iter().map(|&(_, _, c)| c).sum::<u32>()
    );
    Scene {
        nodes,
        edges,
        bounds,
        title,
    }
}

/// 文件级视图:节点是文件,边是文件之间的导入;没有导入关系的文件不画。
fn build_file_scene(
    crate_names: &[String],
    file_crate: &[usize],
    all_files: &[&RawNode],
    file_edges: &[(usize, usize)],
) -> Scene {
    let mut degree = vec![0_u32; all_files.len()];
    let mut imports = vec![0_u32; all_files.len()];
    let mut imported_by = vec![0_u32; all_files.len()];
    for &(a, b) in file_edges {
        degree[a] += 1;
        degree[b] += 1;
        imports[a] += 1;
        imported_by[b] += 1;
    }
    let kept: Vec<usize> = (0..all_files.len()).filter(|&i| degree[i] > 0).collect();
    let dropped = all_files.len() - kept.len();
    let mut remap = vec![usize::MAX; all_files.len()];
    for (new, &old) in kept.iter().enumerate() {
        remap[old] = new;
    }

    let mut pos: Vec<Vec2> = kept
        .iter()
        .map(|&old| {
            let angle = old as f32 * 2.399_963_2;
            let r = 30.0 * (old as f32).sqrt();
            Vec2::new(angle.cos(), angle.sin()) * r
        })
        .collect();
    let edges: Vec<(usize, usize)> = file_edges
        .iter()
        .filter_map(|&(a, b)| {
            let (na, nb) = (remap[a], remap[b]);
            (na != usize::MAX && nb != usize::MAX && na != nb).then_some((na, nb))
        })
        .collect();

    // 跨 crate 的边只用来轻轻拉一下:它们几乎全涌向依赖方的 lib.rs,画出来是毛球。
    // 但权重不能太小——5 个 crate 各自成一团、互不吸引时,排斥力会把它们推散到视野外。
    let weights: Vec<f32> = edges
        .iter()
        .map(|&(a, b)| {
            if file_crate[kept[a]] == file_crate[kept[b]] {
                1.0
            } else {
                0.35
            }
        })
        .collect();
    force_layout(&mut pos, &edges, &weights, 2600.0 * 1600.0);
    let bounds = center_and_bounds(&mut pos, 40.0);

    let mut nodes: Vec<VizNode> = Vec::with_capacity(kept.len());
    for (idx, &old) in kept.iter().enumerate() {
        let crate_idx = file_crate[old];
        let radius = 2.0 + 1.6 * (degree[old] as f32).ln_1p();
        nodes.push(VizNode {
            label: short_name(&all_files[old].file),
            detail: format!(
                "{} · {} · 导入 {} · 被 {} 依赖",
                crate_names[crate_idx], all_files[old].file, imports[old], imported_by[old]
            ),
            pos: pos[idx],
            radius,
            color: crate_color(crate_idx),
            hit: radius + 6.0,
        });
    }

    // 跨 crate 边平时不画(大仓里它们全涌向依赖方的 lib.rs,是毛球);
    // 但边数不多时淡着画出来——这种规模下"哪个 crate 依赖谁"正是主要结构。
    let cross = edges
        .iter()
        .filter(|&&(a, b)| file_crate[kept[a]] != file_crate[kept[b]])
        .count();
    let cross_alpha = if cross <= CROSS_EDGE_VISIBLE_MAX {
        0.08
    } else {
        0.0
    };
    let edges: Vec<VizEdge> = edges
        .iter()
        .map(|&(a, b)| VizEdge {
            a,
            b,
            alpha: if file_crate[kept[a]] == file_crate[kept[b]] {
                0.16
            } else {
                cross_alpha
            },
        })
        .collect();

    let title = format!(
        "{} 个文件 · {} 条 crate 内导入边 + {} 条跨 crate 边 · {} 个 crate · 另有 {dropped} 个文件无导入关系未显示",
        kept.len(),
        edges.len() - cross,
        if cross_alpha > 0.0 { cross } else { 0 },
        crate_names.len()
    );
    Scene {
        nodes,
        edges,
        bounds,
        title,
    }
}

/// 符号级:节点 = 函数/方法/类型,边 = `calls` / `references` / `implements`。
///
/// `contains`(文件→符号)不画:它只是归属关系,画出来每个文件都成了扇心;
/// `imports` 也不画,那是文件级视图要表达的东西。
fn build_symbol_scene(raw: &RawGraph, crate_names: &[String]) -> Scene {
    const KINDS: [&str; 5] = ["function", "method", "struct", "enum", "trait"];
    let crate_ids: HashMap<&str, usize> = crate_names
        .iter()
        .enumerate()
        .map(|(idx, name)| (name.as_str(), idx))
        .collect();
    // 没有任何 calls/references 的符号画出来只是散落的零度点,不进图,只在标题里报数。
    let mut linked: HashSet<&str> = HashSet::new();
    for edge in &raw.edges {
        if matches!(
            edge.relation.as_str(),
            "calls" | "references" | "implements"
        ) && edge.src != edge.dst
        {
            linked.insert(edge.src.as_str());
            linked.insert(edge.dst.as_str());
        }
    }
    let all: Vec<&RawNode> = raw
        .nodes
        .iter()
        .filter(|node| KINDS.contains(&node.kind.as_str()))
        .collect();
    let kept: Vec<&RawNode> = all
        .iter()
        .copied()
        .filter(|node| linked.contains(node.id.as_str()))
        .collect();
    let isolated = all.len() - kept.len();
    let mut remap: HashMap<&str, usize> = HashMap::new();
    for (idx, node) in kept.iter().enumerate() {
        remap.insert(node.id.as_str(), idx);
    }

    // 同一对符号可能既有 calls 又有 references:留权重大的那条,免得同一根线画两遍。
    let mut pair_weight: HashMap<(usize, usize), f32> = HashMap::new();
    for edge in &raw.edges {
        let weight = match edge.relation.as_str() {
            "calls" => 1.0,
            "references" => 0.45,
            "implements" => 0.8,
            _ => continue,
        };
        let (Some(&a), Some(&b)) = (remap.get(edge.src.as_str()), remap.get(edge.dst.as_str()))
        else {
            continue;
        };
        if a == b {
            continue;
        }
        let slot = pair_weight.entry((a.min(b), a.max(b))).or_insert(0.0);
        *slot = slot.max(weight);
    }
    let mut pairs: Vec<((usize, usize), f32)> = pair_weight.into_iter().collect();
    pairs.sort_by_key(|pair| pair.0);

    let mut degree = vec![0_u32; kept.len()];
    for ((a, b), _) in &pairs {
        degree[*a] += 1;
        degree[*b] += 1;
    }

    // 同一文件的符号之间加一条**只参与布局、不画出来**的弱吸引。
    // 不这么做的话,只靠 calls 相连的孤立小岛(比如一个错误构造函数和它的测试、
    // 两个 save_atomic)和主图之间没有任何吸引,排斥力会把它们推到视野边缘。
    let mut by_file: HashMap<&str, Vec<usize>> = HashMap::new();
    for (idx, node) in kept.iter().enumerate() {
        by_file.entry(node.file.as_str()).or_default().push(idx);
    }
    let mut layout_only: Vec<(usize, usize)> = Vec::new();
    for members in by_file.values() {
        if members.len() < 2 {
            continue;
        }
        // 星形连到文件里连接最多的那个符号:文件内的符号往它身上聚,不会两两互拉。
        let anchor = *members
            .iter()
            .max_by_key(|&&idx| degree[idx])
            .unwrap_or(&members[0]);
        for &member in members {
            if member != anchor {
                layout_only.push((anchor.min(member), anchor.max(member)));
            }
        }
    }
    layout_only.sort_unstable();
    layout_only.dedup();

    let mut pos: Vec<Vec2> = (0..kept.len())
        .map(|idx| {
            let angle = idx as f32 * 2.399_963_2;
            let r = 26.0 * (idx as f32).sqrt();
            Vec2::new(angle.cos(), angle.sin()) * r
        })
        .collect();
    let drawn: Vec<(usize, usize)> = pairs.iter().map(|&((a, b), _)| (a, b)).collect();
    let mut edges: Vec<(usize, usize)> = drawn.clone();
    let mut weights: Vec<f32> = pairs.iter().map(|&(_, weight)| weight).collect();
    for (a, b) in &layout_only {
        edges.push((*a, *b));
        weights.push(SAME_FILE_WEIGHT);
    }
    force_layout(&mut pos, &edges, &weights, 3200.0 * 2200.0);
    let bounds = center_and_bounds(&mut pos, 40.0);

    let mut nodes: Vec<VizNode> = Vec::with_capacity(kept.len());
    for (idx, node) in kept.iter().enumerate() {
        let crate_idx = crate_ids
            .get(crate_of(&node.file).as_str())
            .copied()
            .unwrap_or(0);
        let radius = 2.0 + 1.5 * (degree[idx] as f32).ln_1p();
        nodes.push(VizNode {
            label: node.label.clone(),
            detail: format!(
                "{} · {} · {}:{}",
                node.label, node.kind, node.file, node.line
            ),
            pos: pos[idx],
            radius,
            color: crate_color(crate_idx),
            hit: radius + 5.0,
        });
    }

    let edges: Vec<VizEdge> = drawn
        .iter()
        .zip(&pairs)
        .map(|(&(a, b), &(_, weight))| VizEdge {
            a,
            b,
            alpha: if weight >= 0.9 { 0.20 } else { 0.10 },
        })
        .collect();

    let title = format!(
        "{} 个符号 · {} 条 calls/references 边 · {} 个 crate · 另有 {isolated} 个符号无关系未显示 · 节点大小 = 连接数",
        kept.len(),
        pairs.len(),
        crate_names.len()
    );
    Scene {
        nodes,
        edges,
        bounds,
        title,
    }
}

// ---------------------------------------------------------------- 交互

/// `1/2/3` 切 crate / 文件 / 符号三层。切完重算布局并把镜头复位到全图。
///
/// 布局是同步算的(几百毫秒),期间窗口会顿一下——这比"换一层要重开进程"划算。
// bevy 的系统参数就是逐个注入的,拆开反而更绕。
#[allow(clippy::too_many_arguments)]
fn switch_level(
    keys: Res<ButtonInput<KeyCode>>,
    mut current: ResMut<CurrentLevel>,
    loaded: Res<LoadedGraph>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut scene: ResMut<Scene>,
    mut camera: Query<&mut Transform, With<Camera2d>>,
    mut hud: Query<&mut Text, With<HudLabel>>,
    mut hover: ResMut<Hover>,
    mut selection: ResMut<Selection>,
) {
    let wanted = if keys.just_pressed(KeyCode::Digit1) {
        Level::Crate
    } else if keys.just_pressed(KeyCode::Digit2) {
        Level::File
    } else if keys.just_pressed(KeyCode::Digit3) {
        Level::Symbol
    } else {
        return;
    };
    if wanted == current.0 {
        return;
    }

    let next = build_scene(&loaded.0, wanted);
    let title = next.title.clone();
    let viewport = windows.single().map_or(WINDOW_SIZE, |window| {
        Vec2::new(window.width().max(1.0), window.height().max(1.0))
    });
    let fitted = next.fit_camera(viewport);

    *scene = next;
    current.0 = wanted;
    hover.node = None;
    selection.node = None;
    if let Ok(mut transform) = camera.single_mut() {
        *transform = fitted;
    }
    for mut text in &mut hud {
        text.0 = hud_text(wanted, &title);
    }
}

/// 标签用文件名;crate 根用 crate 名,`mod.rs` 带上父目录,免得一堆同名。
fn short_name(file: &str) -> String {
    let parts: Vec<&str> = file.split('/').collect();
    let name = parts.last().copied().unwrap_or(file);
    let parent = if parts.len() >= 2 {
        parts[parts.len() - 2]
    } else {
        ""
    };
    if matches!(name, "lib.rs" | "main.rs") {
        return crate_of(file);
    }
    if name == "mod.rs" && !parent.is_empty() && parent != "src" {
        return format!("{parent}/mod.rs");
    }
    name.to_string()
}

fn update_hover(
    windows: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera2d>>,
    scene: Option<Res<Scene>>,
    drag: Res<Drag>,
    mut hover: ResMut<Hover>,
) {
    let (Some(scene), Ok(window), Ok((camera, camera_transform))) =
        (scene, windows.single(), camera.single())
    else {
        return;
    };
    // 拖动期间别让 hover 跳到别的节点上。
    if drag.node.is_some() || drag.panning {
        return;
    }

    let picked = window
        .cursor_position()
        .and_then(|cursor| camera.viewport_to_world_2d(camera_transform, cursor).ok())
        .and_then(|world| {
            let scale = camera_transform.scale().x;
            scene
                .nodes
                .iter()
                .enumerate()
                .map(|(idx, node)| (idx, node.pos.distance_squared(world), node.hit * scale))
                .filter(|&(_, d2, hit)| d2 <= hit * hit)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(idx, _, _)| idx)
        });

    if hover.node != picked {
        hover.node = picked;
    }
}

/// 左键:按在节点上就拖动节点并锁定它,按在空白处就平移整张图。
// bevy 的系统参数就是逐个注入的,拆开反而更绕。
#[allow(clippy::too_many_arguments)]
fn handle_pointer(
    buttons: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera2d>>,
    mut camera_transform: Query<&mut Transform, With<Camera2d>>,
    mut scene: Option<ResMut<Scene>>,
    hover: Res<Hover>,
    mut drag: ResMut<Drag>,
    mut selection: ResMut<Selection>,
) {
    let (Ok(window), Ok((camera, camera_transform_query))) = (windows.single(), camera.single())
    else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let Ok(world) = camera.viewport_to_world_2d(camera_transform_query, cursor) else {
        return;
    };

    if buttons.just_pressed(MouseButton::Left) {
        selection.node = hover.node;
        match hover.node {
            Some(idx) => {
                let start = scene.as_ref().map_or(world, |scene| scene.nodes[idx].pos);
                drag.node = Some(idx);
                drag.grab = start - world;
            }
            None => {
                drag.panning = true;
                drag.last_cursor = cursor;
            }
        }
    }

    if buttons.pressed(MouseButton::Left) {
        if let Some(idx) = drag.node {
            if let Some(scene) = scene.as_mut() {
                scene.nodes[idx].pos = world + drag.grab;
            }
        } else if drag.panning {
            let delta = cursor - drag.last_cursor;
            drag.last_cursor = cursor;
            if let Ok(mut transform) = camera_transform.single_mut() {
                // 拖动方向与画面移动方向相反;世界 y 与屏幕 y 反向。
                transform.translation.x -= delta.x * transform.scale.x;
                transform.translation.y += delta.y * transform.scale.y;
            }
        }
    }

    if buttons.just_released(MouseButton::Left) {
        drag.node = None;
        drag.panning = false;
    }
}

fn update_detail(
    hover: Res<Hover>,
    selection: Res<Selection>,
    scene: Option<Res<Scene>>,
    mut label: Query<&mut Text, With<DetailLabel>>,
) {
    if !hover.is_changed() && !selection.is_changed() {
        return;
    }
    let focus = selection.node.or(hover.node);
    let text = match (focus, scene.as_deref()) {
        (Some(idx), Some(scene)) => scene.nodes[idx].detail.clone(),
        _ => "把鼠标移到节点上".to_string(),
    };
    for mut existing in &mut label {
        if existing.0 != text {
            existing.0 = text.clone();
        }
    }
}

/// 一个待摆放的标签:屏幕位置、节点屏幕半径、文字宽。
struct LabelCandidate {
    idx: usize,
    screen: Vec2,
    radius_px: f32,
    width: f32,
}

/// 标签避让:按给定顺序(大的在前)贪心放置,放不下的跳过。
///
/// 返回(节点下标, 标签左上角屏幕坐标)。视口里节点少时全都能放下,
/// 缩小到挤不下时只留前排的大节点——这就是"缩小隐藏、放大重现"。
fn place_labels(candidates: &[LabelCandidate], size: Vec2, max: usize) -> Vec<(usize, Vec2)> {
    const PAD: f32 = 5.0;
    const EDGE: f32 = 2.0;
    const TOP: f32 = 6.0;
    const BOTTOM_RESERVED: f32 = 58.0;

    let height = LABEL_SIZE + 5.0;
    let mut placed: Vec<(Vec2, Vec2)> = Vec::new();
    let mut chosen: Vec<(usize, Vec2)> = Vec::new();
    for candidate in candidates {
        if chosen.len() >= max {
            break;
        }
        let min = Vec2::new(
            candidate.screen.x - candidate.width / 2.0 - PAD,
            candidate.screen.y - candidate.radius_px - height - 2.0 - PAD,
        );
        let max = min + Vec2::new(candidate.width + PAD * 2.0, height + PAD * 2.0);
        // 别压到屏幕边缘和底部两条信息栏。
        if min.x < EDGE || min.y < TOP || max.x > size.x - EDGE || max.y > size.y - BOTTOM_RESERVED
        {
            continue;
        }
        if placed.iter().any(|(pmin, pmax)| {
            min.x < pmax.x && max.x > pmin.x && min.y < pmax.y && max.y > pmin.y
        }) {
            continue;
        }
        placed.push((min, max));
        chosen.push((candidate.idx, min));
    }
    chosen
}

/// 给屏幕上的节点摆标签:大节点优先,矩形互不重叠才显示。
///
/// 缩小时屏幕间距变小,能放下的标签自然变少;放大后同一批节点又都会出来。
fn update_labels(
    windows: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera2d>>,
    scene: Option<Res<Scene>>,
    hover: Res<Hover>,
    selection: Res<Selection>,
    mut slots: Query<(&mut Text, &mut Node, &mut TextColor, &mut Visibility), With<LabelSlot>>,
) {
    let (Ok(window), Ok((camera, camera_transform)), Some(scene)) =
        (windows.single(), camera.single(), scene)
    else {
        return;
    };
    let size = window.size();
    let scale = camera_transform.scale().x;
    let center = camera_transform.translation().truncate();
    let half = size / 2.0 * scale;
    let focus = selection.node.or(hover.node);

    // 只看视口内的节点;大的先排,悬停的那个永远排第一。
    let mut candidates: Vec<usize> = scene
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| {
            (node.pos.x - center.x).abs() <= half.x + node.radius
                && (node.pos.y - center.y).abs() <= half.y + node.radius
        })
        .map(|(idx, _)| idx)
        .collect();
    candidates.sort_by(|&a, &b| {
        let priority = |idx: usize| (focus == Some(idx)) as u8;
        priority(b)
            .cmp(&priority(a))
            .then_with(|| scene.nodes[b].radius.total_cmp(&scene.nodes[a].radius))
    });

    // 收集候选的屏幕位置,避让交给纯函数,便于单测。
    let candidates: Vec<LabelCandidate> = candidates
        .into_iter()
        .filter_map(|idx| {
            let node = &scene.nodes[idx];
            // 屏幕上已经缩成一点了就别标。阈值放宽到 0.9:符号级节点本来就小,
            // 按 1.5 卡会一个标签都不出。
            let radius_px = node.radius / scale;
            if radius_px < 0.9 {
                return None;
            }
            let screen = camera
                .world_to_viewport(camera_transform, node.pos.extend(0.0))
                .ok()?;
            Some(LabelCandidate {
                idx,
                screen,
                radius_px,
                width: node.label.chars().count() as f32 * LABEL_SIZE * 0.66 + 6.0,
            })
        })
        .collect();

    let chosen = place_labels(&candidates, size, LABEL_SLOTS);

    let mut slots = slots.iter_mut();
    for (idx, at) in chosen {
        let Some((mut text, mut node, mut color, mut visibility)) = slots.next() else {
            break;
        };
        let target = scene.nodes[idx].label.clone();
        if text.0 != target {
            text.0 = target;
        }
        node.left = Val::Px(at.x);
        node.top = Val::Px(at.y);
        *color = TextColor(scene.nodes[idx].color.with_alpha(0.95));
        *visibility = Visibility::Inherited;
    }
    for (_, _, _, mut visibility) in slots {
        *visibility = Visibility::Hidden;
    }
}

/// 滚轮缩放:以光标下的世界点为锚,滚多少都不跑偏。
fn wheel_zoom(
    mut wheel: MessageReader<MouseWheel>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut camera: Query<&mut Transform, With<Camera2d>>,
) {
    let (Ok(window), Ok(mut transform)) = (windows.single(), camera.single_mut()) else {
        return;
    };
    let size = window.size();
    let cursor = window.cursor_position().unwrap_or(size / 2.0);

    let mut factor = 1.0_f32;
    for event in wheel.read() {
        if event.y != 0.0 {
            factor *= 1.15_f32.powf(-event.y.signum());
        }
    }
    if (factor - 1.0).abs() < f32::EPSILON {
        return;
    }

    let (translation, scale) = zoom_about(
        Vec2::new(transform.translation.x, transform.translation.y),
        transform.scale.x,
        cursor,
        size,
        factor,
    );
    transform.translation = translation.extend(transform.translation.z);
    transform.scale = Vec3::splat(scale);
}

/// 屏幕坐标 → 世界坐标(正交 2D,世界 y 与屏幕 y 反向)。
fn screen_to_world(translation: Vec2, scale: f32, cursor: Vec2, size: Vec2) -> Vec2 {
    let offset = cursor - size / 2.0;
    Vec2::new(
        translation.x + offset.x * scale,
        translation.y - offset.y * scale,
    )
}

/// 以光标下的世界点为锚缩放:缩放前后该点必须落在同一屏幕位置。
fn zoom_about(translation: Vec2, scale: f32, cursor: Vec2, size: Vec2, factor: f32) -> (Vec2, f32) {
    let anchor = screen_to_world(translation, scale, cursor, size);
    let new_scale = (scale * factor).clamp(0.02, 12.0);
    let offset = cursor - size / 2.0;
    (
        Vec2::new(
            anchor.x - offset.x * new_scale,
            anchor.y + offset.y * new_scale,
        ),
        new_scale,
    )
}

fn pan_zoom(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    scene: Option<Res<Scene>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut camera: Query<&mut Transform, With<Camera2d>>,
) {
    let Ok(mut transform) = camera.single_mut() else {
        return;
    };
    let dt = time.delta_secs();

    if keys.just_pressed(KeyCode::KeyR) {
        if let Some(scene) = &scene {
            let viewport = windows.single().map_or(WINDOW_SIZE, |window| {
                Vec2::new(window.width().max(1.0), window.height().max(1.0))
            });
            *transform = scene.fit_camera(viewport);
        }
        return;
    }

    let mut direction = Vec2::ZERO;
    if keys.pressed(KeyCode::KeyW) || keys.pressed(KeyCode::ArrowUp) {
        direction.y += 1.0;
    }
    if keys.pressed(KeyCode::KeyS) || keys.pressed(KeyCode::ArrowDown) {
        direction.y -= 1.0;
    }
    if keys.pressed(KeyCode::KeyA) || keys.pressed(KeyCode::ArrowLeft) {
        direction.x -= 1.0;
    }
    if keys.pressed(KeyCode::KeyD) || keys.pressed(KeyCode::ArrowRight) {
        direction.x += 1.0;
    }
    if direction != Vec2::ZERO {
        let speed = 700.0 * transform.scale.x;
        transform.translation += (direction.normalize() * speed * dt).extend(0.0);
    }

    let mut zoom = 1.0;
    if keys.pressed(KeyCode::KeyE) || keys.pressed(KeyCode::Equal) {
        zoom *= 0.98_f32.powf(dt * 60.0);
    }
    if keys.pressed(KeyCode::KeyQ) || keys.pressed(KeyCode::Minus) {
        zoom *= 1.02_f32.powf(dt * 60.0);
    }
    if zoom != 1.0 {
        transform.scale = Vec3::splat((transform.scale.x * zoom).clamp(0.02, 12.0));
    }
}

impl Scene {
    fn fit_scale(&self, viewport: Vec2) -> f32 {
        (self.bounds.width() / viewport.x.max(1.0))
            .max(self.bounds.height() / viewport.y.max(1.0))
            .max(0.02)
    }

    /// 让整张图正好铺进视口,并给底部 HUD 留出位置。
    fn fit_camera(&self, viewport: Vec2) -> Transform {
        let usable = Vec2::new(viewport.x.max(1.0), (viewport.y - HUD_RESERVED).max(1.0));
        let scale = self.fit_scale(usable);
        // 内容要上移半个 HUD,等价于把镜头往下挪。
        let shift = Vec3::new(0.0, -HUD_RESERVED * 0.5 * scale, 0.0);
        Transform::from_scale(Vec3::splat(scale)).with_translation(shift)
    }
}

// ---------------------------------------------------------------- 绘制

fn draw_graph(
    mut gizmos: Gizmos,
    scene: Option<Res<Scene>>,
    hover: Res<Hover>,
    selection: Res<Selection>,
    camera: Query<&GlobalTransform, With<Camera2d>>,
) {
    let Some(scene) = scene else {
        return;
    };
    // 箭头按屏幕像素给大小:整图缩到 1600px 宽时世界坐标会被压掉一大半,
    // 用世界坐标定尺寸的话箭头会跟着缩没。
    let scale = camera
        .single()
        .map(|transform| transform.scale().x)
        .unwrap_or(1.0)
        .max(1e-4);
    let focus = selection.node.or(hover.node);

    // 聚焦时点亮它的上下游。
    let mut linked = vec![false; scene.nodes.len()];
    if let Some(p) = focus {
        for edge in &scene.edges {
            if edge.a == p {
                linked[edge.b] = true;
            } else if edge.b == p {
                linked[edge.a] = true;
            }
        }
    }

    for edge in &scene.edges {
        let touched = focus.is_some_and(|p| edge.a == p || edge.b == p);
        let (start, end) = if touched {
            // 聚焦:导入方暗、被导入方亮。
            (
                Color::srgba(1.0, 0.7, 0.25, 0.5),
                Color::srgba(1.0, 0.9, 0.45, 1.0),
            )
        } else if edge.alpha > 0.0 {
            let alpha = if focus.is_some() {
                edge.alpha * 0.18
            } else {
                edge.alpha
            };
            (
                Color::srgba(0.55, 0.66, 0.92, alpha * 0.5),
                Color::srgba(0.66, 0.78, 0.98, alpha),
            )
        } else {
            // 只参与布局,不画出来。
            continue;
        };
        draw_arrow_edge(
            &mut gizmos,
            &scene.nodes[edge.a],
            &scene.nodes[edge.b],
            start,
            end,
            scale,
        );
    }

    for (idx, node) in scene.nodes.iter().enumerate() {
        let (radius, color) = if focus == Some(idx) {
            (node.radius + 4.0, Color::WHITE)
        } else if linked[idx] {
            (node.radius, Color::srgba(1.0, 0.9, 0.55, 1.0))
        } else if focus.is_some() {
            (node.radius, node.color.with_alpha(0.3))
        } else {
            (node.radius, node.color)
        };
        gizmos.circle_2d(Isometry2d::from_translation(node.pos), radius, color);
    }
}

/// 画一条带箭头的有向边:`a` 依赖 / 引用 `b`,箭头落在 `b` 那一端。
///
/// 只用渐变(暗→亮)表达方向,缩放到整图时几乎看不出来;这里两头各让出一个节点
/// 半径,再在 `b` 的圆周外补一个倒钩,方向就变成肉眼可读的形状。
/// `scale` 是当前相机缩放——除以它之后,箭头在屏幕上就是固定像素大小。
fn draw_arrow_edge(
    gizmos: &mut Gizmos,
    a: &VizNode,
    b: &VizNode,
    start: Color,
    end: Color,
    scale: f32,
) {
    let delta = b.pos - a.pos;
    let distance = delta.length();
    if distance <= f32::EPSILON {
        return;
    }
    let dir = delta / distance;
    let from = a.pos + dir * (a.radius + 1.5);
    let to = b.pos - dir * (b.radius + 1.5);
    // 两个节点贴在一起时没有画线的余地,画出来只是一个多余的墨点。
    if (to - from).dot(dir) <= 0.0 {
        return;
    }
    gizmos.line_gradient_2d(from, to, start, end);

    // 屏幕上 ~9px。相机 scale 的含义是"世界坐标 / scale = 屏幕像素"
    // (同 hover 命中用的 `node.radius / scale`),所以世界尺寸要**乘** scale;
    // 但不超过边长的 40%:短边上的箭头不能盖住整条线。
    let size = (9.0 * scale).min(distance * 0.4).max(1.0);
    let back = to - dir * size;
    let side = Vec2::new(-dir.y, dir.x) * (size * 0.45);
    gizmos.line_2d(back + side, to, end);
    gizmos.line_2d(back - side, to, end);
}

// ---------------------------------------------------------------- 截图

/// 截图只在桌面端有意义(浏览器里没有 `Screenshot::primary_window` + 磁盘写)。
#[cfg(not(target_arch = "wasm32"))]
fn snapshot_after_warmup(
    mut commands: Commands,
    args: Res<Args>,
    scene: Option<Res<Scene>>,
    time: Res<Time>,
    mut frame: Local<u32>,
    mut shot_at: Local<Option<u32>>,
) {
    let Some(path) = args.snapshot.clone() else {
        return;
    };
    *frame += 1;
    if *frame == 1
        && let Some(scene) = &scene
    {
        println!("{}", scene.title);
    }
    // 预热条件要带**真实时间**:小图的 40 帧可能只有几十毫秒,字体图集和渲染管线
    // 都还没就绪,截出来是一张纯黑图(节点和 HUD 一起缺失)。帧数只保证跑够了帧,
    // 时间才保证渲染器热了。
    let warm = *frame >= 40 && time.elapsed_secs() >= 2.5;
    if shot_at.is_none() && warm {
        let target = path.display().to_string();
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(target.clone()));
        println!(
            "已触发截图: {target}(第 {} 帧,{:.1}s)",
            *frame,
            time.elapsed_secs()
        );
        *shot_at = Some(*frame);
    }
    if let Some(at) = *shot_at
        && (*frame >= at + 120 || time.elapsed_secs() >= 12.0)
    {
        commands.write_message(AppExit::Success);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Vec2 = Vec2::new(1600.0, 1000.0);

    /// 一份最小的图:一个 crate 下两个文件,文件间一条 imports,一个函数。
    fn sample_graph() -> RawGraph {
        serde_json::from_str(
            r#"{
                "nodes": [
                    {"id": "file:crates/a/src/lib.rs", "label": "lib.rs", "kind": "file", "file": "crates/a/src/lib.rs"},
                    {"id": "file:crates/a/src/util.rs", "label": "util.rs", "kind": "file", "file": "crates/a/src/util.rs"},
                    {"id": "crates/a/src/lib.rs::run", "label": "run", "kind": "function", "file": "crates/a/src/lib.rs", "line": 3}
                ],
                "edges": [
                    {"src": "file:crates/a/src/lib.rs", "dst": "file:crates/a/src/util.rs", "relation": "imports"}
                ]
            }"#,
        )
        .expect("测试图能解析")
    }

    #[test]
    fn switching_level_rebuilds_the_scene() {
        let raw = sample_graph();
        // 同一份图,三层各自的节点集不一样:切层必须整套重算,不是换个视角。
        let crate_scene = build_scene(&raw, Level::Crate);
        assert_eq!(crate_scene.nodes.len(), 1, "只有 crate a");
        let file_scene = build_scene(&raw, Level::File);
        assert_eq!(file_scene.nodes.len(), 2, "两个有导入关系的文件");
        // `run` 没有任何 calls/references,符号级会把它当零度点滤掉。
        let symbol_scene = build_scene(&raw, Level::Symbol);
        assert!(symbol_scene.nodes.is_empty());
    }

    #[test]
    fn hud_names_the_current_level() {
        assert!(hud_text(Level::Crate, "标题").contains("crate 级"));
        assert!(hud_text(Level::File, "标题").contains("文件级"));
        assert!(hud_text(Level::Symbol, "标题").contains("符号级"));
        // 三层都能在 HUD 里看到切换提示,不然用户不知道能按。
        assert!(hud_text(Level::Crate, "标题").contains("1/2/3"));
    }

    #[test]
    fn zoom_keeps_the_point_under_the_cursor() {
        let translation = Vec2::new(120.0, -80.0);
        let scale = 1.3_f32;
        for cursor in [
            Vec2::new(0.0, 0.0),
            Vec2::new(800.0, 500.0),
            Vec2::new(1599.0, 999.0),
            Vec2::new(240.0, 910.0),
        ] {
            let before = screen_to_world(translation, scale, cursor, SIZE);
            let (translation, scale) = zoom_about(translation, scale, cursor, SIZE, 0.8);
            let after = screen_to_world(translation, scale, cursor, SIZE);
            assert!(
                before.distance(after) < 1e-3,
                "光标下的点被挪动了:{cursor:?} {before:?} -> {after:?}"
            );
        }
    }

    #[test]
    fn zoom_clamps_at_the_limits() {
        let (_, scale) = zoom_about(Vec2::ZERO, 0.02, SIZE / 2.0, SIZE, 0.25);
        assert!((scale - 0.02).abs() < 1e-6, "最小缩放要夹住:{scale}");
        let (_, scale) = zoom_about(Vec2::ZERO, 12.0, SIZE / 2.0, SIZE, 4.0);
        assert!((scale - 12.0).abs() < 1e-6, "最大缩放要夹住:{scale}");
    }

    /// 缩小时只留得下少数标签,放大(视口里节点变少)后每个都要有名。
    #[test]
    fn labels_thin_out_when_crowded_and_come_back_when_zoomed_in() {
        let dense: Vec<LabelCandidate> = (0..240)
            .map(|i| {
                let (col, row) = (i % 24, i / 24);
                LabelCandidate {
                    idx: i,
                    screen: Vec2::new(60.0 + col as f32 * 64.0, 80.0 + row as f32 * 40.0),
                    radius_px: 4.0,
                    width: 70.0,
                }
            })
            .collect();
        let chosen = place_labels(&dense, SIZE, LABEL_SLOTS);
        assert!(
            chosen.len() < dense.len(),
            "挤在一起时必须舍弃一部分,否则就是糊成一片"
        );
        assert!(
            chosen.len() >= 40,
            "再挤也要留下看得清的那些:{}",
            chosen.len()
        );

        // 放大后视口里只剩少数节点:每一个都得有标签。
        let sparse: Vec<LabelCandidate> = (0..24)
            .map(|i| {
                let (col, row) = (i % 6, i / 6);
                LabelCandidate {
                    idx: i,
                    screen: Vec2::new(160.0 + col as f32 * 240.0, 200.0 + row as f32 * 150.0),
                    radius_px: 18.0,
                    width: 90.0,
                }
            })
            .collect();
        let chosen = place_labels(&sparse, SIZE, LABEL_SLOTS);
        let mut shown: Vec<usize> = chosen.iter().map(|&(idx, _)| idx).collect();
        shown.sort_unstable();
        assert_eq!(shown, (0..24).collect::<Vec<_>>(), "放大后不许有节点没标签");
    }

    /// 拖空白:屏幕位移换算成世界位移,方向要跟手。
    #[test]
    fn dragging_pans_with_the_cursor() {
        let (translation, scale) = (Vec2::new(40.0, 20.0), 2.0_f32);
        let cursor = Vec2::new(500.0, 400.0);
        let before = screen_to_world(translation, scale, cursor, SIZE);
        let delta = Vec2::new(30.0, -12.0);
        // 与 handle_pointer 里的算法一致。
        let moved = Vec2::new(
            translation.x - delta.x * scale,
            translation.y + delta.y * scale,
        );
        let after = screen_to_world(moved, scale, cursor + delta, SIZE);
        assert!(
            before.distance(after) < 1e-3,
            "拖动后光标下的世界点应该跟着走:{before:?} -> {after:?}"
        );
    }
}
