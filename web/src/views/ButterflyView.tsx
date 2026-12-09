import { useEffect, useMemo, useState } from "react";
import {
  Background,
  Controls,
  Handle,
  Position,
  ReactFlow,
  type Edge,
  type Node,
  type NodeProps,
  type Viewport,
} from "@xyflow/react";
import type { ElkNode } from "elkjs/lib/elk-api";
import { butterflyParams } from "../api/params";
import type { AuditOverlay, DataClient, ImpactOverlay, PathEdge } from "../api/types";
import { auditFlag, buildOverlaySpotlight, impactClass, impactDepth, impactLabel } from "./overlayStyle";
import type { ViewRecipe } from "../state/recipe";
import { useData } from "../hooks/useData";
import { useElkLayout } from "../layout/useElkLayout";
import { kindIcon, semanticCategory, shortPath, visibilityOf, type InspectorNode } from "../components/ui";
import { ElkOrthogonalEdge, type RoutedEdgeData } from "../components/ElkOrthogonalEdge";
import { ORTHOGONAL_ROUTING_OPTIONS } from "../layout/routes";
import { useInteractiveGraph } from "../hooks/useInteractiveGraph";
import { SPACE_PAN_CLASS, useSpacePan } from "./canvasViewport";

interface Props {
  client: DataClient;
  recipe: ViewRecipe;
  audit: AuditOverlay | null;
  impact: ImpactOverlay | null;
  canBack: boolean;
  onBack(): void;
  onRecipe(recipe: ViewRecipe): void;
  onNode(node: InspectorNode): void;
  onEdge(title: string, links: PathEdge[]): void;
}

type CardNode = Node<{
  context: import("../api/types").ContextNode;
  pinned: boolean;
  impactDepth: number | null;
  auditFlag: boolean;
  onPin(): void;
  onExpand(): void;
} & Record<string, unknown>, "butterflyCard">;

function ButterflyCard({ data, selected }: NodeProps<CardNode>) {
  const node = data.context;
  const category = semanticCategory(node.kind);
  const visibility = visibilityOf(node.signature);
  const impactTag = impactLabel(data.impactDepth);
  return (
    <div className={`symbol-card sem-${category} side-${node.side} ${selected ? "selected" : ""} ${impactClass(data.impactDepth)} ${data.auditFlag ? "audit-flag" : ""}`}>
      <Handle type="target" position={Position.Left} />
      <div className="card-kicker">
        <span>{node.side === "focus" ? "当前焦点" : node.side === "inbound" ? "调用方" : "被调方"} · d{node.depth}</span>
        <span>{node.kind}</span>
      </div>
      <div className="symbol-title">
        <span className="kind-icon">{kindIcon(node.kind)}</span>
        <strong title={node.label}>{node.label}</strong>
        <span className={`vis-dot vis-${visibility}`} title={`可见性: ${visibility}`} />
        {impactTag && <span className={`impact-pill ${impactClass(data.impactDepth)}`}>{impactTag}</span>}
      </div>
      <div className="parent-scope">{node.parent_scope ?? "file scope"}</div>
      <div className="card-path" title={`${node.file}:${node.line}`}>{shortPath(node.file, 26)}:{node.line}</div>
      <div className="card-metrics tabular"><span>↓{node.in_degree}</span><span>↑{node.out_degree}</span></div>
      <div className="card-actions">
        <button onClick={(event) => { event.stopPropagation(); data.onPin(); }}>{data.pinned ? "已 Pin" : "Pin"}</button>
        {node.side !== "focus" && <button onClick={(event) => { event.stopPropagation(); data.onExpand(); }}>展开</button>}
      </div>
      <Handle type="source" position={Position.Right} />
    </div>
  );
}

const nodeTypes = { butterflyCard: ButterflyCard };
const edgeTypes = { elk: ElkOrthogonalEdge };
type ButterflyFlowEdge = Edge<RoutedEdgeData>;

export function inspectorFromContext(node: import("../api/types").ContextNode): InspectorNode {
  return {
    id: node.id,
    label: node.label,
    kind: node.kind,
    file: node.file,
    line: node.line,
    end_line: node.end_line,
    ...(node.signature ? { signature: node.signature } : {}),
    ...(node.parent_scope ? { parent_scope: node.parent_scope } : {}),
    in_degree: node.in_degree,
    out_degree: node.out_degree,
  };
}

export function ButterflyView({ client, recipe, audit, impact, canBack, onBack, onRecipe, onNode, onEdge }: Props) {
  const spacePan = useSpacePan();
  const [pinned, setPinned] = useState(false);
  const [lod, setLod] = useState<"macro" | "mid" | "micro">("mid");
  const params = useMemo(() => butterflyParams(recipe), [recipe]);
  const query = useData(() => client.butterfly(params), [client, params]);
  const data = query.data;
  useEffect(() => setPinned(false), [recipe.focus]);

  const graph = useMemo<ElkNode | null>(() => {
    if (!data || !data.target) return null;
    return {
      id: "root",
      children: data.nodes.map((node) => ({ id: `${node.side}:${node.id}`, width: 260, height: 142 })),
      edges: data.edges.map((edge, index) => {
        const source = data.nodes.find((node) => node.id === edge.src);
        const target = data.nodes.find((node) => node.id === edge.dst);
        return {
          id: `e${index}`,
          sources: [`${source?.side ?? "outbound"}:${edge.src}`],
          targets: [`${target?.side ?? "inbound"}:${edge.dst}`],
        };
      }),
    };
  }, [data]);
  const options = useMemo(() => ({
    "elk.algorithm": "elk.layered",
    "elk.direction": "RIGHT",
    "elk.spacing.nodeNode": "32",
    "elk.layered.spacing.nodeNodeBetweenLayers": "72",
    "elk.layered.crossingMinimization.strategy": "LAYER_SWEEP",
    ...ORTHOGONAL_ROUTING_OPTIONS,
  }), []);
  const layout = useElkLayout(graph, options);

  const baseNodes = useMemo<CardNode[]>(() => {
    if (!data) return [];
    return data.nodes.flatMap((context) => {
      const key = `${context.side}:${context.id}`;
      const position = layout.positions[key];
      if (!position) return [];
      return [{
        id: key,
        type: "butterflyCard" as const,
        position: { x: position.x, y: position.y },
        width: position.width,
        height: position.height,
        data: {
          context,
          pinned,
          impactDepth: impactDepth(impact, context.id, context.file, context.file),
          auditFlag: auditFlag(audit, context.id, context.file, context.file),
          onPin: () => setPinned((value) => !value),
          onExpand: () => {
            if (!pinned) onRecipe({ ...recipe, view: "butterfly", focus: context.id });
          },
        },
      }];
    });
  }, [data, layout.positions, pinned, onRecipe, recipe, audit, impact]);

  const recommendations = useMemo(() => {
    const typeKinds = new Set(["class", "interface", "type", "trait", "struct", "enum"]);
    return (data?.recommendations ?? []).filter((entry) => !recipe.typeOnly || typeKinds.has(entry.kind));
  }, [data, recipe.typeOnly]);

  const baseEdges = useMemo<ButterflyFlowEdge[]>(() => {
    if (!data) return [];
    return data.edges.flatMap((edge, index) => {
      const source = data.nodes.find((node) => node.id === edge.src);
      const target = data.nodes.find((node) => node.id === edge.dst);
      if (!source || !target) return [];
      const id = `e${index}`;
      const isImpl = edge.relation === "implements" || edge.relation === "inherits";
      const isRef = edge.relation === "imports" || edge.relation === "references" || edge.relation === "uses";
      const stroke = isImpl
        ? "var(--sem-trait)"
        : isRef
          ? "var(--edge-ref)"
          : "var(--edge-default)";
      const strokeDasharray = isImpl ? "6 4" : isRef ? "2 3" : undefined;
      return [{
        id,
        type: "elk",
        source: `${source.side}:${source.id}`,
        target: `${target.side}:${target.id}`,
        data: { ...edge, curved: true },
        ...(edge.relation !== "calls" ? { label: edge.relation } : {}),
        style: {
          stroke,
          strokeWidth: edge.confidence === "EXTRACTED" ? 1.6 : 1.3,
          strokeDasharray,
        },
      }];
    });
  }, [data]);

  const spotlight = useMemo(() => {
    if (!data) return null;
    return buildOverlaySpotlight(
      audit,
      impact,
      data.nodes.map((node) => ({
        nodeId: `${node.side}:${node.id}`,
        matchId: node.id,
        file: node.file,
        path: node.file,
      })),
    );
  }, [data, audit, impact]);

  const interaction = useInteractiveGraph(baseNodes, baseEdges, spotlight);

  if (!recipe.focus) {
    return (
      <div className="hub-picker">
        <div className="hub-intro"><span className="eyebrow">FOCUS BUTTERFLY</span><h2>选择一个枢纽符号</h2><p>仅显示 code_map Top 10，不渲染全量符号。</p>
          <button className={`type-lens-toggle ${recipe.typeOnly ? "active" : ""}`} onClick={() => onRecipe({ ...recipe, typeOnly: !recipe.typeOnly })}>Type / Trait 镜头 {recipe.typeOnly ? "已启用" : ""}</button>
        </div>
        {query.loading && <div className="view-message"><span className="spinner" />正在挑选枢纽…</div>}
        {query.error && <div className="view-message error">{query.error}</div>}
        <div className="hub-grid">
          {recommendations.map((entry, index) => (
            <button key={entry.id} className={`sem-${semanticCategory(entry.kind)}`} onClick={() => onRecipe({ ...recipe, focus: entry.id })}>
              <span className="hub-rank tabular">{String(index + 1).padStart(2, "0")}</span>
              <span className="kind-icon">{kindIcon(entry.kind)}</span>
              <strong>{entry.label}</strong><small>{shortPath(entry.file, 26)}:{entry.line}</small>
              <span className="degree-pill tabular">deg {entry.degree}</span>
            </button>
          ))}
        </div>
      </div>
    );
  }
  if (query.error) return <div className="view-message error">蝴蝶流查询失败：{query.error}</div>;
  if (!data || query.loading || layout.loading) return <div className="view-message"><span className="spinner" />正在展开双向上下文…</div>;
  if (layout.error) return <div className="view-message error">{layout.error}</div>;
  return (
    <div className="flow-view" data-lod={lod}>
      <div className="view-status">
        <button
          className="butterfly-back"
          title={canBack ? "返回上一个焦点或视图" : "没有浏览历史，返回 Top 10 枢纽列表"}
          onClick={onBack}
        >← {canBack ? "返回" : "枢纽列表"}</button>
        <button
          className="butterfly-home"
          title="清除当前焦点，返回 Top 10 枢纽列表"
          onClick={() => onRecipe({ ...recipe, view: "butterfly", focus: null })}
        >枢纽</button>
        <span>← callers</span><strong>{recipe.focus}</strong><span>callees →</span>
        <label className="tabular">入 <input type="range" min="1" max="3" value={recipe.hopsIn} onChange={(event) => onRecipe({ ...recipe, hopsIn: Number(event.target.value) })} />{recipe.hopsIn}</label>
        <label className="tabular">出 <input type="range" min="1" max="3" value={recipe.hopsOut} onChange={(event) => onRecipe({ ...recipe, hopsOut: Number(event.target.value) })} />{recipe.hopsOut}</label>
        <button className={`type-lens-toggle ${recipe.typeOnly ? "active" : ""}`} onClick={() => onRecipe({ ...recipe, typeOnly: !recipe.typeOnly })}>Type / Trait {recipe.typeOnly ? "✓" : ""}</button>
        <button className="layout-reset" disabled={!interaction.canReset} onClick={interaction.resetLayout}>重置布局</button>
        <span className="direction-colors">实线=calls · 虚线=impl · 点线=ref</span>
        {pinned && <span className="pin-indicator">已锁定</span>}
        {data.truncated && <span className="warning">预算截断</span>}
      </div>
      <ReactFlow
        className={spacePan ? SPACE_PAN_CLASS : undefined}
        nodes={interaction.nodes}
        edges={interaction.edges}
        nodeTypes={nodeTypes}
        edgeTypes={edgeTypes}
        onNodesChange={interaction.onNodesChange}
        onMove={(_: unknown, viewport: Viewport) => {
          setLod(viewport.zoom < 0.52 ? "macro" : viewport.zoom >= 1.32 ? "micro" : "mid");
        }}
        elevateEdgesOnSelect
        fitView
        fitViewOptions={{ padding: 0.1, minZoom: 0.15, maxZoom: 1 }}
        minZoom={0.15}
        maxZoom={1.8}
        nodesDraggable={!spacePan}
        nodesConnectable={false}
        onPaneClick={interaction.clearSelection}
        onNodeClick={(_, node) => {
          interaction.selectNode(node.id);
          onNode(inspectorFromContext(node.data.context));
        }}
        onNodeMouseEnter={(_, node) => interaction.hoverNode(node.id)}
        onNodeMouseLeave={() => interaction.hoverNode(null)}
        onEdgeMouseEnter={(_, edge) => interaction.hoverEdge(edge.id)}
        onEdgeMouseLeave={() => interaction.hoverEdge(null)}
        onEdgeClick={(_, edge) => {
          interaction.selectEdge(edge.id);
          const link = edge.data as PathEdge | undefined;
          if (link) onEdge(`${link.src} → ${link.dst}`, [link]);
        }}
      >
        <Background gap={24} size={1} color="var(--grid-dot)" />
        <Controls showInteractive={false} />
      </ReactFlow>
    </div>
  );
}