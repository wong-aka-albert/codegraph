import { useEffect, useMemo, useState } from "react";
import { Background, Controls, Handle, Position, ReactFlow, type Edge, type Node, type NodeProps } from "@xyflow/react";
import type { ElkNode } from "elkjs/lib/elk-api";
import type { AuditOverlay, DataClient, GraphNode, ImpactOverlay, PathEdge, Relation, SymbolHit } from "../api/types";
import { auditFlag, buildOverlaySpotlight, impactClass, impactDepth, impactLabel } from "./overlayStyle";
import type { ViewRecipe } from "../state/recipe";
import { useData } from "../hooks/useData";
import { useElkLayout } from "../layout/useElkLayout";
import { kindIcon, semanticCategory, shortPath, type InspectorNode } from "../components/ui";
import { ElkOrthogonalEdge, type RoutedEdgeData } from "../components/ElkOrthogonalEdge";
import { ORTHOGONAL_ROUTING_OPTIONS } from "../layout/routes";
import { useInteractiveGraph } from "../hooks/useInteractiveGraph";
import { SPACE_PAN_CLASS, useSpacePan } from "./canvasViewport";

interface Props {
  client: DataClient;
  recipe: ViewRecipe;
  audit: AuditOverlay | null;
  impact: ImpactOverlay | null;
  onRecipe(recipe: ViewRecipe): void;
  onNode(node: InspectorNode): void;
  onEdge(title: string, links: PathEdge[]): void;
}

type PathNode = Node<{
  graphNode: GraphNode;
  role: "in" | "out" | "mid";
  active: boolean;
  impactDepth: number | null;
  auditFlag: boolean;
} & Record<string, unknown>, "pathCard">;

function PathCard({ data, selected }: NodeProps<PathNode>) {
  const node = data.graphNode;
  const category = semanticCategory(node.kind);
  const impactTag = impactLabel(data.impactDepth);
  return (
    <div className={`symbol-card path-card sem-${category} ${data.active ? "path-active" : ""} ${selected ? "selected" : ""} ${impactClass(data.impactDepth)} ${data.auditFlag ? "audit-flag" : ""}`}>
      <Handle type="target" position={Position.Left} />
      <div className="card-kicker">
        <span>
          {data.role === "in" && <b className="role-pill role-in">起点 IN</b>}
          {data.role === "out" && <b className="role-pill role-out">终点 OUT</b>}
          {data.role === "mid" && node.kind}
        </span>
        {impactTag && <span className={`impact-pill ${impactClass(data.impactDepth)}`}>{impactTag}</span>}
      </div>
      <div className="symbol-title">
        <span className="kind-icon">{kindIcon(node.kind)}</span>
        <strong title={node.label}>{node.label}</strong>
      </div>
      <div className="card-path tabular" title={`${node.file}:${node.line}`}>{shortPath(node.file, 26)}:{node.line}</div>
      <Handle type="source" position={Position.Right} />
    </div>
  );
}

const nodeTypes = { pathCard: PathCard };

function EndpointInput({
  label,
  value,
  client,
  onChange,
}: {
  label: string;
  value: string;
  client: DataClient;
  onChange(id: string): void;
}) {
  const [text, setText] = useState(value);
  const [focused, setFocused] = useState(false);
  const [hits, setHits] = useState<SymbolHit[]>([]);
  useEffect(() => setText(value), [value]);
  useEffect(() => {
    if (!focused || !text.trim()) {
      setHits([]);
      return;
    }
    let active = true;
    const timer = window.setTimeout(() => {
      void client.search(text.trim(), undefined, 10).then((result) => {
        if (active) setHits(result.hits);
      }).catch(() => {
        if (active) setHits([]);
      });
    }, 100);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [client, text, focused]);
  const choose = (hit: SymbolHit) => {
    setText(hit.id);
    onChange(hit.id);
    setHits([]);
  };
  return (
    <label className="path-endpoint">
      <span>{label}</span>
      <input
        value={text}
        onFocus={() => setFocused(true)}
        onBlur={() => window.setTimeout(() => setFocused(false), 120)}
        onChange={(event) => {
          setText(event.target.value);
          onChange(event.target.value);
        }}
        placeholder="符号名或完整节点 ID"
      />
      {focused && hits.length > 0 && (
        <div className="endpoint-candidates">
          {hits.map((hit) => (
            <button key={hit.id} type="button" onMouseDown={(event) => event.preventDefault()} onClick={() => choose(hit)}>
              <strong>{hit.label}</strong><span className="kind-badge">{hit.kind}</span><small>{hit.file}:{hit.line}</small>
            </button>
          ))}
        </div>
      )}
    </label>
  );
}

const edgeTypes = { elk: ElkOrthogonalEdge };
type PathFlowEdge = Edge<RoutedEdgeData>;
const ALL_PATH_RELATIONS: Relation[] = ["calls", "references", "imports", "implements", "inherits"];

export function PathView({ client, recipe, audit, impact, onRecipe, onNode, onEdge }: Props) {
  const spacePan = useSpacePan();
  const [from, setFrom] = useState(recipe.from ?? "");
  const [to, setTo] = useState(recipe.to ?? "");
  const [selectedPath, setSelectedPath] = useState(0);
  const [callsOnly, setCallsOnly] = useState(true);
  const params = useMemo(() => recipe.from && recipe.to ? {
    from: recipe.from,
    to: recipe.to,
    depth: recipe.pathDepth,
    limit: 50,
    relations: callsOnly ? (["calls"] as Relation[]) : ALL_PATH_RELATIONS,
  } : null, [recipe.from, recipe.to, recipe.pathDepth, callsOnly]);
  const query = useData(
    () => params ? client.path(params) : Promise.resolve(null),
    [client, params],
  );
  const data = query.data;
  useEffect(() => setSelectedPath(0), [data]);

  const graph = useMemo<ElkNode | null>(() => {
    if (!data?.reachable) return null;
    return {
      id: "root",
      children: data.nodes.map((node) => ({ id: node.id, width: 240, height: 92 })),
      edges: data.edges.map((edge, index) => ({ id: `e${index}`, sources: [edge.src], targets: [edge.dst] })),
    };
  }, [data]);
  const options = useMemo(() => ({
    "elk.algorithm": "elk.layered",
    "elk.direction": "RIGHT",
    "elk.spacing.nodeNode": "30",
    "elk.layered.spacing.nodeNodeBetweenLayers": "78",
    ...ORTHOGONAL_ROUTING_OPTIONS,
  }), []);
  const layout = useElkLayout(graph, options);
  const activePath = data?.paths[selectedPath] ?? [];
  const activeNodes = new Set(activePath);
  const activeStepMap = new Map<string, number>();
  activePath.slice(0, -1).forEach((id, index) => {
    activeStepMap.set(`${id}->${activePath[index + 1]}`, index + 1);
  });

  const baseNodes = useMemo<PathNode[]>(() => {
    if (!data) return [];
    return data.nodes.flatMap((node) => {
      const position = layout.positions[node.id];
      if (!position) return [];
      const depth = impactDepth(impact, node.id, node.file, node.file);
      const flagged = auditFlag(audit, node.id, node.file, node.file);
      const role = node.id === data.from ? "in" : node.id === data.to ? "out" : "mid";
      return [{
        id: node.id,
        type: "pathCard" as const,
        position: { x: position.x, y: position.y },
        width: position.width,
        height: position.height,
        data: {
          graphNode: node,
          role,
          active: activeNodes.has(node.id),
          impactDepth: depth,
          auditFlag: flagged,
        },
      }];
    });
  }, [data, layout.positions, selectedPath, audit, impact]);

  const baseEdges = useMemo<PathFlowEdge[]>(() => {
    if (!data) return [];
    return data.edges.map((edge, index) => {
      const id = `e${index}`;
      const route = layout.edges[id];
      const step = activeStepMap.get(`${edge.src}->${edge.dst}`);
      const active = step !== undefined;
      const strokeWidth = active ? 2.6 : 1.4;
      const color = active ? "var(--sem-struct)" : "var(--edge-default)";
      const label = step !== undefined
        ? `[${step}] :${edge.line}`
        : `${edge.relation} :${edge.line}`;
      return {
        id,
        type: "elk",
        source: edge.src,
        target: edge.dst,
        data: { ...edge, ...(route ? { route } : {}), curved: true },
        label,
        className: active ? "is-flowing" : "",
        style: { stroke: color, strokeWidth },
      };
    });
  }, [data, selectedPath, layout.edges]);

  const spotlight = useMemo(() => {
    if (!data) return null;
    return buildOverlaySpotlight(
      audit,
      impact,
      data.nodes.map((node) => ({
        nodeId: node.id,
        matchId: node.id,
        file: node.file,
        path: node.file,
      })),
    );
  }, [data, audit, impact]);

  const interaction = useInteractiveGraph(baseNodes, baseEdges, spotlight);

  const inspectNode = (node: GraphNode) => onNode({
    ...node,
    file: node.file,
    ...(node.signature ? { signature: node.signature } : {}),
  });

  const swapEndpoints = () => {
    const nextFrom = to.trim();
    const nextTo = from.trim();
    setFrom(nextFrom);
    setTo(nextTo);
    if (nextFrom && nextTo) {
      onRecipe({ ...recipe, view: "path", from: nextFrom, to: nextTo });
    }
  };

  return (
    <div className="path-view">
      <form className="path-form" onSubmit={(event) => {
        event.preventDefault();
        if (from.trim() && to.trim()) onRecipe({ ...recipe, view: "path", from: from.trim(), to: to.trim() });
      }}>
        <EndpointInput label="起点 A" value={from} client={client} onChange={setFrom} />
        <button type="button" className="path-swap" title="对调起点与终点" onClick={swapEndpoints}>⇄</button>
        <EndpointInput label="终点 B" value={to} client={client} onChange={setTo} />
        <label className="path-depth tabular">深度 {recipe.pathDepth}<input type="range" min="1" max="4" value={recipe.pathDepth} onChange={(event) => onRecipe({ ...recipe, pathDepth: Number(event.target.value) })} /></label>
        <button type="button" className={`type-lens-toggle ${!callsOnly ? "active" : ""}`} onClick={() => setCallsOnly((v) => !v)}>
          {callsOnly ? "仅 calls" : "全部关系"}
        </button>
        <button className="primary-button" disabled={!from.trim() || !to.trim()}>追踪路径</button>
      </form>
      {query.error && <div className="path-error">{query.error}。请从对应输入框的候选中选择完整节点 ID。</div>}
      {!params && <div className="view-message">选择起点与终点；候选列表会区分同名符号的文件和行号。</div>}
      {params && query.loading && <div className="view-message"><span className="spinner" />正在执行有界 BFS…</div>}
      {data && !data.reachable && <div className="unreachable"><strong>终点不可达</strong><span>当前关系与 {recipe.pathDepth} 跳预算内没有 A → B 的简单路径；这不是查询错误。</span></div>}
      {data?.reachable && (
        <>
          <div className="path-results-bar">
            <span className="tabular">{data.paths.length} 条路径 · 最短优先</span>
            <span className="direction-colors">出=橙 · 入=青</span>
            <button className="layout-reset" disabled={!interaction.canReset} onClick={interaction.resetLayout}>重置布局</button>
            <div className="path-selector">
              {data.paths.map((path, index) => (
                <button key={`${index}-${path.join(">")}`} className={index === selectedPath ? "selected" : ""} onClick={() => setSelectedPath(index)}>
                  {index + 1}. {path.map((id) => id.split("::").pop()).join(" → ")} <small className="tabular">{path.length - 1} 跳</small>
                </button>
              ))}
            </div>
            {data.truncated && <span className="warning">预算已截断</span>}
          </div>
          <div className="path-canvas-wrap">
            {layout.loading ? <div className="view-message"><span className="spinner" />正在布局路径…</div> : layout.error ? <div className="view-message error">{layout.error}</div> : (
              <ReactFlow
                className={spacePan ? SPACE_PAN_CLASS : undefined}
                nodes={interaction.nodes}
                edges={interaction.edges}
                nodeTypes={nodeTypes}
                edgeTypes={edgeTypes}
                onNodesChange={interaction.onNodesChange}
                elevateEdgesOnSelect
                fitView
                fitViewOptions={{ padding: 0.14, minZoom: 0.15, maxZoom: 1 }}
                minZoom={0.1}
                maxZoom={1.8}
                nodesDraggable={!spacePan}
                nodesConnectable={false}
                onPaneClick={interaction.clearSelection}
                onNodeClick={(_, node) => {
                  interaction.selectNode(node.id);
                  inspectNode(node.data.graphNode);
                }}
                onNodeMouseEnter={(_, node) => interaction.hoverNode(node.id)}
                onNodeMouseLeave={() => interaction.hoverNode(null)}
                onEdgeMouseEnter={(_, edge) => interaction.hoverEdge(edge.id)}
                onEdgeMouseLeave={() => interaction.hoverEdge(null)}
                onEdgeClick={(_, edge) => {
                  interaction.selectEdge(edge.id);
                  const link = edge.data as PathEdge | undefined;
                  if (link) onEdge(`路径边 · ${link.src} → ${link.dst}`, [link]);
                }}
              >
                <Background gap={24} size={1} color="var(--grid-dot)" />
                <Controls showInteractive={false} />
              </ReactFlow>
            )}
          </div>
        </>
      )}
    </div>
  );
}