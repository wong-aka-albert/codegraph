# codegraph 设计文档

> 状态：P0/P1 已完成,P2 的**多语言**部分已完成
> (JavaScript / TypeScript / Python / C++ / Java / Go),
> 新鲜度闭环已闭合(过期检测、启动时增量索引、后台看守)。图模型/查询/MCP/CLI/外部图导入、
> Rust tree-sitter 解析器、跨文件链接、增量索引、并发解析与取消、精度审计与差分测试均已落地。
> 剩余 P2:多 root 路由、Streamable HTTP、配置分层。
> 读者：本仓开发者、集成 codegraph 的宿主开发者、代码评审者。

## 1. 问题与定位

AI coding agent 每天都在做三类定位：

1. **定义在哪**：这个名字对应哪个文件、哪一行、什么签名；
2. **谁在用它**：改这个函数/类型，谁会受影响；
3. **仓库长什么样**：这个 crate/模块的入口和热点在哪。

`grep` + `read` 能回答第 1 类的文本匹配，但回答不了调用关系、影响面和仓库结构；
全量读文件则代价太高。codegraph 用一个**确定性、可解释、预算化**的图来回答这三类问题，
并且每个答案都带 `file:line`，让 agent 回到源码核实。

交付形态：

- **MCP server（默认）**：进程隔离，任何支持 MCP 的 agent 都能用；
- **Rust 引擎（`codegraph-core`）**：宿主无关，可被 CLI、服务、其他语言嵌入。

## 2. 目标与非目标

### 2.1 目标

- 从源码 AST 构建**符号/引用/调用/导入**图，不依赖 LLM；
- 提供稳定的查询面：找符号、调用者、被调用者、影响面、仓库地图、导入环；
- 每条边有置信度，歧义不猜；
- 索引可增量、可重建、可原子替换；
- 单机、离线、低依赖；大仓库有明确的时间/内存/文件数上限；
- 通过 MCP 暴露给任意 agent，同时保留可嵌入的库接口。

### 2.2 非目标

- 不做 LLM 语义抽取（文档/PDF/图片/视频）；
- 不做 PR 看板、云服务、多人协作；本地只读 Web 工作台与离线 MCP 微视图属于交付面；
- 不在服务端执行被索引仓库的代码，不跑构建脚本；
- 不追求 100% 名字解析精度；宁可漏边，不可造边；
- 不把整张图塞进模型上下文。

## 3. 设计原则

1. **确定性**：同一份源码、同一版本解析器 → 同一份图；输出排序稳定。
2. **可解释**：`EXTRACTED`（AST 直接看到）/`INFERRED`（名字/导入推断）二选一。
3. **保守解析**：解析不到唯一目标就返回候选或丢弃边，绝不猜。
4. **源码锚点**：所有结果带 `file:line`，模型必须能核实。
5. **预算化**：深度、条数、访问节点数、输出 token 都有上限。
6. **失败可降级**：图缺失/损坏 → 明确错误；agent 退回 grep/read。
7. **宿主无关**：核心不认 agent、不认终端、不认 MCP。

## 4. 总体架构

```
┌──────────────────────────────┐
│ MCP client (agent / editor)  │
└──────────────┬───────────────┘
               │ stdio JSON-RPC (NDJSON)
┌──────────────▼───────────────┐
│ codegraph-mcp                │
│  protocol / tools / service  │
└──────────────┬───────────────┘
               │
┌──────────────▼───────────────┐
│ codegraph-core               │
│  model / extract / index     │
│  query / store               │
└──────────────┬───────────────┘
               │ Extractor trait
┌──────────────▼───────────────┐
│ providers                    │
│  codegraph-rust   (Rust)     │
│  codegraph-langs  (JS/TS/Py/C++) │
└──────────────────────────────┘
```

依赖方向严格向下：

| crate | 职责 | 不允许 |
|---|---|---|
| `codegraph-cli` | 参数、终端格式化、进程入口 | 分析逻辑、直接读源码 |
| `codegraph-viz-server` | 本地只读 HTTP Bridge、静态资源与安全源码读取 | 写操作、非回环监听、图算法 |
| `codegraph-viz-web` | 纯内存图查询/视图的 WASM 绑定 | 磁盘 I/O、文件遍历、系统时钟 |
| `codegraph-mcp` | JSON-RPC/MCP、工具调度、图服务 | 图算法、源码解析 |
| `codegraph-core` | 图模型、索引、查询、存储、抽取接口、跨文件链接 | MCP/CLI/异步运行时/宿主类型 |
| `codegraph-rust` | Rust 解析器（parser provider） | 图算法、落盘、查询、打印 |
| `codegraph-langs` | JS/TS/Python/C++/Java/Go 解析器（通用 tree-sitter 引擎 + 语言 spec） | 图算法、落盘、查询、打印 |

可视化只保留 Web/WASM/HTTP 路径，没有原生 GUI 渲染依赖。workspace 最低 Rust 为 1.88，
日常构建使用 stable；仅 WASM 的 `build-std` 尺寸优化使用 nightly `rust-src`。

## 5. 数据模型

### 5.1 节点

```json
{
  "id": "crates/foo/src/lib.rs::Agent::run",
  "label": "run",
  "kind": "method",
  "file": "crates/foo/src/lib.rs",
  "line": 120,
  "end_line": 160,
  "signature": "fn run(&mut self, turn: Turn) -> Result<()>",
  "language": "rust"
}
```

- `id`：稳定身份，不是展示名。文件节点 `file:<rel>`；符号节点
  `<rel>::<作用域>::<名字>`。
- `kind`：`file/module/function/method/struct/enum/trait/impl/type_alias/const/static/macro/unknown`。
- `line/end_line` 1 基；未知为 0。文件节点的 `end_line` 是真实源码行数（空文件按 1 展示），
  行数与文件语言由 `Node::file_with_meta` 一并写入，并在增量复用时保留。
- `file` 一律工作区相对路径、`/` 分隔。
- 测试路径、可见性与入口点分别由 `is_test_heuristic`、`visibility_heuristic`、
  `is_entry_point_heuristic` 从路径和签名确定性派生，不修改图 schema。

### 5.2 边

```json
{
  "src": "crates/foo/src/lib.rs::Agent::run",
  "dst": "crates/foo/src/lib.rs::Session::append",
  "relation": "calls",
  "confidence": "EXTRACTED",
  "file": "crates/foo/src/lib.rs",
  "line": 132
}
```

关系：`contains/calls/references/has_field/imports/implements/inherits/uses/defines`。
`has_field` 只表达字段/枚举变体的拥有关系（拥有方 → 字段类型）；函数签名、类型别名与常量位置仍用
`references`，同位置不双写。字段类型会递归解包 `Vec<Arc<Item>>` 等容器，并过滤语言内建类型。
置信度：`EXTRACTED/INFERRED`。

### 5.3 图文件

```json
{
  "schema": 1,
  "root": "/abs/path/to/repo",
  "generated_at_ms": 1795922285082,
  "nodes": [],
  "edges": [],
  "warnings": []
}
```

- `schema` 高于当前版本 → 拒绝加载；低于当前版本 → 由迁移逻辑处理（P1）。
- 节点按 `id`、边按 `(src,dst,relation,file,line)` 排序后再写盘，保证稳定。
- 悬空边 → 加载失败；索引损坏要响亮，不静默丢边。

### 5.4 稳定 ID 规则

| 场景 | ID |
|---|---|
| 文件 | `file:src/lib.rs` |
| 自由函数 | `src/lib.rs::run` |
| 模块内函数 | `src/parser.rs::parser::parse` |
| impl 方法 | `src/agent.rs::Agent::run` |
| trait 方法 | `src/store.rs::Store::get`（与 impl 方法同一套作用域规则） |
| 嵌套定义 | 用 `::` 连接作用域；重名时由解析器带上父作用域 |

ID 不保证跨重命名稳定；查询层负责在 ID 变化时仍能按 label/file 找到候选。

`impl` 块**不单独建节点**：方法直接挂在类型作用域下（`Agent::run`），否则
`impl Agent` 的节点 ID 会和 `struct Agent` 撞车（同 ID 后写覆盖）。`NodeKind::Impl`
保留给外部图导入使用。

## 6. 抽取

### 6.1 接口

```rust
pub trait Extractor: Send + Sync {
    fn language(&self) -> Language;
    fn extract(&self, file: &SourceFile<'_>) -> Result<FileFragment>;
}

pub struct FileFragment {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,              // 只能在单文件内确定的边
    pub unresolved: Vec<UnresolvedRef>, // 知道名字、不知道身份的目标
}

pub struct UnresolvedRef {
    pub src: NodeId,        // 引用方节点
    pub relation: Relation, // calls/references/has_field/implements/inherits
    pub name: String,       // 目标短名
    pub qualifier: String,  // 限定路径（可空）
    pub file: String,
    pub line: u32,
}
```

- 解析器只负责「一段源码 → 节点/边分片 + 未解析引用」；
- 文件发现、大小限制、缓存、合并、链接、落盘由 `index` 统一负责；
- 解析器不碰 I/O、不打印、不持有全局可变状态；
- 单文件看不到整个工作区，所以跨文件目标只记名字，由 `link` 阶段决定落边还是丢弃。

### 6.2 Rust v1 范围（已实现，见 `codegraph-rust`）

节点：

- `fn`（自由函数/关联函数）、`impl` 方法；
- `struct`/`enum`/`trait`/`type`/`const`/`static`/`macro_rules!`；
- `mod`（内联/文件模块），文件节点。

边：

| 边 | 来源 | 置信度 |
|---|---|---|
| `contains` | 文件→项、mod→项、impl→方法 | EXTRACTED |
| `calls` | `ExprCall`/`ExprMethodCall`，同文件按词法作用域解析 | EXTRACTED |
| `calls` | 跨文件：名字全局唯一 / 限定路径 / 导入收窄（§7.1） | INFERRED |
| `imports` | `use` 与 `mod x;` 路径→候选模块文件 | EXTRACTED |
| `references` | 函数签名、类型别名、常量与其它非字段类型路径 | EXTRACTED（目标唯一时） |
| `has_field` | 字段/枚举变体类型；递归解包泛型容器 | EXTRACTED（同文件）/ INFERRED（跨文件唯一链接） |
| `implements` | `impl Trait for Type` | EXTRACTED |

实现口径补充：

- `contains`：文件→条目、内联 `mod`→条目、类型→方法；`impl` 块不建节点；
- `imports`：`use` 与 `mod x;` 都落成文件级 `imports` 边；路径按 Rust 模块约定
  映射成候选文件（`a/b.rs`、`a/b/mod.rs`），候选不存在由索引丢弃；
- 跨 crate 的 `use`（`use bevy_ecs::system::Query;`）：首段当 crate 名，按常见
  workspace 布局（`crates/<name>/src`、`<name>/src`、`src/<name>`…）给出该 crate 的
  根文件与模块候选。**目录名与 `use` 里的写法可能只差连字符**（包名 `codegraph-core`
  在 `use` 里写作 `codegraph_core`），所以 `-`/`_` 两种拼法都给。解析器拿不到仓库布局，
  多给的候选由索引按“文件是否存在”丢弃，所以外部库（`use serde::…`）不会落边，
  同 workspace 的 crate 之间才有；
- 限定名解析纪律(全语言共用):`Type::method()` 的限定段**至少保留一段**,不能退化成
  "当前作用域 + 名字"(否则 `impl App` 里的 `Cell::new()` 会连到 `App::new`);
  尾段对不上任何作用域时只允许靠**导入关系**确认,绝不按名字猜
  (`futures::stream::unfold` 不会连到本仓的 `TextFinder::unfold`)；
- 同文件 `calls`：解析顺序见 §7.1；**方法调用只在 receiver 类型确定时解析**
  （`self.x()` 或带显式类型标注的变量 `store: &Store`），名字对上但类型未知
  （`name.fmt(f)` 里的 `str`）一律丢弃——`.fmt()` 属于 `Display for &str`，不是本文件
  的 `ColorWhen::fmt`；
- 调用边的 `line` 指向**被调用的名字**所在行，不是整条链的起点（多行链式调用时
  agent 点开就是那一行）；
- 局部变量/参数的调用（闭包、函数指针）不落 `calls` 边，避免名字撞车；
- 内建类型过滤是定义感知的（§6.4）：本文件定义了同名类型时引用保留。

不做（v1）：trait 动态派发、泛型实例化、宏展开、glob import 多义消解、
条件编译分支求值。这些都要求“宁可漏，不可错”。

### 6.2.1 其它语言（已实现，见 `codegraph-langs`）

一份遍历引擎 + 每语言一份**声明式 spec**,语言差异只落在数据上:

| 语言 | 条目 | 作用域 | 导入→文件 |
|---|---|---|---|
| JavaScript | `function_declaration`、`method_definition`、`const f = () => {}`、类字段箭头函数 | `class_declaration` | 相对说明符(省略扩展名/`index.*`) |
| TypeScript | JS 的全部 + `interface`/`type`/`enum`/`abstract class`/`method_signature` | 类、`namespace` | 同上;`./x.js` 同时尝试 `x.ts`/`x.tsx`(ESM 习惯) |
| Python | `function_definition`(类内即方法) | `class_definition` | 点分模块:绝对导入从工作区根、`from .`/`..` 按点数退目录;`x.py` 与 `x/__init__.py` |
| Java | `method_declaration`/`constructor_declaration`(类内即方法)、`class`/`interface`/`enum`/`record` | 类/接口/枚举 | `import a.b.C;` → `a/b/C.java`,并尝试 `src/main/java`、`src/test/java`、`src` 三种源码根;`import a.b.*;` 与 `package a.b;` 落成包节点 |
| Go | `function_declaration`、`method_declaration`(接收者即作用域) | 包(`package x` 是所有符号的作用域) | `import "example.com/mod/pkg/util"` → 按后缀匹配包目录(`mod/pkg/util`、`pkg/util`、`util`),不存在的丢掉 |
| C/C++ | `function_definition`(含 `void Foo::bar() {}`) | `class`/`struct`/`namespace` | `#include "x.h"` → 同名 `.h` + **同名实现文件**(`.cpp`/`.cc`/`.cxx`) |

共同纪律(与 Rust 相同):

- 方法调用只在 receiver 是 `self`/`this`(或限定的 `Foo::bar()`)时解析,其它一律丢;
- 调用边的 `line` 指向被调用的名字所在行;
- 非字段类型位置(TS 注解/`implements`、Python 基类、C++ 参数等)产生 `references`；
  类/结构体字段产生 `has_field`。覆盖 JS 类字段、TS interface/type/object 与带访问性或 readonly 的
  参数属性、Go 命名/嵌入字段、Java 字段与 record component、C++ 字段声明，以及 Python 类顶层
  显式注解和 `__init__` 中 `self.attr: Type`。函数内局部注解、无类型 `self.attr = x` 不猜；
  字段容器泛型统一解包，内建名过滤；
- 非 UTF-8 源码(GBK 注释等)按替换字符解码后继续解析,不整文件跳过——跳过会把
  "没抽到"变成假否定。

已知边界:C++ 的函数声明(头文件里的原型)不建节点,只认定义;模板偏特化、
宏生成代码、Python 装饰器改写签名、TS 的 `declare module` 都不建模。

#### 包级导入(Java/Go)

Java 与 Go 的导入单位是**包/目录**,解析器不可能知道目录里有哪些文件。处理办法:

- 解析器写 `file:<dir>/` 的导入边;
- 索引阶段把它改指一个 `dir:<path>` 节点(种类 `module`),该节点 `contains` 目录下的文件;
- 链接收窄时,"被导入"既可以是具体文件,也可以是目录前缀;
- `import_cycles` 查循环时再按 `contains` 展开回文件级。

为什么不展开成"每个文件一条边":一个 3 千文件的仓库会产生几十万条边、上百 MB 的图
(实测 546k 边 / 176 MB),而信息量只是"这个文件依赖那个包"。包节点把边数从
O(导入数 × 包内文件) 降到 O(导入数),同一个仓库降到 130k 边 / 78 MB。

包内符号在 Go/Java 里不需要 import 就互相可见,所以链接阶段把**同目录**也算作可达;
这条规则只对 `go`/`java` 生效(`graph::directory_is_package`),Rust/Python/JS/C++ 仍然
按文件级模块判断。

### 6.3 解析器选型

- 首选 tree-sitter：容错（编辑到一半的源码也能解析）、span 精确、增量友好、
  多语言同一套接口；
- 备选 Rust 专用解析器（如 `syn`）：无 grammar/ABI 依赖，但语法错误会让整文件失败；
- 不引入 `rust-analyzer`/`ra_ap_*` 作为 v1 依赖：编译体积和版本耦合过大。
  将来需要精确 call hierarchy 时，作为并列 provider 接入（LSP/SCIP），不替换 v1。

### 6.4 内建符号过滤

- 过滤语言 prelude/标准库类型（`String`/`Vec`/`Option`/`Result` 等），否则它们会
  占据度数榜首；
- 过滤是**定义感知**的：本文件定义了同名类型时，引用必须保留；
- 过滤表按语言维护，不放进跨语言共享表。

### 6.5 错误处理

- 单文件解析失败：记录警告，保留旧分片（增量时），不中断整个索引；
- 非 UTF-8/超大文件：跳过并记警告；
- 解析器 panic：索引器用 `catch_unwind` 隔离（已实现），单文件失败不影响整图。

## 7. 解析与置信度

### 7.1 解析顺序

单文件阶段（解析器内，落 `EXTRACTED` 边）：

1. 同文件词法作用域：当前 impl/trait 的方法 → 外层内联 `mod` → 文件顶层；
2. 同文件唯一同名；
3. 限定路径（`crate::a::b::C` / `self::` / `super::` / `Self::`）按上面两级的
   作用域链匹配。
4. 局部变量/参数名优先，命中则不当作函数调用。

跨文件阶段（`link`，落 `INFERRED` 边）：

5. 名字全局唯一且目标种类相容（`calls` 只认 function/method，`references`/`has_field` 只认类型类；
   `has_field` 仅允许 struct/enum/trait/type_alias，且多义字段链接一律丢弃）；
6. 仍多义 → 用限定路径的最后一段收窄候选的作用域；
7. 仍多义 → 用调用方文件的 `imports` 边收窄；
8. 仍然多义 → **丢弃并计数**（`manifest.link.ambiguous`），绝不猜。

计数进清单（`manifest.link`），`status` 工具可查：`resolved`/`ambiguous`/`missing`/
`pruned_edges`。

### 7.2 置信度

- `EXTRACTED`：AST 里直接能看到的事实（定义、`contains`、同文件调用、显式
  `impl Trait for Type`）；
- `INFERRED`：跨文件名字解析、`use` 推导、trait 方法推断；
- 查询结果默认不区分展示，但 `graph_stats` 给出分布；调用方可以只信
  `EXTRACTED`（P2 加过滤参数）。

### 7.3 歧义策略

- `resolve_target` 解析不到唯一节点时返回 `Ambiguous { candidates }`；
- 工具把候选列表原样交给模型，由模型收窄（加文件限定、用完整 ID）；
- **绝不**用“第一个匹配”或“度数最高”来猜。

## 8. 索引与增量

### 8.1 文件发现

- 使用 `ignore` 的 `WalkBuilder`：遵守 `.gitignore`/`.git/info/exclude`；
- 跳过隐藏文件、符号链接、`.git`/`.codegraph`/`target`/`node_modules`/`dist`/`build`/`vendor`；
- 只保留可识别语言且在 `languages` 配置里的文件；
- 单文件大小上限（默认 1 MiB）、文件数上限（默认 20,000）；
- 结果按相对路径排序，保证确定性。

### 8.2 清单

```json
{
  "schema": 1,
  "extractor": "rust",
  "extractor_version": 1,
  "root": "/abs/path",
  "generated_at_ms": 0,
  "files": {
    "src/lib.rs": {"size": 1234, "mtime_ms": 1795922285082, "hash": "9f2c1b7a43d0e551", "lines": 42}
  },
  "link": {"resolved": 296, "ambiguous": 72, "missing": 307, "pruned_edges": 230},
  "stats": {"files": 19, "parsed": 2, "reused": 17, "removed": 0, "failed": 0},
  "warnings": []
}
```

- 清单与图文件同目录（`manifest.json`）；
- 变更判定按 `size + mtime` 短路，mtime 变了再比内容戳（`hash`，64 位 FNV-1a），
  避免 `touch`/`git checkout` 造成无谓重解析；
- `lines` 持久化真实行数且带 `#[serde(default)]`：旧清单缺省为 0，下一次构建只在
  这类旧条目上补读一次源码；行数与 `hash` 都来自同一次 `read_source`，不二次读盘；
- `extractor`（语言集）+ `extractor_version` 任一变化 → 全量重建，不混用旧分片；
- `stats` 是本次构建的增量统计，`status` 工具直接透出。

### 8.3 增量（已实现）

1. 扫描当前文件集；
2. 对比清单：`size`+`mtime` 未变且已有 `lines` → 直接复用（连文件都不读）；
   旧清单缺 `lines` → 补读一次并保留分片；`size` 未变但 `mtime` 变了 → 读内容比
   `hash`，一致则复用；否则重新解析；
3. 复用文件的**节点、`EXTRACTED` 边、未解析引用**从上一次的图文件原样取回；
   `INFERRED` 边一律丢弃重算（新增同名符号会让旧边变成多义，不能留）；
4. 解析失败（含 panic）的文件保留旧分片，且**不写新戳**，下次构建自动重试；
5. 合并后重写图与清单；
6. 迁移不满足（语言集/解析器版本/root/schema 不一致）→ 静默降级为全量重建。

未解析引用随图文件一起落盘（`GraphFile.unresolved`），这是增量能保持
`INFERRED` 边不消失的前提。

验收：`incremental_rebuild_matches_full_rebuild` 断言"改两个文件后的增量结果"
与"同目录全量重建"逐边相等。

### 8.4 并发与取消（已实现）

- 文件解析按 CPU 数并行（`IndexOptions::threads`，`0` = 自动，`1` = 串行）；
  文件列表按 `threads` 等分成块，每块一个 `std::thread::scope` 线程；
- **合并顺序固定为扫描顺序**：线程只产出逐文件结果，合并在主线程按序进行，
  所以线程数不影响节点/边/警告的顺序（有 `parallel_build_matches_serial_build`
  逐边断言）；
- 单文件 panic 在线程内被 `catch_unwind` 隔离，线程本身崩溃只记一条警告；
- 取消：`IndexOptions::cancel` 传 `CancelToken`，在每个文件解析前检查一次；
  一旦置位，构建返回 `CodeGraphError::Cancelled`，**不写任何文件**，调用方保留旧图。
  取消不打断正在跑的解析，代价最多是"当前文件白解析一次"；
- 查询读旧图，重建写新图后原子换指针；重建期间不长时间持写锁。

### 8.5 新鲜度闭环（已实现）

"图是旧的"比"没有图"更危险:它会用确定的口吻给出假否定。三件事一起解决:

1. **过期检测**(`detect_stale`):拿清单里的 `size`+`mtime` 和磁盘现状对比,只比戳不读
   内容,所以可以在 `open`/`reload`/每次 `status` 前跑。结果进 `IndexStatus::stale`
   (`changed`/`removed`/`sample`);
2. **空结果时明说**:`find_symbol`/`callers`/`callees`/`impact` 命不中时,如果索引过期
   或有语言没接解析器,结果里带 `note`/`notes`——让 agent 知道"没找到"不等于"没有";
3. **自动更新**:`codegraph mcp --auto-index` 启动时先跑一次增量索引;
   `--watch <秒>` 起后台线程,发现源码变了就增量重建并热换图(失败保留旧图,
   只写 stderr)。本仓 21 文件重建 0.04 s,602 文件 0.5 s,看守开销可以忽略。

`refresh` 的语义保持"重新读盘",不隐式重建:重建要解析器,而 MCP 层不持有语言 provider。

### 8.6 语言覆盖度（已实现）

`IndexManifest::coverage` 按语言记 `files`/`extracted`。两者不等说明这个语言的解析器
还没接入,`status` 直接给出,`warnings` 里也有一条。这样"没抽到"和"代码里没有"
在输出上就是两件事。

**没有解析器的语言也进图**:只产文件节点,按扩展名标 `php`/`csharp`/`ruby`/`sql`…。
否则 mediawiki 这类仓库在 `coverage` 里连"有 3188 个 PHP 文件"都看不到,
`find_symbol` 的空结果会被当成"代码里没有"(实测就是这么发现的)。

结果被 `limit` 截断时(CLI 与 MCP)显式说明,避免"只有 30 个调用点"这种假结论。

### 8.6.1 误连防治（dogfooding 后加的硬规则）

真实仓库上抓到的四类误连，都改成了"宁可丢边"：

| 现象 | 根因 | 规则 |
| --- | --- | --- |
| `Cell::new()` 连到同文件唯一的 `App::new` | 限定路径退化成"当前作用域 + 名字" | 限定段至少保留一段；`crate`/`self`/`super`/`Self` 才允许退到根 |
| `futures::stream::unfold` 连到本仓 `TextFinder::unfold` | 尾段对不上时按名字猜 | 尾段对不上：单段直接丢，多段只认导入关系 |
| `fmt.Errorf` / `w.Header().Set` 连到本仓同名函数 | 把外部包/调用结果当限定名 | 只有裸标识符才算包/类型限定；单段限定名对不上就丢 |
| Go 的 `time.Duration` 连到 TS 的 `Duration` | 唯一名跨语言 | 链接与审计都按语言隔离 |

另外两条：参数/字段的**名字**不是类型引用（`func(options *Options)` 里的 `options`
曾被当成类型引用，连到 `dir:modules/options` 包节点）；审计的"唯一名"计数同样要按
语言分桶，否则合法边会被判成"无法解释"。

### 8.6.3 影响面的两层口径

`impact` 返回两样东西,口径不同:

- `sites`:明细,受 `limit` 限制(默认 50),超了置 `truncated` 并提示;
- `files`:受影响文件聚合,**不受 `limit` 影响**(只受 `max_visited` 防爆上限)。

为什么分开:核心类型有上千条入边,如果按截断后的明细聚合,用户看到的"影响 24 个
文件"与真实的 467 个差一个数量级。改动前 bevy 的 `Entity` 就是这么被低估的。

### 8.6.2 文件发现与排除（可配置 + 可追溯）

扫描阶段有三层过滤,加一层"看证据"的门控:

| 层 | 规则 | 能否关 |
| --- | --- | --- |
| 隐藏项 | `.` 开头的文件/目录(被 git 跟踪的会救回来) | 否 |
| 目录名 | `.git` `.codegraph` `.venv` `target` `node_modules` `dist` `build` `vendor`(任意层级) | 否(但可 `--include` 覆盖) |
| 忽略文件 | `.gitignore`(仅在 git 仓库内生效) | `--no-gitignore` |
| 排除模式 | `--exclude <PATTERN>` 与 `<root>/.codegraphignore`(gitignore 语法) | 清空即可 |
| 证据门控 | `build`/`dist`/`vendor` 三个名字先看证据再决定 | 否 |

**证据门控**解决的问题:源码目录恰好叫 `build` 会被整棵剪掉,而 `status` 上看不出
任何异常(索引"成功"、覆盖度 100%)。规则:

1. 目录里有产物/依赖副本标记(`CMakeCache.txt`、`CMakeFiles`、`build.ninja`、
   `.ninja_log`、`modules.txt`、`autoload.php`)→ 剪;
2. 目录里有被 `git ls-files --cached` 跟踪的文件 → **保留**;
3. 其余(git 不可用、或里面没有跟踪文件)→ 剪,与旧行为一致。

`target`/`node_modules` 不参与门控:它们几乎不可能是源码。git 不可用时门控退回
"按名字剪",探不到证据不改变语义。

优先级从高到低:**`--include` > 用户排除(`--exclude`/`.codegraphignore`)> 证据门控
> 目录名默认表**。用户显式排除的目录不再走门控——否则 `--exclude dist/` 会被
"dist 里有 git 跟踪的文件"救回来,这是意图被启发式覆盖。

**tracked 豁免**(与门控共用同一次 `git ls-files`):遍历阶段被**忽略规则**——
隐藏项(`.github/` 这类点目录)或 `.gitignore`——跳过的文件根本不会被产出,所以
遍历结束后按 tracked 列表补一遍:只补真正是代码、尺寸合格、且没被用户显式排除、
也没落在被剪目录下的那些。命中数量记在 `status.restored_files`,并产生一条 warning。

覆盖的是**两条**忽略来源,不只是 `.gitignore`:实测 bevy 0.20 的仓库版比 tarball 版
多出 5 个文件,全部是 `.github/` 下被 git 跟踪的脚本/测试;
易错场景还有 `.gitignore` 里写了 `src/gen/` 却用 `git add -f` 提交了生成代码。

**被跳过的东西一律报告**(这是本节的重点):

| 输出项 | 含义 |
| --- | --- |
| `status.pruned_dirs` | 按规则整目录剪掉的目录(排序,`/` 结尾) |
| `status.kept_dirs` | 按证据保留下来的目录 |
| `status.excluded_files` | 被排除模式忽略的单个文件数 |

`codegraph index` 也会打印"跳过目录: …"和一条 `warning`。这样"索引是全的"这个
假设可以被核对,而不是靠相信。

**配置一致性**:`mcp --auto-index` 与 `--watch` 在 MCP 进程里自己跑索引,必须与
CLI 用同一份排除配置,否则 CLI 建好的图会被 MCP 重建出不同的内容。实现上由
`ScanOptions` 一处转成 `IndexOptions`,两条路径共用。

`status.files` 只数**文件节点**。包级语言(Java/Go)的 `dir:pkg` 节点 `file` 字段
是目录路径,按 distinct file 值统计会把目录算成文件(gitea 实测会多报 371 个)。

实测（602 个 Rust 文件、约 9k 节点 / 15.6k 边，debug 构建，取 3 次中位数）：
串行 1.18 s，自动线程数 0.50 s（≈2.4×），两种线程数产出完全相同的图。

### 8.5 落盘

- 临时文件 + rename；Windows 先摘旧文件再 rename；
- 目录不存在时自动创建；
- 索引损坏 → 全量重建；不静默降级。

### 8.6 多 workspace

- v0.1：一个 server 进程服务一份图（`--graph` 绑定）；
- P2：server 按 canonical root 分桶缓存，请求带 `root`；root 由宿主注入，
  客户端不能借 `root` 越界读别的仓库；
- CLI 天然单 workspace；web 宿主需要多 root 时复用同一服务。

## 9. 查询

### 9.1 `find_symbol`

评分（从高到低）：

1. label 精确匹配；
2. ID 精确匹配；
3. label 前缀；
4. label 子串；
5. 多词全部命中（label 或 file）；
6. ID/文件路径包含；
7. 签名包含。

同分按 `kind` 优先级、文件、行、label、ID 排序；默认 20 条，上限 100。

### 9.2 `callers` / `callees`

- 只走 `calls` 边；
- BFS，默认深度 1，上限 4；默认 30 条，上限 200；
- 每个结果带：
  - `node_file:node_line`：另一端（调用者/被调用者）的定义位置；
  - `call_file:call_line`：调用发生的位置；
  - `depth`、`relation`、`confidence`。
- 去重键 `(节点 ID, call_file, call_line, relation)`；并行边不重复计数。

### 9.3 `trace_path` / 符号上下文

- `trace_paths` 使用迭代 BFS 枚举简单路径，最短路径优先；`limit` 限制路径数，
  `max_visited` 限制路径状态数，逐路径排除重复节点以处理环；
- 路径子图包含排序后的 `paths/nodes/edges`，每条边保留 `confidence` 与 `file:line`；
  不可达返回空路径和 `reachable=false`，不作为错误；
- `symbol_context` 分别按 `hops_in/hops_out` 做双向预算化 BFS，输出三栏 `ContextNode`；
  节点带父作用域、定义文件、出入度，父作用域由节点 ID 与 `contains` 归属边共同恢复；
- MCP `trace_path` 的两端都先经 `resolve_target`，多义时透传候选，不猜测。

### 9.4 `impact`

- 反向 BFS，默认关系集：
  `calls/imports/references/has_field/implements/inherits/uses/contains`；
- 默认深度 2，上限 4；默认 50 条，上限 500；
- `contains` 用于把「符号」映射到「文件」，再沿 `imports` 找到消费者；
- 输出 `files`（按命中数排序）与 `sites`（具体节点）；
- 预算截断时 `truncated=true`，提示缩小范围。

### 9.5 `code_map`

- 分组键：`crates/<name>`、`src`、其他顶层目录、根文件 → `.`；
- 每组统计文件数、符号数；列度数最高的 1–3 个符号；
- `budget` 近似 token：200–8000；分组上限 4–40；
- 输出是紧凑文本，不是 JSON；末尾提示用 `find_symbol` 精确定位。

### 9.6 `import_cycles`

- 只取文件节点之间的 `imports` 边；
- 用迭代式 Kosaraju 求强连通分量，避免递归爆栈；
- 单节点自环也算；
- 按环大小、文件列表排序；最多 200 组。

### 9.7 预算与确定性

- 所有遍历有 `depth/limit/max_visited`；
- 所有输出排序稳定；
- 不返回整张图；不做无界字符串拼接。

### 9.8 视图投影（`codegraph-core::view`）

- 视图层是同步纯数据投影，不依赖 HTTP、MCP、异步运行时或图形库；七个视图分别是
  `architecture_view`、`entry_flow_view`、`domain_model_view`、`butterfly_view`、`trace_paths`、
  `dsm_view`、`treemap_view`；
- 架构图先展开 Java/Go `dir:` 包导入，再以共享 SCC 缩点拓扑计算循环边、拓扑层和
  DAG 传递冗余；孤立外围分组单独进 `isolated_groups`，展开容器按 `Dir → File` 输出
  父子关系，聚合边保留关系计数与最多 10 条 `file:line` 证据。顶层 `src/` 只作源码根，
  投影时省略该层但保留 `tests/`、`view/` 等真实目录；纯 `mod` 父入口声明边不参与文件级
  SCC，若同时存在真实调用/引用仍如实标环；
- 跨容器边默认收敛到折叠分组边界，只有同组内部、两组均展开或显式设置
  `expand_cross_edges` 时才落到文件端点，避免展开核心分组后外部边炸成蛛网；
- EntryFlow 无焦点按 `main`、handler/API 名称模式、public API 根三级发现最多 15 个入口；任意函数/方法
  必须经 `resolve_target` 消歧。有焦点时按调用点行号、目标和位置稳定排序做顺序 DFS，`active_stack`
  产生 `BackEdge`，全局 `expanded` 产生 `Revisit`；每个节点最多展开一次。高入度工具停展，
  深度/步骤/节点/访问预算分别报告截断原因。同泳道折叠先一次反向可达性预计算，保留有跨泳道后代的包装；
- DomainModel 只取 Struct/Enum/Trait/TypeAlias，容器按顶层分组或文件组织，类型卡片带方法采样和角色
  启发式（不写回图）。字段聚合与签名引用严格分离；完全没有 `has_field` 的旧图才启用带标记的
  `references` 降级。全仓中心度 TopN 先给各组代表名额，作用域模式先保核心再保直接外部邻居；
- 蝴蝶流无焦点只给 `code_map` Top 10 推荐；有焦点时输出三栏富节点、双向预算化边和
  Type/Trait 镜头；DSM 按 SCC 分块并反向拓扑排序，使非环依赖落在左下三角；
- Treemap 按文件路径建树并压缩单子目录，文件叶子带 LOC、符号数、跨组耦合、未解析数
  和孤立符号数；Audit Lens 输出完整覆盖率、未解析清单、可点击孤立符号与边审计；
  Blast Radius 复用 `impact_many` 输出 d=0/1/2/3 节点和受影响文件；
- 所有视图使用显式稳定排序；综合夹具断言乱序输入的 JSON 逐字节一致，真实本仓
  `.codegraph` 的 release 集成测试对每次投影执行 100ms 预算；
- `ViewRecipe` 只序列化视图、焦点、路径端点、展开容器、跨容器细线、过滤、叠加层开关，以及
  EntryFlow 的泳道/深度/折叠预算和 DomainModel 的作用域/降噪参数；不保存坐标，旧 JSON 缺字段取默认值。
  Web 默认开启传递约简；

## 10. MCP 接口

### 10.1 传输

- v0.1：stdio，NDJSON JSON-RPC 2.0；
- stdout 只写协议帧；日志/诊断走 stderr；
- 单行请求上限 8 MiB；
- P2：Streamable HTTP，复用同一套工具定义。

### 10.2 生命周期

```
client → initialize
server → {protocolVersion, capabilities.tools, serverInfo}
client → notifications/initialized
client → tools/list
client → tools/call {name, arguments}
```

- 通知（无 `id`）不响应；
- 工具执行失败 → `result.isError=true` + 文本；
- 协议错误（未知方法/JSON 解析失败）→ JSON-RPC `error`。

### 10.3 工具面

| 工具 | 关键参数 | 输出 |
|---|---|---|
| `find_symbol` | `query`、`kind?`、`limit?` | JSON `{hits}` |
| `callers` | `symbol`、`depth?`、`limit?` | JSON `{target,sites}` |
| `callees` | 同上 | JSON `{target,sites}` |
| `trace_path` | `from`、`to`、`depth?`、`limit?`、`relations?` | JSON 路径子图 `{paths,nodes,edges,truncated}` |
| `impact` | `target`、`depth?`、`relations?`、`limit?` | JSON `{target,files,sites,truncated}` |
| `symbol_context` | `symbol`、`hops_in/out?`、`relations?` | JSON 双向符号邻域 |
| `architecture` | `expanded?`、`src/dst?`、`reduce?` | JSON 分组拓扑或模块间证据 |
| `entry_flow` | `entry?`、泳道、深度/步骤、折叠 | JSON `{candidates}` 或 `{entry,lanes,steps,utility_stops,truncated}` |
| `domain_model` | `scope?`、`limit?`、降噪、签名引用 | JSON `{nodes,edges,total_type_count,fallback,hints}` |
| `code_map` | `budget?` | 文本 |
| `graph_stats` | — | JSON |
| `import_cycles` | `max?` | JSON `{cycles}` |
| `status` | — | JSON |
| `refresh` | — | JSON |

`codegraph verify`（边精度审计）与夹具差分测试属于**维护手段**，不进 agent 工具面：
模型需要的是"回答问题"，不是"检查索引自己"。

详细 schema 与示例见 [protocol.md](protocol.md)。

### 10.4 root 与多 workspace

- v0.1：服务绑定单图；请求带 `root` 时校验是否一致，不一致直接报错；
- P2：一个 server 按 root 分桶；root 必须是 canonical 路径，客户端不能借它越界；
- 这与宿主的 session scope 对齐：root 由宿主注入，不由模型自由填写。

### 10.5 版本

- MCP 协议版本跟客户端协商（v0.1 固定声明）；
- 工具 schema 只做加法；破坏性变更升 major 并在 `protocol.md` 记录；
- 图文件 `schema` 独立版本化，不与 crate 版本绑定。

### 10.6 本地只读 Bridge 与纯 WASM

- `codegraph viz` 默认通过 `codegraph-viz-server` 启动同步只读服务，仅绑定
  `127.0.0.1`；`--port 0` 自动选端口，`--no-open` 禁止打开浏览器，`--dev-ui <dir>`
  指定只读静态资源目录；没有原生窗口或遗留渲染分支；
- HTTP API 为 `/api/status`、`/api/search`、`/api/view/{arch,flow,domain,contributing,butterfly,path,dsm,treemap}`、
  `/api/overlay/audit`、`POST /api/overlay/impact`、`/api/git-diff`、`/api/source`；
  参数、过滤与预算直接适配 `codegraph-core` 查询，不在服务层实现图算法；
- `/api/source` 拒绝绝对路径、任何 `..` 与盘符前缀，并对候选路径执行 `canonicalize`
  和 `starts_with(root)`；符号链接逃逸同样拒绝。每次最多返回 200 行；
- 非 Git 工作区的 `/api/git-diff` 返回 `{"files":[],"available":false}`，不是 500；
- `codegraph-core` 默认特性为 `fs`。`viz-web` 使用 `default-features=false`，清单与状态
  类型仍可序列化，但索引、磁盘加载和源码精度审计不编译；`ignore` 是 `fs` 可选依赖；
- `VizEngine` 接收 `graph.json` 与可选清单，输出查询/视图 JSON 字符串。`npm run build:wasm`
  使用 nightly `build-std=std,panic_abort` + `optimize_for_size`、wasm-bindgen 和 Binaryen
  `-Oz --converge`，新增 EntryFlow/DomainModel 后实测原始 `codegraph_viz_web_bg.wasm` 为
  459,061 字节（448.3 KiB）；
  脚本对 500 KiB 原始体积设硬门禁，不以 gzip 大小替代；
- `web/` 是严格 TypeScript + React 四区工作台。`DataClient` 同时由 `HttpBridgeClient`
  与 `WasmClient` 实现，不使用 mock 数据；顶部提供视图/导航/Cmd+K，左栏提供大纲、过滤
  与孤立目录，中栏使用 React Flow 富卡片，右栏显示定义、签名、边证据、200 行源码与
  `vscode://file` 链接；七个视图共享 Recipe、历史、搜索与右侧 Inspector，新视图不使用 mock；
- EntryFlow 默认渲染确定性泳道时序 SVG：行序严格对应核心步序，跨泳道/同泳道折返/环回/复用分别编码，
  点击步骤打开真实调用位置；只有垂直切片拓扑使用 ELK。DomainModel 使用复合容器类图，活跃节点超过
  250 时阻止渲染并要求缩小 scope。两者边端点用独立几何绘制实心/空心三角与菱形，线身止于符号边界；
- ELK 计算全部在 Worker 中。由于 `elk.bundled` 的伪 Worker 与真实 Worker 语义冲突，
  `elk.worker.ts` 只运行官方 API，`elk-engine.worker.ts` 运行算法；两层 requestId 闸门
  丢弃旧结果。架构图使用 DOWN 分层，蝴蝶流使用 RIGHT 三栏，边带对数权重和精确证据；
- 各 React Flow 图均使用 ELK `ORTHOGONAL` 走廊（EntryFlow 默认时间轴除外）。架构边挂到源/目标的最低共同祖先容器，Worker
  同时保留节点父相对坐标和每条 `section` 的拐点，并按 `edge.container` 的祖先原点转换为
  画布绝对坐标；`ElkOrthogonalEdge` 绘制圆角折线、固定尺寸实心箭头和弧长中点标签。
  不得退回丢失拐点的默认贝塞尔直连；节点拖动时才回退动态 SmoothStep；
- `useInteractiveGraph` 统一各拓扑视图的拖动/复位与聚焦：边聚焦保留两端并淡化其余元素，
  节点聚焦以橙色表示出边、青绿色表示入边、红色表示循环；选中边沿流向显示虚线动画。
  展开容器空白区不拦截内部边，标题栏仍可拖动；布局或展开变化后重新 `fitView`，MiniMap
  容器使用半透明填充；
- `NavHistory<ViewRecipe>` 支持后退、前进与分叉截断。过滤器通过共享参数投影传给客户端，
  搜索、Pin、单节点展开与 1–3 跳深度均只改变语义状态；
- 复合容器使用 ELK `INCLUDE_CHILDREN`、BFS 环处理、NETWORK_SIMPLEX 节点放置和
  LAYER_SWEEP 交叉最小化；Worker 保留相对父坐标，React Flow 使用 `parentId`。核心与视图输入
  采用确定性排序；`MODEL_ORDER` 不支持 `INCLUDE_CHILDREN` 嵌套子图（ELK 0.12 会显式拒绝，
  0.11 表现为内部空引用），故复合图不启用该选项。双击或按钮展开/收起，
  `directory_count + file_count` 给出精确活跃节点数，触达 250 即阻止展开，并提供
  “切换 DSM / 先折叠其它容器”选择；
- 聚合边点击进入 `/api/view/contributing` 明细，不以 10 条样例冒充完整清单；端点保留
  `group:` / `file:` 类型，文件对只查询该对文件，绝不扩大成整组。每条明细
  都保留原始 src/dst、关系、置信度与 `file:line`，点击后直接定位右栏源码；
- 路径追踪器提供 A/B 真实候选消歧、最短路径切换和边证据；并行调用边只产生一个节点级
  BFS 状态，但所有调用行都保留。不可达显式显示，不当作异常；
- Treemap 使用独立 Canvas 2D 与递归 squarify，面积指标和连续颜色指标可切换，支持 DPR、
  ResizeObserver、悬停指标、键盘选择与点击文件钻入蝴蝶流。Vitest 验证面积比例、1000 节点
  边界，以及 5000 文件布局 + 命中 `<30ms`；
- TopBar 可激活 Audit Lens 与 Blast Radius。Audit 展示含零覆盖语言的完整清单、位置/身份
  精度、未解析和孤立符号；Blast 优先使用选中节点，否则使用真实 `git diff --name-only`，
  支持 d1–d3 重算。d1/2/3 在架构、蝴蝶、路径、DSM 和 Treemap 中统一为红/橙/黄，
  面板显示对应图例；
- diff 中未纳入图索引的 `file:` 震源由 Bridge 跳过，全部未索引时返回空波及面而非 400。
  显式符号未找到仍是协议错误。两个面板都只读，诊断行可直接定位右栏源码；
- DSM 提供分组/文件粒度与 25–200 上限，行列同时虚拟化，sticky 标题、SCC 块、反馈环、
  上三角标记与单元格证据都来自核心投影；视口只挂载附近单元格，不构造全量矩阵 DOM；
- 蝴蝶流可切换 Type/Trait 镜头，无焦点推荐也过滤为类型节点。EntryFlow 的 focus 兼作入口，
  Flow/Domain 默认各自隐藏测试而不污染旧五视图的共享过滤。`ViewRecipe` 的全部语义
  字段（不含布局坐标）规范化后写入 URL hash 与 `localStorage`，刷新、复制 URL 和
  hashchange 均可恢复；Blast 激活状态会从持久化焦点或 diff 自动重算。

### 10.7 MCP Apps 离线微视图

- `initialize` 同时声明 `resources` 与 `extensions["io.modelcontextprotocol/ui"]`；
  `resources/list` 返回 `ui://codegraph/micro-view`，`resources/read` 返回
  `text/html;profile=mcp-app` 的内嵌单文件 HTML，未知 URI 是 `-32602`；
- `code_map`、`callers`、`callees`、`impact`、`trace_path` 的定义含
  `_meta.ui.resourceUri`。结果新增 `structuredContent`，硬上限 20 节点/40 边，附 ViewRecipe；
  原 `content[0].text` 的纯文本/JSON 序列化路径完全不变；
- `web/mcp.html` 与 `microView.ts` 独立构建为 `codegraph-mcp/src/micro_view.html`。
  HTML 通过 `ui/initialize`、`ui/notifications/tool-result` 和 `ui/open-link` 做 postMessage
  JSON-RPC 交互；CSP 禁止网络连接，不引用 CDN、外部脚本或字体。

## 11. 配置

### 11.1 CLI（v0.1）

| 参数 | 默认 | 说明 |
|---|---|---|
| `index <path>` | `.` | 工作区根 |
| `--out <file>` | `<path>/.codegraph/graph.json` | 图输出 |
| `--max-files <n>` | 20000 | 文件上限 |
| `--full` | 关 | 忽略上次的图，强制全量重建 |
| `--threads <n>` | 0（按 CPU） | 并行解析线程数，1 = 串行 |
| `--graph <file>` | `.codegraph/graph.json` | 查询/服务用图 |
| `--root <dir>` | 从图路径推断 | `mcp` 的源码根(`<root>/.codegraph/graph.json`) |
| `--auto-index` | 关 | `mcp` 启动时先跑一次增量索引 |
| `--watch <secs>` | 关 | `mcp` 后台看守:源码变了增量重建并热换图 |
| `impact <target>...` | 一个或多个 | 多目标影响面（并集） |
| `viz --port <n>` | 0 | 仅 127.0.0.1；0 自动选择空闲端口 |
| `viz --no-open` | 关 | 启动 Bridge 但不自动打开浏览器 |
| `viz --dev-ui <dir>` | `<root>/web/dist` | 只读静态前端目录 |
| `--depth/--limit/--max` | 见各命令 | 查询预算 |

### 11.2 配置（P2）

```toml
[codegraph]
root = "."
index_dir = ".codegraph"
languages = ["rust", "typescript"]
max_files = 20000
max_file_bytes = 1048576
```

配置优先级：命令行 > 环境变量 > 工作区配置 > 用户配置 > 默认。

### 11.3 上限

| 项 | 默认 | 硬上限 |
|---|---|---|
| 单文件字节 | 1 MiB | 8 MiB |
| 文件数 | 20,000 | 100,000 |
| 查询深度 | 1/2 | 4 |
| 查询条数 | 20–50 | 200–500 |
| MCP 单行 | — | 8 MiB |
| code_map 预算 | 1200 | 8000 |
| EntryFlow 深度 / 步骤 / 节点 / 访问 | 5 / 120 / 80 / 5000（MCP 为 4 / 60 / 80 / 5000） | 8 / 400（MCP 200）/ 200 / 20000 |
| DomainModel 类型（MCP 默认 50） | 80 | 200（MCP 150） |

## 12. 性能

目标（本机、SSD、release 构建）：

| 场景 | 目标 |
|---|---|
| 冷索引（约 20 万行 Rust） | < 3 s |
| 增量（改 1 个文件） | < 200 ms |
| `find_symbol` p95 | < 20 ms |
| `callers`/`impact` p95 | < 50 ms |
| 常驻内存（20 万行） | < 150 MB |

测量方法：

- 固定一份仓库快照 + 固定机器；
- 冷索引：删 `.codegraph/` 后 `codegraph index` 三次取中位数；
- 增量：touch 一个文件后重索引；
- 查询：每个查询跑 100 次取 p95；
- 内存：进程 RSS 峰值。

## 13. 安全

- **不执行被索引仓库的代码**：不跑 `cargo`/`npm`/构建脚本/宏；
- **路径边界**：只索引 root 内文件；拒绝 `..`/符号链接逃逸；Windows 路径归一化；
- **资源上限**：文件大小/数量、遍历深度、输出条数、单行请求；
- **panic 隔离**：解析器调用包 `catch_unwind`，单文件失败不拖垮进程（已实现）；
- **stdio 纪律**：stdout 只写协议，日志走 stderr；避免协议被日志污染；
- **不信任图文件**：加载时校验 schema、悬空边、字段类型；损坏即拒绝；
- **无网络**：v0.1 不发起任何出站请求。

## 14. 测试与验收

### 14.1 测试层（当前实现）

- **单测**：图模型、查询排序、解析歧义、增量、并发、存储往返、审计；EntryFlow 验证顺序、环回、
  复用、工具停展与预算，DomainModel 验证字段、作用域、角色、降噪和旧图降级，综合夹具比较七视图 JSON；
- **解析器夹具**：`codegraph-rust/src/tests.rs` 与 `codegraph-langs/src/tests.rs`，
  逐条断言节点 ID / 边 / 未解析引用；
- **端到端平台**：`codegraph-rust/tests/cross_file.rs`、`codegraph-langs/tests/cross_file.rs`
  在真实目录树上跑 index + link，含"增量结果 = 全量结果"；
- **差分（已实现）**：`codegraph-rust/tests/differential.rs`
  1. 定义覆盖：语法树里每个条目都必须有节点（名字 + 行号一致）；
  2. 调用完整性：语法树里每个自由函数调用都必须落成 `calls` 边或未解析引用；
  3. 基准图快照：`fixtures/expected_graph.json` 逐行比对，差异按"新增/消失"解释，
     `CODEGRAPH_RECORD=1` 重录。
- **精度审计（已实现）**：`codegraph verify` 把边拿回源码核对，输出位置精度与身份
  可解释率（口径见下）；
- **端到端**：解析器 + 索引 + 链接在真实目录上跑通，断言"增量结果 == 全量结果"；
- **性能**：固定快照 + 基线，回归超过 20% 需要说明。

### 14.1.1 精度口径

- **位置精度**：边的 `file:line` 附近（默认 2 行窗口）确实出现目标名。这是对着
  源码核对的独立真值，能抓出解析器的行号/目标错配。
- **身份可解释率**：`INFERRED` 边必须能用「名字全图唯一 / 调用点写了限定路径 /
  调用方 import 了目标文件」之一解释；解释不了说明链接阶段越权猜了。
- 本仓业务视图完成后实测：2967 条受审边，位置精度 100%，身份可解释率 100%；其中
  `calls` 1814/1814、`has_field` 320/320、`implements` 10/10、`inherits` 8/8、
  `references` 815/815（证据：extracted 1890 / unique_name 991 / qualified 83 / imported 3）。

> 这两项是**可解释性**指标，不是"与外部工具对比的绝对正确率"。P1 出口条件里的
> "call 边 precision ≥ 90%"按此口径判定；真正的外部对比见 §14.3。

**多语言实测（release 构建，2026-02 本机）**

| 语料 | 文件 | 节点 | 边 | 位置精度 | 身份可解释 | 耗时 |
|---|---|---|---|---|---|---|
| 本仓（Rust） | 28 | 641 | 2028 | 100% | 100% | 0.38 s |
| 真实 Python 工程 | 216 | 1467 | 2569 | 100% | 100% | 0.28 s |
| 真实 C++ 工程 | 61 | 476 | 710 | 100% | 100% | 0.04 s |
| 真实 JS 工程 | 75 | 1718 | 5200 | 100% | 100% | 0.33 s |
| 真实 TS 工程 | 3269 | 20579 | 58341 | 100% | 100% | 1.74 s |
| 真实 Java 工程 | 521 | 2854 | 7760 | 100% | 100% | 0.18 s |
| 真实 Go 工程 | 3297 | 22755 | 130462 | 100% | 100% | 3.6 s |

### 14.2 验收（每个 PR）

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] 新查询/新工具：有单测 + `protocol.md` schema
- [ ] 失败路径：有明确错误，不 panic
- [ ] 性能：不超基线 20%

### 14.3 真实价值验证（P1 后）

选 10 个代表性任务（找定义、追调用链、评估改动面、理解模块），对比：

| 指标 | 基线（grep/read） | codegraph | 目标 |
|---|---|---|---|
| read/grep 次数 |  |  | −30% |
| 输入 token |  |  | −20% |
| 首次定位正确率 |  |  | 不降 |
| 任务完成时间 |  |  | 不升 |

没有这组数据，不宣称“提升了 agent 效率”。

## 15. 路线图

| 阶段 | 内容 | 退出条件 |
|---|---|---|
| P0（当前） | 图模型/查询/存储、node-link 导入、MCP stdio、CLI、文档 | `cargo test` 全绿；MCP 握手/查询可用 |
| P1（已完成） | Rust tree-sitter 解析器、增量索引、并发解析与取消、call 边精度审计、差分测试 | ✅ 602 文件全量 0.5 s；定义覆盖 100%（差分测试断言）；位置精度 100%、身份可解释率 100% |
| P2（进行中） | ✅ JS/TS/Python/C++/Java/Go 解析器、✅ 包级导入、✅ 新鲜度闭环（stale/auto-index/watch）、✅ 语言覆盖度；余下：多 root、Streamable HTTP、配置分层 | 六语言真机精度 100%；多 root 与 HTTP 未做 |
| P3 | 可嵌入 crate、repo map 注入、watcher、更多语言 | 宿主集成测试通过 |

### 15.1 功能完备度（自检）

按"agent 会问什么"逐条对照，全部有实测路径：

| 问题 | 工具/命令 | 状态 |
|---|---|---|
| 定义在哪、签名是什么 | `find_symbol` / `query` | ✅ |
| 一个文件里有什么 | `query <path>` | ✅ |
| 谁调用它 / 它调用谁 | `callers` / `callees` | ✅ |
| 改这里会波及什么 | `impact` | ✅ |
| 这次改了这几个文件，还要看哪些 | `impact <file>...` / `targets: [...]` | ✅ |
| 仓库长什么样 | `code_map` / `graph_stats` | ✅ |
| 有没有循环依赖 | `import_cycles` | ✅ |
| 图还能不能信（是否过期） | `status.stale` + 空结果 `note` | ✅ |
| 哪些语言没被抽取 | `status.coverage` | ✅ |
| 索引要不要重建、能不能自动更新 | `--auto-index` / `--watch` | ✅ |

仍未做（都是 P2 基础设施，不是查询能力）：多 root 路由、Streamable HTTP、配置分层、
发布工程（CI/跨平台验证/版本标签）。

## 16. 开放问题

1. **trait 方法解析**：v1 只按名字 + impl 块匹配；是否需要更精确的 receiver 类型推断？
2. **宏**：`macro_rules!` 生成的项是否展开？v1 不展开，可能漏边。
3. ~~**内容 hash**：用 `blake3` 还是 `sha2`？~~ 已定：`codegraph-core` 内置 64 位
   FNV-1a。它只用于"内容变没变"，碰撞概率与文件规模无关，不值得为此引入加密哈希
   依赖；若将来要做跨机器缓存共享，再换 `blake3`。
4. **存储格式**：JSON 便于调试；10 万节点以上是否换二进制（postcard/bincode）？
5. **多 root 路由**：一个 server 多 root，还是每 root 一个进程？前者省内存，后者隔离好。
6. **Windows 长路径**：是否需要 `\\?\` 前缀与 260 字符兼容层？
7. **权限**：只读工具默认放行；索引写 `.codegraph/` 是否算“写操作”？（当前不算，
   它是宿主元数据。）

## 附录：依赖表

| 依赖 | 用途 | 备注 |
|---|---|---|
| `serde`/`serde_json` | 图/清单/协议序列化 | 核心依赖 |
| `thiserror` | 错误类型 | 核心依赖 |
| `ignore` | `.gitignore` 感知的文件遍历 | 仅核心 `fs` 特性；WASM 不编译 |
| `tiny_http` 0.12 | 同步只读本地 HTTP Bridge | MIT/Apache-2.0；仅 `codegraph-viz-server` |
| `wasm-bindgen` 0.2.120 | `VizEngine` WASM 绑定 | MIT/Apache-2.0；仅 `codegraph-viz-web` |
| `tree-sitter` / `tree-sitter-rust` | Rust 语法树 | 仅 `codegraph-rust` |
| `tree-sitter-javascript` / `-typescript` / `-python` / `-cpp` / `-java` / `-go` | 其它语言语法树 | 仅 `codegraph-langs` |
| `clap` | CLI 参数 | 仅 CLI |
| `tempfile` | 测试临时目录 | 仅 dev |
| `react` / `react-dom` | Web 工作台组件 | MIT；仅 `web/` |
| `@xyflow/react` | 富节点关系图与交互 | MIT；仅 `web/` |
| `elkjs` 0.11 | 独立 Worker 分层布局 | EPL-2.0；仅 `web/`，为计划指定布局引擎 |
| `vite` / `typescript` | Web 构建与严格类型检查 | MIT/Apache-2.0；仅 `web/` |
| `vitest` | Web 单元测试 | MIT；仅 `web/` dev |
| `binaryen` 132 | `wasm-opt -Oz` 尺寸优化 | Apache-2.0；仅 `web/` 构建期 dev |

P1 待新增：`blake3`（增量 hash）。`tree-sitter` 已作为 `codegraph-rust` 的依赖接入，
核心层不依赖任何语法实现。