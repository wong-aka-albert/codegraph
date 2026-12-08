# Karta 语言解析器平权拆分与薄底座重构方案（详细设计文档）

> **状态**：已实施并验收（Step 1 → Step 8 全部完成；`karta-langs` 已彻底删除）  
> **适用对象**：本仓开发者与后续执行重构的编码代理。所有目标目录、模块边界、Rust 类型与函数签名、宿主特性开关、架构规则（`karta.arch.toml`）、CI 隔离校验、防呆清单与分步验收命令已全部写定。  
> **执行纪律**：按 **Step 1 → Step 8** 顺序串行实施。**禁止跳步、禁止保留 `karta-langs` 空壳转发层、禁止在 `karta-core` 引入语法依赖、禁止在语言 crate 之间建立任何相互依赖、禁止破坏现有 `EXTRACTOR_VERSION` 与精度/差分基线。**

---

## 0. 硬红线（任何一步都不得违背）

1. **`karta-core` 零外部依赖膨胀（见 [AGENTS.md](../AGENTS.md) §3）**：
   - 引擎无关抽取纪律层（`extract::builder`）只使用 Rust `std` 与 `karta-core` 既有图模型类型，**严禁**新增任何外部依赖。
   - `cargo check -p karta-core --no-default-features` 与 `karta-viz-web` 的 `wasm32-unknown-unknown` 依赖树必须继续保持**零** `tree-sitter`、`karta-treesitter`、`toml`、`sqlparser`、`ignore`、`notify`、`karta-artifacts`；WASM 产物包体不得回退。
2. **`karta-treesitter` 极薄约束（Toolkit，严禁变成 Framework）**：
   - `crates/karta-treesitter` 只允许依赖 `karta-core` 与 `tree-sitter`（共享解析器运行期）。
   - **严禁**依赖任何具体语言 grammar（如 `tree-sitter-rust` / `tree-sitter-javascript` 等）。
   - **严禁**出现 `Language` 枚举分支、`LangSpec`、导入路径策略、内建符号表或任何 AST 遍历控制流（`Walker` / `visit_*` / `scan_bodies`）。
   - 非测试源码总行数硬上限 **≤ 250 行**，只提供无状态的解析入口与节点/文本/签名读取原语。
3. **6 个语言 crate 彻底独立、零耦合**：
   - `karta-rust`、`karta-js`、`karta-python`、`karta-go`、`karta-java`、`karta-cpp` **彼此平权且严禁互相依赖**；只能向下依赖 `karta-core` 与（当前使用 tree-sitter 时）`karta-treesitter`。
   - 所有语言 crate **严禁**依赖 `karta-artifacts`、`karta-mcp`、`karta-cli`、`karta-viz-server` 或 `karta-viz-web`。
   - 每一门语言完全握有自己的 AST 遍历控制权、作用域规则、字段提取、局部变量推断与导入路径解析逻辑，不得再引入跨语言的统一遍历器或全局开关表。
4. **安全与卫生红线**：
   - 所有解析器维持单文件无状态、零磁盘 I/O、零网络、不执行被索引仓库代码。
   - 全仓保持 `#![forbid(unsafe_code)]`；库代码零 `unwrap` / `expect`、零 `println!` / `eprintln!`；所有产出经稳定排序或有序容器保证确定性。
5. **无历史包袱原则**：
   - Step 6 切换完毕后**彻底删除** `crates/karta-langs` 目录并从工作区移除；**禁止**保留转发型 `karta-langs` 空壳 crate，**禁止**保留 `LangSpec` 兼容垫片或双轨运行开关。
6. **零行为回归**：
   - 本次重构属于内部架构拆分，**不改动** `FileFragment` 产出语义，`EXTRACTOR_VERSION` 保持不变。
   - 重构前后，`karta-rust` 差分测试（[differential.rs](../crates/karta-rust/tests/differential.rs)）逐项通过；各语言在等量夹具上的节点、边与 `UnresolvedRef` 集合与拆分前逐条等价；本仓自举 `karta verify --min-precision 0.99` 继续保持 100.0% 位置精度与身份可解释率。

---

## 1. 现状诊断与核心架构决策

### 1.1 现状痛点（按文件量化）

当前语言解析层被历史演进割裂为「`karta-rust` 单语言专用实现 + `karta-langs` 六语言大杂烩」两条平行路径：

| 维度 | `crates/karta-rust` | `crates/karta-langs` | 架构问题 |
|---|---|---|---|
| **定位** | 独立 Rust 解析器 | 除 Rust 之外 6 门语言的聚合 crate | 按「Rust vs 非 Rust」不对称划分，新语言与 Rust 无法平权演进 |
| **遍历主文件** | [walk.rs](../crates/karta-rust/src/walk.rs)（937 行） | [walk.rs](../crates/karta-langs/src/walk.rs)（1459 行） | 两边各写一套 `Walker`、三段流程（`prescan` → 条目 → `scan_bodies`）、符号表、同文件消歧与 `make_id`，改一项纪律需双份同步 |
| **声明层膨胀** | 无（全部逻辑直接写死在 Rust 遍历中） | [spec.rs](../crates/karta-langs/src/spec.rs)（128 行）+ [specs.rs](../crates/karta-langs/src/specs.rs)（529 行） | `LangSpec` 已长满单语言特判字段：`cpp_declarator_names`、`arrow_variables`、`package_scope`、`MemberCall::PackageQualifier`/`UpperTypeQualifier`、`ImportStyle::Java`/`GoPackage` |
| **语言逻辑外泄** | 内聚于 `karta-rust` | 全部混入通用 `walk.rs` | `record_parameter_properties`（TS）、`record_python_fields` / `record_python_init_fields`（Python）、`java_targets`（Java）、`go_targets`（Go）、`cpp_name`（C++）已塞爆通用引擎 |
| **构建裁剪与演进** | 可单独引 `karta-rust` | 一旦引入即强绑 6 套 C grammar | 若后续某门语言接入专有前端（如 TS 接 Oxc、Python 接专有语义分析器），在 `karta-langs` 内既无法优雅隔离依赖，又会拖垮其他 5 门语言 |

实操层面上，这种架构处于最差中间态：**既重复维护了两条遍历路径，又把 6 门异构语言硬绑在同一套逐渐失控的通用框架里。**

### 1.2 核心设计原则

> **控制权归各语言，纪律归薄底座（Library/Toolkit，而非 Framework）。**

1. **图谱纪律上收至 `karta-core`（引擎无关）**：稳定 ID 拼装、作用域栈、符号表登记、同文件词法消歧与限定路径收窄纪律、本地定义感知的内建名过滤、局部变量遮蔽与 `FileFragment` 去重产出，**不依赖任何语法解析器**，统一收敛为 `karta_core::extract::FragmentBuilder`。未来即便某语言从 tree-sitter 换成 Oxc 或 SCIP 导入器，依然直接复用这份协议纪律。
2. **语法工具下沉为极薄 `karta-treesitter`**：仅抽取多语言都绕不开的 tree-sitter 样板原语（创建 `Parser`、取命名子节点、1 基行号、UTF-8 裁剪、单行签名截断），不含任何遍历骨架或语言判断。
3. **AST 控制权 100% 还给各语言 crate**：每门语言独占一个平等的 provider crate，自行决定何时预扫描、如何递归容器、如何提取字段与局部变量类型、如何展开导入候选。彼此之间连 `Cargo.toml` 都互不可见。

### 1.3 四项关键边界决策

| 决策点 | 结论 | 理由 |
|---|---|---|
| **1. tree-sitter 薄工具层命名** | 命名为 **`karta-treesitter`**（crate 名）/ `karta_treesitter` | 若叫 `karta-ts` 会与 TypeScript 混淆；`karta-treesitter` 直白表达「仅限 tree-sitter 原语」的职责边界 |
| **2. JavaScript 与 TypeScript 是否拆分** | 合并为 **`karta-js`**（同时导出 `JsExtractor`、`TsExtractor`、`extractors()`） | `.js`/`.jsx`/`.mjs`/`.cjs` 与 `.ts`/`.tsx` 共享同一套词法、箭头函数变量声明、JSX 组件调用、相对路径及 ESM `./x.js` → `x.ts/.tsx` 回退规则；且未来若迁往 Oxc 前端，也是单一 JS/TS 解析栈整包替换，拆成两份只会人工复制同一份前端逻辑 |
| **3. 是否保留 `karta-langs` 作为聚合转发 crate** | **否，彻底删除** | 全仓调用 `karta_langs` 注册解析器的地方只有 3 处（`karta-cli` 1 处 + `karta-artifacts` 集成测试 2 处）。保留空壳聚合 crate 只会引入无意义的包装层，而且会挡住 `karta-cli` 通过 Cargo features 按语言裁剪二进制的能力 |
| **4. 纪律层放 `karta-core` 还是独立 crate** | **放进 `karta-core::extract::builder`** | `FragmentBuilder` 仅依赖 `std` 与 `karta-core` 自己的 `Node`/`Edge`/`UnresolvedRef`/`FileFragment`；放进 core 避免引入多余 crate，同时保持 `--no-default-features` 与 WASM 零污染 |

---

## 2. 目标目录与依赖拓扑

### 2.1 目标工作区结构

```text
crates/
  karta-core/              # 核心图模型、Extractor 接口、FragmentBuilder（纪律层）、索引/链接/查询/视图
    src/
      extract.rs           # 保持原路径：定义 Extractor/Language/规范 ID，导出 builder 模块
      extract/
        builder.rs         # [新增] 引擎无关纪律层：FragmentBuilder、LocalBindings、QualifierPolicy
  karta-treesitter/        # [新增] 极薄 tree-sitter 辅助库（≤250 行，无语言 grammar，无遍历流）
  karta-rust/              # 独立 Rust provider（RustExtractor；迁移至 FragmentBuilder + karta-treesitter）
  karta-js/                # [新增] 独立 JS/TS provider（JsExtractor + TsExtractor + extractors()）
  karta-python/            # [新增] 独立 Python provider（PythonExtractor）
  karta-go/                # [新增] 独立 Go provider（GoExtractor）
  karta-java/              # [新增] 独立 Java provider（JavaExtractor）
  karta-cpp/               # [新增] 独立 C/C++ provider（CppExtractor）
  karta-artifacts/         # 非 AST 制品提取（不变）
  karta-mcp/               # MCP 服务（不变，dev-dep 仅保留 karta-rust）
  karta-viz-server/        # 只读 HTTP Bridge（不变）
  karta-viz-web/           # WASM 纯内存绑定（不变：default-features = false 依赖 core）
  karta-cli/               # CLI 入口（按 Cargo feature 装配各语言 provider）
  (删除 crates/karta-langs)
```

### 2.2 严格向下依赖拓扑

```mermaid
flowchart TB
  cli["karta-cli"]
  mcp["karta-mcp"]
  srv["karta-viz-server"]
  web["karta-viz-web (WASM)"]
  art["karta-artifacts"]

  rust["karta-rust"]
  js["karta-js"]
  py["karta-python"]
  go["karta-go"]
  java["karta-java"]
  cpp["karta-cpp"]

  ts["karta-treesitter (≤250行原语)"]
  core["karta-core (+ extract::builder)"]

  cli --> mcp
  cli --> srv
  cli --> art
  cli --> rust & js & py & go & java & cpp
  cli --> core

  mcp --> art
  mcp --> core
  srv --> core
  web --> core
  art --> core

  rust & js & py & go & java & cpp --> ts
  rust & js & py & go & java & cpp --> core
  ts --> core
```

> **核心不变量**：
> - `karta-core` 与 `karta-viz-web` 的依赖树中**永远不出现** `karta-treesitter` 或任意语言 crate；
> - 6 个语言 crate 之间**水平零连边**；
> - `karta-treesitter` 绝不向上了解任何语言特性。

### 2.3 根 `Cargo.toml` 与 `karta-cli/Cargo.toml` 规划

根 [Cargo.toml](../Cargo.toml) `members` 更新为（移除 `crates/karta-langs`，加入 `karta-treesitter` 与 5 个新语言 crate）：

```toml
[workspace]
resolver = "3"
members = [
    "crates/karta-core",
    "crates/karta-treesitter",
    "crates/karta-artifacts",
    "crates/karta-mcp",
    "crates/karta-cli",
    "crates/karta-rust",
    "crates/karta-js",
    "crates/karta-python",
    "crates/karta-go",
    "crates/karta-java",
    "crates/karta-cpp",
    "crates/karta-viz-web",
    "crates/karta-viz-server",
]
```

[crates/karta-cli/Cargo.toml](../crates/karta-cli/Cargo.toml) 通过 Cargo features 显式声明可选语言包（默认全部开启，支持嵌入端按需裁剪）：

```toml
[features]
default = ["lang-rust", "lang-js", "lang-python", "lang-go", "lang-java", "lang-cpp"]
lang-rust = ["dep:karta-rust"]
lang-js = ["dep:karta-js"]
lang-python = ["dep:karta-python"]
lang-go = ["dep:karta-go"]
lang-java = ["dep:karta-java"]
lang-cpp = ["dep:karta-cpp"]

[dependencies]
karta-core = { path = "../karta-core" }
karta-artifacts = { path = "../karta-artifacts" }
karta-mcp = { path = "../karta-mcp" }
karta-viz-server = { path = "../karta-viz-server" }
karta-rust = { path = "../karta-rust", optional = true }
karta-js = { path = "../karta-js", optional = true }
karta-python = { path = "../karta-python", optional = true }
karta-go = { path = "../karta-go", optional = true }
karta-java = { path = "../karta-java", optional = true }
karta-cpp = { path = "../karta-cpp", optional = true }
clap = { workspace = true }
notify = { workspace = true }
serde_json = { workspace = true }
```

### 2.4 `karta.arch.toml` 目标架构守护规则

重构完成后，[karta.arch.toml](../karta.arch.toml) 用显式模块与规则锁死每一门语言的隔离性：

```toml
# 移除原 langs 模块，新增 treesitter / js / python / go / java / cpp 六个模块：
[[modules]]
id = "treesitter"
label = "tree-sitter 薄辅助库"
include = ["crates/karta-treesitter/**"]

[[modules]]
id = "rust"
label = "Rust 解析器"
include = ["crates/karta-rust/**"]

[[modules]]
id = "js"
label = "JS/TS 解析器"
include = ["crates/karta-js/**"]

[[modules]]
id = "python"
label = "Python 解析器"
include = ["crates/karta-python/**"]

[[modules]]
id = "go"
label = "Go 解析器"
include = ["crates/karta-go/**"]

[[modules]]
id = "java"
label = "Java 解析器"
include = ["crates/karta-java/**"]

[[modules]]
id = "cpp"
label = "C/C++ 解析器"
include = ["crates/karta-cpp/**"]
```

对应的 `[[allow]]` 与 `[[forbid]]` 规则矩阵：

| `from` | `[[allow]]` | 新增 `[[forbid]]` |
|---|---|---|
| `treesitter` | `core` | `rust` / `js` / `python` / `go` / `java` / `cpp` / `artifacts` / 宿主全部禁止 |
| 各语言（`rust`/`js`/`python`/`go`/`java`/`cpp`） | `core`, `treesitter` | 禁止互相引用（其余 5 门语言全部 `forbid`）；禁止 `artifacts`、`mcp`、`cli`、`viz_server`、`viz_web` |
| `cli` | `core`, `artifacts`, `treesitter`(不需直连，可不列), 6 个语言, `mcp`, `viz_server` | — |
| `viz_web` | `core` | `treesitter` 与全部 6 个语言（沿用既有的逐项 `forbid` 清单） |
| `core` | 无 | 保持 `to = "*"` |

---

## 3. 引擎无关纪律层设计（`karta-core::extract::builder`）

### 3.1 模块挂载方式

严格遵循仓库约束：**保留 [crates/karta-core/src/extract.rs](../crates/karta-core/src/extract.rs) 原文件与全部既有公开 API**，仅在文件内新增：

```rust
mod builder;

pub use builder::{
    DeclaredItem, FragmentBuilder, LocalBindings, QualifierPolicy, dir_of, make_symbol_id,
    strip_quotes,
};
```

并在 `crates/karta-core/src/lib.rs` 中一并重导出上述类型，供所有外部语言 crate（以及未来 `karta-scip` 或非 tree-sitter 前端）直接 `use karta_core::...` 使用。经预先核对，`extract.rs` 当前无同名 `builder` 符号或子目录，不存在冲突。

### 3.2 完整公开类型与函数契约

```rust
//! 引擎无关的单文件抽取纪律层（`crates/karta-core/src/extract/builder.rs`）。
//!
//! 职责：
//! - 稳定节点 ID 与路径字符串纯函数；
//! - 本文件符号登记、定义感知内建过滤、局部绑定遮蔽；
//! - 同文件词法作用域解析与限定路径防误连纪律；
//! - 去重产出 `FileFragment`。
//!
//! 边界：不感知任何 AST 节点、语法库或磁盘路径。

/// 限定路径解析策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualifierPolicy {
    /// 通用策略（JS/TS/Python/C++/Java/Go）：
    /// `qualifier` 至少保留 1 个限定段（禁止退化成 "当前作用域 + 名字"），
    /// 过滤 `self` / `cls` 段后匹配 `scope + qualifier[..depth]` 与 `qualifier.last()`。
    Standard,
    /// Rust 路径策略：
    /// 处理前导 `crate`（清零基作用域并允许退到根）、`self`（保留当前基作用域并允许退到根）、
    /// `super`（弹栈并允许退到根）、`Self`（展开当前类型作用域并允许退到根）；
    /// 不含上述显式前缀时同样强制至少保留 1 个限定段，防止 `Cell::new()` 误连 `App::new()`。
    RustPath,
}

/// 本文件已登记的一个符号摘要（只读查询用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredItem {
    pub name: String,
    pub id: NodeId,
    pub kind: NodeKind,
}

/// 函数/方法体内的局部变量与显式类型标注记录。
#[derive(Debug, Default, Clone)]
pub struct LocalBindings {
    names: HashSet<String>,
    types: HashMap<String, String>,
}

impl LocalBindings {
    pub fn new() -> Self;
    /// 记录局部名与可选静态类型；跳过空名与非字母/下划线开头的噪声文本。
    pub fn note(&mut self, name: &str, ty: Option<String>);
    /// 是否是当前函数体内的局部变量/参数/闭包绑定（命中时自由调用不得连到同名全局函数）。
    pub fn contains(&self, name: &str) -> bool;
    /// 查询变量的显式类型短名（用于 `store.get()` 等已知 receiver 方法调用）。
    pub fn type_of(&self, name: &str) -> Option<&str>;
}

/// 工作区相对路径的目录部分（`/` 分隔，无目录返回 `""`）。
pub fn dir_of(path: &str) -> &str;

/// 去掉字面量首尾成对单/双引号（并 trim 空白）。
pub fn strip_quotes(text: &str) -> &str;

/// 由文件相对路径、作用域链与符号名拼装稳定 `NodeId`：
/// - `scope` 为空 → `<file>::<name>`
/// - `scope` 非空 → `<file>::<scope.join("::")>::<name>`
pub fn make_symbol_id(file: &str, scope: &[String], name: &str) -> NodeId;

/// 单文件抽取构建器（封装图谱协议纪律，不持有遍历控制流）。
pub struct FragmentBuilder<'a> { /* ... */ }

impl<'a> FragmentBuilder<'a> {
    pub fn new(file: &'a str, language: &'static str) -> Self;
    pub fn file(&self) -> &'a str;

    // ---- 作用域栈管理（各语言遍历器自主驱动） ----
    pub fn scope(&self) -> &[String];
    pub fn push_scope(&mut self, segment: String);
    pub fn pop_scope(&mut self) -> Option<String>;
    pub fn scope_len(&self) -> usize;
    pub fn truncate_scope(&mut self, len: usize);

    // ---- 符号表与预扫描 ----
    /// 在预扫描阶段登记“本文件定义的类型名 → 节点 ID”（供定义感知内建过滤与 `impl` 归属）。
    pub fn prescan_type(&mut self, name: &str, id: &NodeId);
    /// 本文件是否声明了同名类型（命中时即使名字在 `BUILTINS` 表中也不得过滤）。
    pub fn has_local_type(&self, name: &str) -> bool;
    /// 若本文件恰有一个同名类型，返回其 `NodeId`（Rust 跨/同文件 `impl` 归属判定）。
    pub fn unique_type(&self, name: &str) -> Option<NodeId>;
    /// 当前是否已产出该 `NodeId`。
    pub fn contains_node(&self, id: &NodeId) -> bool;

    /// 构造标准 `NodeId` 并写入 `Node`（`end_line = end_line.max(line)`，`language = Some(lang)`），
    /// 同时登记到本文件符号表；返回生成的 `NodeId`。
    #[allow(clippy::too_many_arguments)]
    pub fn push_symbol(
        &mut self,
        id: NodeId,
        name: &str,
        kind: NodeKind,
        line: u32,
        end_line: u32,
        signature: Option<String>,
    ) -> NodeId;

    // ---- 边与未解析引用 ----
    /// 写入一条置信度为 `EXTRACTED` 的边（`file: Some(self.file)`）。
    pub fn push_edge(&mut self, src: NodeId, dst: NodeId, relation: Relation, line: u32);

    /// 写入文件级导入边（`file:<self.file>` --[imports]--> `file:<target>`）。
    /// 支持 Go/Java 包级目录候选 `target`（以 `/` 结尾，交由 `index` 归一化为 `dir:<path>`）。
    pub fn push_file_import(&mut self, target: &str, line: u32);

    /// 压入一条待跨文件链接的 `UnresolvedRef`。
    pub fn push_unresolved(
        &mut self,
        src: &NodeId,
        relation: Relation,
        name: &str,
        qualifier: &str,
        line: u32,
    );

    // ---- 统一消歧与发射原语 ----
    /// 按“词法作用域链（`qualifier` 为空）→ 限定路径（`QualifierPolicy`）→ 本文件唯一同名”
    /// 在本文件内解析兼容种类的目标节点：
    /// - `Relation::Calls` 仅匹配 `Function | Method`
    /// - `Relation::References | Relation::HasField | Relation::Implements | Relation::Inherits`
    ///   仅匹配 `Struct | Enum | Trait | TypeAlias`
    pub fn resolve_in_file(
        &self,
        name: &str,
        qualifier: &str,
        scope: &[String],
        relation: Relation,
        policy: QualifierPolicy,
    ) -> Option<NodeId>;

    /// 统一发射调用边或未解析引用：
    /// - 空名直接返回；
    /// - `check_locals == true` 且命中 `locals.contains(name)` 时直接丢弃（局部变量/闭包防撞车）；
    /// - 否则调用 `resolve_in_file`，命中落 `EXTRACTED` 边，未命中记录 `UnresolvedRef`。
    #[allow(clippy::too_many_arguments)]
    pub fn emit_call(
        &mut self,
        owner: &NodeId,
        scope: &[String],
        locals: &LocalBindings,
        check_locals: bool,
        name: &str,
        qualifier: &str,
        line: u32,
        policy: QualifierPolicy,
    );

    /// 统一发射类型关系（`References` / `HasField` / `Implements` / `Inherits`）：
    /// - 空名或 `Self`/`self`/`cls`/`this` 跳过；
    /// - 定义感知过滤：若 `is_builtin(name)` 为真且 `!self.has_local_type(name)` 跳过；
    /// - 尝试 `resolve_in_file`：命中且 `target != *owner` 落 `EXTRACTED` 边，未命中且允许跨文件时记 `UnresolvedRef`；
    /// - 注：`target == *owner` 时直接跳过不记 `UnresolvedRef`（避免自引用循环噪音）。
    #[allow(clippy::too_many_arguments)]
    pub fn emit_type_relation(
        &mut self,
        owner: &NodeId,
        name: &str,
        qualifier: &str,
        relation: Relation,
        line: u32,
        is_builtin: bool,
        policy: QualifierPolicy,
    );

    /// 结束单文件抽取，返回 `FileFragment`。
    pub fn finish(self) -> FileFragment;
}
```

### 3.3 统一两处细微差异的口径说明

合并两套 `Walker` 纪律时，预先比对现有 `karta-rust/src/walk.rs` 与 `karta-langs/src/walk.rs`，仅存在两处细微差异，本方案提前锁定处理方式：

1. **`resolve_in_file` 对目标 `NodeKind` 的校验**：
   - 旧 `karta-langs` 在作用域/限定路径查找时对 `known` 同步校对了 `accepts(item.kind)`（`Calls` 只认函数/方法，类型关系只认类型）；旧 `karta-rust` 仅在同名兜底分支校验了 `kind`，作用域命中分支直接查 `known`。
   - **统一口径**：`FragmentBuilder::resolve_in_file` 统一要求 `accepts(item.kind)`。唯一需在 Step 3 核对的是当函数与类型同名（如 Rust 元组结构体 `struct Foo(u32)` 同时作构造函数调用 `Foo(1)`，或某类型和函数撞名）时，是否在 `karta-rust` 既有单测/差分快照中有影响。由于 `FileFragment` 中只记录 `NodeKind::Struct` 而非 `Function`，`Foo(1)` 构造调用原本也不应连成函数 `calls` 边；Step 3 落地时通过 `differential.rs` 与自举快照实测锁定。
2. **包级目录导入的尾斜杠约定**：
   - Go 与 Java 的目录候选（如 `pkg/util/`、`com/example/`）调用 `push_file_import(&dir, line)` 时 `target` 以 `/` 结尾，`dst` 生成 `file:pkg/util/`。`FragmentBuilder::push_file_import` 保持原样字符串拼接，不剥离尾斜杠，确保 `karta_core::index` 的 `dir:` 转换协议零改动。

---

## 4. 极薄 tree-sitter 辅助库设计（`crates/karta-treesitter`）

### 4.1 `crates/karta-treesitter/Cargo.toml`

```toml
[package]
name = "karta-treesitter"
description = "Thin, grammar-agnostic tree-sitter helpers for karta language providers"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[dependencies]
karta-core = { path = "../karta-core" }
tree-sitter = { workspace = true }
```

### 4.2 公开接口（`crates/karta-treesitter/src/lib.rs`，≤ 150 行）

仅提供 7 个纯辅助函数（加上 `pub use tree_sitter::{Language as TsLanguage, Node as TsNode, Tree};` 方便调用方无需重声明底层类型，语言 crate 仍各自传自己的 grammar 常量进来）：

```rust
#![forbid(unsafe_code)]

use karta_core::{KartaError, Result};
use tree_sitter::{Language as TsLanguage, Node as TsNode, Parser, Tree};

/// 用调用方传入的 grammar 解析单段源码；失败返回 `KartaError::Unsupported`。
pub fn parse(grammar: TsLanguage, path: &str, source: &str) -> Result<Tree>;

/// 节点的全部具名子节点。
pub fn named_children<'tree>(node: TsNode<'tree>) -> Vec<TsNode<'tree>>;

/// 节点起始行（1 基）。
pub fn line_of(node: TsNode<'_>) -> u32;

/// 节点结束行（1 基，至少等于起始行）。
pub fn end_line_of(node: TsNode<'_>) -> u32;

/// 读取节点源码文本并 trim，非 UTF-8 或空串返回 `None`。
pub fn text_opt(node: TsNode<'_>, source: &str) -> Option<String>;

/// 读取节点源码文本并 trim，失败返回空串。
pub fn text_of(node: TsNode<'_>, source: &str) -> String;

/// 抽取单行签名（截断到 `body` 字段或首个 `{`/`;`，折叠空白，可选按字符数截断）。
/// - `max_chars = Some(160)`：超出时截断并追加 `"..."`（JS/TS/Py/Cpp/Java/Go 当前口径）；
/// - `max_chars = None`：不追加省略号（Rust 当前口径，`signature_text`）。
pub fn signature_of(
    node: TsNode<'_>,
    value: Option<TsNode<'_>>,
    source: &str,
    max_chars: Option<usize>,
) -> Option<String>;
```

**守门清单（CI Review 核对）**：
- `crates/karta-treesitter/src/lib.rs` 中不得出现任何语言名字符串（`"rust"`、`"python"` 等）、不得出现 AST 节点种类字符串（`"function_definition"`、`"call_expression"` 等）、不得出现 `karta_core::Language` 或 `NodeKind`。

---

## 5. 六个独立语言 Crate 详细映射设计

每个语言 crate 彻底拥有自己的文件结构、测试夹具与语义演化空间；内部**统一推荐**采用清晰的 4–5 模块结构（按语言实际复杂度微调，不强求空文件）：

```text
crates/karta-<lang>/
  Cargo.toml               # 仅依赖 karta-core + karta-treesitter + 对应 tree-sitter-<lang>
  src/
    lib.rs                 # Extractor impl & 公共导出
    walk.rs                # 本语言独有的 AST 遍历、字段/局部收集、调用分派（直接用 FragmentBuilder）
    paths.rs               # 本语言模块/导入候选映射 + 类型名归一化
    builtins.rs            # 本语言标准库/prelude 过滤表（若短小可并入 paths.rs）
    tests.rs               # 从原 karta-rust/src/tests.rs 或 karta-langs/src/tests.rs 迁来的单测
  tests/
    cross_file.rs          # 本语言的跨文件索引与链接集成测试
```

### 5.1 六语言 Crate 详表

| Crate | 依赖的 grammar crate | 对外导出 | 迁入的现有源码与测试 | 各自独有的语言特性（互不牵扯） |
|---|---|---|---|---|
| **`karta-rust`** | `tree-sitter-rust` | `RustExtractor` | 原位重构 `walk.rs`（937 行删减至 ~480 行，共用 `FragmentBuilder` + `karta-treesitter`）；保留 `paths.rs`、`tests.rs`、`tests/cross_file.rs`、`tests/differential.rs` 与夹具 `fixtures/` | `impl` 不单独建节点（方法挂在目标类型作用域下）、`impl Trait for Type` 取 trait 行号、`mod foo;` vs 内联 `mod`、完整 `use` 树展开（`a::{b, c as d, *}`）、workspace crate `-`/`_` 双拼与 `crate_root` 推断、`let`/参数显式类型标注、`QualifierPolicy::RustPath` |
| **`karta-js`** | `tree-sitter-javascript`、`tree-sitter-typescript` | `JsExtractor`、`TsExtractor`、`extractors()` | 从 `karta-langs` 迁出 `JS_BUILTINS`、`TS_BUILTINS`、`relative_candidates`、`.tsx` grammar 选择、箭头函数变量/类字段（`const f = () => {}`）、JSX 组件调用、`class`/`abstract class`/`interface`/`type`/`enum`/`namespace`、TS 字段与构造参数属性（`public`/`private`/`protected`/`readonly`）、`extends`/`implements` 抽取 | **可独立深化**：TS/JS 导入扩展（`tsconfig.json` `paths`/barrel `export *`），甚至**未来可整包切换至 `oxc_parser` + `oxc_semantic` + `oxc_resolver` 而不影响其他任何 crate**（移除 `karta-treesitter` 依赖，保留 `FragmentBuilder`） |
| **`karta-python`** | `tree-sitter-python` | `PythonExtractor` | 从 `karta-langs` 迁出 `PYTHON_BUILTINS`、`dotted_candidates`（支持 `from .`/`..` 退级与 `__init__.py`）、`class_definition`/`function_definition`、基类列表 `inherits`、类顶层注解与 `__init__` 内 `self.attr: Type` 的 `HasField` 抽取 | **可独立深化**：Python 装饰器、类型注解字符串前向引用、异步协程、`__all__` 重导出链、虚拟环境/PEP 420 包路径规则 |
| **`karta-go`** | `tree-sitter-go` | `GoExtractor` | 从 `karta-langs` 迁出 `GO_BUILTINS`、`go_import_dirs`、文件级 `package_clause` 自动压栈、函数/方法接收者作用域提取（`func (s *Server) Start()`）、Go `struct` 命名字段与嵌入类型（Embedded Types → `HasField`）、外部选择器 `pkg.Func()` 与本地包符号收窄 | **可独立深化**：`go.mod` 模块前缀匹配、Go 隐式接口满足候选、结构体方法提升、多文件同包耦合优化 |
| **`karta-java`** | `tree-sitter-java` | `JavaExtractor` | 从 `karta-langs` 迁出 `JAVA_BUILTINS`、`java_import_candidates`（4 源码根尝试 + 通配符 `file:<dir>/` + `package` 隐式目录导入）、`class`/`record`/`interface`/`@interface`/`enum`、构造/紧凑构造、类字段与 record component、Java 首字母大写静态调用 `Helper.run()`、无前缀同作用域隐式 `this` 调用 | **可独立深化**：Javadoc/注解关系、内部类、`import static`、Maven/Gradle 多模块源码根识别、未来扩展 Kotlin 独立分支 |
| **`karta-cpp`** | `tree-sitter-cpp` | `CppExtractor` | 从 `karta-langs` 迁出 `CPP_BUILTINS`、`include_candidates`（`#include "x.h"` 同时给出 `.cpp`/`.cc`/`.cxx` 候选，跳过 `<...>`）、`cpp_name` 声明符剥离与 `Foo::bar` 限定作用域恢复、`class`/`struct`/`union`/`enum`/`typedef`/`using`、`qualified_identifier` 嵌套容器展开 | **可独立深化**：头文件声明与实现定义合并、`using namespace`、模板/特化与宏边界控制 |

### 5.2 各语言 `tests.rs` 与 `cross_file.rs` 拆分清单

原 [crates/karta-langs/src/tests.rs](../crates/karta-langs/src/tests.rs) 的 13 个单测按语言一对一迁移（一个不漏）：

- `karta-js/src/tests.rs` ← `javascript_items_and_calls`、`typescript_interfaces_and_types`、`tsx_extracts_jsx_calls_interface_trait_implements_and_signatures`、`typescript_fields_and_parameter_properties_are_has_field` + `relative_specifiers_expand_like_bundlers`、`bare_specifiers_are_external`（来自 `paths.rs`）
- `karta-python/src/tests.rs` ← `python_classes_functions_and_imports`、`python_annotated_class_and_init_fields_are_has_field` + `python_dotted_modules`
- `karta-go/src/tests.rs` ← `go_external_selectors_do_not_become_local_calls`、`go_package_scope_and_methods`、`go_struct_fields_and_embedded_types_are_has_field` + `go_imports_become_directory_suffixes`
- `karta-java/src/tests.rs` ← `java_package_and_items`、`java_class_and_record_fields_are_has_field` + `java_imports_try_source_roots`、`java_wildcards_become_directories`
- `karta-cpp/src/tests.rs` ← `cpp_functions_classes_and_includes`、`cpp_field_templates_and_pointers_are_unwrapped` + `cpp_includes`

原 [crates/karta-langs/tests/cross_file.rs](../crates/karta-langs/tests/cross_file.rs) 中的 5 门语言跨文件索引与链接断言（JS/TS、Python、C++、Java、Go）分别拆入对应语言 crate 的 `tests/cross_file.rs`；同时在 `crates/karta-cli/tests/multi_lang_e2e.rs` 新增一份混合多语言工作区端到端测试，验证不同语言共存同一仓库时 `coverage` 与跨语言链接隔离纪律（如 Go `Duration` 不误连 TS `Duration`）。

---

## 6. 宿主、测试夹具与治理同步清单

### 6.1 宿主与测试引用点（经全仓搜索确认共 5 处）

1. **`crates/karta-cli/src/main.rs`**：
   ```rust
   /// 宿主注册解析器的地方:各语言 provider 按特性注入 core,核心不认具体语法。
   fn registry() -> ExtractorRegistry {
       let mut registry = ExtractorRegistry::new();
       #[cfg(feature = "lang-rust")]
       registry.register(Box::new(karta_rust::RustExtractor::new()));
       #[cfg(feature = "lang-js")]
       for extractor in karta_js::extractors() {
           registry.register(extractor);
       }
       #[cfg(feature = "lang-python")]
       registry.register(Box::new(karta_python::PythonExtractor::new()));
       #[cfg(feature = "lang-go")]
       registry.register(Box::new(karta_go::GoExtractor::new()));
       #[cfg(feature = "lang-java")]
       registry.register(Box::new(karta_java::JavaExtractor::new()));
       #[cfg(feature = "lang-cpp")]
       registry.register(Box::new(karta_cpp::CppExtractor::new()));
       registry
   }
   ```
2. **`crates/karta-artifacts/Cargo.toml`（`dev-dependencies` 按需收敛）**：
   - 核查 [data_e2e.rs](../crates/karta-artifacts/tests/data_e2e.rs) 与 [self_bootstrap.rs](../crates/karta-artifacts/tests/self_bootstrap.rs) 的夹具语言范围：前者使用 Rust / TS / Python / SQL / Prisma，后者使用真实 TS（`client.ts`）+ Rust（`api.rs`、`tools.rs`）。
   - 因此 `karta-artifacts` 的 `dev-dependencies` 收敛为仅依赖 `karta-rust`、`karta-js`、`karta-python`（不再引入用不到的 Go/Java/Cpp grammar 加速测试编译）。
3. **`crates/karta-mcp/Cargo.toml`**：
   - 保持不变（`dev-dependencies` 仅依赖 `karta-rust`），继续确保 [contracts_registration.rs](../crates/karta-mcp/tests/contracts_registration.rs) 通过。
4. **`karta-artifacts` 内两个集成测试的 `language_registry()`**：
   - `self_bootstrap.rs` 注册 `karta_rust::RustExtractor` + `karta_js::extractors()`；
   - `data_e2e.rs` 注册 `karta_rust::RustExtractor` + `karta_js::extractors()` + `karta_python::PythonExtractor`。

### 6.2 `.github/workflows/ci.yml` 依赖隔离校验升级

在 [ci.yml](../.github/workflows/ci.yml) 的「依赖隔离（WASM 侧）」步骤中，补齐对 `karta-treesitter` 与 6 语言互隔离的硬门禁：

```bash
# 1. WASM 与 core --no-default-features 禁止出现 tree-sitter 与语言 crate
if cargo tree -p karta-viz-web | grep -E '(notify|toml|sqlparser|karta-artifacts|karta-treesitter|tree-sitter) v[0-9]'; then
  echo "::error::karta-viz-web 依赖树被污染"
  exit 1
fi
if cargo tree -p karta-core --no-default-features | grep -E '(notify|toml|sqlparser|ignore|karta-treesitter|tree-sitter) v[0-9]'; then
  echo "::error::karta-core --no-default-features 依赖树被污染"
  exit 1
fi

# 2. 6 个语言 crate 彼此互不依赖（且不得拉入任何其他语言或 artifacts/mcp）
for pkg in karta-rust karta-js karta-python karta-go karta-java karta-cpp; do
  others=$(printf '%s\n' karta-rust karta-js karta-python karta-go karta-java karta-cpp | grep -vx "$pkg" | paste -sd '|')
  if cargo tree -p "$pkg" | grep -E "($others|karta-artifacts|karta-mcp) v[0-9]"; then
    echo "::error::$pkg 跨语言或越层依赖被污染"
    exit 1
  fi
done
```

### 6.3 需同步更新的文档

- [AGENTS.md](../AGENTS.md)：更新 §3 目录清单与依赖方向图（列出 `karta-treesitter` 与 6 个平权语言 crate，写明语言 crate 之间禁止相互依赖；新语言单建平权 crate 或在确认同族后共用，不再向单一巨型 crate 堆砌 spec）。
- [docs/design.md](../docs/design.md)：
  - 更新 §4 总体架构表、自举 Mermaid 图（运行 `karta export --sync docs/design.md` 自动生成并由 `--check` 验证）；
  - 更新 §6.2 与 §6.2.1 标题与模块引用（指向各自独立语言 crate 与测试路径）；
  - 更新 §14.1 夹具路径说明与附录依赖表（登记 `karta-treesitter` 与 6 个语言 crate 的职责与 grammar 归属，移除 `karta-langs`）。
- [README.md](../README.md)：更新架构一览表中的「解析与制品」一行。

---

## 7. 分步实施路线（Step 1 → Step 8）

| 步骤 | 主题 | 关键改动范围 | 每步验收核心 |
|---|---|---|---|
| **Step 1** | 在 `karta-core` 落地引擎无关纪律层 | `karta-core/src/extract.rs`、`extract/builder.rs`(新)、`lib.rs` | `FragmentBuilder` + `QualifierPolicy` + `LocalBindings` 完整单测；`--no-default-features` 与 `wasm32` 全绿 |
| **Step 2** | 新增极薄 `karta-treesitter` 工具库 | `Cargo.toml`、`crates/karta-treesitter/*`(新) | 源码 ≤ 250 行；`parse`/`signature_of` 等单测全绿；`cargo tree` 不含任何语言 grammar |
| **Step 3** | 重构 `karta-rust` 接入薄底座 | `crates/karta-rust/Cargo.toml`、`walk.rs`、`paths.rs`、`lib.rs` | `karta-rust` 全量单测 + `cross_file.rs` + `differential.rs` 逐边零变化通过 |
| **Step 4** | 拆出独立 `karta-js` 与 `karta-python` | `Cargo.toml`、`crates/karta-js/*`(新)、`crates/karta-python/*`(新) | 单测与跨文件测试通过；与旧 `karta-langs` 在对应语言夹具上产出逐条相等断言 |
| **Step 5** | 拆出独立 `karta-go`、`karta-java`、`karta-cpp` | `Cargo.toml`、`crates/karta-go/*`、`karta-java/*`、`karta-cpp/*`(新) | 同上：单测、跨文件测试与旧 `karta-langs` 等价性对照全通过 |
| **Step 6** | 切换宿主注册并彻底删除 `karta-langs` | `karta-cli/*`、`karta-artifacts/*`、删除 `crates/karta-langs/`、根 `Cargo.toml` | `karta-cli` 按默认与 `--no-default-features --features lang-rust` 均可编译；新增多语言混合 `tests/multi_lang_e2e.rs` 通过 |
| **Step 7** | 架构规则、CI 隔离与文档同步 | `karta.arch.toml`、`.github/workflows/ci.yml`、`AGENTS.md`、`docs/design.md`、`README.md` | `karta arch check` 0 违规；`karta export --sync docs/design.md --check` 退出 0；全仓 `cargo tree` 隔离脚本通过 |
| **Step 8** | 全仓 DoD 终验收 | 全仓构建、测试、WASM 包体、自举精度与性能验证 | 对标重构前基线确认精度 100%、WASM 未膨胀、性能无回退 |

> **说明**：Step 4 与 Step 5 执行期间，`karta-langs` 暂时留在工作区作为对照基线，可以写临时对比断言验证「新独立 crate 产出的节点/边/`UnresolvedRef` 与旧 `karta-langs` 逐条相等」，到 Step 6 再连同对照脚手架一并清理删除，保证零静默回归。

### 7.1 各步验收命令（Windows PowerShell 5.1 语法）

**Step 1（核心纪律层）**：
```powershell
cargo test -p karta-core; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo check -p karta-core --no-default-features; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo check -p karta-viz-web --target wasm32-unknown-unknown; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

**Step 2（`karta-treesitter`）**：
```powershell
cargo test -p karta-treesitter; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo tree -p karta-treesitter | Select-String 'tree-sitter-'
```
*(预期 `Select-String` 无任何具体语言 grammar 命中；PowerShell 中用 `@(...).Count -eq 0` 校验。)*

**Step 3（`karta-rust` 迁移）**：
```powershell
cargo test -p karta-rust; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test -p karta-mcp --test contracts_registration; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

**Step 4 & Step 5（5 个新语言 crate 独立构建与测试）**：
```powershell
cargo test -p karta-js -p karta-python; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test -p karta-go -p karta-java -p karta-cpp; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

**Step 6（切换宿主并删除 `karta-langs`）**：
```powershell
cargo check -p karta-cli --no-default-features --features lang-rust; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test -p karta-cli -p karta-artifacts; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

**Step 7 & Step 8（全仓终验收门槛，PowerShell 5.1）**：
```powershell
cargo fmt --all -- --check; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo clippy --workspace --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test --workspace; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo check -p karta-core --no-default-features; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo check -p karta-viz-web --target wasm32-unknown-unknown; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# 使用独立 target 目录编译临时 CLI 二进制，避免 Windows 下文件锁冲突
cargo build --release -p karta-cli --target-dir target\split-gate; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
.\target\split-gate\release\karta.exe index .; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
.\target\split-gate\release\karta.exe verify --min-precision 0.99; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
.\target\split-gate\release\karta.exe export --sync docs/design.md --check; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
.\target\split-gate\release\karta.exe arch check --format sarif > $null; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Remove-Item -Recurse -Force target\split-gate
```

---

## 8. 风险矩阵与防呆清单

| 编号 | 风险点 | 根因说明 | 硬性防呆措施 |
|---|---|---|---|
| **R1** | `resolve_in_file` 种类校验在 Rust 与旧 `karta-langs` 间产生边差异 | 旧 `karta-rust` 在作用域查找时未过滤 `item.kind`，而 `FragmentBuilder` 统一按 `relation` 校验 `Function|Method` 与类型种类 | Step 3 跑 `cargo test -p karta-rust` 时若 `differential.rs` 报错，**禁止**修改 `expected_graph.json`，必须先核对差异节点种类再决定是否在合理处收口 |
| **R2** | Go/Java `dir:` 包级导入边被误归一化丢失尾 `/` | Go/Java 靠 `file:pkg/util/` 的尾斜杠触发 `index` 构造 `dir:` 节点 | `FragmentBuilder::push_file_import` 严禁做 `trim_end_matches('/')`，保持原样拼接 `file:{target}` |
| **R3** | `karta-treesitter` 慢慢退化成第二个 `karta-langs` | 后续实现图省事把 AST 遍历或 `visit_import` 塞进 `karta-treesitter` | 在本设计 §0 立下硬上限（≤ 250 行、禁止 `Language`/`LangSpec`/控制流），Code Review 一票否决 |
| **R4** | `karta-mcp` 契约测试与 `self_bootstrap.rs` 编译路径失效 | `self_bootstrap.rs` 与 `data_e2e.rs` 原先调用 `karta_langs::extractors()` | Step 6 同步更新这两处集成测试的 `dev-dependencies` 与 `language_registry()`，保持 `karta-mcp` 仅 dev-dep `karta-rust` |
| **R5** | WASM 包体误拉入 `karta-treesitter` 或 C 符号表 | 若未把 `builder.rs` 与 `karta-treesitter` 物理隔离，可能误绑 `tree-sitter` 至 `karta-core` | Step 1 与 Step 8 在 CI 强制执行 `cargo tree -p karta-viz-web` 关键字拦截与 `wasm32` 编译门禁 |
| **R6** | 增量缓存被错误失效或保留旧碎片 | 若随意改动节点 ID 规则或 `signature_of` 截断口径，会导致既有 `.karta/graph.json` 行为漂移 | 重构期严格复用 `make_symbol_id` 原格式（`<file>::<scope>::<name>`）与 `signature_of`（Rust `max_chars = None`，其他语言 `Some(160)`），确保产出逐字节一致 |

---

## 9. 未来演进衔接（P3 专有引擎与 `karta-scip`）

拆分到位后，后续多语言深度解析能力可以直接“零冲突插拔”，不再受限于共用框架：

### 9.1 单语言换装专有前端（以 `karta-js` 为例）

当无构建模式下的 `tsconfig.json` `paths` 别名、barrel `export *` 重导出或 `import type` 过滤成为实际痛点时，**只需在 `crates/karta-js` 内部演进**：
- 可选移除 `karta-treesitter` 与 `tree-sitter-javascript`/`typescript`；
- 内部接入纯 Rust 的 `oxc_parser` + `oxc_semantic` + `oxc_resolver`；
- 对外 `JsExtractor` / `TsExtractor` 与 `karta_core::extract::FragmentBuilder` 契约**完全不变**，其余 5 门语言与 `karta-core` 零改动。

### 9.2 P3 编译器级精化通道（独立 `crates/karta-scip`）

针对多态分派、Rust 过程宏、Go 隐式接口嵌入、C++ 模板/ADL 等纯语法静态分析的天然天花板，P3 应跳过常驻 LSP 与高耦合的进程内编译执行（严格遵守「不在服务端执行被索引仓库代码」红线），新增平级 crate **`karta-scip`**（仅依赖 `karta-core` 与离线 Protobuf 解析）：

1. **只读摄入用户/CI 产出的 `.scip` 索引**，不启动构建工具链；
2. 复用现有 AST 解析节点记录的 `line..end_line` 精确边界，执行四步还原管线：
   - **函数区间归属**：将 SCIP 非定义引用匹配到最内层包围符号，合成 `caller -> callee`；
   - **读写角色修正**：对照引用点后的源码赋值上下文修正 `scip-go`/`scip-python` 写操作误标；
   - **名称一致性过滤**：核对引用处字面量与 SCIP 描述符名称，剔除重导出错绑；
   - **单文件实时叠加**：当本地未重跑 SCIP 时，仅对修改过的文件回退为单语言实时 `FileFragment` 并标记陈旧，未改文件保留 SCIP 高可信边。
