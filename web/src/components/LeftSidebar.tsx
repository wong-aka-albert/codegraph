import { useState } from "react";
import type { ArchNode, ArchitectureView, Relation, ViewFilters } from "../api/types";
import { ALL_RELATIONS } from "../state/recipe";

interface Props {
  architecture: ArchitectureView | null;
  filters: ViewFilters;
  reduce: boolean;
  expandCross: boolean;
  onFilters(filters: ViewFilters): void;
  onReduce(): void;
  onExpandCross(): void;
  onSelect(node: ArchNode): void;
  onClose(): void;
}

export function LeftSidebar(props: Props) {
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const [isolatedOpen, setIsolatedOpen] = useState(true);
  const nodes = props.architecture?.nodes ?? [];
  const isolated = props.architecture?.isolated_groups ?? [];
  const roots = nodes.filter((node) => !node.parent);
  const childrenOf = (id: string) => nodes.filter((node) => node.parent === id);

  const renderNode = (node: ArchNode, depth = 0): React.ReactNode => {
    const children = childrenOf(node.id);
    const isCollapsed = collapsed.has(node.id);
    return (
      <div key={node.id}>
        <div className="outline-row" style={{ paddingLeft: `${depth * 12 + 4}px` }}>
          {children.length > 0 ? (
            <button
              className="tree-toggle"
              aria-label={isCollapsed ? "展开目录" : "折叠目录"}
              onClick={() => {
                setCollapsed((previous) => {
                  const next = new Set(previous);
                  if (next.has(node.id)) next.delete(node.id); else next.add(node.id);
                  return next;
                });
              }}
            >{isCollapsed ? "▸" : "▾"}</button>
          ) : <span className="tree-spacer" />}
          <button className={`outline-label ${node.has_cycle ? "cycle" : ""}`} onClick={() => props.onSelect(node)}>
            <span>{node.label}</span><small>{node.kind === "group" ? node.file_count : node.symbol_count}</small>
          </button>
        </div>
        {!isCollapsed && children.map((child) => renderNode(child, depth + 1))}
      </div>
    );
  };

  const toggleRelation = (relation: Relation) => {
    const current = props.filters.relations;
    const relations = current.includes(relation)
      ? current.filter((item) => item !== relation)
      : ALL_RELATIONS.filter((item) => [...current, relation].includes(item));
    props.onFilters({ ...props.filters, relations });
  };

  return (
    <aside className="left-sidebar panel">
      <div className="panel-heading">
        <strong>目录大纲</strong>
        <div className="heading-actions">
          <span>{nodes.length}</span>
          <button className="panel-close" title="收起左侧导览栏 (快捷键 [)" aria-label="收起左侧导览栏" onClick={props.onClose}>×</button>
        </div>
      </div>
      <div className="outline-tree">
        {roots.map((node) => renderNode(node))}
        {roots.length === 0 && isolated.length === 0 && <div className="empty-state">架构数据加载后显示目录。</div>}
        {isolated.length > 0 && (
          <div className="isolated-group">
            <button
              type="button"
              className="isolated-toggle"
              title="当前筛选下无跨组连边，已从主画布收纳"
              onClick={() => setIsolatedOpen((open) => !open)}
            >
              <span>{isolatedOpen ? "▾" : "▸"} 无跨组连边</span>
              <small className="tabular">{isolated.length}</small>
            </button>
            {isolatedOpen && isolated.map((node) => (
              <div key={node.id} className="outline-row">
                <span className="tree-spacer" />
                <button className="outline-label muted" onClick={() => props.onSelect(node)}>
                  <span>◇ {node.label}</span>
                  <small className="tabular">{node.file_count} 文件</small>
                </button>
              </div>
            ))}
          </div>
        )}
      </div>
      <div className="filter-section">
        <div className="section-title">降噪与投影</div>
        <label className="toggle-row">
          <input
            type="checkbox"
            checked={props.filters.hide_tests}
            onChange={(event) => props.onFilters({ ...props.filters, hide_tests: event.target.checked })}
          />隐藏测试
        </label>
        <label className="toggle-row">
          <input
            type="checkbox"
            checked={props.filters.extracted_only}
            onChange={(event) => props.onFilters({ ...props.filters, extracted_only: event.target.checked })}
          />仅 EXTRACTED
        </label>
        <label className="toggle-row" title="快捷键 T">
          <input type="checkbox" checked={props.reduce} onChange={props.onReduce} />传递约简 <kbd>T</kbd>
        </label>
        <label className="toggle-row" title="默认把跨容器关系收敛到分组边界；开启后显示已展开一侧的文件细线">
          <input type="checkbox" checked={props.expandCross} onChange={props.onExpandCross} />展开跨容器文件细线
        </label>
        <div className="relation-filter">
          {ALL_RELATIONS.map((relation) => (
            <button
              key={relation}
              className={props.filters.relations.includes(relation) ? "selected" : ""}
              onClick={() => toggleRelation(relation)}
            >{relation}</button>
          ))}
        </div>
      </div>
    </aside>
  );
}
