//! 通用遍历:按 [`LangSpec`] 产出节点、确定的边与未解析引用。
//!
//! 本文件包含:
//! - [`extract`] —单文件入口(预扫描 → 收集条目 → 扫描函数体);
//! - [`Walker`] —作用域栈、符号表、待扫描函数体;
//! - 条目处理:函数、类型、作用域容器、导入、`const f = () => {}`;
//! - 调用处理:同文件按作用域解析,跨文件留给链接阶段。
//!
//! 语言差异只通过 [`LangSpec`] 与少数钩子(`name_of`/`imports`)进入,遍历逻辑共用。

use std::collections::{HashMap, HashSet};

use codegraph_core::{
    Confidence, Edge, FileFragment, Language, Node, NodeId, NodeKind, Relation, UnresolvedRef,
};
use tree_sitter::{Node as TsNode, Tree};

use crate::paths;
use crate::spec::{ImportStyle, LangSpec, MemberCall};

/// 单文件抽取入口。
pub(crate) fn extract(
    spec: &'static LangSpec,
    file: &str,
    source: &str,
    tree: &Tree,
) -> FileFragment {
    let mut walker = Walker::new(spec, file, source);
    walker.prescan(tree.root_node(), &mut Vec::new());
    walker.push_package_scope(tree.root_node());
    walker.walk_container(tree.root_node(), &format!("file:{file}"));
    walker.scan_bodies();
    walker.finish()
}

/// 本文件声明的一个符号。
struct Item {
    name: String,
    id: NodeId,
    kind: NodeKind,
}

/// 待扫描的函数体。
struct Body<'tree> {
    node: TsNode<'tree>,
    owner: NodeId,
    scope: Vec<String>,
}

/// 遍历状态。
struct Walker<'a, 'tree> {
    spec: &'static LangSpec,
    file: &'a str,
    source: &'a str,
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    unresolved: Vec<UnresolvedRef>,
    items: Vec<Item>,
    known: HashSet<NodeId>,
    types: HashMap<String, Vec<NodeId>>,
    bodies: Vec<Body<'tree>>,
    scope: Vec<String>,
    in_type_scope: bool,
    /// 文件级包名(Go 的 `package x`);用作无限定调用的默认限定与 ID 作用域。
    package: Option<String>,
}

impl<'a, 'tree> Walker<'a, 'tree> {
    fn new(spec: &'static LangSpec, file: &'a str, source: &'a str) -> Self {
        Self {
            spec,
            file,
            source,
            nodes: Vec::new(),
            edges: Vec::new(),
            unresolved: Vec::new(),
            items: Vec::new(),
            known: HashSet::new(),
            types: HashMap::new(),
            bodies: Vec::new(),
            scope: Vec::new(),
            in_type_scope: false,
            package: None,
        }
    }

    /// 把文件级包名压进作用域(Go):包内的符号 ID 都带包名。
    fn push_package_scope(&mut self, root: TsNode<'tree>) {
        let Some(kind) = self.spec.package_scope else {
            return;
        };
        let Some(clause) = named_children(root)
            .into_iter()
            .find(|child| child.kind() == kind)
        else {
            return;
        };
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
        self.scope.push(name);
    }

    fn finish(self) -> FileFragment {
        FileFragment {
            nodes: self.nodes,
            edges: self.edges,
            unresolved: self.unresolved,
        }
    }

    // ---- 预扫描:先记住本文件的类型名 ---------------------------------------

    fn prescan(&mut self, node: TsNode<'tree>, scope: &mut Vec<String>) {
        for child in named_children(node) {
            if let Some(style) = self.spec.scope_style(child.kind())
                && let Some((_, name)) = self.name_of(child)
            {
                let _ = style;
                if let Some(body) = child.child_by_field_name("body") {
                    scope.push(name);
                    self.prescan(body, scope);
                    scope.pop();
                }
                continue;
            }
            if let Some(kind) = self.spec.node_kind(child.kind())
                && let Some((_, name)) = self.name_of(child)
            {
                let id = make_id(self.file, scope, &name);
                self.types.entry(name).or_default().push(id);
                let _ = kind;
            }
            self.prescan(child, scope);
        }
    }

    // ---- 条目 ---------------------------------------------------------------

    fn walk_container(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        for child in named_children(node) {
            self.walk_item(child, parent);
        }
    }

    fn walk_item(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        // 装饰器/模板包装:只对里面的定义感兴趣。
        if matches!(node.kind(), "decorated_definition" | "template_declaration") {
            if let Some(inner) = node.child_by_field_name("definition").or_else(|| {
                named_children(node).into_iter().find(|child| {
                    self.spec.is_function(child.kind())
                        || self.spec.node_kind(child.kind()).is_some()
                        || self.spec.scope_style(child.kind()).is_some()
                })
            }) {
                self.walk_item(inner, parent);
            }
            return;
        }

        if let Some(style) = self.spec.scope_style(node.kind()) {
            self.visit_scope(node, parent, style);
            return;
        }
        if self.spec.is_function(node.kind()) {
            if self.method_definition_outside_class(node) {
                return;
            }
            self.visit_function(node, parent, None);
            return;
        }
        if let Some(kind) = self.type_kind(node) {
            self.visit_type(node, parent, kind);
            return;
        }
        if self.spec.is_import(node.kind()) {
            self.visit_import(node);
            // `export class X {}` / `export default class {}` 里还有条目,继续往下走。
            self.walk_container(node, parent);
            return;
        }
        // `const f = () => {}` / `class A { foo = () => {} }`:声明即函数条目。
        if self.spec.arrow_variables
            && matches!(node.kind(), "variable_declarator" | "field_definition")
            && let Some(value) = node.child_by_field_name("value")
            && matches!(
                value.kind(),
                "arrow_function" | "function_expression" | "generator_function"
            )
        {
            self.visit_function(node, parent, Some(value));
            return;
        }
        // 其余节点继续往下找条目(块、声明列表、if 里的函数声明等)。
        self.walk_container(node, parent);
    }

    /// 类型声明的节点种类;Go 的 `type X struct{}` / `interface{}` 要按内部类型区分。
    fn type_kind(&self, node: TsNode<'tree>) -> Option<NodeKind> {
        if let Some(kind) = self.spec.node_kind(node.kind()) {
            if node.kind() == "type_spec" {
                return Some(match node.child_by_field_name("type").map(|ty| ty.kind()) {
                    Some("interface_type") => NodeKind::Trait,
                    Some("struct_type") => NodeKind::Struct,
                    _ => NodeKind::TypeAlias,
                });
            }
            return Some(kind);
        }
        None
    }

    /// 对象字面量里的 `method_definition` 不是类成员,不建方法节点。
    fn method_definition_outside_class(&self, node: TsNode<'tree>) -> bool {
        if node.kind() != "method_definition" && node.kind() != "method_signature" {
            return false;
        }
        let Some(parent) = node.parent() else {
            return true;
        };
        !matches!(
            parent.kind(),
            "class_body" | "interface_body" | "object_type" | "declaration_list"
        )
    }

    fn visit_scope(
        &mut self,
        node: TsNode<'tree>,
        parent: &NodeId,
        style: crate::spec::ScopeStyle,
    ) {
        let Some((qualifier, name)) = self.name_of(node) else {
            return;
        };
        let kind = self.type_kind(node).unwrap_or(match style {
            crate::spec::ScopeStyle::Class => NodeKind::Struct,
            crate::spec::ScopeStyle::Namespace => NodeKind::Module,
        });
        let id = make_id(self.file, &self.scope, &name);
        let line = line_of(node);
        let signature = signature_of(node, None, self.source);
        self.push_symbol(node, &id, &name, kind, signature);
        self.push_edge(parent.clone(), id.clone(), Relation::Contains, line);
        self.note_type(&name, &id);
        self.record_heritage(&id, node);
        self.record_fields(&id, node);

        let Some(body) = node.child_by_field_name("body") else {
            return;
        };
        let _ = qualifier;
        let scope_len = self.scope.len();
        let was_in_type = self.in_type_scope;
        self.scope.push(name);
        self.in_type_scope = true;
        self.walk_container(body, &id);
        self.scope.truncate(scope_len);
        self.in_type_scope = was_in_type;
    }

    fn visit_function(
        &mut self,
        node: TsNode<'tree>,
        parent: &NodeId,
        value: Option<TsNode<'tree>>,
    ) {
        let Some((qualifier, name)) = self.name_of(node) else {
            return;
        };
        let kind = if self.in_type_scope || !qualifier.is_empty() {
            NodeKind::Method
        } else {
            NodeKind::Function
        };
        let mut id_scope = self.scope.clone();
        if let Some(receiver) = self.receiver_type(node) {
            id_scope.push(receiver);
        }
        id_scope.extend(qualifier.iter().cloned());
        let id = make_id(self.file, &id_scope, &name);
        let line = line_of(node);
        let signature = signature_of(node, value, self.source);
        self.push_symbol(node, &id, &name, kind, signature);
        self.push_edge(parent.clone(), id.clone(), Relation::Contains, line);
        self.note_type(&name, &id);

        // 参数类型/返回类型上的引用(TS/Python/C++/Java/Go)。
        if let Some(parameters) = node.child_by_field_name("parameters") {
            for parameter in named_children(parameters) {
                if let Some(ty) = parameter.child_by_field_name("type") {
                    self.add_type_refs(&id, ty);
                }
            }
        }
        for field in ["return_type", "result", "type"] {
            if let Some(ty) = node.child_by_field_name(field) {
                self.add_type_refs(&id, ty);
            }
        }
        let body = value
            .and_then(|value| value.child_by_field_name("body"))
            .or_else(|| node.child_by_field_name("body"));
        if body.is_some() {
            self.bodies.push(Body {
                node: value.unwrap_or(node),
                owner: id,
                scope: id_scope,
            });
        }
        // 函数体内联类型/嵌套函数由调用扫描忽略,这里不再下钻。
    }

    fn visit_type(&mut self, node: TsNode<'tree>, parent: &NodeId, kind: NodeKind) {
        let Some((_, name)) = self.name_of(node) else {
            return;
        };
        let id = make_id(self.file, &self.scope, &name);
        let line = line_of(node);
        let signature = signature_of(node, None, self.source);
        self.push_symbol(node, &id, &name, kind, signature);
        self.push_edge(parent.clone(), id.clone(), Relation::Contains, line);
        self.note_type(&name, &id);
        self.record_heritage(&id, node);
        self.record_fields(&id, node);
    }

    /// 只从类型声明的字段位置提取组合关系，不把普通参数或局部变量混入。
    fn record_fields(&mut self, owner: &NodeId, node: TsNode<'tree>) {
        match self.spec.language {
            Language::Go => {
                if node.kind() == "type_spec"
                    && let Some(ty) = node.child_by_field_name("type")
                    && ty.kind() == "struct_type"
                {
                    self.record_field_declarations(owner, ty);
                }
            }
            Language::Python => {
                if let Some(body) = node.child_by_field_name("body") {
                    self.record_python_fields(owner, body);
                }
            }
            Language::Java => {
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
            Language::TypeScript | Language::JavaScript | Language::Cpp => {
                if let Some(body) = node
                    .child_by_field_name("body")
                    .or_else(|| node.child_by_field_name("value"))
                {
                    self.record_field_declarations(owner, body);
                    if matches!(
                        self.spec.language,
                        Language::TypeScript | Language::JavaScript
                    ) {
                        self.record_parameter_properties(owner, body);
                    }
                }
            }
            _ => {}
        }
    }

    /// 扫描字段列表；遇到方法、嵌套类型或初始化表达式就停止下钻。
    fn record_field_declarations(&mut self, owner: &NodeId, container: TsNode<'tree>) {
        for child in named_children(container) {
            match child.kind() {
                "field_declaration"
                | "property_signature"
                | "public_field_definition"
                | "field_definition" => {
                    if let Some(ty) = child.child_by_field_name("type") {
                        self.add_type_refs_with_relation(owner, ty, Relation::HasField);
                    }
                }
                "field_declaration_list"
                | "class_body"
                | "interface_body"
                | "object_type"
                | "struct_type" => self.record_field_declarations(owner, child),
                _ => {}
            }
        }
    }

    /// TypeScript 构造函数参数属性也是字段，但必须有显式可访问性或 readonly 修饰。
    fn record_parameter_properties(&mut self, owner: &NodeId, body: TsNode<'tree>) {
        for member in named_children(body) {
            if member.kind() != "method_definition"
                || member
                    .child_by_field_name("name")
                    .map(|name| text_of(name, self.source))
                    .as_deref()
                    != Some("constructor")
            {
                continue;
            }
            let Some(parameters) = member.child_by_field_name("parameters") else {
                continue;
            };
            for parameter in named_children(parameters) {
                if !matches!(
                    parameter.kind(),
                    "required_parameter" | "optional_parameter"
                ) {
                    continue;
                }
                let is_property = named_children(parameter).into_iter().any(|child| {
                    child.kind() == "accessibility_modifier"
                        || text_of(child, self.source) == "readonly"
                });
                if is_property && let Some(ty) = parameter.child_by_field_name("type") {
                    self.add_type_refs_with_relation(owner, ty, Relation::HasField);
                }
            }
        }
    }

    fn record_python_fields(&mut self, owner: &NodeId, body: TsNode<'tree>) {
        for statement in named_children(body) {
            if statement.kind() == "expression_statement" {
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
                continue;
            }
            if statement.kind() == "function_definition"
                && statement
                    .child_by_field_name("name")
                    .map(|name| text_of(name, self.source))
                    .as_deref()
                    == Some("__init__")
                && let Some(init_body) = statement.child_by_field_name("body")
            {
                self.record_python_init_fields(owner, init_body);
            }
        }
    }

    fn record_python_init_fields(&mut self, owner: &NodeId, node: TsNode<'tree>) {
        for child in named_children(node) {
            if matches!(child.kind(), "function_definition" | "class_definition") {
                continue;
            }
            if child.kind() == "assignment"
                && child.child_by_field_name("left").is_some_and(|left| {
                    left.kind() == "attribute"
                        && left
                            .child_by_field_name("object")
                            .map(|object| text_of(object, self.source))
                            .as_deref()
                            == Some("self")
                })
                && let Some(ty) = child.child_by_field_name("type")
            {
                self.add_type_refs_with_relation(owner, ty, Relation::HasField);
            }
            self.record_python_init_fields(owner, child);
        }
    }

    fn visit_import(&mut self, node: TsNode<'tree>) {
        let line = line_of(node);
        let (files, directories) = match self.spec.import_style {
            ImportStyle::Relative => (self.relative_targets(node), Vec::new()),
            ImportStyle::Dotted => (self.dotted_targets(node), Vec::new()),
            ImportStyle::Java => self.java_targets(node),
            ImportStyle::GoPackage => (Vec::new(), self.go_targets(node)),
        };
        for target in files {
            self.push_file_import(&target, line);
        }
        for directory in directories {
            self.push_file_import(&directory, line);
        }
    }

    /// Java:`import a.b.C;` / `import a.b.*;` / `package a.b;`。
    fn java_targets(&self, node: TsNode<'tree>) -> (Vec<String>, Vec<String>) {
        if node.kind() == "package_declaration" {
            // 同包类型不需要 import:把本包目录当成隐式导入,跨文件同包调用才能收窄。
            let text = text_of(node, self.source);
            let name = text
                .trim_start_matches("package")
                .trim()
                .trim_end_matches(';')
                .trim();
            let (_, dirs) = paths::java_import_candidates(&format!("{name}.*"));
            return (Vec::new(), dirs);
        }
        let mut text = text_of(node, self.source);
        text = text.trim_start_matches("import").trim().to_string();
        text = text.trim_start_matches("static").trim().to_string();
        text = text.trim_end_matches(';').trim().to_string();
        paths::java_import_candidates(&text)
    }

    /// Go:每个 import spec 给出目录候选。
    fn go_targets(&self, node: TsNode<'tree>) -> Vec<String> {
        let mut dirs = Vec::new();
        let visit = |spec: TsNode<'tree>, dirs: &mut Vec<String>| {
            let text = text_of(spec, self.source);
            // `alias "path"` / `_ "path"` / 纯路径
            let path = text
                .split_whitespace()
                .find(|part| part.starts_with('"') || part.starts_with('`'))
                .unwrap_or(&text);
            dirs.extend(paths::go_import_dirs(path));
        };
        for child in named_children(node) {
            if child.kind() == "import_spec" {
                visit(child, &mut dirs);
            } else if child.kind() == "import_spec_list" {
                for spec in named_children(child) {
                    visit(spec, &mut dirs);
                }
            }
        }
        dirs.sort();
        dirs.dedup();
        dirs
    }

    fn relative_targets(&self, node: TsNode<'tree>) -> Vec<String> {
        if self.spec.language == codegraph_core::Language::Cpp {
            let Some(path) = node.child_by_field_name("path") else {
                return Vec::new();
            };
            return paths::include_candidates(self.file, text_of(path, self.source).as_str());
        }
        let mut targets = Vec::new();
        for field in ["source", "source_module"] {
            if let Some(source) = node.child_by_field_name(field) {
                let text = text_of(source, self.source);
                targets.extend(paths::relative_candidates(
                    self.file,
                    &text,
                    self.spec.module_extensions,
                    &["index", "mod"],
                ));
            }
        }
        targets
    }

    fn dotted_targets(&self, node: TsNode<'tree>) -> Vec<String> {
        let mut targets = Vec::new();
        let mut push = |module: &str, dots: usize| {
            targets.extend(paths::dotted_candidates(self.file, module, dots));
        };
        match node.kind() {
            "import_statement" => {
                for child in named_children(node) {
                    let text = text_of(child, self.source);
                    let module = text.split(" as ").next().unwrap_or(&text);
                    push(module, 0);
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
                push(&module, dots);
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
                        .unwrap_or(&leaf)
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
                    push(&combined, dots);
                }
            }
            _ => {}
        }
        targets
    }

    // ---- 调用 ---------------------------------------------------------------

    fn scan_bodies(&mut self) {
        let bodies = std::mem::take(&mut self.bodies);
        for body in bodies {
            let mut locals = Locals::default();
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
        locals: &Locals,
    ) {
        for child in named_children(node) {
            if self.spec.is_function(child.kind())
                || self.type_kind(child).is_some()
                || self.spec.scope_style(child.kind()).is_some()
            {
                continue;
            }
            if self.spec.is_call(child.kind()) {
                self.record_call(child, owner, scope, locals);
            }
            if self.spec.arrow_variables
                && matches!(child.kind(), "arrow_function" | "function_expression")
            {
                // 嵌套函数里的调用归它自己那条 `bodies` 记录,这里不重复算。
                continue;
            }
            self.scan_calls(child, owner, scope, locals);
        }
    }

    fn record_call(
        &mut self,
        call: TsNode<'tree>,
        owner: &NodeId,
        scope: &[String],
        locals: &Locals,
    ) {
        if matches!(
            call.kind(),
            "jsx_opening_element" | "jsx_self_closing_element"
        ) {
            let Some(name_node) = call.child_by_field_name("name") else {
                return;
            };
            let target = match name_node.kind() {
                "identifier" => {
                    let name = text_of(name_node, self.source);
                    name.bytes()
                        .next()
                        .is_some_and(|byte| byte.is_ascii_uppercase())
                        .then(|| (name, Receiver::None, line_of(name_node)))
                }
                "member_expression" | "nested_identifier" => {
                    let prop = name_node.child_by_field_name("property");
                    let obj = name_node.child_by_field_name("object");
                    prop.and_then(|prop_node| {
                        let name = text_of(prop_node, self.source);
                        name.bytes()
                            .next()
                            .is_some_and(|byte| byte.is_ascii_uppercase())
                            .then(|| {
                                let qualifier = obj
                                    .and_then(|object| text_opt(object, self.source))
                                    .map(|object| normalize_type(&object))
                                    .unwrap_or_default();
                                let recv = if qualifier.is_empty() {
                                    Receiver::Unknown
                                } else {
                                    Receiver::Qualified(qualifier)
                                };
                                (name, recv, line_of(prop_node))
                            })
                    })
                }
                _ => None,
            };
            if let Some((name, receiver, line)) = target {
                self.emit_call(owner, scope, locals, name, receiver, Relation::Calls, line);
            }
            return;
        }

        let relation = if matches!(call.kind(), "new_expression" | "object_creation_expression") {
            Relation::References
        } else {
            Relation::Calls
        };

        // Java 把名字放在 `name`、receiver 放在 `object`。
        if call.kind() == "method_invocation" {
            let Some(name_node) = call.child_by_field_name("name") else {
                return;
            };
            let name = text_of(name_node, self.source);
            let line = line_of(name_node);
            let receiver = match call.child_by_field_name("object") {
                Some(object) => self.classify_receiver(object, locals),
                None => Receiver::SelfScope,
            };
            self.emit_call(owner, scope, locals, name, receiver, relation, line);
            return;
        }

        let field = match call.kind() {
            "new_expression" => "constructor",
            "object_creation_expression" => "type",
            _ => "function",
        };
        let Some(function) = call.child_by_field_name(field) else {
            return;
        };
        // 行号取**名字**所在行,不是整条链的起点:Go/JS 常见的多行链式调用
        // (`x.Where(..)\n .OrderBy(..)`)否则会指到第一行去。
        let target = match function.kind() {
            "identifier" | "type_identifier" => Some((
                text_of(function, self.source),
                Receiver::None,
                line_of(function),
            )),
            "member_expression" => {
                let property = function.child_by_field_name("property");
                let object = function.child_by_field_name("object");
                property.map(|property| {
                    (
                        text_of(property, self.source),
                        object.map_or(Receiver::Unknown, |object| {
                            self.classify_receiver(object, locals)
                        }),
                        line_of(property),
                    )
                })
            }
            "attribute" => {
                let attribute = function.child_by_field_name("attribute");
                let object = function.child_by_field_name("object");
                attribute.map(|attribute| {
                    (
                        text_of(attribute, self.source),
                        object.map_or(Receiver::Unknown, |object| {
                            self.classify_receiver(object, locals)
                        }),
                        line_of(attribute),
                    )
                })
            }
            "field_expression" => {
                let field = function.child_by_field_name("field");
                let argument = function.child_by_field_name("argument");
                field.map(|field| {
                    (
                        text_of(field, self.source),
                        argument.map_or(Receiver::Unknown, |argument| {
                            self.classify_receiver(argument, locals)
                        }),
                        line_of(field),
                    )
                })
            }
            "selector_expression" => {
                let field = function.child_by_field_name("field");
                let operand = function.child_by_field_name("operand");
                field.map(|field| {
                    (
                        text_of(field, self.source),
                        operand.map_or(Receiver::Unknown, |operand| {
                            self.classify_receiver(operand, locals)
                        }),
                        line_of(field),
                    )
                })
            }
            "qualified_identifier" => {
                let name = function.child_by_field_name("name");
                let scope_name = function
                    .child_by_field_name("scope")
                    .and_then(|scope| text_opt(scope, self.source));
                name.map(|name| {
                    (
                        text_of(name, self.source),
                        Receiver::Qualified(normalize_type(&scope_name.unwrap_or_default())),
                        line_of(name),
                    )
                })
            }
            "field_identifier" | "property_identifier" => Some((
                text_of(function, self.source),
                Receiver::None,
                line_of(function),
            )),
            "generic_function" | "template_function" => function
                .child_by_field_name("function")
                .or_else(|| function.named_child(0))
                .map(|inner| (text_of(inner, self.source), Receiver::None, line_of(inner))),
            _ => None,
        };
        let Some((name, receiver, line)) = target else {
            return;
        };
        self.emit_call(owner, scope, locals, name, receiver, relation, line);
    }

    /// receiver 能确定到什么程度。
    fn classify_receiver(&self, receiver: TsNode<'tree>, locals: &Locals) -> Receiver {
        let text = text_of(receiver, self.source);
        if matches!(receiver.kind(), "this" | "super") || text == "this" || text == "self" {
            return Receiver::SelfScope;
        }
        if let Some(ty) = locals.types.get(&text) {
            return Receiver::Qualified(ty.clone());
        }
        // 只有**裸标识符**才可能是包/类型名:`w.Header().Set(...)` 的 receiver 是调用结果,
        // `fmt.Errorf` 的 receiver 是外部包但本仓没有这个包,都不能当限定名用。
        let bare = matches!(
            receiver.kind(),
            "identifier" | "type_identifier" | "package_identifier"
        );
        if !bare {
            return Receiver::Unknown;
        }
        match self.spec.member_call {
            MemberCall::Drop => Receiver::Unknown,
            MemberCall::PackageQualifier => Receiver::Qualified(normalize_type(&text)),
            MemberCall::UpperTypeQualifier => {
                if text.chars().next().is_some_and(char::is_uppercase) {
                    Receiver::Qualified(normalize_type(&text))
                } else {
                    // `store.save()`:局部变量类型未知,名字对上也不能算调用。
                    Receiver::Unknown
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_call(
        &mut self,
        owner: &NodeId,
        scope: &[String],
        locals: &Locals,
        name: String,
        receiver: Receiver,
        relation: Relation,
        line: u32,
    ) {
        if name.is_empty() {
            return;
        }
        let qualifier = match receiver {
            Receiver::Unknown => return,
            Receiver::None | Receiver::SelfScope => {
                if locals.names.contains(&name) {
                    // 局部变量/闭包/函数值:不落边,避免名字撞车。
                    return;
                }
                String::new()
            }
            Receiver::Qualified(qualifier) => qualifier,
        };
        // Go 的包内符号默认带包名:同包跨文件调用靠它收窄。
        let qualifier = if qualifier.is_empty() {
            self.package.clone().unwrap_or_default()
        } else {
            qualifier
        };
        if let Some(target) = self.resolve_in_file(&name, &qualifier, scope, relation) {
            self.push_edge(owner.clone(), target, relation, line);
            return;
        }
        self.unresolved.push(UnresolvedRef {
            src: owner.clone(),
            relation,
            name,
            qualifier,
            file: self.file.to_string(),
            line,
        });
    }

    /// 同文件解析:词法作用域 → 限定路径 → 本文件唯一同名。
    fn resolve_in_file(
        &self,
        name: &str,
        qualifier: &str,
        scope: &[String],
        relation: Relation,
    ) -> Option<NodeId> {
        let accepts = |kind: NodeKind| match relation {
            Relation::Calls => matches!(kind, NodeKind::Function | NodeKind::Method),
            _ => matches!(
                kind,
                NodeKind::Struct | NodeKind::Enum | NodeKind::Trait | NodeKind::TypeAlias
            ),
        };
        let known_accepts = |id: &str| {
            self.known.contains(id)
                && self
                    .items
                    .iter()
                    .any(|item| item.id == id && accepts(item.kind))
        };
        if qualifier.is_empty() {
            for depth in (0..=scope.len()).rev() {
                let id = make_id(self.file, &scope[..depth], name);
                if known_accepts(&id) {
                    return Some(id);
                }
            }
            let matches: Vec<&Item> = self
                .items
                .iter()
                .filter(|item| item.name == name && accepts(item.kind))
                .collect();
            return match matches.len() {
                1 => Some(matches[0].id.clone()),
                _ => None,
            };
        }
        let segments: Vec<String> = qualifier
            .split("::")
            .map(str::trim)
            .filter(|segment| !segment.is_empty())
            .filter(|segment| !matches!(*segment, "self" | "cls"))
            .map(str::to_string)
            .collect();
        // 至少保留一个限定段:退到 0 会变成"当前作用域 + 名字",
        // 把 `util.Helper()` 错连成同包的 `Helper`,或把 `Cell::new()` 连成 `App::new`。
        for depth in (1..=segments.len()).rev() {
            let mut full = scope.to_vec();
            full.extend(segments[..depth].iter().cloned());
            let id = make_id(self.file, &full, name);
            if known_accepts(&id) {
                return Some(id);
            }
        }
        if let Some(last) = segments.last() {
            let id = make_id(self.file, std::slice::from_ref(last), name);
            if known_accepts(&id) {
                return Some(id);
            }
        }
        None
    }

    // ---- 引用 ---------------------------------------------------------------

    /// 普通类型位置上的引用:唯一命中落 `references` 边,否则交给链接阶段。
    fn add_type_refs(&mut self, owner: &NodeId, node: TsNode<'tree>) {
        self.add_type_refs_with_relation(owner, node, Relation::References);
    }

    /// 递归解包泛型/指针/切片等容器，只对内层用户类型发射指定关系。
    fn add_type_refs_with_relation(
        &mut self,
        owner: &NodeId,
        node: TsNode<'tree>,
        relation: Relation,
    ) {
        // 参数/字段节点只认它的 `type` 子节点:Go 的 `(a, b, c string)` 会把名字拆成
        // 若干节点,递归下去会把 `b`/`c` 当成类型引用。
        if matches!(
            node.kind(),
            "parameter"
                | "parameter_declaration"
                | "formal_parameter"
                | "required_parameter"
                | "optional_parameter"
                | "typed_parameter"
                | "typed_default_parameter"
        ) {
            if let Some(ty) = node.child_by_field_name("type") {
                self.add_type_refs_with_relation(owner, ty, relation);
            }
            return;
        }
        // C++ 的 `std::vector<Item>` 外层是 qualified_identifier，名字字段是 template_type。
        // 只处理名字与其实参，忽略命名空间，避免把 `vector<Item>` 整段当成类型名。
        if node.kind() == "qualified_identifier"
            && let Some(name) = node.child_by_field_name("name")
        {
            self.add_type_refs_with_relation(owner, name, relation);
            return;
        }
        match node.kind() {
            "type_identifier"
            | "identifier"
            | "qualified_identifier"
            | "scoped_type_identifier"
            | "nested_type_identifier" => {
                let Some((qualifier, name)) = self.name_parts(node) else {
                    return;
                };
                self.push_type_relation(owner, &name, &qualifier, relation, line_of(node));
            }
            "predefined_type" | "primitive_type" | "string" | "comment" | "number" => {}
            _ => {
                // 只递归"类型"位置:字段/变量的 `name` 子节点是名字不是类型。
                // generic_type 自身的 name 例外，否则 Array<Item> 连 Item 也会一起丢掉。
                let name_child = (node.kind() != "generic_type" && node.kind() != "template_type")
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

    fn record_heritage(&mut self, owner: &NodeId, node: TsNode<'tree>) {
        let mut clauses: Vec<(TsNode<'tree>, Relation)> = Vec::new();
        for child in named_children(node) {
            match child.kind() {
                "implements_clause" | "super_interfaces" => {
                    clauses.push((child, Relation::Implements))
                }
                "extends_clause" | "extends_type_clause" | "superclasses" | "superclass" => {
                    clauses.push((child, Relation::Inherits))
                }
                "class_heritage" => {
                    for sub in named_children(child) {
                        match sub.kind() {
                            "implements_clause" => clauses.push((sub, Relation::Implements)),
                            "extends_clause" | "extends_type_clause" => {
                                clauses.push((sub, Relation::Inherits))
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        for (clause, relation) in clauses {
            self.add_relation_refs(owner, clause, relation);
        }
    }

    fn add_relation_refs(&mut self, owner: &NodeId, node: TsNode<'tree>, relation: Relation) {
        match node.kind() {
            "type_identifier"
            | "identifier"
            | "qualified_identifier"
            | "scoped_type_identifier"
            | "nested_type_identifier" => {
                let Some((qualifier, name)) = self.name_parts(node) else {
                    return;
                };
                self.push_type_relation(owner, &name, &qualifier, relation, line_of(node));
            }
            "predefined_type" | "primitive_type" | "string" | "comment" | "number" => {}
            _ => {
                for child in named_children(node) {
                    self.add_relation_refs(owner, child, relation);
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
        let name = name.trim();
        if name.is_empty() || matches!(name, "Self" | "self" | "cls" | "this") {
            return;
        }
        if self.spec.is_builtin(name) && !self.types.contains_key(name) {
            return;
        }
        if let Some(target) = self.resolve_in_file(name, qualifier, &self.scope.clone(), relation) {
            if target != *owner {
                self.push_edge(owner.clone(), target, relation, line);
            }
            return;
        }
        self.unresolved.push(UnresolvedRef {
            src: owner.clone(),
            relation,
            name: name.to_string(),
            qualifier: qualifier.to_string(),
            file: self.file.to_string(),
            line,
        });
    }

    // ---- 小工具 -------------------------------------------------------------

    /// Go 方法声明的方法接收者类型:`func (s *Server) Start()` → `Server`。
    fn receiver_type(&self, node: TsNode<'tree>) -> Option<String> {
        if node.kind() != "method_declaration" {
            return None;
        }
        let receiver = node.child_by_field_name("receiver")?;
        let parameter = named_children(receiver).into_iter().next()?;
        let ty = parameter
            .child_by_field_name("type")
            .or_else(|| parameter.child_by_field_name("name"))?;
        let name = normalize_type(&text_of(ty, self.source));
        (!name.is_empty()).then_some(name)
    }

    /// 条目的名字与限定前缀(C++ 的 `Foo::bar` 会带上 `Foo`)。
    fn name_of(&self, node: TsNode<'tree>) -> Option<(Vec<String>, String)> {
        if self.spec.cpp_declarator_names {
            return cpp_name(node, self.source);
        }
        node.child_by_field_name("name")
            .and_then(|name| text_opt(name, self.source))
            .map(|name| (Vec::new(), name))
    }

    fn name_parts(&self, node: TsNode<'tree>) -> Option<(String, String)> {
        let text = text_opt(node, self.source)?;
        let text = text.trim();
        // `a::B`(Rust/C++)与 `a.B`(Java/TS 的限定类型)都取最后一段当名字。
        let split = text
            .rsplit_once("::")
            .or_else(|| text.rsplit_once('.'))
            .or_else(|| text.rsplit_once("->"));
        Some(match split {
            Some((qualifier, name)) => (qualifier.to_string(), name.to_string()),
            None => (String::new(), text.to_string()),
        })
    }

    fn note_type(&mut self, name: &str, id: &NodeId) {
        self.types
            .entry(name.to_string())
            .or_default()
            .push(id.clone());
    }

    fn push_symbol(
        &mut self,
        node: TsNode<'tree>,
        id: &str,
        name: &str,
        kind: NodeKind,
        signature: Option<String>,
    ) {
        let line = line_of(node);
        let end_line = node.end_position().row as u32 + 1;
        self.nodes.push(Node {
            id: id.to_string(),
            label: name.to_string(),
            kind,
            file: self.file.to_string(),
            line,
            end_line: end_line.max(line),
            signature,
            language: Some(self.spec.tag.to_string()),
        });
        self.known.insert(id.to_string());
        self.items.push(Item {
            name: name.to_string(),
            id: id.to_string(),
            kind,
        });
    }

    fn push_edge(&mut self, src: NodeId, dst: NodeId, relation: Relation, line: u32) {
        self.edges.push(Edge {
            src,
            dst,
            relation,
            confidence: Confidence::Extracted,
            file: Some(self.file.to_string()),
            line,
        });
    }

    fn push_file_import(&mut self, target: &str, line: u32) {
        self.edges.push(Edge {
            src: format!("file:{}", self.file),
            dst: format!("file:{target}"),
            relation: Relation::Imports,
            confidence: Confidence::Extracted,
            file: Some(self.file.to_string()),
            line,
        });
    }
}

/// 由文件、作用域、名字拼稳定 ID。
fn make_id(file: &str, scope: &[String], name: &str) -> NodeId {
    if scope.is_empty() {
        format!("{file}::{name}")
    } else {
        format!("{file}::{scope}::{name}", scope = scope.join("::"))
    }
}

/// 抽取单行签名(截断到 `body` 或首个 `{` / `;`，折叠空白并限长 160 字符)。
fn signature_of(node: TsNode<'_>, value: Option<TsNode<'_>>, source: &str) -> Option<String> {
    let start = node.start_byte();
    let body_start = value
        .and_then(|val| {
            val.child_by_field_name("body")
                .map(|body| body.start_byte())
        })
        .or_else(|| {
            node.child_by_field_name("body")
                .map(|body| body.start_byte())
        });
    let mut end = body_start
        .unwrap_or_else(|| node.end_byte())
        .min(source.len());
    if start >= end {
        return None;
    }
    let slice = source.get(start..end)?;
    if body_start.is_none()
        && let Some(brace_offset) = slice.find(['{', ';'])
    {
        end = start + brace_offset;
    }
    let header = source.get(start..end)?.trim();
    if header.is_empty() {
        return None;
    }
    let single_line = header.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_line.chars();
    let limited: String = chars.by_ref().take(160).collect();
    if chars.next().is_some() {
        Some(format!("{limited}..."))
    } else {
        Some(limited)
    }
}

/// C++ 的名字在声明符里:`void Foo::bar() {}` → 作用域 `Foo`,名字 `bar`。
fn cpp_name(node: TsNode<'_>, source: &str) -> Option<(Vec<String>, String)> {
    let name_field = node.child_by_field_name("name");
    if let Some(name) = name_field.and_then(|name| text_opt(name, source)) {
        return Some((Vec::new(), name));
    }
    let mut declarator = node.child_by_field_name("declarator")?;
    loop {
        match declarator.kind() {
            "function_declarator" | "pointer_declarator" | "reference_declarator" => {
                declarator = declarator.child_by_field_name("declarator").or_else(|| {
                    named_children(declarator)
                        .into_iter()
                        .find(|child| child.kind().ends_with("declarator"))
                })?;
            }
            "qualified_identifier" => {
                let name = declarator
                    .child_by_field_name("name")
                    .and_then(|name| text_opt(name, source))?;
                let scope = declarator
                    .child_by_field_name("scope")
                    .and_then(|scope| text_opt(scope, source))
                    .map(|scope| scope.split("::").map(str::to_string).collect::<Vec<_>>())
                    .unwrap_or_default();
                return Some((scope, name));
            }
            _ => return text_opt(declarator, source).map(|name| (Vec::new(), name)),
        }
    }
}

fn named_children<'tree>(node: TsNode<'tree>) -> Vec<TsNode<'tree>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

fn line_of(node: TsNode<'_>) -> u32 {
    node.start_position().row as u32 + 1
}

fn text_opt(node: TsNode<'_>, source: &str) -> Option<String> {
    let text = text_of(node, source);
    (!text.is_empty()).then_some(text)
}

fn text_of(node: TsNode<'_>, source: &str) -> String {
    node.utf8_text(source.as_bytes())
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// `obj.method()` 里 receiver 能确定到什么程度。
enum Receiver {
    /// 自由调用(`foo()`),或 C++ 的 `Foo::bar()` 限定调用。
    None,
    /// `self.` / `this.` / Java 无 receiver 的调用:在本作用域里找。
    SelfScope,
    /// receiver 类型/包名已知:用限定路径收窄。
    Qualified(String),
    /// receiver 类型未知:丢掉。
    Unknown,
}

/// 函数体内的局部名字与已知类型。
#[derive(Default)]
struct Locals {
    names: HashSet<String>,
    types: HashMap<String, String>,
}

impl Locals {
    fn note(&mut self, name: &str, ty: Option<String>) {
        let name = name.trim();
        if name.is_empty()
            || !name
                .chars()
                .next()
                .is_some_and(|ch| ch.is_alphabetic() || ch == '_')
        {
            return;
        }
        if let Some(ty) = ty.filter(|ty| !ty.is_empty()) {
            self.types.insert(name.to_string(), ty);
        }
        self.names.insert(name.to_string());
    }
}

/// 收集参数、局部变量、字段里的名字与类型。
fn collect_locals(node: TsNode<'_>, source: &str, locals: &mut Locals) {
    match node.kind() {
        "formal_parameter"
        | "parameter_declaration"
        | "required_parameter"
        | "optional_parameter"
        | "typed_parameter"
        | "typed_default_parameter"
        | "spread_parameter"
        | "receiver"
        | "variable_declarator"
        | "var_spec"
        | "assignment" => {
            let ty = node
                .child_by_field_name("type")
                .map(|ty| normalize_type(&text_of(ty, source)));
            if let Some(name) = declaration_name(node, source) {
                locals.note(&name, ty);
            }
        }
        "local_variable_declaration"
        | "field_declaration"
        | "var_declaration"
        | "constant_declaration"
        | "lexical_declaration" => {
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
        .find(|child| {
            matches!(
                child.kind(),
                "identifier" | "package_identifier" | "field_identifier" | "property_identifier"
            )
        })
        .map(|child| text_of(child, source))
}

/// 类型文本归一:`*pkg.Foo<T>[]` → `Foo`(取最后一段、去掉泛型/指针/下标)。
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
