//! 分片构造:规范端点节点、`handled_by` 边与 `calls_endpoint` 引用。
//!
//! 本文件包含:
//! - [`Builder`] —单个文件的构造上下文(所属文件、AST 既有节点、产出列表);
//! - [`Handler`] —处理方的三种来源(具名函数、注册处所属函数、文件);
//! - [`Builder::endpoint`] —产出语言无关的 `endpoint:` 节点(按 ID 去重);
//! - [`Builder::handled_by`] —`endpoint --[handled_by]--> 处理函数/文件`(方向固定);
//! - [`Builder::calls_endpoint`] —`函数/文件 --[calls_endpoint]--> endpoint` 的未解析引用;
//! - [`Builder::table_node`] —产出语言无关的 `table:` 节点(定义方专用);
//! - [`Builder::read_table`]/[`Builder::write_table`]/[`Builder::table_ref_from`] —
//!   `函数/文件 --[reads_table|writes_table]--> table:` 的未解析引用;
//! - [`Builder::foreign_key`] —`子表 --[foreign_key]--> 父表` 的未解析引用。
//!
//! 纪律:
//! - 只有定义方(路由/`.proto`/OpenAPI/MCP 注册/DDL/ORM Schema)产出规范节点;
//!   调用方、读写方只发引用,缺定义由链接阶段物化占位节点;
//! - 具名 handler 只认同文件唯一同名函数/方法,找不到就落到注册处所属函数,不猜跨文件同名;
//! - 所有列表按扫描顺序追加,去重只用 `BTreeSet`/`HashSet` 做成员判断,输出确定。

use std::collections::BTreeSet;

use karta_core::{
    Confidence, Edge, FileFragment, Mount, Node, NodeKind, Relation, UnresolvedRef, canonical_node,
};

/// 处理方来源。
#[derive(Debug, Clone, Copy)]
pub(crate) enum Handler<'a> {
    /// 具名 handler(可能带限定路径)。
    Named {
        /// 限定路径(可为空),如 `handlers::users`。
        qualifier: &'a str,
        /// 最后一段名字,如 `list_users`。
        name: &'a str,
    },
    /// 内联 handler(闭包/分发 arm):落到注册处所属函数,找不到才落到文件。
    Inline,
    /// 注解下方的第一个函数/方法(Spring `@KafkaListener`/`@RabbitListener`/`@EventListener`)。
    Next,
}

/// 单文件的契约分片构造器。
pub(crate) struct Builder<'a> {
    file: &'a str,
    existing: &'a [Node],
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    unresolved: Vec<UnresolvedRef>,
    endpoints: BTreeSet<String>,
    handled: BTreeSet<(String, String, u32)>,
    handled_refs: BTreeSet<(String, String, u32)>,
    calls: BTreeSet<(String, String, u32)>,
    tables: BTreeSet<String>,
    table_uses: BTreeSet<(String, &'static str, String, u32)>,
    foreign_keys: BTreeSet<(String, String, u32)>,
    events: BTreeSet<String>,
    event_uses: BTreeSet<(String, &'static str, String, u32)>,
    mounts: Vec<Mount>,
}

impl<'a> Builder<'a> {
    /// 新建构造器;`existing` 是本文件主语言 AST 已产出的节点。
    pub(crate) fn new(file: &'a str, existing: &'a [Node]) -> Self {
        Self {
            file,
            existing,
            nodes: Vec::new(),
            edges: Vec::new(),
            unresolved: Vec::new(),
            endpoints: BTreeSet::new(),
            handled: BTreeSet::new(),
            handled_refs: BTreeSet::new(),
            calls: BTreeSet::new(),
            tables: BTreeSet::new(),
            table_uses: BTreeSet::new(),
            foreign_keys: BTreeSet::new(),
            events: BTreeSet::new(),
            event_uses: BTreeSet::new(),
            mounts: Vec::new(),
        }
    }

    /// 记录一条跨文件路由挂载事实(`.nest("/api", routes::public::router())`)。
    ///
    /// 单文件视野只到"目标是一条函数路径"为止;前缀由 `karta_core::mount` 在全图合并后
    /// 落到该函数产出的端点上。`prefix` 为 `None` 表示动态/多义,链接阶段不猜。
    pub(crate) fn mount(
        &mut self,
        prefix: Option<String>,
        target: &str,
        parent: Option<&str>,
        line: u32,
    ) {
        self.mounts.push(Mount {
            prefix,
            target: target.to_string(),
            parent: parent.map(str::to_string),
            file: self.file.to_string(),
            line,
        });
    }

    /// 产出端点节点;同一 ID 只留第一次(扫描按行序,故保留最早定义行)。
    ///
    /// 返回 `true` 表示本次新加,调用方可以据此决定是否继续补边。
    pub(crate) fn endpoint(&mut self, id: &str, line: u32, signature: Option<&str>) -> bool {
        if !self.endpoints.insert(id.to_string()) {
            return false;
        }
        let Some(node) = canonical_node(NodeKind::ApiEndpoint, id, self.file, line, signature)
        else {
            self.endpoints.remove(id);
            return false;
        };
        self.nodes.push(node);
        true
    }

    /// 产出 `endpoint --[handled_by]--> 处理函数/文件`。
    ///
    /// - 具名 handler 在本文件唯一同名函数/方法时直接落 `EXTRACTED` 边;
    /// - 本文件找不到(或多义)时发 [`Relation::HandledBy`] 未解析引用,交给链接阶段按
    ///   "唯一名 + 语言隔离"跨文件解析;多义/无候选就**不落边**,既不猜也不制造
    ///   无法核实的 `handled_by`;
    /// - 内联分发(闭包/表达式/分发 arm)落到注册处所属函数,找不到才落到文件节点。
    pub(crate) fn handled_by(&mut self, endpoint: &str, line: u32, handler: Handler<'_>) {
        let Handler::Named { qualifier, name } = handler else {
            let owner = if matches!(handler, Handler::Next) {
                self.owner_after(line)
            } else {
                self.owner(line)
            };
            self.handled_edge(endpoint, line, owner);
            return;
        };
        if let Some(dst) = self.same_file_symbol(name) {
            self.handled_edge(endpoint, line, dst);
            return;
        }
        let key = (endpoint.to_string(), name.to_string(), line);
        if !self.handled_refs.insert(key) {
            return;
        }
        self.unresolved.push(UnresolvedRef {
            src: endpoint.to_string(),
            relation: Relation::HandledBy,
            name: name.to_string(),
            qualifier: qualifier.to_string(),
            file: self.file.to_string(),
            line,
        });
    }

    /// 落一条 `EXTRACTED` 的 `handled_by` 边。
    fn handled_edge(&mut self, endpoint: &str, line: u32, dst: String) {
        let key = (endpoint.to_string(), dst.clone(), line);
        if !self.handled.insert(key) {
            return;
        }
        self.edges.push(Edge {
            src: endpoint.to_string(),
            dst,
            relation: Relation::HandledBy,
            confidence: Confidence::Extracted,
            file: Some(self.file.to_string()),
            line,
        });
    }

    /// 产出 `函数/文件 --[calls_endpoint]--> endpoint` 的未解析引用。
    pub(crate) fn calls_endpoint(&mut self, id: &str, line: u32) {
        let src = self.owner(line);
        let key = (src.clone(), id.to_string(), line);
        if !self.calls.insert(key) {
            return;
        }
        self.unresolved.push(UnresolvedRef {
            src,
            relation: Relation::CallsEndpoint,
            name: id.to_string(),
            qualifier: String::new(),
            file: self.file.to_string(),
            line,
        });
    }

    /// 产出语言无关的 `table:` 节点;同一 ID 只留第一次(保留最早定义行)。
    ///
    /// 只有定义方(DDL/ORM Schema)可以调用;读写方一律发引用,避免多端互相覆盖。
    pub(crate) fn table_node(&mut self, id: &str, line: u32, signature: Option<&str>) -> bool {
        if !self.tables.insert(id.to_string()) {
            return false;
        }
        let Some(node) = canonical_node(NodeKind::DbTable, id, self.file, line, signature) else {
            self.tables.remove(id);
            return false;
        };
        self.nodes.push(node);
        true
    }

    /// 读表引用:src 取最内层所属函数/方法,找不到落文件节点。
    pub(crate) fn read_table(&mut self, id: &str, line: u32) {
        let src = self.owner(line);
        self.table_ref_from(&src, Relation::ReadsTable, id, line);
    }

    /// 写表引用:src 取最内层所属函数/方法,找不到落文件节点。
    pub(crate) fn write_table(&mut self, id: &str, line: u32) {
        let src = self.owner(line);
        self.table_ref_from(&src, Relation::WritesTable, id, line);
    }

    /// 显式指定 src 的表读写引用(迁移脚本固定为 `file:<path>`)。
    ///
    /// 同一 `src + 关系 + 表 + 行` 只发一次:多方言回退或重复扫描不会造重复边。
    pub(crate) fn table_ref_from(&mut self, src: &str, relation: Relation, id: &str, line: u32) {
        let key = (src.to_string(), relation.as_str(), id.to_string(), line);
        if !self.table_uses.insert(key) {
            return;
        }
        self.unresolved.push(UnresolvedRef {
            src: src.to_string(),
            relation,
            name: id.to_string(),
            qualifier: String::new(),
            file: self.file.to_string(),
            line,
        });
    }

    /// 外键引用:子表 → 父表(两端都是规范 `table:` ID)。
    ///
    /// 子表节点必须已经存在(定义方或其它文件的分片);真正缺失时由链接阶段丢弃,
    /// 不会凭空造一条没有起点的边。自引用外键由核心链接阶段跳过,这里直接不发。
    pub(crate) fn foreign_key(&mut self, child: &str, parent: &str, line: u32) {
        if child == parent {
            return;
        }
        let key = (child.to_string(), parent.to_string(), line);
        if !self.foreign_keys.insert(key) {
            return;
        }
        self.unresolved.push(UnresolvedRef {
            src: child.to_string(),
            relation: Relation::ForeignKey,
            name: parent.to_string(),
            qualifier: String::new(),
            file: self.file.to_string(),
            line,
        });
    }

    /// 产出权威事件通道节点;同一 ID 只留第一次(AsyncAPI 定义方专用)。
    ///
    /// 与 [`Self::table_node`] 同口径:源码里的发布方/消费方只发引用,缺定义由链接阶段
    /// 物化占位节点,避免多端互相覆盖。
    pub(crate) fn event_channel(&mut self, id: &str, line: u32, signature: Option<&str>) -> bool {
        if !self.events.insert(id.to_string()) {
            return false;
        }
        let Some(node) = canonical_node(NodeKind::EventChannel, id, self.file, line, signature)
        else {
            self.events.remove(id);
            return false;
        };
        self.nodes.push(node);
        true
    }

    /// 发布事件:`函数/文件 --[publishes_event]--> event:<broker>:<topic>`。
    ///
    /// 通道可能还没被任何 AsyncAPI 定义,链接阶段会按"字典序首个发布方"物化占位。
    pub(crate) fn publishes_event(&mut self, id: &str, line: u32) {
        let src = self.owner(line);
        let key = (
            src.clone(),
            Relation::PublishesEvent.as_str(),
            id.to_string(),
            line,
        );
        if !self.event_uses.insert(key) {
            return;
        }
        self.unresolved.push(UnresolvedRef {
            src,
            relation: Relation::PublishesEvent,
            name: id.to_string(),
            qualifier: String::new(),
            file: self.file.to_string(),
            line,
        });
    }

    /// 订阅事件:`event:<broker>:<topic> --[subscribes_event]--> 消费函数/文件`。
    ///
    /// 与其它引用相反:这里的 `src` 是规范通道(可能尚未存在),`name` 才是要解析的
    /// 消费方符号。链接阶段先按"字典序首个发布方、否则首个消费方"物化通道,再按普通
    /// 符号解析消费者——否则孤儿消费者(没有发布方)整条边会丢。
    pub(crate) fn subscribes_event(&mut self, id: &str, line: u32, consumer: Handler<'_>) {
        // 内联消费者直接把**节点 ID** 写成引用目标(链接阶段优先按 ID 命中),
        // 具名回调才走"名字 + 限定路径"的普通符号解析。
        let (name, qualifier): (String, String) = match consumer {
            Handler::Named { name, qualifier } => (name.to_string(), qualifier.to_string()),
            Handler::Inline => (self.owner(line), String::new()),
            Handler::Next => (self.owner_after(line), String::new()),
        };
        let key = (
            id.to_string(),
            Relation::SubscribesEvent.as_str(),
            name.to_string(),
            line,
        );
        if !self.event_uses.insert(key) {
            return;
        }
        self.unresolved.push(UnresolvedRef {
            src: id.to_string(),
            relation: Relation::SubscribesEvent,
            name,
            qualifier,
            file: self.file.to_string(),
            line,
        });
    }

    /// 注解下方的第一个函数/方法(行号 ≥ `line` 的最小者),没有就退回 [`Self::owner`]。
    ///
    /// Spring 的 `@KafkaListener` 写在方法上方,注解行本身不属于任何函数;用"下方第一个"
    /// 才能把消费者落到真实方法上,而不是落到类或文件。
    pub(crate) fn owner_after(&self, line: u32) -> String {
        let mut best: Option<&Node> = None;
        for node in self.existing {
            if node.file != self.file
                || !matches!(node.kind, NodeKind::Function | NodeKind::Method)
                || node.line < line
            {
                continue;
            }
            let better = match best {
                None => true,
                Some(current) => {
                    (node.line, node.id.as_str()) < (current.line, current.id.as_str())
                }
            };
            if better {
                best = Some(node);
            }
        }
        best.map_or_else(|| self.owner(line), |node| node.id.clone())
    }

    /// 最内层所属函数/方法;没有就落到文件节点。
    pub(crate) fn owner(&self, line: u32) -> String {
        let mut best: Option<&Node> = None;
        for node in self.existing {
            if node.file != self.file
                || !matches!(node.kind, NodeKind::Function | NodeKind::Method)
                || node.line == 0
                || node.line > line
                || line > node.end_line.max(node.line)
            {
                continue;
            }
            let better = match best {
                None => true,
                Some(current) => {
                    (
                        node.line,
                        std::cmp::Reverse(node.end_line),
                        node.id.as_str(),
                    ) > (
                        current.line,
                        std::cmp::Reverse(current.end_line),
                        current.id.as_str(),
                    )
                }
            };
            if better {
                best = Some(node);
            }
        }
        best.map_or_else(|| format!("file:{}", self.file), |node| node.id.clone())
    }

    /// 本文件唯一的同名函数/方法;0 个或多个返回 `None`。
    fn same_file_symbol(&self, name: &str) -> Option<String> {
        let mut found: Option<&Node> = None;
        for node in self.existing {
            if node.file != self.file
                || node.label != name
                || !matches!(node.kind, NodeKind::Function | NodeKind::Method)
            {
                continue;
            }
            if found.is_some() {
                // 同名重载/重复定义:不猜。
                return None;
            }
            found = Some(node);
        }
        found.map(|node| node.id.clone())
    }

    /// 完成分片。
    pub(crate) fn finish(self) -> FileFragment {
        FileFragment {
            nodes: self.nodes,
            edges: self.edges,
            unresolved: self.unresolved,
            mounts: self.mounts,
        }
    }
}
