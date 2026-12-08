//! Java 语法树遍历:产出节点、确定的边与待解析引用。
//!
//! 本文件包含:
//! - [`extract`] —单文件入口(预扫描 → 收集条目 → 扫描方法体);
//! - [`Walker`] —遍历状态:待扫描方法体、当前作用域与类型作用域标记;
//! - 条目处理:`class`/`interface`/`enum`/`record`/`@interface`、方法、构造、紧凑构造;
//! - 导入处理:`package`/`import` → Maven/Gradle 源码根候选(见 `java_import_candidates`);
//! - 调用处理:`Helper.run()` 这类类型限定静态调用、`this.m()`/无 receiver 的隐式调用。
//!
//! 图谱纪律(稳定 ID、作用域消歧、限定路径收窄、内建过滤、统一产出)全部交给
//! [`karta_core::FragmentBuilder`];本文件只负责 Java 的语法判断与路径策略。
//!
//! 纪律:
//! - **不做跨文件猜测**:方法体里解析不到的目标只留名字,交给 `karta_core::link`;
//! - **receiver 类型未知就丢**:`store.save()` 的 `store` 是小写标识符、类型未知,
//!   名字对上也不落边;只有首字母大写的 `Helper.run()` 才当类型限定;
//! - **注解类型不下钻**:`@interface` 只建类型节点,体里的成员不再产出条目;
//! - **继承只看 `extends`/`implements` 子句**:Java 的 `interface A extends B` 用的是
//!   `extends_interfaces`,与 `class ... extends ...` 的 `superclass` 不同口径,
//!   本 walker 保持只认后者(与拆分前逐条等价)。

use karta_core::{
    FileFragment, FragmentBuilder, LocalBindings, NodeId, NodeKind, QualifierPolicy, Relation,
    make_symbol_id,
};
use karta_treesitter::{
    Tree, TsNode, end_line_of, line_of, named_children, signature_of, text_of, text_opt,
};

use crate::builtins::is_builtin;
use crate::paths::java_import_candidates;

/// Java 的限定路径策略:通用作用域消歧(至少保留一个限定段)。
const POLICY: QualifierPolicy = QualifierPolicy::Standard;

/// 单行签名长度上限(Java/JS/TS/Python/Go/C++ 同一口径)。
const SIGNATURE_CHARS: usize = 160;

/// 单文件抽取入口。
pub(crate) fn extract(file: &str, source: &str, tree: &Tree) -> FileFragment {
    let mut walker = Walker::new(file, source);
    walker.prescan(tree.root_node(), &mut Vec::new());
    walker.visit_container(tree.root_node(), &format!("file:{file}"));
    walker.scan_bodies();
    walker.finish()
}

/// 待扫描的方法体:条目处理完、符号表齐了再解析调用。
struct Body<'tree> {
    /// 方法/构造节点(取参数与局部变量声明,过滤局部名字)。
    node: TsNode<'tree>,
    /// 所属方法/构造的节点 ID。
    owner: NodeId,
    /// 方法所在作用域(外层类型链)。
    scope: Vec<String>,
}

/// 调用里 receiver 能确定到什么程度。
enum Receiver {
    /// `this.x()` 或无 receiver 的 `x()`:在当前类型作用域里找。
    SelfScope,
    /// receiver 是已知类型名(`Helper.run()`):按限定路径收窄。
    Qualified(String),
    /// receiver 类型未知(`store.save()`):丢掉。
    Unknown,
}

/// 遍历状态。
struct Walker<'a, 'tree> {
    /// 工作区相对路径。
    file: &'a str,
    /// 源文本。
    source: &'a str,
    /// 图谱纪律层(节点/边/引用/符号表)。
    builder: FragmentBuilder<'a>,
    /// 待扫描的方法体。
    bodies: Vec<Body<'tree>>,
    /// 是否处在类型作用域内(类/接口/枚举/记录体):命中时函数条目是方法。
    in_type_scope: bool,
}

impl<'a, 'tree> Walker<'a, 'tree> {
    fn new(file: &'a str, source: &'a str) -> Self {
        Self {
            file,
            source,
            builder: FragmentBuilder::new(file, "java"),
            bodies: Vec::new(),
            in_type_scope: false,
        }
    }

    /// 收尾:交出分片。
    fn finish(self) -> FileFragment {
        self.builder.finish()
    }

    // ---- 阶段 1:预扫描类型声明 ------------------------------------------------

    /// 先扫一遍类型声明,这样"先引用后定义"与内建名过滤也能看到本文件的类型。
    ///
    /// 与条目遍历的口径差异是刻意的:预扫描只关心"这个名字在本文件出现过",
    /// 嵌套在方法体/注解体里的类型也登记(它们不会被建成节点,但仍代表本地定义)。
    fn prescan(&mut self, node: TsNode<'tree>, scope: &mut Vec<String>) {
        for child in named_children(node) {
            if is_scope(child.kind())
                && let Some(name) = self.name_of(child)
            {
                if let Some(body) = child.child_by_field_name("body") {
                    scope.push(name);
                    self.prescan(body, scope);
                    scope.pop();
                }
                continue;
            }
            if is_type(child.kind())
                && let Some(name) = self.name_of(child)
            {
                let id = make_symbol_id(self.file, scope, &name);
                self.builder.prescan_type(&name, &id);
            }
            self.prescan(child, scope);
        }
    }

    // ---- 阶段 2:收集条目 ------------------------------------------------------

    fn visit_container(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        for child in named_children(node) {
            self.visit_item(child, parent);
        }
    }

    fn visit_item(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        match node.kind() {
            kind if is_scope(kind) => {
                self.visit_scope(node, parent);
                return;
            }
            kind if is_function(kind) => {
                self.visit_function(node, parent);
                return;
            }
            "annotation_type_declaration" => {
                self.visit_type(node, parent, NodeKind::Trait);
                return;
            }
            kind if is_import(kind) => {
                self.visit_import(node);
            }
            _ => {}
        }
        // 导入语句与其余节点(块、成员列表、匿名类体等)继续往下找条目。
        self.visit_container(node, parent);
    }

    /// 类型作用域(类/接口/枚举/记录):建节点并把成员挂到它下面。
    fn visit_scope(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        let kind = match node.kind() {
            "enum_declaration" => NodeKind::Enum,
            "interface_declaration" => NodeKind::Trait,
            _ => NodeKind::Struct,
        };
        let id = make_symbol_id(self.file, self.builder.scope(), &name);
        let line = line_of(node);
        let signature = signature_of(node, None, self.source, Some(SIGNATURE_CHARS));
        self.builder
            .push_symbol(id.clone(), &name, kind, line, end_line_of(node), signature);
        self.builder
            .push_edge(parent.clone(), id.clone(), Relation::Contains, line);
        // 类型名也要进本文件符号表:内建表里的名字被本地定义时不得过滤。
        self.builder.prescan_type(&name, &id);
        self.record_heritage(&id, node);
        self.record_fields(&id, node);

        let Some(body) = node.child_by_field_name("body") else {
            return;
        };
        let scope_len = self.builder.scope_len();
        let was_in_type = self.in_type_scope;
        self.builder.push_scope(name);
        self.in_type_scope = true;
        self.visit_container(body, &id);
        self.builder.truncate_scope(scope_len);
        self.in_type_scope = was_in_type;
    }

    /// 方法/构造/紧凑构造:类内即方法,参数类型与返回类型落 `references` 边。
    fn visit_function(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        let kind = if self.in_type_scope {
            NodeKind::Method
        } else {
            NodeKind::Function
        };
        let id = make_symbol_id(self.file, self.builder.scope(), &name);
        let line = line_of(node);
        let signature = signature_of(node, None, self.source, Some(SIGNATURE_CHARS));
        self.builder
            .push_symbol(id.clone(), &name, kind, line, end_line_of(node), signature);
        self.builder
            .push_edge(parent.clone(), id.clone(), Relation::Contains, line);
        self.builder.prescan_type(&name, &id);

        if let Some(parameters) = node.child_by_field_name("parameters") {
            for parameter in named_children(parameters) {
                if let Some(ty) = parameter.child_by_field_name("type") {
                    self.add_type_refs(&id, ty);
                }
            }
        }
        // 方法的返回类型在 `type` 字段;构造没有返回类型。
        if let Some(ty) = node.child_by_field_name("type") {
            self.add_type_refs(&id, ty);
        }
        if node.child_by_field_name("body").is_some() {
            self.bodies.push(Body {
                node,
                owner: id,
                scope: self.builder.scope().to_vec(),
            });
        }
    }

    /// 只建节点、不下钻的类型声明(`@interface`):体里的成员不再产出条目。
    fn visit_type(&mut self, node: TsNode<'tree>, parent: &NodeId, kind: NodeKind) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        let id = make_symbol_id(self.file, self.builder.scope(), &name);
        let line = line_of(node);
        let signature = signature_of(node, None, self.source, Some(SIGNATURE_CHARS));
        self.builder
            .push_symbol(id.clone(), &name, kind, line, end_line_of(node), signature);
        self.builder
            .push_edge(parent.clone(), id.clone(), Relation::Contains, line);
        self.builder.prescan_type(&name, &id);
        self.record_heritage(&id, node);
        self.record_fields(&id, node);
    }

    // ---- 继承与字段 -----------------------------------------------------------

    /// `extends` → `inherits`,`implements` → `implements`。
    fn record_heritage(&mut self, owner: &NodeId, node: TsNode<'tree>) {
        let mut clauses: Vec<(TsNode<'tree>, Relation)> = Vec::new();
        for child in named_children(node) {
            match child.kind() {
                "super_interfaces" => clauses.push((child, Relation::Implements)),
                "superclass" => clauses.push((child, Relation::Inherits)),
                _ => {}
            }
        }
        for (clause, relation) in clauses {
            self.add_relation_refs(owner, clause, relation);
        }
    }

    /// 类字段与 record component 的 `has_field` 组合关系。
    ///
    /// 只从字段位置提取,不把方法参数或局部变量混入;record 的 component
    /// 语义上就是字段,所以 `record Pair(User user, Item item)` 落两条 `has_field`。
    fn record_fields(&mut self, owner: &NodeId, node: TsNode<'tree>) {
        if node.kind() == "record_declaration"
            && let Some(parameters) = node.child_by_field_name("parameters")
        {
            for parameter in named_children(parameters) {
                if parameter.kind() == "formal_parameter"
                    && let Some(ty) = parameter.child_by_field_name("type")
                {
                    self.add_type_refs_with_relation(owner, ty, Relation::HasField);
                }
            }
        }
        if let Some(body) = node.child_by_field_name("body") {
            self.record_field_declarations(owner, body);
        }
    }

    /// 扫描成员列表里的字段声明;遇到方法、嵌套类型或初始化表达式就停止下钻。
    fn record_field_declarations(&mut self, owner: &NodeId, container: TsNode<'tree>) {
        for child in named_children(container) {
            match child.kind() {
                "field_declaration" => {
                    if let Some(ty) = child.child_by_field_name("type") {
                        self.add_type_refs_with_relation(owner, ty, Relation::HasField);
                    }
                }
                "class_body" | "interface_body" => {
                    self.record_field_declarations(owner, child);
                }
                _ => {}
            }
        }
    }

    // ---- 导入 ----------------------------------------------------------------

    /// `package a.b;` → 同包目录导入;`import a.b.C;` → 源码根候选文件;
    /// `import a.b.*;` → 源码根候选目录。
    fn visit_import(&mut self, node: TsNode<'tree>) {
        let line = line_of(node);
        let (files, directories) = self.import_targets(node);
        for target in files {
            self.builder.push_file_import(&target, line);
        }
        for directory in directories {
            // 目录候选保留尾斜杠:`file:a/b/` 交给索引归一化成 `dir:a/b`。
            self.builder.push_file_import(&directory, line);
        }
    }

    fn import_targets(&self, node: TsNode<'tree>) -> (Vec<String>, Vec<String>) {
        if node.kind() == "package_declaration" {
            // 同包类型不需要 import:把本包目录当隐式导入,跨文件同包调用才能收窄。
            let text = text_of(node, self.source);
            let name = text
                .trim_start_matches("package")
                .trim()
                .trim_end_matches(';')
                .trim();
            let (_, dirs) = java_import_candidates(&format!("{name}.*"));
            return (Vec::new(), dirs);
        }
        let mut text = text_of(node, self.source);
        // `import static a.b.C.m;` 与 `import a.b.C;` 的目标文件是同一个。
        text = text.trim_start_matches("import").trim().to_string();
        text = text.trim_start_matches("static").trim().to_string();
        text = text.trim_end_matches(';').trim().to_string();
        java_import_candidates(&text)
    }

    // ---- 阶段 3:方法体里的调用 -------------------------------------------------

    fn scan_bodies(&mut self) {
        let bodies = std::mem::take(&mut self.bodies);
        for body in bodies {
            let mut locals = LocalBindings::new();
            if let Some(parameters) = body.node.child_by_field_name("parameters") {
                collect_locals(parameters, self.source, &mut locals);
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
            // 嵌套条目(方法/类型)里的调用不归当前方法:它们有自己的 `bodies` 记录,
            // 或者干脆没有节点(注解体里的成员)。
            if is_function(child.kind()) || is_type(child.kind()) {
                continue;
            }
            if is_call(child.kind()) {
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
        if call.kind() == "method_invocation" {
            // Java 把名字放在 `name`、receiver 放在 `object`。
            let Some(name_node) = call.child_by_field_name("name") else {
                return;
            };
            let name = text_of(name_node, self.source);
            let line = line_of(name_node);
            let receiver = match call.child_by_field_name("object") {
                Some(object) => self.classify_receiver(object, locals),
                // `bump()` / `this.bump()`:在当前类型作用域里找。
                None => Receiver::SelfScope,
            };
            self.emit_method_call(owner, scope, locals, &name, receiver, line);
            return;
        }
        // `new Foo()` 不是调用而是指向类型的引用。
        let Some(type_node) = call.child_by_field_name("type") else {
            return;
        };
        // 只有裸类型名能当引用目标:`new ArrayList<Item>()` / `new a.b.Foo()` 的
        // 泛型实参与包名不在这里猜。
        if !matches!(type_node.kind(), "identifier" | "type_identifier") {
            return;
        }
        let name = text_of(type_node, self.source);
        let line = line_of(type_node);
        self.emit_creation_ref(owner, scope, locals, &name, line);
    }

    /// receiver 能确定到什么程度。
    fn classify_receiver(&self, receiver: TsNode<'tree>, locals: &LocalBindings) -> Receiver {
        let text = text_of(receiver, self.source);
        if matches!(receiver.kind(), "this" | "super") || text == "this" || text == "self" {
            return Receiver::SelfScope;
        }
        if let Some(ty) = locals.type_of(&text) {
            return Receiver::Qualified(ty.to_string());
        }
        // 只有**裸标识符**才可能是类型名:`fetch().go()` 的 receiver 是调用结果,
        // `items.get(0)` 的 receiver 是字段,都不能当限定名用。
        let bare = matches!(
            receiver.kind(),
            "identifier" | "type_identifier" | "package_identifier"
        );
        if !bare {
            return Receiver::Unknown;
        }
        // `Helper.run()` 是类型限定静态调用;`store.save()` 的 `store` 是小写标识符,
        // 类型未知,名字对上也不能算调用。
        if text.chars().next().is_some_and(char::is_uppercase) {
            Receiver::Qualified(normalize_type(&text))
        } else {
            Receiver::Unknown
        }
    }

    /// 方法调用:落 `calls` 边或 `calls` 未解析引用。
    fn emit_method_call(
        &mut self,
        owner: &NodeId,
        scope: &[String],
        locals: &LocalBindings,
        name: &str,
        receiver: Receiver,
        line: u32,
    ) {
        let (qualifier, check_locals) = match receiver {
            Receiver::Unknown => return,
            Receiver::SelfScope => (String::new(), true),
            // 限定调用是"类型名.成员",与同名局部变量无关。
            Receiver::Qualified(qualifier) => (qualifier, false),
        };
        self.builder.emit_call(
            owner,
            scope,
            locals,
            check_locals,
            name,
            &qualifier,
            line,
            POLICY,
        );
    }

    /// `new Foo()`:落 `references` 边或 `references` 未解析引用。
    ///
    /// 与 [`Self::emit_method_call`] 同一套纪律(局部遮蔽 → 同文件解析 → 交给链接),
    /// 只是关系是 `references` 而不是 `calls`,所以不复用 `FragmentBuilder::emit_call`。
    fn emit_creation_ref(
        &mut self,
        owner: &NodeId,
        scope: &[String],
        locals: &LocalBindings,
        name: &str,
        line: u32,
    ) {
        if name.is_empty() || locals.contains(name) {
            return;
        }
        if let Some(target) =
            self.builder
                .resolve_in_file(name, "", scope, Relation::References, POLICY)
        {
            self.builder
                .push_edge(owner.clone(), target, Relation::References, line);
            return;
        }
        self.builder
            .push_unresolved(owner, Relation::References, name, "", line);
    }

    // ---- 引用与边 -------------------------------------------------------------

    /// 普通类型位置上的引用(参数类型、返回类型)。
    fn add_type_refs(&mut self, owner: &NodeId, node: TsNode<'tree>) {
        self.add_type_refs_with_relation(owner, node, Relation::References);
    }

    /// 递归解包泛型/数组/通配等容器,只对内层用户类型发射指定关系。
    ///
    /// 调用方传进来的永远是**类型**节点(参数/字段的 `type` 字段、record component
    /// 的类型、返回类型),所以这里不需要再回头剥参数包装。
    fn add_type_refs_with_relation(
        &mut self,
        owner: &NodeId,
        node: TsNode<'tree>,
        relation: Relation,
    ) {
        match node.kind() {
            "type_identifier" | "identifier" | "scoped_type_identifier" => {
                let Some((qualifier, name)) = self.type_parts(node) else {
                    return;
                };
                let line = line_of(node);
                self.push_type_relation(owner, &name, &qualifier, relation, line);
            }
            _ => {
                // 只递归"类型"位置:`generic_type` 的 `name` 也是类型
                // (`List<Item>` 的 `List` 要按内建过滤,而不是连名字一起跳过)。
                let name_child = (node.kind() != "generic_type")
                    .then(|| node.child_by_field_name("name"))
                    .flatten();
                for child in named_children(node) {
                    if Some(child) == name_child {
                        continue;
                    }
                    self.add_type_refs_with_relation(owner, child, relation);
                }
            }
        }
    }

    /// 继承子句里的类型引用(`extends Base` / `implements Runnable`)。
    fn add_relation_refs(&mut self, owner: &NodeId, node: TsNode<'tree>, relation: Relation) {
        match node.kind() {
            "type_identifier" | "identifier" | "scoped_type_identifier" => {
                let Some((qualifier, name)) = self.type_parts(node) else {
                    return;
                };
                let line = line_of(node);
                self.push_type_relation(owner, &name, &qualifier, relation, line);
            }
            _ => {
                for child in named_children(node) {
                    self.add_relation_refs(owner, child, relation);
                }
            }
        }
    }

    /// 一条类型引用:同文件唯一就落 `EXTRACTED` 边,内建名只在本地定义时才算。
    fn push_type_relation(
        &mut self,
        owner: &NodeId,
        name: &str,
        qualifier: &str,
        relation: Relation,
        line: u32,
    ) {
        self.builder.emit_type_relation(
            owner,
            name,
            qualifier,
            relation,
            line,
            is_builtin(name),
            POLICY,
        );
    }

    // ---- 小工具 ---------------------------------------------------------------

    fn name_of(&self, node: TsNode<'tree>) -> Option<String> {
        node.child_by_field_name("name")
            .and_then(|name| text_opt(name, self.source))
    }

    /// 类型节点的限定部分与名字:`a.b.Foo` → (`a.b`, `Foo`)。
    fn type_parts(&self, node: TsNode<'tree>) -> Option<(String, String)> {
        let text = text_opt(node, self.source)?;
        let text = text.trim();
        // `a.B`(Java/TS 的限定类型)与 `a::B`(Rust/C++)都取最后一段当名字。
        Some(
            match text.rsplit_once('.').or_else(|| text.rsplit_once("::")) {
                Some((qualifier, name)) => (qualifier.to_string(), name.to_string()),
                None => (String::new(), text.to_string()),
            },
        )
    }
}

/// 是否是作用域容器(类/接口/枚举/记录)。
fn is_scope(kind: &str) -> bool {
    matches!(
        kind,
        "class_declaration" | "interface_declaration" | "enum_declaration" | "record_declaration"
    )
}

/// 是否是类型声明(含不下钻的 `@interface`)。
fn is_type(kind: &str) -> bool {
    is_scope(kind) || kind == "annotation_type_declaration"
}

/// 是否是函数条目(方法、构造、记录的紧凑构造)。
fn is_function(kind: &str) -> bool {
    matches!(
        kind,
        "method_declaration" | "constructor_declaration" | "compact_constructor_declaration"
    )
}

/// 是否是导入语句。
fn is_import(kind: &str) -> bool {
    matches!(kind, "import_declaration" | "package_declaration")
}

/// 是否是调用表达式(`new Foo()` 也在其中,关系由调用处决定)。
fn is_call(kind: &str) -> bool {
    matches!(kind, "method_invocation" | "object_creation_expression")
}

/// 收集参数、局部变量与字段里的名字与类型标注。
fn collect_locals(node: TsNode<'_>, source: &str, locals: &mut LocalBindings) {
    match node.kind() {
        "formal_parameter" | "variable_declarator" => {
            let ty = node
                .child_by_field_name("type")
                .map(|ty| normalize_type(&text_of(ty, source)));
            if let Some(name) = declaration_name(node, source) {
                locals.note(&name, ty);
            }
        }
        // 一条声明里的多个声明符共用同一个类型。
        "local_variable_declaration" | "field_declaration" => {
            let ty = node
                .child_by_field_name("type")
                .map(|ty| normalize_type(&text_of(ty, source)));
            for child in named_children(node) {
                if let Some(name) = declaration_name(child, source) {
                    locals.note(&name, ty.clone());
                }
                for inner in named_children(child) {
                    if let Some(name) = declaration_name(inner, source) {
                        locals.note(&name, ty.clone());
                    }
                }
            }
        }
        _ => {}
    }
    for child in named_children(node) {
        collect_locals(child, source, locals);
    }
}

/// 声明里的名字:`name` 字段 → `declarator` 字段 → 第一个标识符。
fn declaration_name(node: TsNode<'_>, source: &str) -> Option<String> {
    if let Some(name) = node.child_by_field_name("name") {
        let text = normalize_type(&text_of(name, source));
        if !text.is_empty() {
            return Some(text);
        }
    }
    if let Some(declarator) = node.child_by_field_name("declarator") {
        return declaration_name(declarator, source);
    }
    named_children(node)
        .into_iter()
        .find(|child| matches!(child.kind(), "identifier" | "field_identifier"))
        .map(|child| text_of(child, source))
}

/// 类型文本归一:`Map<String, List<Foo>>[]` → `Map`(去掉泛型/数组/通配)。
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
