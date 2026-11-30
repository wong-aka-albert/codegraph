//! 语言无关的 tree-sitter 抽取引擎:一份遍历逻辑 + 每语言一份 spec。
//!
//! 本文件包含:
//! - [`LangSpec`] —一个语言的声明式描述(条目/作用域/调用/导入/内建类型);
//! - [`ScopeStyle`] —作用域如何取名字(类、命名空间、模块);
//! - [`ImportStyle`] —导入语句怎么落到文件;
//! - [`CallShape`] —调用表达式长什么样。
//!
//! 为什么不用"每语言一个 walker":新增语言的成本必须落在**数据**上,而不是复制一份
//! 遍历。语言差异集中在三类:条目种类名、名字在哪、导入怎么映射成文件。其余(节点 ID、
//! 作用域栈、同文件解析、未解析引用)完全共用。

use codegraph_core::{Language, NodeKind};

/// 作用域(容器)的取义方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeStyle {
    /// `class_declaration`/`class_definition`/`class_specifier`:名字在 `name` 字段。
    Class,
    /// `namespace_definition` / `mod`:名字在 `name` 字段,可嵌套。
    Namespace,
}

/// 调用表达式的目标形状。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallShape {
    /// `function` 字段是标识符或成员表达式(JS/TS/Python/C++ 大体一致)。
    Standard,
}

/// `obj.method()` 里 receiver 类型不明时怎么处理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberCall {
    /// 丢掉(默认:宁可漏,不可错)。
    Drop,
    /// `pkg.Func()`:receiver 当包/命名空间限定(Go)。
    PackageQualifier,
    /// `ClassName.method()`:首字母大写才当类型限定(Java)。
    UpperTypeQualifier,
}

/// 导入语句怎么映射成文件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportStyle {
    /// 相对路径(`./x`、`../y`):JS/TS 的 `import ... from`,C++ 的 `#include "x.h"`。
    Relative,
    /// 点分模块(`a.b.c`、`.rel`):Python 的 `import` / `from ... import`。
    Dotted,
    /// Java:`import a.b.C;` → `a/b/C.java`,并尝试 Maven/Gradle 源码根。
    Java,
    /// Go:`import "example.com/mod/pkg"` → 按路径后缀匹配包目录。
    GoPackage,
}

/// 一个语言的声明式描述。
#[derive(Debug, Clone, Copy)]
pub struct LangSpec {
    /// 语言标识。
    pub language: Language,
    /// 展示用短名。
    pub tag: &'static str,
    /// 函数定义种类。
    pub functions: &'static [&'static str],
    /// 类型声明种类 → 节点种类。
    pub types: &'static [(&'static str, NodeKind)],
    /// 作用域容器种类。
    pub scopes: &'static [(&'static str, ScopeStyle)],
    /// 调用表达式种类。
    pub calls: &'static [&'static str],
    /// 导入语句种类。
    pub imports: &'static [&'static str],
    /// 导入到文件的映射方式。
    pub import_style: ImportStyle,
    /// 内建/标准库里不该占度数的名字。
    pub builtins: &'static [&'static str],
    /// 调用目标的形状。
    pub call_shape: CallShape,
    /// 是否用 C++ 风格的声明符取名字(`void Foo::bar() {}`)。
    pub cpp_declarator_names: bool,
    /// 是否把 `const f = () => {}` / 类字段箭头函数当成函数条目。
    pub arrow_variables: bool,
    /// 相对导入可以省略的扩展名与目录索引。
    pub module_extensions: &'static [&'static str],
    /// 文件级包声明种类(Go 的 `package x`):包名会成为所有符号的作用域。
    pub package_scope: Option<&'static str>,
    /// receiver 类型不明时的处理方式。
    pub member_call: MemberCall,
    /// 是否从参数/局部变量声明里收集类型(用于 `obj.method()` 的 receiver)。
    pub typed_locals: bool,
}

impl LangSpec {
    /// 语法种类是否是函数定义。
    pub fn is_function(&self, kind: &str) -> bool {
        self.functions.contains(&kind)
    }

    /// 语法种类对应的节点种类。
    pub fn node_kind(&self, kind: &str) -> Option<NodeKind> {
        self.types
            .iter()
            .find(|(candidate, _)| *candidate == kind)
            .map(|(_, node_kind)| *node_kind)
    }

    /// 语法种类是否是作用域容器。
    pub fn scope_style(&self, kind: &str) -> Option<ScopeStyle> {
        self.scopes
            .iter()
            .find(|(candidate, _)| *candidate == kind)
            .map(|(_, style)| *style)
    }

    /// 是否是调用表达式。
    pub fn is_call(&self, kind: &str) -> bool {
        self.calls.contains(&kind)
    }

    /// 是否是导入语句。
    pub fn is_import(&self, kind: &str) -> bool {
        self.imports.contains(&kind)
    }

    /// 是否是内建名字。
    pub fn is_builtin(&self, name: &str) -> bool {
        self.builtins.contains(&name)
    }
}
