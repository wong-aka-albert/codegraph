import { useEffect, useMemo, useRef, useState } from "react";
import type { AuditOverlay, DataClient, ImpactOverlay, TreemapNode, ViewFilters } from "../api/types";
import { auditFlag, impactColor, impactDepth } from "./overlayStyle";
import { useData } from "../hooks/useData";
import type { InspectorNode } from "../components/ui";
import {
  findDirAncestors,
  hitTest,
  layoutTreemap,
  metricColor,
  metricValue,
  type PositionedTreemapNode,
  type Rect,
  type TreemapMetric,
} from "./treemapLayout";

interface Props {
  client: DataClient;
  theme: "dark" | "light";
  filters: ViewFilters;
  audit: AuditOverlay | null;
  impact: ImpactOverlay | null;
  onNode(node: InspectorNode): void;
  onDrill(node: TreemapNode): void;
}

const metricLabels: Record<TreemapMetric, string> = {
  loc: "LOC",
  symbol_count: "符号数",
  cross_coupling: "跨组耦合",
  unresolved_count: "未解析",
  isolated_symbol_count: "孤立符号",
};

function filesOf(nodes: TreemapNode[]): TreemapNode[] {
  return nodes.flatMap((node) => node.kind === "file" ? [node] : filesOf(node.children));
}

export function TreemapView({ client, theme, filters, audit, impact, onNode, onDrill }: Props) {
  const query = useData(() => client.treemap(filters), [client, filters]);
  const [areaMetric, setAreaMetric] = useState<TreemapMetric>("loc");
  const [colorMetric, setColorMetric] = useState<TreemapMetric>("cross_coupling");
  const [zoomDir, setZoomDir] = useState<string | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [bounds, setBounds] = useState<Rect>({ x: 0, y: 0, width: 800, height: 600 });
  const [hover, setHover] = useState<PositionedTreemapNode | null>(null);
  const [pointer, setPointer] = useState({ x: 0, y: 0 });
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);

  const ancestors = useMemo(
    () => (query.data && zoomDir ? findDirAncestors(query.data.roots, zoomDir) : []),
    [query.data, zoomDir],
  );
  const currentDir = ancestors.at(-1) ?? null;
  const parentDir = ancestors.length >= 2 ? ancestors[ancestors.length - 2]! : null;
  const activeRoots = useMemo(
    () => (currentDir ? [currentDir] : query.data?.roots ?? []),
    [currentDir, query.data],
  );
  const goUp = () => setZoomDir(parentDir ? parentDir.path : null);

  const layout = useMemo(
    () => activeRoots.length > 0 ? layoutTreemap(activeRoots, bounds, areaMetric) : [],
    [activeRoots, bounds, areaMetric],
  );
  const allFiles = useMemo(() => filesOf(activeRoots), [activeRoots]);

  useEffect(() => {
    const element = containerRef.current;
    if (!element) return;
    const resize = () => {
      const rect = element.getBoundingClientRect();
      setBounds({ x: 0, y: 0, width: Math.max(1, rect.width), height: Math.max(1, rect.height) });
    };
    resize();
    const observer = new ResizeObserver(resize);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const dpr = window.devicePixelRatio || 1;
    canvas.width = Math.max(1, Math.round(bounds.width * dpr));
    canvas.height = Math.max(1, Math.round(bounds.height * dpr));
    const context = canvas.getContext("2d");
    if (!context) return;
    context.setTransform(dpr, 0, 0, dpr, 0, 0);
    context.clearRect(0, 0, bounds.width, bounds.height);
    const maximum = layout.reduce((max, item) => (
      item.node.kind === "file" ? Math.max(max, metricValue(item.node, colorMetric)) : max
    ), 0);
    const dirFill = theme === "dark" ? "#111316" : "#F2F0EB";
    const dirStroke = theme === "dark" ? "#44484E" : "#D1CDC4";
    const dirText = theme === "dark" ? "#B9BCC1" : "#52504B";
    const fileText = theme === "dark" ? "#E8E9EC" : "#181715";
    const fileSub = theme === "dark" ? "#B9BCC1" : "#52504B";
    const fileStroke = theme === "dark" ? "#0B0C0F" : "#FAF9F7";

    for (const item of layout) {
      const directory = item.node.kind === "directory";
      const depth = impactDepth(impact, item.node.id, item.node.file ?? null, item.node.path);
      const flagged = auditFlag(audit, item.node.id, item.node.file ?? null, item.node.path);
      const isActive = hover?.node.id === item.node.id || selectedId === item.node.id;
      context.fillStyle = depth !== null
        ? impactColor(depth, theme)
        : directory
          ? dirFill
          : metricColor(metricValue(item.node, colorMetric), maximum, theme);
      context.fillRect(item.x, item.y, item.width, item.height);
      context.strokeStyle = isActive
        ? (theme === "dark" ? "#6CCEFE" : "#2563EB")
        : flagged
          ? (theme === "dark" ? "#F9725A" : "#C83226")
          : directory
            ? dirStroke
            : fileStroke;
      context.lineWidth = isActive ? 2 : directory ? 1 : 2;
      context.strokeRect(item.x + 0.5, item.y + 0.5, Math.max(0, item.width - 1), Math.max(0, item.height - 1));
      if (directory && item.width >= 44 && item.height >= 20) {
        context.fillStyle = dirText;
        context.font = "600 11px Inter, Segoe UI, sans-serif";
        context.fillText(item.node.label, item.x + 6, item.y + 13, item.width - 12);
      } else if (!directory && item.width >= 44 && item.height >= 20) {
        context.fillStyle = fileText;
        context.font = "500 12px JetBrains Mono, Cascadia Code, monospace";
        context.fillText(item.node.label, item.x + 6, item.y + 16, item.width - 12);
        if (item.width >= 72 && item.height >= 36) {
          context.fillStyle = fileSub;
          context.font = "10.5px JetBrains Mono, Cascadia Code, monospace";
          context.fillText(`${item.node.loc} LOC · ${item.node.symbol_count} sym`, item.x + 6, item.y + 31, item.width - 12);
        }
      }
    }
  }, [bounds, layout, colorMetric, hover, selectedId, audit, impact, theme]);

  const inspect = (node: TreemapNode) => {
    if (node.kind !== "file") return;
    setSelectedId(node.id);
    onNode({
      id: node.id,
      label: node.label,
      kind: "file",
      file: node.file ?? node.path,
      line: 1,
      end_line: node.loc,
      in_degree: node.cross_coupling,
      out_degree: node.cross_coupling,
    });
  };

  return (
    <div className="treemap-view">
      <div className="treemap-toolbar">
        <strong>度量树图</strong>
        <span className="tabular">{query.data?.total_files ?? 0} 文件 · {query.data?.total_loc ?? 0} LOC</span>
        <label>面积 <select value={areaMetric} onChange={(event) => setAreaMetric(event.target.value as TreemapMetric)}>
          {Object.entries(metricLabels).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
        </select></label>
        <label>颜色 <select value={colorMetric} onChange={(event) => setColorMetric(event.target.value as TreemapMetric)}>
          {Object.entries(metricLabels).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
        </select></label>
        <span className="treemap-scale" title="顺序热力色阶：低 → 高">
          低 {[0, 2, 4, 7, 10].map((v) => <i key={v} style={{ background: metricColor(v, 10, theme) }} />)} 高
        </span>
        <select aria-label="键盘选择 Treemap 文件" value="" onChange={(event) => {
          const file = allFiles.find((node) => node.id === event.target.value);
          if (file) inspect(file);
        }}>
          <option value="">选择文件…</option>
          {allFiles.map((file) => <option key={file.id} value={file.id}>{file.path}</option>)}
        </select>
      </div>
      {ancestors.length > 0 && (
        <div className="treemap-crumb-bar">
          <button
            type="button"
            className="treemap-up"
            title={parentDir ? `返回上一层 (${parentDir.path})` : "返回全仓视图"}
            onClick={goUp}
          >↑ 上一层</button>
          <nav className="treemap-crumbs" aria-label="目录层级">
            <button type="button" onClick={() => setZoomDir(null)}>全仓</button>
            {ancestors.map((dir, index) => {
              const isLast = index === ancestors.length - 1;
              return (
                <span key={dir.id} className="treemap-crumb-item">
                  <span>›</span>
                  {isLast ? (
                    <strong title={dir.path}>{dir.label}</strong>
                  ) : (
                    <button type="button" title={dir.path} onClick={() => setZoomDir(dir.path)}>
                      {dir.label}
                    </button>
                  )}
                </span>
              );
            })}
          </nav>
        </div>
      )}
      <div className="treemap-canvas-wrap" ref={containerRef}>
        {query.loading && <div className="view-message"><span className="spinner" />正在计算文件指标…</div>}
        {query.error && <div className="view-message error">{query.error}</div>}
        <canvas
          ref={canvasRef}
          aria-label="文件指标 Treemap；单击目录放大或单击文件查看详情，双击文件钻取蝴蝶流"
          onMouseMove={(event) => {
            const rect = event.currentTarget.getBoundingClientRect();
            const x = event.clientX - rect.left;
            const y = event.clientY - rect.top;
            const hit = hitTest(layout, x, y);
            setPointer({ x, y });
            if (hit?.node.id !== hover?.node.id) setHover(hit);
          }}
          onMouseLeave={() => setHover(null)}
          onClick={(event) => {
            const rect = event.currentTarget.getBoundingClientRect();
            const hit = hitTest(layout, event.clientX - rect.left, event.clientY - rect.top);
            if (!hit) return;
            if (hit.node.kind === "directory") {
              if (hit.node.path === zoomDir) {
                goUp();
              } else {
                setZoomDir(hit.node.path);
              }
            } else {
              inspect(hit.node);
            }
          }}
          onDoubleClick={(event) => {
            const rect = event.currentTarget.getBoundingClientRect();
            const hit = hitTest(layout, event.clientX - rect.left, event.clientY - rect.top);
            if (hit && hit.node.kind === "file") {
              onDrill(hit.node);
            }
          }}
        />
        {hover && (
          <div className="treemap-tooltip" style={{ left: Math.min(pointer.x + 14, bounds.width - 250), top: Math.min(pointer.y + 14, bounds.height - 108) }}>
            <strong>{hover.node.path}</strong>
            <span className="tabular">{hover.node.loc} LOC · {hover.node.symbol_count} 符号</span>
            <span className="tabular">耦合 {hover.node.cross_coupling} · 未解析 {hover.node.unresolved_count} · 孤立 {hover.node.isolated_symbol_count}</span>
            <small>
              {hover.node.kind === "directory"
                ? (hover.node.path === zoomDir ? "单击返回上一层" : "单击放大目录")
                : "单击看源码 · 双击进蝴蝶流"}
            </small>
          </div>
        )}
      </div>
    </div>
  );
}