//! Go 语法树遍历:产出节点、确定的边与待解析引用。
//!
//! 本文件包含:
//! - [`extract`] —单文件入口(预扫描类型 → 压入包作用域 → 收集条目 → 扫描函数体);
//! - [`Walker`] —遍历状态:待扫描函数体、文件级包名;
//! - 条目处理:`func`/方法(接收者即作用域)、`type X struct|interface`、`import`;
//! - 引用处理:字段与嵌入类型(`has_field`)、参数/返回值类型引用、`pkg.Func()` 与同包调用;
//! - 导入处理:每个 `import_spec` 按后缀展开成包目录候选。
//!
//! 图谱纪律(稳定 ID、作用域消歧、限定路径收窄、内建过滤、统一产出)全部交给
//! [`karta_core::FragmentBuilder`];本文件只负责 Go 自己的语法判断与导入路径策略。
//!
//! Go 的口径(与拆分前逐条一致):
//! - **包名是所有符号的作用域前缀**:`pkg/util/util.go::util::Cache`;
//! - **接收者只是作用域段**:`func (c *Cache) Bump()` 的节点 ID 是
//!   `pkg/util/util.go::util::Cache::Bump`,标签是 `Bump`(节点种类沿用 `Function`);
//! - **无边限定的调用默认带包名**:同包跨文件调用靠它收窄;
//! - **外部选择子不落本地边**:`fmt.Errorf(...)` 与 `w.Header().Set(...)` 的 receiver
//!   既不是本仓的包也不是已知类型,本地解析不到就只留待链接的名字;
//! - **复合字面量不推类型**:`app := &App{}` 不产生 receiver 类型,只有
//!   `var app App` / 接收者 / 参数这种显式标注才会把 `app.Handle()` 收窄到 `App::Handle`。

use karta_core::{
    FileFragment, FragmentBuilder, LocalBindings, NodeId, NodeKind, QualifierPolicy, Relation,
    make_symbol_id,
};
use karta_treesitter::{
    Tree, TsNode, end_line_of, line_of, named_children, signature_of, text_of, text_opt,
};

use crate::builtins::is_builtin_type;
use crate::paths::import_dirs;

/// 限定路径策略:`store.Save()` 至少保留 1 个限定段,不得退化成「包名 + Save」。
const POLICY: QualifierPolicy = QualifierPolicy::Standard;

/// 签名口径:折叠空白后截断到 160 字符并追加 `"..."`(六门非 Rust 语言的统一口径)。
const SIGNATURE_CHARS: Option<usize> = Some(160);

/// 单文件抽取入口。
pub(crate) fn extract(file: &str, source: &str, tree: &Tree) -> FileFragment {
    let mut walker = Walker::new(file, source);
    walker.prescan_types(tree.root_node());
    walker.push_package_scope(tree.root_node());
    walker.visit_container(tree.root_node(), &format!("file:{file}"));
    walker.scan_bodies();
    walker.builder.finish()
}

/// 待扫描的函数体:条目处理完、符号表齐了再解析调用。
struct Body<'tree> {
    /// 函数声明节点(取参数、接收者、`var` 绑定)。
    node: TsNode<'tree>,
    /// 所属函数/方法的节点 ID。
    owner: NodeId,
    /// 函数所在作用域(包名 + 接收者类型)。
    scope: Vec<String>,
}

/// 遍历状态。
struct Walker<'a, 'tree> {
    /// 工作区相对路径。
    file: &'a str,
    /// 源文本。
    source: &'a str,
    /// 图谱纪律层(节点/边/引用/符号表/作用域栈)。
    builder: FragmentBuilder<'a>,
    /// 待扫描函数体。
    bodies: Vec<Body<'tree>>,
    /// 文件级包名(`package x`);用作无限定调用的默认限定。
    package: Option<String>,
}

impl<'a, 'tree> Walker<'a, 'tree> {
    fn new(file: &'a str, source: &'a str) -> Self {
        Self {
            file,
            source,
            builder: FragmentBuilder::new(file, "go"),
            bodies: Vec::new(),
            package: None,
        }
    }

    // ---- 阶段 1:预扫描类型声明 ------------------------------------------------

    /// 先扫一遍类型声明:这样「先引用后定义」也能在同文件内解析,内建名过滤也能
    /// 感知到本文件确实声明了同名类型。
    fn prescan_types(&mut self, node: TsNode<'tree>) {
        for child in named_children(node) {
            if child.kind() == "type_spec"
                && let Some(name) = self.name_of(child)
            {
                let id = make_symbol_id(self.file, &[], &name);
                self.builder.prescan_type(&name, &id);
            }
            self.prescan_types(child);
        }
    }

    /// 把文件级包名压进作用域:包内符号的 ID 都带包名。
    fn push_package_scope(&mut self, root: TsNode<'tree>) {
        let Some(clause) = named_children(root)
            .into_iter()
            .find(|child| child.kind() == "package_clause")
        else {
            return;
        };
        // Go 语法的 `package_clause` 没有 `name` 字段,名字是 `package_identifier` 子节点。
        let Some(name) = clause
            .child_by_field_name("name")
            .and_then(|name| text_opt(name, self.source))
            .or_else(|| {
                named_children(clause)
                    .into_iter()
                    .find(|child| child.kind() == "package_identifier")
                    .and_then(|child| text_opt(child, self.source))
            })
        else {
            return;
        };
        self.package = Some(name.clone());
        self.builder.push_scope(name);
    }

    // ---- 阶段 2:收集条目 ------------------------------------------------------

    fn visit_container(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        for child in named_children(node) {
            self.visit_item(child, parent);
        }
    }

    fn visit_item(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        match node.kind() {
            "function_declaration" | "method_declaration" => {
                self.visit_function(node, parent);
                return;
            }
            "type_spec" => {
                self.visit_type(node, parent);
                return;
            }
            "import_declaration" => {
                self.visit_import(node);
                // `import` 里没有条目,但保持与其余分支一致的继续下钻(无副作用)。
                self.visit_container(node, parent);
                return;
            }
            // `package_clause` 不产生导入边:包内文件由包目录节点 `contains`。
            _ => {}
        }
        // 其余节点继续往下找条目:`type_declaration` 里的 `type_spec`、块里的声明等。
        self.visit_container(node, parent);
    }

    fn visit_function(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        // 接收者(`func (c *Cache) Bump()`)是 ID 的作用域段,不是标签的一部分。
        let mut id_scope = self.builder.scope().to_vec();
        if let Some(receiver) = self.receiver_type(node) {
            id_scope.push(receiver);
        }
        let id = make_symbol_id(self.file, &id_scope, &name);
        let line = line_of(node);
        let signature = signature_of(node, None, self.source, SIGNATURE_CHARS);
        self.builder.push_symbol(
            id.clone(),
            &name,
            NodeKind::Function,
            line,
            end_line_of(node),
            signature,
        );
        self.builder
            .push_edge(parent.clone(), id.clone(), Relation::Contains, line);
        // 与拆分前一致:函数名也登记进「本文件已声明的名字」表。
        self.builder.prescan_type(&name, &id);

        // 参数类型引用:`(w http.ResponseWriter)` 只认 `type` 子节点。
        if let Some(parameters) = node.child_by_field_name("parameters") {
            for parameter in named_children(parameters) {
                if let Some(ty) = parameter.child_by_field_name("type") {
                    self.record_type_refs(&id, ty, Relation::References);
                }
            }
        }
        // 返回值:`result`(Go)/`return_type`(Java/TS)/`type`(C++)。
        for field in ["return_type", "result", "type"] {
            if let Some(ty) = node.child_by_field_name(field) {
                self.record_type_refs(&id, ty, Relation::References);
            }
        }
        if node.child_by_field_name("body").is_some() {
            self.bodies.push(Body {
                node,
                owner: id,
                scope: id_scope,
            });
        }
    }

    /// `type X struct{}` → `Struct`,`type X interface{}` → `Trait`,其余 → `TypeAlias`。
    fn visit_type(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        let declared = node.child_by_field_name("type");
        let kind = match declared.map(|ty| ty.kind()) {
            Some("interface_type") => NodeKind::Trait,
            Some("struct_type") => NodeKind::Struct,
            _ => NodeKind::TypeAlias,
        };
        let id = make_symbol_id(self.file, self.builder.scope(), &name);
        let line = line_of(node);
        let signature = signature_of(node, None, self.source, SIGNATURE_CHARS);
        self.builder
            .push_symbol(id.clone(), &name, kind, line, end_line_of(node), signature);
        self.builder
            .push_edge(parent.clone(), id.clone(), Relation::Contains, line);
        self.builder.prescan_type(&name, &id);

        // 只有结构体的字段与嵌入类型算组合关系;interface 方法签名不建节点。
        if let Some(struct_type) = declared.filter(|ty| ty.kind() == "struct_type") {
            self.record_field_declarations(&id, struct_type);
        }
    }

    /// 扫描字段列表:命名字段与嵌入类型的类型都算 `has_field`。
    fn record_field_declarations(&mut self, owner: &NodeId, container: TsNode<'tree>) {
        for child in named_children(container) {
            match child.kind() {
                "field_declaration" => {
                    if let Some(ty) = child.child_by_field_name("type") {
                        self.record_type_refs(owner, ty, Relation::HasField);
                    }
                }
                "field_declaration_list" => self.record_field_declarations(owner, child),
                _ => {}
            }
        }
    }

    // ---- 导入 ------------------------------------------------------------------

    fn visit_import(&mut self, node: TsNode<'tree>) {
        let line = line_of(node);
        for target in self.import_targets(node) {
            self.builder.push_file_import(&target, line);
        }
    }

    /// 每个 `import_spec` 给出包目录候选(排序去重,保证确定性)。
    fn import_targets(&self, node: TsNode<'tree>) -> Vec<String> {
        let mut dirs = Vec::new();
        for child in named_children(node) {
            match child.kind() {
                "import_spec" => collect_import_spec(child, self.source, &mut dirs),
                "import_spec_list" => {
                    for spec in named_children(child) {
                        collect_import_spec(spec, self.source, &mut dirs);
                    }
                }
                _ => {}
            }
        }
        dirs.sort();
        dirs.dedup();
        dirs
    }

    // ---- 阶段 3:函数体里的调用 ------------------------------------------------

    fn scan_bodies(&mut self) {
        let bodies = std::mem::take(&mut self.bodies);
        for body in bodies {
            let mut locals = LocalBindings::new();
            // 接收者与参数都是局部名字:同名自由调用不得连到全局函数。
            for field in ["parameters", "receiver"] {
                if let Some(node) = body.node.child_by_field_name(field) {
                    collect_locals(node, self.source, &mut locals);
                }
            }
            collect_locals(body.node, self.source, &mut locals);
            self.scan_calls(body.node, &body.owner, &body.scope, &locals);
        }
    }

    fn scan_calls(
        &mut self,
        node: TsNode<'tree>,
        owner: &NodeId,
        scope: &[String],
        locals: &LocalBindings,
    ) {
        for child in named_children(node) {
            // 嵌套声明归它自己那条记录,不算进当前函数体。
            if is_declaration_kind(child.kind()) {
                continue;
            }
            if child.kind() == "call_expression" {
                self.record_call(child, owner, scope, locals);
            }
            self.scan_calls(child, owner, scope, locals);
        }
    }

    fn record_call(
        &mut self,
        call: TsNode<'tree>,
        owner: &NodeId,
        scope: &[String],
        locals: &LocalBindings,
    ) {
        let Some(function) = call.child_by_field_name("function") else {
            return;
        };
        // 行号指向**被调用的名字**,不是整条链的起点:多行链式调用否则会指到第一行。
        let Some((name, receiver, line)) = self.call_target(function, locals) else {
            return;
        };
        let check_locals = receiver.checks_locals();
        let qualifier = match receiver {
            // receiver 类型不明:`store.save()` 名字对上也不算调用。
            Receiver::Unknown => return,
            Receiver::Free | Receiver::SelfScope => String::new(),
            Receiver::Qualified(qualifier) => qualifier,
        };
        // Go 的包内符号默认带包名:同包跨文件调用靠它收窄。
        let qualifier = if qualifier.is_empty() {
            self.package.clone().unwrap_or_default()
        } else {
            qualifier
        };
        self.builder.emit_call(
            owner,
            scope,
            locals,
            check_locals,
            &name,
            &qualifier,
            line,
            POLICY,
        );
    }

    /// 调用的名字、receiver 与行号;`function` 不是能识别的形状时返回 `None`。
    fn call_target(
        &self,
        function: TsNode<'tree>,
        locals: &LocalBindings,
    ) -> Option<(String, Receiver, u32)> {
        match function.kind() {
            "identifier" => Some((
                text_of(function, self.source),
                Receiver::Free,
                line_of(function),
            )),
            "selector_expression" => {
                let field = function.child_by_field_name("field")?;
                let operand = function.child_by_field_name("operand");
                Some((
                    text_of(field, self.source),
                    operand.map_or(Receiver::Unknown, |operand| {
                        self.classify_receiver(operand, locals)
                    }),
                    line_of(field),
                ))
            }
            // `f[int](x)`、`(f)(x)`、`handlers[0](x)`:选择子形状不明,不猜。
            _ => None,
        }
    }

    /// receiver 能确定到什么程度。
    fn classify_receiver(&self, receiver: TsNode<'tree>, locals: &LocalBindings) -> Receiver {
        let text = text_of(receiver, self.source);
        if text == "this" || text == "self" {
            return Receiver::SelfScope;
        }
        if let Some(ty) = locals.type_of(&text) {
            return Receiver::Qualified(ty.to_string());
        }
        // 只有**裸标识符**才可能是包名:`w.Header().Set(...)` 的 receiver 是调用结果,
        // `fmt.Errorf` 的 receiver 是外部包,都不能当本仓的限定名用。
        if !matches!(
            receiver.kind(),
            "identifier" | "package_identifier" | "type_identifier"
        ) {
            return Receiver::Unknown;
        }
        Receiver::Qualified(normalize_type(&text))
    }

    // ---- 类型引用 -------------------------------------------------------------

    /// 递归解包指针/切片/映射/函数/泛型容器,只对内层用户类型发射指定关系。
    fn record_type_refs(&mut self, owner: &NodeId, node: TsNode<'tree>, relation: Relation) {
        // 参数声明只认 `type` 子节点:`(a, b, c string)` 里的名字不是类型引用,
        // 函数类型字段(`Run func(Thing) Thing`)也照此收窄。
        if node.kind() == "parameter_declaration" {
            if let Some(ty) = node.child_by_field_name("type") {
                self.record_type_refs(owner, ty, relation);
            }
            return;
        }
        match node.kind() {
            "type_identifier" | "identifier" => {
                let Some((qualifier, name)) = self.type_path_parts(node) else {
                    return;
                };
                let line = line_of(node);
                self.builder.emit_type_relation(
                    owner,
                    &name,
                    &qualifier,
                    relation,
                    line,
                    is_builtin_type(&name),
                    POLICY,
                );
            }
            _ => {
                // 只递归「类型」位置:字段/变量的 `name` 子节点是名字不是类型。
                // `generic_type` 例外——它的 `type` 字段就是被参数化的类型本身。
                let name_child = (node.kind() != "generic_type")
                    .then(|| node.child_by_field_name("name"))
                    .flatten();
                for child in named_children(node) {
                    if Some(child) == name_child {
                        continue;
                    }
                    self.record_type_refs(owner, child, relation);
                }
            }
        }
    }

    // ---- 小工具 ---------------------------------------------------------------

    fn name_of(&self, node: TsNode<'tree>) -> Option<String> {
        node.child_by_field_name("name")
            .and_then(|name| text_opt(name, self.source))
    }

    /// 类型节点的限定部分与名字(`pkg.Type` → 限定 `pkg`、名字 `Type`)。
    fn type_path_parts(&self, node: TsNode<'tree>) -> Option<(String, String)> {
        let text = text_opt(node, self.source)?;
        Some(match text.rsplit_once('.') {
            Some((qualifier, name)) => (qualifier.to_string(), name.to_string()),
            None => (String::new(), text),
        })
    }

    /// 方法声明的方法接收者类型:`func (s *Server) Start()` → `Server`。
    fn receiver_type(&self, node: TsNode<'tree>) -> Option<String> {
        if node.kind() != "method_declaration" {
            return None;
        }
        let receiver = node.child_by_field_name("receiver")?;
        let parameter = named_children(receiver).into_iter().next()?;
        // 接收者通常是 `(c *Cache)`:类型字段优先,退化时才读名字字段(错误恢复用)。
        let ty = parameter
            .child_by_field_name("type")
            .or_else(|| parameter.child_by_field_name("name"))?;
        let name = normalize_type(&text_of(ty, self.source));
        (!name.is_empty()).then_some(name)
    }
}

/// `obj.method()` 里 receiver 能确定到什么程度。
enum Receiver {
    /// 自由调用(`Helper()`):在本包/当前作用域里找。
    Free,
    /// `self.`/`this.`:在本作用域里找。
    SelfScope,
    /// receiver 类型或包名已知:用限定路径收窄。
    Qualified(String),
    /// receiver 类型未知:丢掉。
    Unknown,
}

impl Receiver {
    /// 是否要按局部绑定遮蔽(自由调用与 `self.` 共享这条纪律)。
    fn checks_locals(&self) -> bool {
        matches!(self, Receiver::Free | Receiver::SelfScope)
    }
}

/// 嵌套声明节点:扫描函数体时跳过,避免把嵌套函数算进调用方。
fn is_declaration_kind(kind: &str) -> bool {
    matches!(
        kind,
        "function_declaration" | "method_declaration" | "type_spec"
    )
}

/// 一个 `import_spec` 的包目录候选。
///
/// `alias "path"` / `_ "path"` / 纯路径都取那个带引号(或反引号)的部分。
fn collect_import_spec(spec: TsNode<'_>, source: &str, out: &mut Vec<String>) {
    let text = text_of(spec, source);
    let path = text
        .split_whitespace()
        .find(|part| part.starts_with('"') || part.starts_with('`'))
        .unwrap_or(&text);
    out.extend(import_dirs(path));
}

/// 收集参数、接收者与 `var` 声明里的局部名字和显式类型。
fn collect_locals(node: TsNode<'_>, source: &str, out: &mut LocalBindings) {
    match node.kind() {
        "parameter_declaration" | "var_spec" => {
            let ty = node
                .child_by_field_name("type")
                .map(|ty| normalize_type(&text_of(ty, source)));
            if let Some(name) = declaration_name(node, source) {
                out.note(&name, ty);
            }
        }
        // `var app App` 缺 `type` 时在 `var_spec` 上补,这里只保证名字先入表。
        "field_declaration" | "var_declaration" => {
            let ty = node
                .child_by_field_name("type")
                .map(|ty| normalize_type(&text_of(ty, source)));
            for child in named_children(node) {
                if let Some(name) = declaration_name(child, source) {
                    out.note(&name, ty.clone());
                }
                for inner in named_children(child) {
                    if let Some(name) = declaration_name(inner, source) {
                        out.note(&name, ty.clone());
                    }
                }
            }
        }
        _ => {}
    }
    for child in named_children(node) {
        collect_locals(child, source, out);
    }
}

/// 声明里的名字:`name` 字段 → 第一个标识符。
fn declaration_name(node: TsNode<'_>, source: &str) -> Option<String> {
    if let Some(name) = node.child_by_field_name("name") {
        let text = normalize_type(&text_of(name, source));
        if !text.is_empty() {
            return Some(text);
        }
    }
    named_children(node)
        .into_iter()
        .find(|child| matches!(child.kind(), "identifier" | "field_identifier"))
        .map(|child| text_of(child, source))
}

/// 类型文本归一:`*pkg.Foo` → `Foo`(取最后一段、去掉指针/下标/泛型)。
///
/// 裁剪的字符集(`<>&?[]*`)与拆分前逐字一致:Go 只用到 `*`、`[]` 与 `[T]`,
/// 其余是当年为 Java/TS/C++ 一并写的,保留是为了产出不变。
fn normalize_type(text: &str) -> String {
    let mut text = text.trim();
    if let Some(index) = text.find('<') {
        text = &text[..index];
    }
    let text = text
        .trim_end_matches(['*', '&', '?', ']', '[', ' '])
        .trim_start_matches(['*', '&', ' ']);
    let text = text.rsplit(['.', ':']).next().unwrap_or(text);
    text.trim().to_string()
}
