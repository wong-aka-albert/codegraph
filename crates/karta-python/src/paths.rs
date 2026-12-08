//! Python 的导入路径 → 候选文件(纯字符串运算,不碰 I/O)。
//!
//! 本文件只保留 Python 自己的那条映射:[`dotted_candidates`]。
//! `dir_of` / `strip_quotes` 这类通用纯函数直接用 [`karta_core`] 的公共版本,
//! 不再本地复制一份。
//!
//! 候选不存在时由索引统一丢弃,所以这里可以宽容地多给几个
//! (`a/b.py`、`a/b/__init__.py`)。

use karta_core::dir_of;

/// Python 点分模块 → 候选文件。
///
/// `relative_dots` 是 `from .` 里点的个数(0 = 绝对导入):每个点向上退一级目录。
/// `a.b` 会展开成 `a/b.py` 与 `a/b/__init__.py`。
///
/// - 绝对导入从工作区根算;
/// - 相对导入从引用方文件所在目录算,再看 `..` 逐级退;
/// - `from . import a`:模块自己是包,候选补上包的 `__init__.py`。
pub(crate) fn dotted_candidates(caller: &str, module: &str, relative_dots: usize) -> Vec<String> {
    let module = module.trim();
    let mut base = if relative_dots == 0 {
        String::new()
    } else {
        dir_of(caller).to_string()
    };
    for _ in 0..relative_dots.saturating_sub(1) {
        base = dir_of(&base).to_string();
    }
    let mut path = base.clone();
    if !module.is_empty() {
        for segment in module.split('.').filter(|segment| !segment.is_empty()) {
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(segment);
        }
    }
    let mut candidates = if path.is_empty() {
        Vec::new()
    } else {
        vec![format!("{path}.py"), format!("{path}/__init__.py")]
    };
    // `from . import a`:模块自己是包,叶子在下面。
    if module.is_empty() && !base.is_empty() {
        candidates.push(format!("{base}/__init__.py"));
    }
    candidates.sort();
    candidates.dedup();
    candidates.retain(|candidate| !candidate.is_empty() && candidate != caller);
    candidates
}
