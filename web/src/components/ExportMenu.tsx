/**
 * 顶部「导出 ▾」:把当前视图导出成 Mermaid / D2 / LikeC4。
 *
 * 本文件包含:
 * - [`ExportMenu`] —只读浮层:复制 DSL、复制 Markdown 同步围栏、下载文件。
 *
 * 约束:
 * - 内容全部来自 Bridge `GET /api/export`,前端不改写/不重排 DSL;
 * - 只在用户点击时发请求(零后台轮询),关闭浮层不打断画布;
 * - 复制失败(非安全上下文)时退化为下载,并给出明确状态文案,绝不假装成功。
 */

import { useEffect, useRef, useState, type CSSProperties } from "react";
import type { DataClient, ExportFormat } from "../api/types";
import type { ViewRecipe } from "../state/recipe";
import {
  EXPORT_EXTENSIONS,
  EXPORT_FORMATS,
  EXPORT_FORMAT_LABELS,
  exportParams,
  markdownFence,
} from "../state/exportParams";

interface Props {
  client: DataClient;
  recipe: ViewRecipe;
}

export function ExportMenu({ client, recipe }: Props) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState<ExportFormat | null>(null);
  const [status, setStatus] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const buttonRef = useRef<HTMLButtonElement | null>(null);
  /** 浮层是 `position: fixed`:44px 顶栏是横向滚动容器,会把 absolute 浮层裁在 y=44px。 */
  const [anchor, setAnchor] = useState<{ top: number; right: number } | null>(null);

  const place = () => {
    const button = buttonRef.current;
    const rect = button?.getBoundingClientRect();
    if (!button || !rect) return;
    // 垂直方向锚在整条 44px 顶栏下方(按钮只有 26px 高,直接用按钮底边会让浮层压住栏线)。
    const bar = button.closest(".topbar")?.getBoundingClientRect();
    setAnchor({
      top: Math.round(Math.max(rect.bottom, bar?.bottom ?? rect.bottom) + 6),
      right: Math.round(Math.max(8, window.innerWidth - rect.right)),
    });
  };

  // 状态只做一次性反馈:4 秒后自动消失,不在 44px 顶栏上长期占位。
  useEffect(() => {
    if (status === null) return;
    const timer = window.setTimeout(() => setStatus(null), 4_000);
    return () => window.clearTimeout(timer);
  }, [status]);

  useEffect(() => {
    if (!open) return;
    const onDown = (event: MouseEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    // 锚点是打开那一刻的视口矩形:窗口/顶栏一旦移动就关掉,不留错位浮层。
    const onMove = () => setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    window.addEventListener("resize", onMove);
    window.addEventListener("scroll", onMove, true);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
      window.removeEventListener("resize", onMove);
      window.removeEventListener("scroll", onMove, true);
    };
  }, [open]);

  const run = async (format: ExportFormat, action: "copy" | "fence" | "download") => {
    setBusy(format);
    setStatus(null);
    try {
      const document = await client.exportDiagram(exportParams(recipe, format));
      const text = action === "fence" ? markdownFence(recipe, format, document.content) : document.content;
      const label = `${EXPORT_FORMAT_LABELS[format]} · ${document.node_count} 节点 / ${document.edge_count} 边`;
      if (action === "download") {
        download(`${document.view}.${EXPORT_EXTENSIONS[format]}`, text);
        setStatus(`已下载 ${label}`);
      } else if (action === "copy" && await copy(text)) {
        setStatus(`已复制 ${label}`);
      } else if (action === "fence" && await copy(text)) {
        setStatus(`已复制 Markdown 围栏(${label})`);
      } else {
        download(`${document.view}.${EXPORT_EXTENSIONS[format]}`, text);
        setStatus("剪贴板不可用,已改为下载文件");
      }
      if (document.truncated) {
        setStatus((current) => `${current ?? ""} · 已按预算截断`.trim());
      }
    } catch (error) {
      setStatus(`导出失败:${error instanceof Error ? error.message : String(error)}`);
    } finally {
      setBusy(null);
    }
  };

  const dropdownStyle: CSSProperties | undefined = anchor
    ? { top: anchor.top, right: anchor.right }
    : undefined;

  return (
    <div className="export-menu" ref={rootRef}>
      <button
        ref={buttonRef}
        type="button"
        className={open ? "active" : ""}
        title="把当前视图导出成工程图 DSL(只读,不写工作区)"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => {
          if (open) {
            setOpen(false);
            return;
          }
          place();
          setOpen(true);
        }}
      >导出 ▾</button>
      {open && anchor && (
        <div className="export-dropdown" role="menu" style={dropdownStyle}>
          {EXPORT_FORMATS.map((format) => (
            <div className="export-row" key={format}>
              <span className="export-name">{EXPORT_FORMAT_LABELS[format]}</span>
              <button
                type="button"
                role="menuitem"
                disabled={busy !== null}
                onClick={() => void run(format, "copy")}
              >复制</button>
              <button
                type="button"
                role="menuitem"
                disabled={busy !== null}
                onClick={() => void run(format, "download")}
              >下载</button>
            </div>
          ))}
          <button
            type="button"
            className="export-fence"
            role="menuitem"
            disabled={busy !== null}
            title="复制可直接粘进设计文档、且能被 `codegraph export --sync` 校对的围栏"
            onClick={() => void run("mermaid", "fence")}
          >复制 Markdown 围栏</button>
          <p className="export-hint">Mermaid 围栏可直接被 `codegraph export --check` 做文档防过期门禁。</p>
        </div>
      )}
      {status && <span className="export-status" role="status">{status}</span>}
    </div>
  );
}

async function copy(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

function download(name: string, text: string) {
  const blob = new Blob([text], { type: "text/plain;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = name;
  anchor.click();
  URL.revokeObjectURL(url);
}