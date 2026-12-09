import { useMemo } from "react";
import { Background, Controls, Handle, Position, ReactFlow, type Edge, type Node, type NodeProps } from "@xyflow/react";
import type { EntryFlowView, FlowLane, FlowNode, PathEdge } from "../api/types";
import { ElkOrthogonalEdge, type RoutedEdgeData } from "../components/ElkOrthogonalEdge";
import type { InspectorNode } from "../components/ui";
import { kindIcon, shortPath } from "../components/ui";
import { useInteractiveGraph } from "../hooks/useInteractiveGraph";
import { aggregateFlowSteps, BUSINESS_LAYOUT_OPTIONS, flowLayoutGraph, type FlowTopologyEdge } from "../layout/businessGraph";
import { useElkLayout } from "../layout/useElkLayout";
import { flowStepLink, inspectorFromFlow } from "./flowShared";
import { SPACE_PAN_CLASS, useSpacePan } from "./canvasViewport";

type LaneNode = Node<{ lane: FlowLane } & Record<string, unknown>, "flowLane">;
type SymbolNode = Node<{ flow: FlowNode } & Record<string, unknown>, "flowSymbol">;
type GraphNode = Node<Record<string, unknown>>;
type FlowEdge = Edge<RoutedEdgeData>;

function LaneCard({ data }: NodeProps<LaneNode>) {
  return (
    <div className="business-container flow-lane-container">
      <strong>{data.lane.label}</strong>
      <span>{data.lane.file_count} 文件 · {data.lane.step_count} 步</span>
      <small title={data.lane.path}>{shortPath(data.lane.path, 36)}</small>
    </div>
  );
}

function SymbolCard({ data, selected }: NodeProps<SymbolNode>) {
  const node = data.flow;
  return (
    <div className={`symbol-card flow-symbol-card ${node.is_utility ? "utility" : ""} ${selected ? "selected" : ""}`}>
      <Handle type="target" position={Position.Left} />
      <div className="card-kicker"><span>d{node.depth} · {node.kind}</span><span>{node.expanded_children ? "已展开" : "叶子/停展"}</span></div>
      <div className="symbol-title"><span className="kind-icon">{kindIcon(node.kind)}</span><strong>{node.label}</strong></div>
      <div className="card-path" title={`${node.file}:${node.line}`}>{shortPath(node.file, 34)}:{node.line}</div>
      {node.is_utility && <span className="utility-badge">公共工具 · 停展</span>}
      <Handle type="source" position={Position.Right} />
    </div>
  );
}

const nodeTypes = { flowLane: LaneCard, flowSymbol: SymbolCard };
const edgeTypes = { elk: ElkOrthogonalEdge };

interface Props {
  data: EntryFlowView;
  onNode(node: InspectorNode): void;
  onEdge(title: string, links: PathEdge[]): void;
}

export function FlowTopology({ data, onNode, onEdge }: Props) {
  const spacePan = useSpacePan();
  const graph = useMemo(() => flowLayoutGraph(data), [data]);
  const layout = useElkLayout(graph, BUSINESS_LAYOUT_OPTIONS);
  const baseNodes = useMemo<GraphNode[]>(() => {
    const result: GraphNode[] = [];
    for (const lane of data.lanes) {
      const position = layout.positions[lane.id];
      if (!position) continue;
      result.push({
        id: lane.id,
        type: "flowLane",
        position: { x: position.x, y: position.y },
        width: position.width,
        height: position.height,
        zIndex: 0,
        data: { lane },
      });
    }
    for (const flow of data.nodes) {
      const position = layout.positions[flow.id];
      if (!position) continue;
      result.push({
        id: flow.id,
        type: "flowSymbol",
        position: { x: position.x, y: position.y },
        width: position.width,
        height: position.height,
        parentId: flow.lane_id,
        extent: "parent",
        zIndex: 1,
        data: { flow },
      });
    }
    return result;
  }, [data, layout.positions]);
  const baseEdges = useMemo<FlowEdge[]>(() => aggregateFlowSteps(data.steps).map((edge, index) => {
    const id = `e${index}`;
    const route = layout.edges[id];
    const back = edge.steps.some((step) => step.edge_kind === "back_edge");
    const revisit = edge.steps.every((step) => step.edge_kind === "revisit");
    return {
      id,
      type: "elk",
      source: edge.src,
      target: edge.dst,
      data: { ...edge, ...(route ? { route } : {}) },
      label: `[${edge.steps.map((step) => `#${step.step_index}`).join(", ")}]`,
      className: back ? "flow-back-edge" : revisit ? "flow-revisit-edge" : "",
      style: {
        stroke: back ? "var(--sem-risk)" : revisit ? "var(--text-muted)" : "var(--accent)",
        strokeWidth: Math.min(4, 1.4 + edge.steps.length * 0.25),
        strokeDasharray: back ? "7 5" : revisit ? "3 5" : undefined,
      },
    };
  }), [data.steps, layout.edges]);
  const interaction = useInteractiveGraph(baseNodes, baseEdges);

  if (layout.loading) return <div className="view-message"><span className="spinner" />正在计算垂直切片…</div>;
  if (layout.error) return <div className="view-message error">ELK 布局失败：{layout.error}</div>;
  return (
    <div className="flow-view">
      <div className="view-status"><span>{baseNodes.length} 节点（含泳道）</span><span>{baseEdges.length} 聚合调用边</span><button className="layout-reset" disabled={!interaction.canReset} onClick={interaction.resetLayout}>重置布局</button></div>
      <ReactFlow
        className={spacePan ? SPACE_PAN_CLASS : undefined}
        nodes={interaction.nodes}
        edges={interaction.edges}
        nodeTypes={nodeTypes}
        edgeTypes={edgeTypes}
        onNodesChange={interaction.onNodesChange}
        elevateNodesOnSelect={false}
        fitView
        fitViewOptions={{ padding: 0.12, minZoom: 0.12, maxZoom: 1 }}
        minZoom={0.1}
        maxZoom={1.8}
        nodesDraggable={!spacePan}
        nodesConnectable={false}
        onPaneClick={interaction.clearSelection}
        onNodeClick={(_, node) => {
          interaction.selectNode(node.id);
          const flow = (node.data as { flow?: FlowNode }).flow;
          if (flow) onNode(inspectorFromFlow(flow));
        }}
        onNodeMouseEnter={(_, node) => interaction.hoverNode(node.id)}
        onNodeMouseLeave={() => interaction.hoverNode(null)}
        onEdgeMouseEnter={(_, edge) => interaction.hoverEdge(edge.id)}
        onEdgeMouseLeave={() => interaction.hoverEdge(null)}
        onEdgeClick={(_, edge) => {
          interaction.selectEdge(edge.id);
          const routed = edge.data as (FlowTopologyEdge & RoutedEdgeData) | undefined;
          if (routed) onEdge(`调用切片 · ${routed.src} → ${routed.dst}`, routed.steps.map(flowStepLink));
        }}
      >
        <Background gap={24} size={1} color="var(--grid-dot)" />
        <Controls showInteractive={false} />
      </ReactFlow>
    </div>
  );
}
