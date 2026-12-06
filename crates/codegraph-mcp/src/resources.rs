//! MCP Apps（SEP-1865）的离线 HTML 资源。

use serde_json::{Value, json};

/// 微视图唯一资源 URI。
pub const MICRO_VIEW_URI: &str = "ui://codegraph/micro-view";
/// MCP Apps HTML MIME profile。
pub const MICRO_VIEW_MIME: &str = "text/html;profile=mcp-app";
/// 由 `web/vite.mcp.config.ts` 独立构建的单文件微视图。
pub const MICRO_VIEW_HTML: &str = include_str!("micro_view.html");

/// `resources/list` 的静态资源描述。
pub fn list() -> Value {
    json!({
        "resources": [{
            "uri": MICRO_VIEW_URI,
            "name": "codegraph-micro-view",
            "title": "codegraph 离线微视图",
            "description": "预算化显示 8–20 个关系节点；无外部脚本、字体或网络请求。",
            "mimeType": MICRO_VIEW_MIME,
        }]
    })
}

/// 读取内嵌资源；未知 URI 返回 `None`，由服务器映射为 invalid params。
pub fn read(uri: &str) -> Option<Value> {
    (uri == MICRO_VIEW_URI).then(|| {
        json!({
            "contents": [{
                "uri": MICRO_VIEW_URI,
                "mimeType": MICRO_VIEW_MIME,
                "text": MICRO_VIEW_HTML,
            }]
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn micro_view_is_single_file_and_offline() {
        assert!(MICRO_VIEW_HTML.len() < 32 * 1024);
        assert!(!MICRO_VIEW_HTML.contains("http://"));
        assert!(!MICRO_VIEW_HTML.contains("https://"));
        assert!(!MICRO_VIEW_HTML.contains("src=\"/"));
        assert!(MICRO_VIEW_HTML.contains("ui/open-link"));
        assert_eq!(list()["resources"][0]["uri"], MICRO_VIEW_URI);
        assert!(read("ui://unknown").is_none());
    }
}
