//! HTTP 客户端调用扫描:`fetch`、`axios.*`、Rust `reqwest` 与封装型 `request(...)`。
//!
//! 本文件包含:
//! - [`scan`] —按语言分派(JS/TS 与 Rust);
//! - [`scan_js`] —`fetch`/`axios`/`this.request` 等封装调用;
//! - [`scan_rust`] —`reqwest::get`/`reqwest::Client` 变量与 `.send()` 链;
//! - [`wrapped_method`] —从 `{ method: "POST" }` 推断方法,缺省 GET;
//! - 路径门禁:直接客户端接受稳定路径,封装型 `request` 只认 `/api/` 或 `/v<digits>/`
//!   前缀(§6.2「封装型 HTTP Client 漏检或动态 URL 误报」);静态资源后缀直接跳过。
//!
//! 客户端**不建节点**:只产出 `calls_endpoint` 未解析引用,由链接阶段按规范 ID 汇合;
//! 纯动态 URL(`fetch(url)`、`` `${base}${path}` ``)一律跳过。

use std::collections::BTreeSet;

use codegraph_core::{Language, SourceFile, canonical_http_path, http_endpoint_id};

use crate::builder::Builder;
use crate::methods::standard_method;
use crate::text;

/// 封装型请求方法的可能接收者(不含 `axios`,它单独识别)。
const WRAPPED_RECEIVERS: [&str; 6] = ["this", "http", "client", "apiclient", "httpclient", "self"];

/// 浏览器 `fetch` 的常见显式接收者。
const FETCH_RECEIVERS: [&str; 3] = ["window", "globalthis", "self"];

/// 扫描一个源码文件里的 HTTP 客户端调用。
pub(crate) fn scan(file: &SourceFile<'_>, builder: &mut Builder<'_>) {
    match file.language {
        Language::TypeScript | Language::JavaScript => scan_js(file, builder),
        Language::Rust => scan_rust(file, builder),
        _ => {}
    }
}

/// JS/TS:`fetch` / `axios.*` / `this.request(...)` 等封装调用。
fn scan_js(file: &SourceFile<'_>, builder: &mut Builder<'_>) {
    for (base, line_text) in text::logical_lines(file.source) {
        for call in text::calls(&line_text) {
            let Some(args) = text::split_args(&line_text, call.open) else {
                continue;
            };
            let Some(path_span) = args.first() else {
                continue;
            };
            let Some(literal) = text::read_string_literal(&line_text, path_span.0) else {
                continue;
            };
            if literal.end != path_span.1 {
                continue;
            }
            let tail = call.receiver_tail().map(str::to_ascii_lowercase);
            let (method, wrapped) = if call.name == "fetch"
                && tail
                    .as_deref()
                    .is_none_or(|receiver| FETCH_RECEIVERS.contains(&receiver))
            {
                (Some("GET"), false)
            } else if tail.as_deref() == Some("axios") {
                (standard_method(&call.name), false)
            } else {
                let wrapped_receiver = match tail.as_deref() {
                    Some(receiver) => WRAPPED_RECEIVERS.contains(&receiver),
                    None => call.name == "request",
                };
                if !wrapped_receiver {
                    continue;
                }
                (wrapped_method(&call.name, &args, &line_text), true)
            };
            let Some(method) = method else {
                continue;
            };
            let Some(canonical) = canonical_http_path(&literal.value) else {
                continue;
            };
            if static_asset(&canonical) {
                continue;
            }
            if wrapped && !wrapped_path(&canonical) {
                continue;
            }
            let Some(id) = http_endpoint_id(method, &canonical) else {
                continue;
            };
            let line = text::line_of_offset(&line_text, base, literal.start);
            builder.calls_endpoint(&id, line);
        }
    }
}

/// Rust:`reqwest::get`、`reqwest::Client` 变量与 `.send()` 链。
fn scan_rust(file: &SourceFile<'_>, builder: &mut Builder<'_>) {
    let mut clients: BTreeSet<String> = BTreeSet::new();
    for (base, line_text) in text::logical_lines(file.source) {
        if line_text.contains("reqwest::Client")
            && let Some(var) = rust_let_var(&line_text)
        {
            clients.insert(var);
        }
        for call in text::calls(&line_text) {
            let Some(method) = standard_method(&call.name) else {
                continue;
            };
            let receiver = call.receiver_tail();
            let direct = receiver == Some("reqwest")
                || line_text
                    .get(..call.open)
                    .is_some_and(|head| head.contains("reqwest::Client"))
                || receiver.is_some_and(|tail| clients.contains(tail))
                || line_text
                    .get(call.open..)
                    .is_some_and(|rest| rest.contains(".send()"));
            if !direct {
                continue;
            }
            let Some(args) = text::split_args(&line_text, call.open) else {
                continue;
            };
            let Some(path_span) = args.first() else {
                continue;
            };
            let Some(literal) = text::read_string_literal(&line_text, path_span.0) else {
                continue;
            };
            if literal.end != path_span.1 {
                continue;
            }
            let Some(canonical) = canonical_http_path(&literal.value) else {
                continue;
            };
            if static_asset(&canonical) {
                continue;
            }
            let Some(id) = http_endpoint_id(method, &canonical) else {
                continue;
            };
            let line = text::line_of_offset(&line_text, base, literal.start);
            builder.calls_endpoint(&id, line);
        }
    }
}

/// 封装型调用的方法:显式 HTTP 方法名 → `{ method: "POST" }` → 缺省 GET。
fn wrapped_method(name: &str, args: &[(usize, usize)], line_text: &str) -> Option<&'static str> {
    if let Some(method) = standard_method(name) {
        return Some(method);
    }
    if name != "request" && name != "fetch" {
        return None;
    }
    if let Some(second) = args.get(1)
        && let Some(text) = line_text.get(second.0..second.1)
        && let Some(method) = options_method(text)
    {
        return Some(method);
    }
    Some("GET")
}

/// 从 `{ method: "POST", … }` / `{ method = "POST" }` 里取方法。
fn options_method(options: &str) -> Option<&'static str> {
    let at = options.find("method")?;
    let rest = options.get(at + "method".len()..)?.trim_start();
    let rest = rest.strip_prefix(':').or_else(|| rest.strip_prefix('='))?;
    let rest = rest.trim_start();
    let literal = text::read_string_literal(rest, 0)?;
    standard_method(&literal.value)
}

/// 封装型 `request(...)` 的路径门禁:首段必须是 `api` 或 `v<digits>`。
fn wrapped_path(canonical: &str) -> bool {
    let first = canonical
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or("");
    first.eq_ignore_ascii_case("api") || is_version_segment(first)
}

/// `v1`/`V2` 这类版本前缀。
fn is_version_segment(segment: &str) -> bool {
    let mut chars = segment.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !matches!(first, 'v' | 'V') {
        return false;
    }
    let rest: String = chars.collect();
    !rest.is_empty() && rest.chars().all(|ch| ch.is_ascii_digit())
}

/// 静态资源后缀:不是 API 契约,直接跳过(避免 `/manifest.json` 这类假端点)。
fn static_asset(canonical: &str) -> bool {
    let last = canonical.rsplit('/').next().unwrap_or("");
    let extension = last.rsplit_once('.').map(|(_, extension)| extension);
    extension.is_some_and(|extension| {
        matches!(
            extension.to_ascii_lowercase().as_str(),
            "json"
                | "js"
                | "mjs"
                | "cjs"
                | "css"
                | "map"
                | "wasm"
                | "svg"
                | "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "ico"
                | "html"
                | "txt"
                | "xml"
                | "webmanifest"
                | "woff"
                | "woff2"
                | "ttf"
        )
    })
}

/// Rust `let <var> = …` 的变量名。
fn rust_let_var(line_text: &str) -> Option<String> {
    let at = line_text.find("let ")?;
    let (name, mut end) = text::read_ident(line_text, at + 4)?;
    let index = text::skip_trivia(line_text, end);
    if line_text
        .get(index..)
        .is_some_and(|rest| rest.starts_with("mut "))
    {
        end = index + 4;
    } else {
        end = index;
    }
    let between = line_text.get(end..)?;
    let equal = between.find('=')?;
    let annotation = between.get(..equal).unwrap_or("");
    if annotation.contains(';') || annotation.contains('(') {
        return None;
    }
    Some(name.to_string())
}
