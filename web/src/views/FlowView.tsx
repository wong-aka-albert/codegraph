import { useMemo } from "react";
import { flowParams } from "../api/params";
import type { DataClient, EntryFlowView, PathEdge } from "../api/types";
import type { InspectorNode } from "../components/ui";
import { shortPath } from "../components/ui";
import { CanvasLegend } from "../components/CanvasLegend";
import { useData } from "../hooks/useData";
import type { ViewRecipe } from "../state/recipe";
import { FlowTimeline } from "./FlowTimeline";
import { FlowToolbar } from "./FlowToolbar";
import { FlowTopology } from "./FlowTopology";
import { entryKindLabel } from "./flowShared";

interface Props {
  client: DataClient;
  recipe: ViewRecipe;
  onRecipe(recipe: ViewRecipe): void;
  onNode(node: InspectorNode): void;
  onEdge(title: string, links: PathEdge[]): void;
}

const ENTRY_GROUPS: Array<EntryFlowView["candidates"][number]["entry_kind"]> = [
  "binary_main",
  "handler_pattern",
  "public_api_root",
];

export function FlowView({ client, recipe, onRecipe, onNode, onEdge }: Props) {
  const params = useMemo(() => flowParams(recipe), [recipe]);
  const query = useData(() => client.flow(params), [client, params]);
  const data = query.data;

  if (!recipe.focus) {
    return (
      <div className="hub-picker entry-picker">
        <div className="hub-intro">
          <span className="eyebrow">ENTRY FLOW · C4 DYNAMIC</span>
          <h2>从业务入口展开有序执行流</h2>
          <p>入口按确定性源码模式发现；也可以通过 Ctrl+K 搜索任意函数或方法作为起点。</p>
        </div>
        {query.loading && <div className="view-message"><span className="spinner" />正在发现业务入口…</div>}
        {query.error && <div className="view-message error">入口发现失败：{query.error}</div>}
        {data && ENTRY_GROUPS.map((kind) => {
          const candidates = data.candidates.filter((entry) => entry.entry_kind === kind);
          if (candidates.length === 0) return null;
          return (
            <section className="entry-group" key={kind}>
              <h3>{entryKindLabel(kind)}<span className="tabular">{candidates.length}</span></h3>
              <div className="hub-grid">
                {candidates.map((entry, index) => (
                  <button key={entry.id} className="sem-fn" onClick={() => onRecipe({ ...recipe, view: "flow", focus: entry.id })}>
                    <span className="hub-rank tabular">{String(index + 1).padStart(2, "0")}</span>
                    <span className="kind-icon">ƒ</span>
                    <strong title={entry.label}>{entry.label}</strong>
                    <small title={`${entry.file}:${entry.line}`}>{shortPath(entry.file, 34)}:{entry.line}</small>
                    <span className="degree-pill tabular">↑{entry.out_degree} · {entry.reachable_groups} 组</span>
                  </button>
                ))}
              </div>
            </section>
          );
        })}
        {data && data.candidates.length === 0 && <div className="empty-state">没有发现带生产调用的入口；请用搜索指定任意函数。</div>}
      </div>
    );
  }

  if (query.error) return <div className="view-message error">执行流查询失败：{query.error}</div>;
  if (!data || query.loading) return <div className="view-message"><span className="spinner" />正在按调用行恢复执行顺序…</div>;
  if (!data.entry) return <div className="view-message error">入口不是可执行的函数或方法，请重新选择。</div>;

  return (
    <div className="entry-flow-view">
      <FlowToolbar
        entry={data.entry}
        nodeCount={data.nodes.length}
        stepCount={data.steps.length}
        laneCount={data.lanes.length}
        truncated={data.truncated}
        truncateReason={data.truncate_reason}
        recipe={recipe}
        onRecipe={onRecipe}
      />
      <div className="entry-flow-content">
        <CanvasLegend
          title="调用图例"
          items={[
            { swatch: "solid", label: "实线 = 源码直连" },
            { swatch: "dashed", label: "虚线 = 跨文件解析" },
            { swatch: "cycle", color: "var(--sem-risk)", label: "↺ = 递归 / 环回" },
            { swatch: "text", symbol: "↗", color: "var(--sem-fn)", label: "↗ = 已在前面步骤展开" },
            { swatch: "diamond", color: "var(--text-muted)", label: "◆ = 公共工具停展" },
          ]}
        />
        {recipe.flowMode === "timeline"
          ? <FlowTimeline data={data} onEdge={onEdge} />
          : <FlowTopology data={data} onNode={onNode} onEdge={onEdge} />}
      </div>
    </div>
  );
}