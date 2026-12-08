//! Python 语法树遍历:产出节点、确定的边与待解析引用。
//!
//! 本文件包含:
//! - [`extract`] —单文件入口(收集条目 → 扫描函数体);
//! - [`Walker`] —遍历状态:待扫描函数体、当前作用域与类内标记;
//! - 条目处理:`class` / `def` / 装饰器包装 / 导入;
//! - 字段处理:类体注解与 `__init__` 里 `self.x: T` 的 `has_field`;
//! - 调用处理:同文件能唯一定位就落 `EXTRACTED` 边,否则记
//!   [`karta_core::UnresolvedRef`]。
//!
//! 图谱纪律(稳定 ID、作用域消歧、限定路径防误连、内建过滤、统一产出)全部交给
//! [`karta_core::FragmentBuilder`];本文件只负责 Python 自己的语法判断与导入路径
//! 策略,不依赖任何跨语言 spec。
//!
//! 纪律:
//! - **不做跨文件猜测**:函数体里解析不到的目标只留名字,交给 `karta_core::link`;
//! - **receiver 类型未知的方法调用直接丢**:`store.save()` 里的 `store` 只是个名字,
//!   名字对上不等于同一个实体;
//! - **函数体不下钻**:函数体内联的 `def` / `class` 不是本文件的条目,它们内部的
//!   调用也不算外层函数的调用;
//! - 类体内的函数是 `method`,模块级函数是 `function`。
//!
//! 与拆分前 `karta-langs` 的 Python 行为逐条一致,包括两处历史口径(本次拆分
//! 不改产出语义,故保留并在此写明):
//! - 基类列表(`class Child(Base)`)不产生 `inherits` 边:旧通用引擎按节点**种类**
//!   `superclasses` 匹配,而 tree-sitter-python 里基类节点的种类是 `argument_list`;
//! - `from a.b import C` 会先按模块 `a.b`、再按叶子 `a.b.C` 各展开一批候选文件
//!   (旧引擎对叶子的读取天然重复一次,重复边由索引的边去重吸收)。

use karta_core::{
    FileFragment, FragmentBuilder, LocalBindings, NodeId, NodeKind, QualifierPolicy, Relation,
    make_symbol_id,
};
use karta_treesitter::{
    Tree, TsNode, end_line_of, line_of, named_children, signature_of, text_of, text_opt,
};

use crate::builtins::is_builtin;
use crate::paths::dotted_candidates;

/// Python 的限定路径策略(`self` / `cls` 段过滤,限定段至少保留 1 个)。
const POLICY: QualifierPolicy = QualifierPolicy::Standard;

/// 节点上的语言标签(与 `karta_core::Language::Python` 的展示名一致)。
const LANGUAGE: &str = "python";

/// 单行签名口径:折叠空白后按 160 个字符截断(超出补 `...`)。
const SIGNATURE_LIMIT: Option<usize> = Some(160);

/// 单文件抽取入口。
pub(crate) fn extract(file: &str, source: &str, tree: &Tree) -> FileFragment {
    let mut walker = Walker::new(file, source);
    // 没有独立的预扫描:Python 唯一的类型声明(`class`)本身就是作用域容器,
    // 旧引擎的预扫描对它什么也不登记(先引用后定义的类名不参与同文件消歧)。
    walker.walk_container(tree.root_node(), &format!("file:{file}"));
    walker.scan_bodies();
    walker.finish()
}

/// 待扫描的函数体:条目处理完、符号表齐了再解析调用。
struct Body<'tree> {
    /// 函数节点(取参数与局部绑定,过滤局部名字)。
    node: TsNode<'tree>,
    /// 所属函数/方法的节点 ID。
    owner: NodeId,
    /// 函数所在作用域(类名链)。
    scope: Vec<String>,
}

/// 遍历状态。
struct Walker<'a, 'tree> {
    /// 源文本。
    source: &'a str,
    /// 图谱纪律层(节点/边/引用/符号表)。
    builder: FragmentBuilder<'a>,
    /// 待扫描函数体。
    bodies: Vec<Body<'tree>>,
    /// 是否处在类体里(决定 `def` 落在 `method` 还是 `function`)。
    in_class: bool,
}

impl<'a, 'tree> Walker<'a, 'tree> {
    fn new(file: &'a str, source: &'a str) -> Self {
        Self {
            source,
            builder: FragmentBuilder::new(file, LANGUAGE),
            bodies: Vec::new(),
            in_class: false,
        }
    }

    /// 收尾:交出分片。
    fn finish(self) -> FileFragment {
        self.builder.finish()
    }

    // ---- 条目 ---------------------------------------------------------------

    fn walk_container(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        for child in named_children(node) {
            self.walk_item(child, parent);
        }
    }

    fn walk_item(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        match node.kind() {
            // 装饰器包装:只对里面的定义感兴趣(`@decorator` 本身不是条目)。
            "decorated_definition" => {
                let inner = node.child_by_field_name("definition").or_else(|| {
                    named_children(node)
                        .into_iter()
                        .find(|child| is_item_kind(child.kind()))
                });
                if let Some(inner) = inner {
                    self.walk_item(inner, parent);
                }
            }
            "class_definition" => self.visit_class(node, parent),
            "function_definition" => self.visit_function(node, parent),
            "import_statement" | "import_from_statement" => {
                self.visit_import(node);
                // 导入语句下的名字不是条目,继续下钻只为与旧引擎同序兜底。
                self.walk_container(node, parent);
            }
            // 其余节点(块、`if`、表达式语句……)继续往下找条目。
            _ => self.walk_container(node, parent),
        }
    }

    fn visit_class(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        let id = make_symbol_id(self.builder.file(), self.builder.scope(), &name);
        let line = line_of(node);
        let signature = signature_of(node, None, self.source, SIGNATURE_LIMIT);
        self.builder.push_symbol(
            id.clone(),
            &name,
            NodeKind::Struct,
            line,
            end_line_of(node),
            signature,
        );
        self.builder
            .push_edge(parent.clone(), id.clone(), Relation::Contains, line);
        self.note_type(&name, &id);
        // 基类列表(`bases`)不发射 `inherits`:拆分前的通用引擎按节点种类
        // `superclasses` 匹配,tree-sitter-python 里基类节点是 `argument_list`,
        // 从来没匹配上。本次拆分不改产出语义,详见模块文档。
        self.record_class_fields(&id, node);

        let Some(body) = node.child_by_field_name("body") else {
            return;
        };
        let scope_len = self.builder.scope_len();
        let was_in_class = self.in_class;
        self.builder.push_scope(name);
        self.in_class = true;
        self.walk_container(body, &id);
        self.builder.truncate_scope(scope_len);
        self.in_class = was_in_class;
    }

    fn visit_function(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        let kind = if self.in_class {
            NodeKind::Method
        } else {
            NodeKind::Function
        };
        let scope = self.builder.scope().to_vec();
        let id = make_symbol_id(self.builder.file(), &scope, &name);
        let line = line_of(node);
        let signature = signature_of(node, None, self.source, SIGNATURE_LIMIT);
        self.builder
            .push_symbol(id.clone(), &name, kind, line, end_line_of(node), signature);
        self.builder
            .push_edge(parent.clone(), id.clone(), Relation::Contains, line);
        self.note_type(&name, &id);

        // 参数类型与返回类型上的引用(`x: User`、`-> User`)。
        if let Some(parameters) = node.child_by_field_name("parameters") {
            for parameter in named_children(parameters) {
                if let Some(ty) = parameter.child_by_field_name("type") {
                    self.add_type_refs(&id, ty);
                }
            }
        }
        if let Some(return_type) = node.child_by_field_name("return_type") {
            self.add_type_refs(&id, return_type);
        }
        if node.child_by_field_name("body").is_some() {
            self.bodies.push(Body {
                node,
                owner: id,
                scope,
            });
        }
    }

    // ---- 字段 ---------------------------------------------------------------

    /// 类体上的注解字段与 `__init__` 里的 `self.x: T` 都是组合关系。
    ///
    /// 只从这两个位置取,不把普通参数或局部变量混进 `has_field`。
    fn record_class_fields(&mut self, owner: &NodeId, node: TsNode<'tree>) {
        let Some(body) = node.child_by_field_name("body") else {
            return;
        };
        for statement in named_children(body) {
            match statement.kind() {
                // `items: list[Item]`:类体里的裸注解(左侧必须是裸名字)。
                "expression_statement" => {
                    for assignment in named_children(statement) {
                        if assignment.kind() == "assignment"
                            && assignment
                                .child_by_field_name("left")
                                .is_some_and(|left| left.kind() == "identifier")
                            && let Some(ty) = assignment.child_by_field_name("type")
                        {
                            self.add_type_refs_with_relation(owner, ty, Relation::HasField);
                        }
                    }
                }
                // `def __init__(...): self.owner: User = user`
                "function_definition" => {
                    let is_init = statement
                        .child_by_field_name("name")
                        .is_some_and(|name| text_of(name, self.source) == "__init__");
                    if is_init && let Some(init_body) = statement.child_by_field_name("body") {
                        self.record_init_fields(owner, init_body);
                    }
                }
                _ => {}
            }
        }
    }

    fn record_init_fields(&mut self, owner: &NodeId, node: TsNode<'tree>) {
        for child in named_children(node) {
            // 嵌套函数/类里的 `self.x` 不属于本类的构造字段。
            if matches!(child.kind(), "function_definition" | "class_definition") {
                continue;
            }
            if child.kind() == "assignment"
                && child.child_by_field_name("left").is_some_and(|left| {
                    left.kind() == "attribute"
                        && left
                            .child_by_field_name("object")
                            .is_some_and(|object| text_of(object, self.source) == "self")
                })
                && let Some(ty) = child.child_by_field_name("type")
            {
                self.add_type_refs_with_relation(owner, ty, Relation::HasField);
            }
            self.record_init_fields(owner, child);
        }
    }

    // ---- 导入 ---------------------------------------------------------------

    fn visit_import(&mut self, node: TsNode<'tree>) {
        let line = line_of(node);
        for target in self.dotted_targets(node) {
            self.builder.push_file_import(&target, line);
        }
    }

    /// `import a.b` / `import a.b as c` / `from a.b import C` / `from . import x`。
    fn dotted_targets(&self, node: TsNode<'tree>) -> Vec<String> {
        let file = self.builder.file();
        let mut targets: Vec<String> = Vec::new();
        match node.kind() {
            "import_statement" => {
                for child in named_children(node) {
                    let text = text_of(child, self.source);
                    let module = text.split(" as ").next().unwrap_or(text.as_str());
                    targets.extend(dotted_candidates(file, module, 0));
                }
            }
            "import_from_statement" => {
                let (module, dots) = match node.child_by_field_name("module_name") {
                    Some(module_node) if module_node.kind() == "relative_import" => {
                        let text = text_of(module_node, self.source);
                        let dots = text.chars().take_while(|ch| *ch == '.').count();
                        (text.trim_start_matches('.').to_string(), dots)
                    }
                    Some(module_node) => (text_of(module_node, self.source), 0),
                    None => (String::new(), 1),
                };
                targets.extend(dotted_candidates(file, &module, dots));

                // 被导入的叶子:`name` 字段(0.25 语法里可重复,取第一个),
                // 再逐个展开它自己的子节点。`names` 字段与 `import_list` 节点在
                // 当前语法里都不存在,读取顺序保持与旧引擎一致,便于日后核对。
                let mut leaves: Vec<String> = Vec::new();
                for field in ["name", "names"] {
                    if let Some(names) = node.child_by_field_name(field) {
                        leaves.push(text_of(names, self.source));
                        for name in named_children(names) {
                            leaves.push(text_of(name, self.source));
                        }
                    }
                }
                for child in named_children(node) {
                    if child.kind() == "import_list" {
                        for name in named_children(child) {
                            leaves.push(text_of(name, self.source));
                        }
                    }
                }
                for leaf in leaves {
                    let leaf = leaf
                        .split(" as ")
                        .next()
                        .unwrap_or(leaf.as_str())
                        .trim()
                        .to_string();
                    if leaf.is_empty() || leaf == "*" {
                        continue;
                    }
                    let combined = if module.is_empty() {
                        leaf
                    } else {
                        format!("{module}.{leaf}")
                    };
                    targets.extend(dotted_candidates(file, &combined, dots));
                }
            }
            _ => {}
        }
        targets
    }

    // ---- 函数体里的调用 -----------------------------------------------------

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
            if is_item_kind(child.kind()) {
                continue;
            }
            if child.kind() == "call" {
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
        // 行号指向**被调用的名字**,不是整条链的起点。
        let (name, receiver, line) = match function.kind() {
            "identifier" => (
                text_of(function, self.source),
                Receiver::Free,
                line_of(function),
            ),
            "attribute" => {
                let Some(attribute) = function.child_by_field_name("attribute") else {
                    return;
                };
                let receiver = function
                    .child_by_field_name("object")
                    .map_or(Receiver::Unknown, |object| {
                        self.classify_receiver(object, locals)
                    });
                (
                    text_of(attribute, self.source),
                    receiver,
                    line_of(attribute),
                )
            }
            _ => return,
        };
        self.emit_call(owner, scope, locals, &name, receiver, line);
    }

    /// receiver 能确定到什么程度:`self` → 当前类作用域;已知静态类型的变量 →
    /// 该类型;其余(局部变量、调用结果、外部包)一律未知。
    fn classify_receiver(&self, receiver: TsNode<'tree>, locals: &LocalBindings) -> Receiver {
        let text = text_of(receiver, self.source);
        if text == "self" {
            return Receiver::SelfScope;
        }
        if let Some(ty) = locals.type_of(&text) {
            return Receiver::Qualified(ty.to_string());
        }
        Receiver::Unknown
    }

    fn emit_call(
        &mut self,
        owner: &NodeId,
        scope: &[String],
        locals: &LocalBindings,
        name: &str,
        receiver: Receiver,
        line: u32,
    ) {
        if name.is_empty() {
            return;
        }
        // receiver 已知类型时走限定路径,不做局部名过滤(名字本来就不是局部变量);
        // 自由调用与 `self.` 调用才需要用局部绑定挡住同名的全局函数。
        let (qualifier, check_locals) = match receiver {
            Receiver::Unknown => return,
            Receiver::Free | Receiver::SelfScope => (String::new(), true),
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

    // ---- 类型引用 -----------------------------------------------------------

    /// 普通类型位置上的引用(参数/返回/字段):唯一命中落边,否则交给链接阶段。
    fn add_type_refs(&mut self, owner: &NodeId, node: TsNode<'tree>) {
        self.add_type_refs_with_relation(owner, node, Relation::References);
    }

    /// 递归解包注解容器(`list[Item]`、`A | B`)后发射指定关系。
    fn add_type_refs_with_relation(
        &mut self,
        owner: &NodeId,
        node: TsNode<'tree>,
        relation: Relation,
    ) {
        match node.kind() {
            "identifier" => {
                if let Some((qualifier, name)) = self.name_parts(node) {
                    self.push_type_relation(owner, &name, &qualifier, relation, line_of(node));
                }
            }
            // 字符串注解(`x: "User"`)与字面量不算类型引用。
            "string" | "comment" | "number" => {}
            _ => {
                // 只递归类型位置:字段/变量的 `name` 子节点是名字不是类型。
                let name_child = node.child_by_field_name("name");
                for child in named_children(node) {
                    if Some(child) == name_child {
                        continue;
                    }
                    self.add_type_refs_with_relation(owner, child, relation);
                }
            }
        }
    }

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

    // ---- 小工具 -------------------------------------------------------------

    fn name_of(&self, node: TsNode<'tree>) -> Option<String> {
        node.child_by_field_name("name")
            .and_then(|name| text_opt(name, self.source))
    }

    /// 类型文本的限定部分与名字(`a.B` → 限定 `a`、名字 `B`)。
    fn name_parts(&self, node: TsNode<'tree>) -> Option<(String, String)> {
        let text = text_opt(node, self.source)?;
        let text = text.trim();
        let split = text
            .rsplit_once("::")
            .or_else(|| text.rsplit_once('.'))
            .or_else(|| text.rsplit_once("->"));
        Some(match split {
            Some((qualifier, name)) => (qualifier.to_string(), name.to_string()),
            None => (String::new(), text.to_string()),
        })
    }

    /// 把条目名登记进本文件符号表(内建过滤要用「本文件是否声明了同名类型」)。
    ///
    /// 注意登记时机是**遍历到条目时**,不是提前预扫描:先引用后定义的类名
    /// 不参与同文件消歧,这一点与拆分前完全一致。
    fn note_type(&mut self, name: &str, id: &NodeId) {
        self.builder.prescan_type(name, id);
    }
}

/// 是否是条目节点(扫描函数体时跳过,避免把嵌套定义算进调用方)。
fn is_item_kind(kind: &str) -> bool {
    matches!(kind, "function_definition" | "class_definition")
}

/// `obj.method()` 里 receiver 能确定到什么程度。
enum Receiver {
    /// 自由调用(`foo()`、`pkg.func()`)。
    Free,
    /// `self.` 开头的调用:在本作用域里找。
    SelfScope,
    /// receiver 的静态类型已知:用限定路径收窄。
    Qualified(String),
    /// receiver 类型未知:丢掉。
    Unknown,
}

/// 收集参数与局部变量里的名字与显式类型标注。
///
/// Python 只对**带注解**的参数(`x: T`)与赋值语句登记:裸参数
/// (`def f(x)`)在拆分前也没有登记,这里保持一致。
fn collect_locals(node: TsNode<'_>, source: &str, out: &mut LocalBindings) {
    if matches!(
        node.kind(),
        "typed_parameter" | "typed_default_parameter" | "assignment"
    ) {
        let ty = node
            .child_by_field_name("type")
            .map(|ty| normalize_type(&text_of(ty, source)));
        if let Some(name) = declaration_name(node, source) {
            out.note(&name, ty);
        }
    }
    for child in named_children(node) {
        collect_locals(child, source, out);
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
        .find(|child| child.kind() == "identifier")
        .map(|child| text_of(child, source))
}

/// 类型文本归一:`pkg.Foo[int]` → `Foo`(取最后一段、去掉下标/指针)。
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
