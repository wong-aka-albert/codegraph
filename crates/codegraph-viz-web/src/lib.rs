//! 浏览器入口:复用 [`codegraph_viz`] 的整套场景与交互,只换掉输入来源。
//!
//! 桌面端从文件系统读图,这里由 JS 把图读成字符串传进来。除此之外没有别的差异:
//! 布局、命中测试、缩放锚点、箭头绘制都是同一份代码。

#![forbid(unsafe_code)]

use wasm_bindgen::prelude::*;

/// 起窗口并显示一张图。`level` 取 `crate` / `file` / `symbol`,认不出来就按 crate 级。
#[wasm_bindgen]
pub fn run_viz(graph_json: &str, level: &str) {
    let level = codegraph_viz::Level::parse(level).unwrap_or_default();
    if let Err(error) = codegraph_viz::run_json(graph_json, level, None) {
        web_sys::console::error_1(&JsValue::from_str(&format!("codegraph viz: {error}")));
    }
}