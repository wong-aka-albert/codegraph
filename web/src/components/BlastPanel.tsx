import { useState } from "react";
import type { ImpactOverlay } from "../api/types";
import { kindIcon, shortPath, type InspectorNode } from "./ui";

interface Props {
  data: ImpactOverlay | null;
  loading: boolean;
  error: string | null;
  targets: string[];
  depth: number;
  onDepth(depth: number): void;
  onClose(): void;
  onUseDiff(): void;
  onNode(node: InspectorNode): void;
  onSource(file: string, line: number): void;
}

export function BlastPanel(props: Props) {
  const { data } = props;
  const [drawerOpen, setDrawerOpen] = useState(false);

  return (
    <div className="overlay-bar-wrap">
      <div className="overlay-summary-bar blast-bar">
        <strong className="overlay-tag impact">Blast Radius</strong>
        <div className="blast-depth-group tabular">
          {[1, 2, 3].map((depth) => (
            <button key={depth} className={props.depth === depth ? "selected" : ""} onClick={() => props.onDepth(depth)}>
              d{depth}
            </button>
          ))}
        </div>
        <button className="summary-pill" onClick={props.onUseDiff}>使用 git diff</button>
        <div className="impact-legend tabular">
          <span className="legend-d0">震源</span>
          <span className="legend-d1">d1 必断</span>
          <span className="legend-d2">d2 间接</span>
          <span className="legend-d3">d3 传递</span>
        </div>
        {props.loading && <span className="tabular"><i className="spinner" /> 计算波及…</span>}
        {props.error && <span className="source-error">{props.error}</span>}
        {props.targets.length === 0 && !props.loading && (
          <span className="overlay-hint">先点击节点，或点击「使用 git diff」</span>
        )}
        {data && (
          <span className="tabular">
            {data.nodes.length} 节点 · {data.files.length} 文件{data.truncated ? " (截断)" : ""}
          </span>
        )}
        <button className="bar-expand" onClick={() => setDrawerOpen((v) => !v)}>{drawerOpen ? "收起明细" : "展开明细"}</button>
        <button className="bar-close" title="关闭 Blast Radius" onClick={props.onClose}>×</button>
      </div>
      {drawerOpen && data && (
        <section className="diagnostic-panel blast-panel">
          <div className="diagnostic-content">
            <div className="section-title">震源与波及节点</div>
            <div className="diagnostic-list impact-list">
              {data.nodes.map((node) => (
                <button key={node.id} className={`impact-row impact-${Math.min(3, node.depth)}`} onClick={() => props.onNode({
                  id: node.id,
                  label: node.label,
                  kind: node.kind,
                  file: node.file,
                  line: node.line,
                  end_line: node.line,
                })}>
                  <span className="impact-depth tabular">{node.depth === 0 ? "震源" : `d${node.depth}`}</span>
                  <strong>{kindIcon(node.kind)} {node.label}</strong>
                  <small className="tabular">{shortPath(node.file)}:{node.line}</small>
                </button>
              ))}
            </div>
            <div className="section-title">受影响文件</div>
            <div className="diagnostic-list compact">
              {data.files.map((file) => (
                <button key={file.file} onClick={() => props.onSource(file.file, 1)}>
                  <strong>{shortPath(file.file)}</strong><span className="tabular">{file.sites} 处波及</span>
                </button>
              ))}
            </div>
          </div>
        </section>
      )}
    </div>
  );
}