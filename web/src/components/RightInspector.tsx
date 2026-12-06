import { useEffect, useRef, useState } from "react";
import type { DataClient, PathEdge, SourceLine, SourceResponse } from "../api/types";
import {
  endpointPresentation,
  highlightCodeLine,
  initialSourceWindow,
  kindIcon,
  relationPresentation,
  shortPath,
  visibilityOf,
  type InspectorValue,
  type SourceRequest,
} from "./ui";

interface Props {
  client: DataClient;
  root: string;
  value: InspectorValue | null;
  sourceRequest: SourceRequest | null;
  onSource(file: string, line: number): void;
  onClose(): void;
}

function RelationCard({
  link,
  active,
  onSource,
}: {
  link: PathEdge;
  active: boolean;
  onSource(file: string, line: number): void;
}) {
  const relation = relationPresentation(link.relation);
  const source = endpointPresentation(link.src);
  const target = endpointPresentation(link.dst);
  const confidenceTitle = link.confidence === "EXTRACTED"
    ? "解析器直接从源码语法确认此关系"
    : "调用写在源码中；目标由唯一名称、限定路径或导入范围解析，多义目标不会落边";
  return (
    <button
      className={`relation-card ${active ? "active" : ""}`}
      onClick={() => link.file && onSource(link.file, link.line)}
      title="查看此关系的真实源码证据"
    >
      <span className="relation-card-head">
        <strong>{relation.action}关系</strong>
        <span className={`evidence-badge ${link.confidence.toLowerCase()}`} title={confidenceTitle}>
          {link.confidence === "EXTRACTED" ? "源码直接确认" : "跨文件目标"}
        </span>
      </span>
      <span className="relation-endpoint">
        <span className="endpoint-role">{relation.sourceRole}</span>
        <strong title={link.src}>{source.name}</strong>
        {source.file && <code>{source.file}</code>}
      </span>
      <span className="relation-connector" aria-hidden="true">↓</span>
      <span className="relation-endpoint target">
        <span className="endpoint-role">{relation.targetRole}</span>
        <strong title={link.dst}>{target.name}</strong>
        {target.file && <code>{target.file}</code>}
      </span>
      <span className="relation-evidence">
        {link.file ? `证据 ${link.file}:${link.line}` : "此关系没有位置证据"}
        {link.file && <span>查看源码 ↗</span>}
      </span>
    </button>
  );
}

const SNIPPET_EXPAND_CHUNK = 80;
const FULL_EXPAND_CHUNK = 500;

function mergeSourceLines(first: SourceLine[], second: SourceLine[]): SourceLine[] {
  const seen = new Set<number>();
  const merged: SourceLine[] = [];
  for (const item of [...first, ...second]) {
    if (seen.has(item.number)) continue;
    seen.add(item.number);
    merged.push(item);
  }
  return merged;
}

export function RightInspector({ client, root, value, sourceRequest, onSource, onClose }: Props) {
  const [source, setSource] = useState<SourceResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState<"up" | "down" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [expandedKey, setExpandedKey] = useState<string | null>(null);
  const reqIdRef = useRef(0);
  const preRef = useRef<HTMLPreElement>(null);
  const activeLineRef = useRef<HTMLDivElement>(null);
  const shouldScrollToTargetRef = useRef(false);
  const selectedNode = value?.type === "node" ? value.node : null;
  const file = sourceRequest?.file ?? selectedNode?.file ?? null;
  const line = sourceRequest?.line ?? selectedNode?.line ?? 0;
  const endLine = sourceRequest ? sourceRequest.line : (selectedNode?.end_line ?? line);
  const symbolKind = sourceRequest ? null : (selectedNode?.kind ?? null);
  const evidenceMode = sourceRequest !== null;
  const currentSourceKey = `${file ?? ""}:${line}:${endLine}:${symbolKind ?? ""}:${evidenceMode ? "e" : "s"}`;
  const expandedFull = expandedKey === currentSourceKey;
  const initialWindow = initialSourceWindow({
    kind: symbolKind,
    line,
    endLine,
    evidenceMode,
    expandedFull,
  });
  const sourceMode = initialWindow.mode;
  const expandChunk = sourceMode === "full" ? FULL_EXPAND_CHUNK : SNIPPET_EXPAND_CHUNK;
  const symbolEnd = !evidenceMode && selectedNode && selectedNode.kind !== "file"
    ? Math.max(line, selectedNode.end_line || line)
    : line;

  useEffect(() => {
    const reqId = ++reqIdRef.current;
    setError(null);
    setSource(null);
    setLoadingMore(null);
    if (!file || !client.capabilities.source) return;
    let active = true;
    setLoading(true);
    void client.source(file, initialWindow.start, initialWindow.end)
      .then((result) => {
        if (active && reqIdRef.current === reqId) {
          shouldScrollToTargetRef.current = sourceMode === "full" && line > 1;
          setSource(result);
        }
      })
      .catch((reason: unknown) => {
        if (active && reqIdRef.current === reqId) {
          setError(reason instanceof Error ? reason.message : String(reason));
        }
      })
      .finally(() => {
        if (active && reqIdRef.current === reqId) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [client, file, line, initialWindow.start, initialWindow.end, sourceMode]);

  useEffect(() => {
    if (!source || !shouldScrollToTargetRef.current) return;
    shouldScrollToTargetRef.current = false;
    activeLineRef.current?.scrollIntoView({ block: "center" });
  }, [source]);

  const loadEarlier = async () => {
    if (!file || !source || source.start <= 1 || loadingMore) return;
    const reqId = reqIdRef.current;
    const nextStart = Math.max(1, source.start - expandChunk);
    const nextEnd = source.start - 1;
    const prevHeight = preRef.current?.scrollHeight ?? 0;
    setLoadingMore("up");
    try {
      let result = await client.source(file, nextStart, nextEnd);
      if (reqIdRef.current !== reqId) return;
      if (result.lines.length > 0 && result.end < nextEnd) {
        const alignedStart = Math.max(1, source.start - result.lines.length);
        result = await client.source(file, alignedStart, nextEnd);
        if (reqIdRef.current !== reqId) return;
      }
      setSource((prev) => (prev ? {
        ...prev,
        available: true,
        start: Math.min(prev.start, result.start),
        total_lines: result.total_lines,
        lines: mergeSourceLines(result.lines, prev.lines),
      } : prev));
      window.requestAnimationFrame(() => {
        const pre = preRef.current;
        if (pre) pre.scrollTop += pre.scrollHeight - prevHeight;
      });
    } catch (reason: unknown) {
      if (reqIdRef.current === reqId) {
        setError(reason instanceof Error ? reason.message : String(reason));
      }
    } finally {
      if (reqIdRef.current === reqId) setLoadingMore(null);
    }
  };

  const loadLater = async () => {
    if (!file || !source || source.end >= source.total_lines || loadingMore) return;
    const reqId = reqIdRef.current;
    const nextStart = source.end + 1;
    const nextEnd = Math.min(source.total_lines, source.end + expandChunk);
    setLoadingMore("down");
    try {
      const result = await client.source(file, nextStart, nextEnd);
      if (reqIdRef.current !== reqId) return;
      setSource((prev) => (prev ? {
        ...prev,
        available: true,
        end: Math.max(prev.end, result.end),
        total_lines: result.total_lines,
        truncated: result.truncated,
        lines: mergeSourceLines(prev.lines, result.lines),
      } : prev));
    } catch (reason: unknown) {
      if (reqIdRef.current === reqId) {
        setError(reason instanceof Error ? reason.message : String(reason));
      }
    } finally {
      if (reqIdRef.current === reqId) setLoadingMore(null);
    }
  };

  const editorLink = file
    ? `vscode://file/${root.replace(/\\/g, "/").replace(/\/$/, "")}/${file}:${Math.max(1, line)}`
    : null;
  const isComplete = source ? source.start <= 1 && source.end >= source.total_lines : false;
  const sourcePreview = <>
    {editorLink && <a className="editor-link" href={editorLink}>在 VS Code 中打开 ↗</a>}
    {!client.capabilities.source && file && (
      <div className="wasm-note">纯 WASM 模式不读取磁盘；上方签名与位置仍可直接核实。</div>
    )}
    {loading && <div className="source-loading"><span className="spinner" />读取只读源码…</div>}
    {error && <div className="source-error">{error}</div>}
    {source && source.available && (
      <div className={sourceMode === "evidence" ? "source-viewer compact" : "source-viewer"}>
        <div className="source-title">
          <span title={source.file}>{sourceMode === "evidence" ? "命中源码" : shortPath(source.file)}</span>
          <div className="source-title-meta">
            <span className="tabular">
              {isComplete
                ? `共 ${source.total_lines} 行`
                : `第 ${source.start}–${source.end} / ${source.total_lines} 行`}
            </span>
            {!isComplete && sourceMode !== "full" && (
              <button
                type="button"
                className="source-action"
                onClick={() => setExpandedKey(currentSourceKey)}
              >查看完整文件</button>
            )}
          </div>
        </div>
        <pre ref={preRef}>
          {source.start > 1 && (
            <button
              type="button"
              className="source-more-btn"
              disabled={loadingMore !== null}
              onClick={() => void loadEarlier()}
            >
              {loadingMore === "up"
                ? "正在加载更早行…"
                : `↑ 向上显示前 ${Math.min(expandChunk, source.start - 1)} 行（上方还有 ${source.start - 1} 行）`}
            </button>
          )}
          {source.lines.map((sourceLine) => {
            const isActive = sourceLine.number === line;
            const inRange = !isActive && sourceLine.number > line && sourceLine.number <= symbolEnd;
            return (
              <div
                key={sourceLine.number}
                ref={isActive ? activeLineRef : undefined}
                className={isActive ? "source-line active" : inRange ? "source-line in-range" : "source-line"}
              >
                <span className="tabular">{sourceLine.number}</span>
                <code>{highlightCodeLine(sourceLine.text).map((part, idx) => (
                  <span key={idx} className={`tok-${part.token}`}>{part.text}</span>
                ))}</code>
              </div>
            );
          })}
          {source.end < source.total_lines && (
            <button
              type="button"
              className="source-more-btn"
              disabled={loadingMore !== null}
              onClick={() => void loadLater()}
            >
              {loadingMore === "down"
                ? "正在加载后续行…"
                : `↓ 向下显示后 ${Math.min(expandChunk, source.total_lines - source.end)} 行（下方还有 ${source.total_lines - source.end} 行）`}
            </button>
          )}
        </pre>
      </div>
    )}
  </>;

  const visibility = selectedNode ? visibilityOf(selectedNode.signature) : null;

  return (
    <aside className={`right-inspector panel ${value?.type === "edge" ? "edge-mode" : "node-mode"}`}>
      <div className="panel-heading">
        <strong>源码与引用</strong>
        <div className="heading-actions">
          <span>{client.mode}</span>
          <button className="panel-close" title="收起检视器 (快捷键 ])" aria-label="收起检视器" onClick={onClose}>×</button>
        </div>
      </div>
      {!value && <div className="empty-state inspector-empty">点击节点查看定义，点击边查看精确引用行。</div>}
      {selectedNode && (
        <div className="definition-card">
          <div className="definition-title">
            <span className="kind-icon">{kindIcon(selectedNode.kind)}</span>
            <strong>{selectedNode.label}</strong>
            {visibility && <span className={`vis-dot vis-${visibility}`} title={`可见性: ${visibility}`} />}
            <span className="kind-badge">{selectedNode.kind}</span>
          </div>
          {selectedNode.parent_scope && <div className="scope-card">scope · {selectedNode.parent_scope}</div>}
          {selectedNode.file && <div className="location-card tabular">{selectedNode.file}:{selectedNode.line}–{selectedNode.end_line}</div>}
          {selectedNode.signature && <pre className="signature-card">{selectedNode.signature}</pre>}
          {(selectedNode.in_degree !== undefined || selectedNode.out_degree !== undefined) && (
            <div className="degree-cards tabular"><span>入度 {selectedNode.in_degree ?? 0}</span><span>出度 {selectedNode.out_degree ?? 0}</span></div>
          )}
        </div>
      )}
      {value?.type === "edge" && sourcePreview}
      {value?.type === "edge" && (
        <div className="reference-list">
          <div className="section-title tabular">全部关系 · {value.links.length}</div>
          <div className="reference-context" title={value.title}>{value.title}</div>
          {value.links.map((link, index) => (
            <RelationCard
              key={`${link.src}-${link.dst}-${link.file}-${link.line}-${index}`}
              link={link}
              active={sourceRequest !== null && sourceRequest.file === link.file && sourceRequest.line === link.line}
              onSource={onSource}
            />
          ))}
          {value.links.length === 0 && <div className="empty-state">此聚合边没有位置证据。</div>}
        </div>
      )}
      {value?.type !== "edge" && sourcePreview}
    </aside>
  );
}