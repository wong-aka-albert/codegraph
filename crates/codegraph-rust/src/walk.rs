//! Rust 语法树遍历:产出节点、确定的边与待解析引用。
//!
//! 本文件包含:
//! - [`extract`] —单文件入口(预扫描 → 收集条目 → 扫描函数体);
//! - [`Walker`] —遍历状态:作用域栈、本文件符号表、待扫描函数体;
//! - 条目处理:`fn`/`impl`/`mod`/`trait`/`struct`/`enum`/`type`/`const`/`static`/`macro`;
//! - 引用处理:同文件能唯一定位就落 `EXTRACTED` 边,否则记 [`UnresolvedRef`]。
//!
//! 纪律:
//! - **不做跨文件猜测**:函数体里解析不到的目标只留名字,交给 `codegraph_core::link`;
//! - **方法调用不跨文件推断**:receiver 类型未知时"名字像"不等于"就是这个",只在本
//!   文件内按作用域解析,解析不到就丢;
//! - **宏不展开**:`macro_rules!` 体与宏调用里的内容不产出节点/边;
//! - `impl` 块不单独建节点(方法直接挂在类型作用域下),避免和类型节点 ID 撞车。

use std::collections::{HashMap, HashSet};

use codegraph_core::UnresolvedRef;
use codegraph_core::{Confidence, Edge, FileFragment, Node, NodeId, NodeKind, Relation};
use tree_sitter::{Node as TsNode, Tree};

use crate::paths::{is_builtin_type, mod_files, module_files, signature_text, type_name};

/// 单文件抽取入口。
pub(crate) fn extract(file: &str, source: &str, tree: &Tree) -> FileFragment {
    let mut walker = Walker::new(file, source);
    walker.prescan(tree.root_node(), &mut Vec::new());
    walker.visit_container(tree.root_node(), &format!("file:{file}"));
    walker.scan_bodies();
    walker.finish()
}

/// 本文件声明的一个符号(用于同文件解析)。
struct Item {
    /// 展示名(短名)。
    name: String,
    /// 稳定 ID。
    id: NodeId,
    /// 节点种类。
    kind: NodeKind,
}

/// 待扫描的函数体:条目处理完、符号表齐了再解析调用。
struct Body<'tree> {
    /// 函数节点(取参数与 `let` 绑定,过滤局部名字)。
    node: TsNode<'tree>,
    /// 所属函数/方法的节点 ID。
    owner: NodeId,
    /// 函数所在作用域(模块 + impl 类型)。
    scope: Vec<String>,
}

/// 遍历状态。
struct Walker<'a, 'tree> {
    /// 工作区相对路径。
    file: &'a str,
    /// 源文本。
    source: &'a str,
    /// 产出节点。
    nodes: Vec<Node>,
    /// 产出边。
    edges: Vec<Edge>,
    /// 待解析引用。
    unresolved: Vec<UnresolvedRef>,
    /// 本文件符号表。
    items: Vec<Item>,
    /// 本文件已产出的节点 ID(同文件解析用)。
    known: HashSet<NodeId>,
    /// 本文件定义的类型名 → 节点 ID。
    types: HashMap<String, Vec<NodeId>>,
    /// 待扫描函数体。
    bodies: Vec<Body<'tree>>,
    /// 当前作用域(模块 + impl 类型)。
    scope: Vec<String>,
    /// 是否处在类型作用域内(impl/trait 体)。
    in_type_scope: bool,
}

impl<'a, 'tree> Walker<'a, 'tree> {
    fn new(file: &'a str, source: &'a str) -> Self {
        Self {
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
        }
    }

    /// 收尾:交出分片。
    fn finish(self) -> FileFragment {
        FileFragment {
            nodes: self.nodes,
            edges: self.edges,
            unresolved: self.unresolved,
        }
    }

    // ---- 阶段 1:预扫描类型声明 ------------------------------------------------

    /// 先扫一遍类型/模块声明,这样"先引用后定义"也能在同文件内解析。
    fn prescan(&mut self, node: TsNode<'tree>, scope: &mut Vec<String>) {
        for child in named_children(node) {
            match child.kind() {
                "mod_item" => {
                    let Some(name) = self.name_of(child) else {
                        continue;
                    };
                    if let Some(body) = child.child_by_field_name("body") {
                        scope.push(name);
                        self.prescan(body, scope);
                        scope.pop();
                    }
                }
                "struct_item" | "enum_item" | "trait_item" | "type_item" => {
                    self.record_type(child, scope)
                }
                _ => {}
            }
        }
    }

    fn record_type(&mut self, node: TsNode<'tree>, scope: &[String]) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        let id = make_id(self.file, scope, &name);
        self.types.entry(name).or_default().push(id);
    }

    // ---- 阶段 2:收集条目 ------------------------------------------------------

    fn visit_container(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        for child in named_children(node) {
            self.visit_item(child, parent);
        }
    }

    fn visit_item(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        match node.kind() {
            "function_item" | "function_signature_item" => self.visit_function(node, parent),
            "struct_item" => self.visit_type_item(node, parent, NodeKind::Struct),
            "enum_item" => self.visit_type_item(node, parent, NodeKind::Enum),
            "type_item" => self.visit_type_item(node, parent, NodeKind::TypeAlias),
            "const_item" => self.visit_type_item(node, parent, NodeKind::Const),
            "static_item" => self.visit_type_item(node, parent, NodeKind::Static),
            "macro_definition" => self.visit_type_item(node, parent, NodeKind::Macro),
            "trait_item" => self.visit_trait(node, parent),
            "impl_item" => self.visit_impl(node, parent),
            "mod_item" => self.visit_mod(node, parent),
            "use_declaration" => self.visit_use(node),
            _ => {}
        }
    }

    fn visit_function(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        let id = make_id(self.file, &self.scope, &name);
        let kind = if self.in_type_scope {
            NodeKind::Method
        } else {
            NodeKind::Function
        };
        let line = line_of(node);
        self.push_symbol(node, &id, &name, kind, signature_text(node, self.source));
        self.push_edge(parent.clone(), id.clone(), Relation::Contains, line);

        if let Some(parameters) = node.child_by_field_name("parameters") {
            self.add_type_refs(&id, parameters);
        }
        if let Some(return_type) = node.child_by_field_name("return_type") {
            self.add_type_refs(&id, return_type);
        }
        if node.child_by_field_name("body").is_some() {
            self.bodies.push(Body {
                node,
                owner: id,
                scope: self.scope.clone(),
            });
        }
    }

    fn visit_type_item(&mut self, node: TsNode<'tree>, parent: &NodeId, kind: NodeKind) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        let id = make_id(self.file, &self.scope, &name);
        let line = line_of(node);
        let signature = node
            .child_by_field_name("type")
            .and_then(|type_node| text_of(type_node, self.source));
        self.push_symbol(node, &id, &name, kind, signature);
        self.push_edge(parent.clone(), id.clone(), Relation::Contains, line);

        match kind {
            NodeKind::Struct | NodeKind::Enum => {
                if let Some(body) = node.child_by_field_name("body") {
                    self.add_field_type_refs(&id, body);
                }
            }
            NodeKind::TypeAlias | NodeKind::Const | NodeKind::Static => {
                if let Some(type_node) = node.child_by_field_name("type") {
                    self.add_type_refs(&id, type_node);
                }
            }
            _ => {}
        }
    }

    fn visit_trait(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        let id = make_id(self.file, &self.scope, &name);
        let line = line_of(node);
        self.push_symbol(node, &id, &name, NodeKind::Trait, None);
        self.push_edge(parent.clone(), id.clone(), Relation::Contains, line);

        if let Some(bounds) = node.child_by_field_name("bounds") {
            for supertrait in named_children(bounds) {
                let Some((qualifier, name)) = self.path_parts(supertrait) else {
                    continue;
                };
                self.push_reference(&id, Relation::Inherits, &name, &qualifier, line);
            }
        }

        let scope_len = self.scope.len();
        let was_in_type = self.in_type_scope;
        self.scope.push(name);
        self.in_type_scope = true;
        if let Some(body) = node.child_by_field_name("body") {
            self.visit_container(body, &id);
        }
        self.scope.truncate(scope_len);
        self.in_type_scope = was_in_type;
    }

    fn visit_impl(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        let self_type = node
            .child_by_field_name("type")
            .and_then(|type_node| type_name(type_node, self.source));
        let trait_node = node.child_by_field_name("trait");
        let trait_name = trait_node.and_then(|type_node| type_name(type_node, self.source));
        let line = line_of(node);
        // 实现边的行号取 **trait 名所在行**:跨行的 `impl<...> Trait<...> for X` 里,
        // impl 起始行上是泛型参数,审计(和读者)在那里找不到 trait 名。
        let trait_line = trait_node.map_or(line, line_of);

        let defined_here = self_type.as_ref().and_then(|name| self.unique_type(name));
        if let (Some(type_id), Some(trait_name)) = (defined_here.clone(), trait_name.as_ref()) {
            self.push_reference(&type_id, Relation::Implements, trait_name, "", trait_line);
        }

        let Some(self_type) = self_type else {
            return;
        };
        let container = defined_here.unwrap_or_else(|| parent.clone());
        let scope_len = self.scope.len();
        let was_in_type = self.in_type_scope;
        self.scope.push(self_type);
        self.in_type_scope = true;
        if let Some(body) = node.child_by_field_name("body") {
            self.visit_container(body, &container);
        }
        self.scope.truncate(scope_len);
        self.in_type_scope = was_in_type;
    }

    fn visit_mod(&mut self, node: TsNode<'tree>, parent: &NodeId) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        let Some(body) = node.child_by_field_name("body") else {
            // `mod foo;`:内容在别的文件里,只留文件级依赖,不建空模块节点。
            let line = line_of(node);
            for target in mod_files(self.file, &name) {
                self.push_file_import(&target, line);
            }
            return;
        };
        let id = make_id(self.file, &self.scope, &name);
        let line = line_of(node);
        self.push_symbol(node, &id, &name, NodeKind::Module, None);
        self.push_edge(parent.clone(), id.clone(), Relation::Contains, line);
        self.scope.push(name);
        self.visit_container(body, &id);
        self.scope.pop();
    }

    fn visit_use(&mut self, node: TsNode<'tree>) {
        let line = line_of(node);
        let mut leaves: Vec<Vec<String>> = Vec::new();
        // `pub use` 的第一个具名子节点是 `visibility_modifier`,`named_child(0)` 会
        // 抓到它而不是路径前缀,整条 re-export 就变成空叶子被丢掉。优先读 argument 字段。
        if let Some(argument) = node
            .child_by_field_name("argument")
            .or_else(|| node.named_child(0))
        {
            let mut prefix = Vec::new();
            self.flatten_use(argument, &mut prefix, &mut leaves);
        }
        for leaf in leaves {
            let mut segments: Vec<&str> = leaf.iter().map(String::as_str).collect();
            let wildcard = segments.last().is_some_and(|segment| *segment == "*");
            segments.retain(|segment| !segment.is_empty() && *segment != "*");
            if segments.is_empty() {
                continue;
            }
            for target in module_files(self.file, &segments, !wildcard) {
                self.push_file_import(&target, line);
            }
        }
    }

    /// 展开 `use` 树:`a::b::{c, d as e, *}` → 若干条完整路径。
    fn flatten_use(
        &self,
        node: TsNode<'tree>,
        prefix: &mut Vec<String>,
        out: &mut Vec<Vec<String>>,
    ) {
        match node.kind() {
            "scoped_use_list" => {
                let saved = prefix.len();
                let path = node
                    .child_by_field_name("path")
                    .or_else(|| node.named_child(0));
                if let Some(path) = path {
                    prefix.extend(path_segments(path, self.source));
                }
                if let Some(list) = node.child_by_field_name("list") {
                    self.flatten_use(list, prefix, out);
                }
                prefix.truncate(saved);
            }
            "use_list" => {
                for child in named_children(node) {
                    self.flatten_use(child, prefix, out);
                }
            }
            "use_as_clause" => {
                let mut path = prefix.clone();
                match node
                    .child_by_field_name("path")
                    .or_else(|| node.named_child(0))
                {
                    Some(path_node) => path.extend(path_segments(path_node, self.source)),
                    None => return,
                }
                out.push(path);
            }
            "use_wildcard" => {
                let mut path = prefix.clone();
                match node
                    .child_by_field_name("path")
                    .or_else(|| node.named_child(0))
                {
                    Some(path_node) => path.extend(path_segments(path_node, self.source)),
                    None => return,
                }
                path.push("*".into());
                out.push(path);
            }
            _ => {
                let mut path = prefix.clone();
                let segments = path_segments(node, self.source);
                if segments.is_empty() {
                    return;
                }
                path.extend(segments);
                out.push(path);
            }
        }
    }

    // ---- 阶段 3:函数体里的调用 -------------------------------------------------

    fn scan_bodies(&mut self) {
        let bodies = std::mem::take(&mut self.bodies);
        for body in bodies {
            let mut locals = Locals::default();
            if let Some(parameters) = body.node.child_by_field_name("parameters") {
                collect_locals(parameters, self.source, &mut locals);
            }
            collect_let_locals(body.node, self.source, &mut locals);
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
            if is_item_kind(child.kind()) {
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
        locals: &Locals,
    ) {
        let Some(function) = call.child_by_field_name("function") else {
            return;
        };
        // 行号指向"被调用的名字",不是整条链的起点——agent 要跳的就是那一行。
        let (name, qualifier, method, line, receiver_type) = match function.kind() {
            "identifier" => (
                text_of(function, self.source).unwrap_or_default(),
                String::new(),
                false,
                line_of(function),
                None,
            ),
            "scoped_identifier" => {
                let (qualifier, name) = self.split_path(function);
                let line = function
                    .child_by_field_name("name")
                    .map_or_else(|| line_of(function), line_of);
                (name, qualifier, false, line, None)
            }
            "field_expression" => {
                let Some(field) = function.child_by_field_name("field") else {
                    return;
                };
                let receiver_type = function
                    .child_by_field_name("value")
                    .and_then(|value| self.receiver_type(value, scope, locals));
                (
                    text_of(field, self.source).unwrap_or_default(),
                    String::new(),
                    true,
                    line_of(field),
                    receiver_type,
                )
            }
            "generic_function" => {
                let Some(inner) = function.child_by_field_name("function") else {
                    return;
                };
                match inner.kind() {
                    "identifier" => (
                        text_of(inner, self.source).unwrap_or_default(),
                        String::new(),
                        false,
                        line_of(inner),
                        None,
                    ),
                    "scoped_identifier" => {
                        let (qualifier, name) = self.split_path(inner);
                        let line = inner
                            .child_by_field_name("name")
                            .map_or_else(|| line_of(inner), line_of);
                        (name, qualifier, false, line, None)
                    }
                    _ => return,
                }
            }
            _ => return,
        };
        if name.is_empty() || name == "Self" {
            return;
        }
        // 局部变量/参数的调用是闭包或函数指针,名字撞上同名函数也不是同一条边。
        if !method && locals.names.contains(&name) {
            return;
        }
        if method {
            // 方法调用只在 receiver 类型确定时解析:`self.x()` 或显式类型标注的变量。
            // 名字对上了不等于同一个实体(`.fmt(f)` 可能是 `Display for &str`),不猜。
            let Some(receiver_type) = receiver_type else {
                return;
            };
            let target = make_id(self.file, std::slice::from_ref(&receiver_type), &name);
            if self.known.contains(&target) {
                self.push_edge(owner.clone(), target, Relation::Calls, line);
            }
            return;
        }
        if let Some(target) = self.resolve_call(&name, &qualifier, scope) {
            self.push_edge(owner.clone(), target, Relation::Calls, line);
            return;
        }
        self.unresolved.push(UnresolvedRef {
            src: owner.clone(),
            relation: Relation::Calls,
            name,
            qualifier,
            file: self.file.to_string(),
            line,
        });
    }

    /// receiver 的静态类型:`self` → 当前 impl/trait 类型;标识符 → 显式类型标注。
    fn receiver_type(
        &self,
        value: TsNode<'tree>,
        scope: &[String],
        locals: &Locals,
    ) -> Option<String> {
        match value.kind() {
            "self" => scope.last().cloned(),
            "identifier" => locals.types.get(&text_of(value, self.source)?).cloned(),
            // `&x` / `&mut x`
            "reference_expression" => value
                .child_by_field_name("value")
                .and_then(|inner| self.receiver_type(inner, scope, locals)),
            // `*x`
            "unary_expression" => value
                .named_child(0)
                .and_then(|inner| self.receiver_type(inner, scope, locals)),
            _ => None,
        }
    }

    /// 同文件解析调用目标:词法作用域 → 限定路径 → 本文件唯一同名。
    fn resolve_call(&self, name: &str, qualifier: &str, scope: &[String]) -> Option<NodeId> {
        if qualifier.is_empty() {
            for depth in (0..=scope.len()).rev() {
                let id = make_id(self.file, &scope[..depth], name);
                if self.known.contains(&id) {
                    return Some(id);
                }
            }
            let matches: Vec<&Item> = self
                .items
                .iter()
                .filter(|item| {
                    item.name == name && matches!(item.kind, NodeKind::Function | NodeKind::Method)
                })
                .collect();
            return match matches.len() {
                1 => Some(matches[0].id.clone()),
                _ => None,
            };
        }

        let mut base: Vec<String> = scope.to_vec();
        // 只有带 `crate`/`self`/`super`/`Self` 前缀时,"路径为空"才有意义;
        // 普通类型限定(`Cell::new`)退到 depth 0 会变成"当前作用域 + 名字",
        // 把 `Cell::new()` 错连成外层的 `App::new`。
        let mut path_prefixed = false;
        let mut segments: Vec<String> = qualifier
            .split("::")
            .map(str::trim)
            .filter(|segment| !segment.is_empty())
            .map(str::to_string)
            .collect();
        while let Some(first) = segments.first().cloned() {
            match first.as_str() {
                "crate" => {
                    segments.remove(0);
                    base.clear();
                    path_prefixed = true;
                }
                "self" => {
                    segments.remove(0);
                    path_prefixed = true;
                }
                "super" => {
                    segments.remove(0);
                    base.pop();
                    path_prefixed = true;
                }
                "Self" => {
                    path_prefixed = true;
                    segments.remove(0);
                    if let Some(owner) = scope.last() {
                        base = scope[..scope.len() - 1].to_vec();
                        segments.insert(0, owner.clone());
                    }
                }
                _ => break,
            }
        }

        let shallowest = usize::from(!path_prefixed);
        for depth in (shallowest..=segments.len()).rev() {
            let mut full = base.clone();
            full.extend(segments[..depth].iter().cloned());
            let id = make_id(self.file, &full, name);
            if self.known.contains(&id) {
                return Some(id);
            }
        }
        if let Some(last) = segments.last() {
            let id = make_id(self.file, std::slice::from_ref(last), name);
            if self.known.contains(&id) {
                return Some(id);
            }
        }
        None
    }

    // ---- 引用与边 -------------------------------------------------------------

    /// 收集某个语法子树里的普通类型引用(参数表、返回类型、where 约束)。
    fn add_type_refs(&mut self, owner: &NodeId, node: TsNode<'tree>) {
        self.add_type_refs_with_relation(owner, node, Relation::References);
    }

    /// 递归解包泛型与引用容器，并按调用位置发射指定关系。
    fn add_type_refs_with_relation(
        &mut self,
        owner: &NodeId,
        node: TsNode<'tree>,
        relation: Relation,
    ) {
        match node.kind() {
            "type_identifier" | "primitive_type" | "scoped_type_identifier" => {
                let Some((qualifier, name)) = self.path_parts(node) else {
                    return;
                };
                let line = line_of(node);
                self.push_reference(owner, relation, &name, &qualifier, line);
            }
            "field_identifier" | "lifetime" => {}
            _ => {
                for child in named_children(node) {
                    self.add_type_refs_with_relation(owner, child, relation);
                }
            }
        }
    }

    /// 结构体/枚举字段的类型引用。
    fn add_field_type_refs(&mut self, owner: &NodeId, node: TsNode<'tree>) {
        match node.kind() {
            "field_declaration" => {
                if let Some(type_node) = node.child_by_field_name("type") {
                    self.add_type_refs_with_relation(owner, type_node, Relation::HasField);
                }
            }
            "ordered_field_declaration_list" => {
                for child in named_children(node) {
                    self.add_type_refs_with_relation(owner, child, Relation::HasField);
                }
            }
            _ => {
                for child in named_children(node) {
                    self.add_field_type_refs(owner, child);
                }
            }
        }
    }

    /// 一条引用:同文件唯一就落 `EXTRACTED` 边,否则留给链接阶段。
    fn push_reference(
        &mut self,
        owner: &NodeId,
        relation: Relation,
        name: &str,
        qualifier: &str,
        line: u32,
    ) {
        let name = name.trim();
        if name.is_empty() || name == "Self" {
            return;
        }
        let builtin = is_builtin_type(name);
        if builtin && !self.types.contains_key(name) {
            return;
        }
        if let Some(target) = self.resolve_type(name, qualifier) {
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

    /// 同文件类型解析:唯一 → 命中;带限定路径时按作用域尾段收窄。
    fn resolve_type(&self, name: &str, qualifier: &str) -> Option<NodeId> {
        let candidates = self.types.get(name)?;
        if candidates.len() == 1 {
            return Some(candidates[0].clone());
        }
        let mut segments: Vec<&str> = qualifier
            .split("::")
            .map(str::trim)
            .filter(|segment| !matches!(*segment, "" | "crate" | "self" | "super" | "Self"))
            .collect();
        let last = segments.pop()?;
        let narrowed: Vec<&NodeId> = candidates
            .iter()
            .filter(|id| {
                id.rsplit("::")
                    .nth(1)
                    .is_some_and(|scope| scope.rsplit("::").next() == Some(last))
            })
            .collect();
        match narrowed.len() {
            1 => Some(narrowed[0].clone()),
            _ => None,
        }
    }

    /// 本文件唯一定义的同名类型。
    fn unique_type(&self, name: &str) -> Option<NodeId> {
        match self.types.get(name)?.as_slice() {
            [only] => Some(only.clone()),
            _ => None,
        }
    }

    // ---- 小工具 ---------------------------------------------------------------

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
            language: Some("rust".into()),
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

    fn name_of(&self, node: TsNode<'tree>) -> Option<String> {
        node.child_by_field_name("name")
            .or_else(|| {
                node.named_child(0)
                    .filter(|child| child.kind() == "identifier")
            })
            .and_then(|name| text_of(name, self.source))
    }

    /// 路径节点的限定部分与名字。
    fn path_parts(&self, node: TsNode<'tree>) -> Option<(String, String)> {
        let text = text_of(node, self.source)?;
        let text = text.split_whitespace().collect::<String>();
        Some(match text.rsplit_once("::") {
            Some((qualifier, name)) => (qualifier.to_string(), name.to_string()),
            None => (String::new(), text),
        })
    }

    fn split_path(&self, node: TsNode<'tree>) -> (String, String) {
        self.path_parts(node).unwrap_or_default()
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

/// 是否是"条目级"语法种类(函数体扫描不进去)。
fn is_item_kind(kind: &str) -> bool {
    matches!(
        kind,
        "function_item"
            | "function_signature_item"
            | "struct_item"
            | "enum_item"
            | "trait_item"
            | "impl_item"
            | "mod_item"
            | "type_item"
            | "const_item"
            | "static_item"
            | "macro_definition"
    )
}

fn named_children<'tree>(node: TsNode<'tree>) -> Vec<TsNode<'tree>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

fn line_of(node: TsNode<'_>) -> u32 {
    node.start_position().row as u32 + 1
}

fn text_of(node: TsNode<'_>, source: &str) -> Option<String> {
    node.utf8_text(source.as_bytes())
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

/// 路径节点的段(用于 `use` 展开)。
fn path_segments(node: TsNode<'_>, source: &str) -> Vec<String> {
    text_of(node, source)
        .map(|text| {
            text.split("::")
                .map(str::trim)
                .filter(|segment| !segment.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// 函数体内的局部信息:名字(过滤闭包调用)与显式类型标注(解析方法调用)。
#[derive(Debug, Default)]
struct Locals {
    /// 局部变量/参数名。
    names: HashSet<String>,
    /// 显式类型标注:变量名 → 类型名(`graph: &Graph`、`let s: Store`）。
    types: HashMap<String, String>,
}

/// 收集参数:名字 + 类型标注。
fn collect_locals(node: TsNode<'_>, source: &str, out: &mut Locals) {
    for child in named_children(node) {
        match child.kind() {
            "parameter" => {
                if let Some(pattern) = child.child_by_field_name("pattern") {
                    collect_pattern_names(pattern, source, &mut out.names);
                    if pattern.kind() == "identifier"
                        && let (Some(name), Some(type_name)) = (
                            text_of(pattern, source),
                            child
                                .child_by_field_name("type")
                                .and_then(|type_node| type_name(type_node, source)),
                        )
                    {
                        out.types.insert(name, type_name);
                    }
                }
            }
            "self_parameter" => {}
            _ => collect_locals(child, source, out),
        }
    }
}

/// 收集 `let` 绑定:名字 + 显式类型标注。
fn collect_let_locals(node: TsNode<'_>, source: &str, out: &mut Locals) {
    for child in named_children(node) {
        if is_item_kind(child.kind()) {
            continue;
        }
        if child.kind() == "let_declaration"
            && let Some(pattern) = child.child_by_field_name("pattern")
        {
            collect_pattern_names(pattern, source, &mut out.names);
            if pattern.kind() == "identifier"
                && let (Some(name), Some(type_name)) = (
                    text_of(pattern, source),
                    child
                        .child_by_field_name("type")
                        .and_then(|type_node| type_name(type_node, source)),
                )
            {
                out.types.insert(name, type_name);
            }
        }
        collect_let_locals(child, source, out);
    }
}

/// 收集模式里的标识符(参数、`let` 绑定)。
fn collect_pattern_names(node: TsNode<'_>, source: &str, out: &mut HashSet<String>) {
    if node.kind() == "identifier"
        && let Some(name) = text_of(node, source)
    {
        out.insert(name);
        return;
    }
    for child in named_children(node) {
        collect_pattern_names(child, source, out);
    }
}
