//! C/C++ 的导入路径策略:`#include "x.h"` → 候选文件(纯字符串运算,零 I/O)。
//!
//! 本文件只包含 [`include_candidates`];`strip_quotes` / `dir_of` 复用
//! [`karta_core`](karta_core::strip_quotes) 的纪律层实现,不再各语言各写一份。
//!
//! 候选不存在时由索引统一丢弃,所以这里可以宽容地多给几个。

use karta_core::{dir_of, strip_quotes};

/// C++ 的 `#include "x.h"`:相对引用方文件所在目录。
///
/// 头文件通常只有声明,定义在同名 `.cpp` 里。所以除了头文件本身,还给出**同名实现
/// 文件**的候选:这样「调用 → 头文件 → 实现」这条 C++ 的常规路径能被链接阶段收窄,
/// 否则同名函数在多语言仓库里会直接判为多义。
///
/// `#include <x>`(系统/第三方头)一律返回空:那不是本仓库的文件。
pub(crate) fn include_candidates(caller: &str, specifier: &str) -> Vec<String> {
    let specifier = strip_quotes(specifier);
    if specifier.is_empty() || specifier.starts_with('<') {
        return Vec::new();
    }
    let mut bases = vec![specifier.to_string()];
    let dir = dir_of(caller);
    if !dir.is_empty() {
        bases.push(format!("{dir}/{specifier}"));
    }
    let mut candidates = bases.clone();
    for base in &bases {
        for (header, implementation) in [
            (".h", ".cpp"),
            (".h", ".cc"),
            (".h", ".cxx"),
            (".hpp", ".cpp"),
            (".hpp", ".cc"),
            (".hh", ".cpp"),
            (".hxx", ".cpp"),
        ] {
            if let Some(stem) = base.strip_suffix(header) {
                candidates.push(format!("{stem}{implementation}"));
            }
        }
    }
    candidates.sort();
    candidates.dedup();
    candidates.retain(|candidate| candidate != caller);
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_implementation_candidates() {
        // `utils.h` 只给一条基路径时,同名实现文件也要出现。
        assert_eq!(
            include_candidates("src/engine/core.cpp", "utils.h"),
            vec![
                "src/engine/utils.cc".to_string(),
                "src/engine/utils.cpp".to_string(),
                "src/engine/utils.cxx".to_string(),
                "src/engine/utils.h".to_string(),
                "utils.cc".to_string(),
                "utils.cpp".to_string(),
                "utils.cxx".to_string(),
                "utils.h".to_string(),
            ]
        );
    }

    #[test]
    fn implementation_candidates_follow_header_suffix() {
        assert_eq!(
            include_candidates("src/a.cpp", "core.hpp"),
            vec![
                "core.cc".to_string(),
                "core.cpp".to_string(),
                "core.hpp".to_string(),
                "src/core.cc".to_string(),
                "src/core.cpp".to_string(),
                "src/core.hpp".to_string(),
            ]
        );
    }

    #[test]
    fn system_includes_and_empty_specifiers_are_skipped() {
        assert!(include_candidates("src/a.cpp", "<vector>").is_empty());
        assert!(include_candidates("src/a.cpp", "\"\"").is_empty());
        // 自引用(include 的文件就是自己)不留在候选里。
        assert!(
            !include_candidates("util.h", "util.h").contains(&"util.h".to_string()),
            "候选里不该出现引用方自己"
        );
    }
}
