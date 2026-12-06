import { useMemo, useState } from "react";
import type { EntryFlowView, FlowStep, PathEdge } from "../api/types";
import type { InspectorNode } from "../components/ui";
import { shortPath } from "../components/ui";
import {
  firstExpansionSteps,
  flowStepLink,
  inspectorFromFlow,
  SEQUENCE_LANE_WIDTH,
  SEQUENCE_ROW_HEIGHT,
  SEQUENCE_SELF_LOOP_HEIGHT,
  sequenceLaneX,
  sequenceRowY,
  sequenceSelfSourceY,
  sequenceWidth,
} from "./flowShared";

interface Props {
  data: EntryFlowView;
  onNode(node: InspectorNode): void;
  onEdge(title: string, links: PathEdge[]): void;
}

function stepBadge(step: FlowStep, first: ReadonlyMap<string, number>, utility: boolean): string | null {
  if (step.edge_kind === "back_edge") return "↺ 递归/环回";
  if (step.edge_kind === "revisit") return `↗ 已于 #${first.get(step.dst) ?? "?"} 展开`;
  return utility ? "◆ 工具停展" : null;
}

function stepSummary(step: FlowStep, target: string, badge: string | null): string {
  const base = `#${step.step_index} · ${step.call_order}  ${target}()  :${step.line}`;
  return badge ? `${base}  ${badge}` : base;
}

function compactText(text: string, limit: number): string {
  return text.length > limit ? `${text.slice(0, limit - 1)}…` : text;
}

export function FlowTimeline({ data, onNode, onEdge }: Props) {
  const [active, setActive] = useState<number | null>(null);
  const laneIndices = useMemo(() => new Map(data.lanes.map((lane, index) => [lane.id, index])), [data.lanes]);
  const nodes = useMemo(() => new Map(data.nodes.map((node) => [node.id, node])), [data.nodes]);
  const first = useMemo(() => firstExpansionSteps(data.steps), [data.steps]);
  const width = sequenceWidth(data.lanes.length);
  const height = Math.max(90, data.steps.length * SEQUENCE_ROW_HEIGHT + 42);
  const activeStep = active === null ? null : data.steps[active - 1];

  return (
    <div className="sequence-scroll">
      <div className="sequence-inner" style={{ width }}>
        <div className="sequence-lane-headers">
          {data.lanes.map((lane, index) => {
            const laneNodes = data.nodes.filter((node) => node.lane_id === lane.id);
            return (
              <section
                key={lane.id}
                className={activeStep && (activeStep.src_lane === lane.id || activeStep.dst_lane === lane.id) ? "active" : ""}
                style={{ left: sequenceLaneX(index) - SEQUENCE_LANE_WIDTH / 2, width: SEQUENCE_LANE_WIDTH }}
              >
                <div><strong title={lane.path}>{lane.label}</strong><span className="tabular">{lane.step_count} 步</span></div>
                <small title={lane.path}>{shortPath(lane.path, 34)} · {lane.file_count} 文件</small>
                <div className="sequence-node-links">
                  {laneNodes.slice(0, 2).map((node) => (
                    <button key={node.id} title={`${node.file}:${node.line}`} onClick={() => onNode(inspectorFromFlow(node))}>{node.label}</button>
                  ))}
                  {laneNodes.length > 2 && <span>+{laneNodes.length - 2}</span>}
                </div>
              </section>
            );
          })}
        </div>
        <svg
          className="sequence-svg"
          width={width}
          height={height}
          viewBox={`0 0 ${width} ${height}`}
          role="img"
          aria-label="业务入口调用时序"
        >
          {data.lanes.map((lane, index) => {
            const x = sequenceLaneX(index);
            const highlighted = activeStep && (activeStep.src_lane === lane.id || activeStep.dst_lane === lane.id);
            return (
              <g key={lane.id} className={highlighted ? "sequence-lifeline active" : "sequence-lifeline"}>
                <line x1={x} y1={0} x2={x} y2={height} />
                <circle cx={x} cy={0} r={4} />
              </g>
            );
          })}
          {data.steps.map((step, index) => {
            const srcIndex = laneIndices.get(step.src_lane);
            const dstIndex = laneIndices.get(step.dst_lane);
            if (srcIndex === undefined || dstIndex === undefined) return null;
            const x1 = sequenceLaneX(srcIndex);
            const x2 = sequenceLaneX(dstIndex);
            const y = sequenceRowY(index);
            const target = nodes.get(step.dst)?.label ?? step.dst.split("::").at(-1) ?? step.dst;
            const utility = nodes.get(step.dst)?.is_utility === true;
            const sameLane = x1 === x2;
            const direction = x2 >= x1 ? 1 : -1;
            const shaftX = sameLane ? x2 + 10 : x2 - direction * 10;
            const loopY = y + SEQUENCE_SELF_LOOP_HEIGHT;
            const badge = stepBadge(step, first, utility);
            const fullSummary = stepSummary(step, target, badge);
            const sourceName = step.file.split("/").at(-1) || step.file;
            const mainText = compactText(`#${step.step_index} · ${target}() :${step.line}`, sameLane ? 34 : 46);
            const sourceText = badge ? `${sourceName} · ${step.confidence} · ${badge}` : `${sourceName} · ${step.confidence}`;
            const classes = [
              "sequence-step",
              step.cross_lane ? "cross-lane" : "same-lane",
              `edge-${step.edge_kind}`,
              step.confidence === "INFERRED" ? "inferred" : "",
              utility ? "utility" : "",
              active === step.step_index ? "active" : "",
            ].filter(Boolean).join(" ");
            return (
              <g
                key={step.step_index}
                className={classes}
                role="button"
                tabIndex={0}
                aria-label={fullSummary}
                onMouseEnter={() => setActive(step.step_index)}
                onMouseLeave={() => setActive(null)}
                onClick={() => onEdge(`调用 #${step.step_index} · ${step.src} → ${step.dst}`, [flowStepLink(step)])}
                onKeyDown={(event) => {
                  if (event.key === "Enter" || event.key === " ") {
                    event.preventDefault();
                    onEdge(`调用 #${step.step_index} · ${step.src} → ${step.dst}`, [flowStepLink(step)]);
                  }
                }}
              >
                <title>{`${fullSummary}\n${step.file}:${step.line} · ${step.confidence}`}</title>
                <rect className="sequence-hit" x={0} y={y - 26} width={width} height={SEQUENCE_ROW_HEIGHT - 4} />
                <text className="sequence-order tabular" x={4} y={y + 4}>{step.step_index}</text>
                <circle className="sequence-call-origin" cx={x1} cy={y} r={2.5} />
                {sameLane ? (
                  <path className="sequence-call-line" d={`M ${x1},${y} h 40 V ${loopY} H ${shaftX}`} />
                ) : (
                  <line className="sequence-call-line" x1={x1} y1={y} x2={shaftX} y2={y} />
                )}
                <polygon
                  className="sequence-arrow"
                  points={sameLane
                    ? `${x2},${loopY} ${x2 + 10},${loopY - 4.5} ${x2 + 10},${loopY + 4.5}`
                    : `${x2},${y} ${x2 - direction * 10},${y - 4.5} ${x2 - direction * 10},${y + 4.5}`}
                />
                <text
                  className="sequence-label"
                  x={sameLane ? x1 + 8 : (x1 + x2) / 2}
                  y={y - 10}
                  textAnchor={sameLane ? "start" : "middle"}
                >{mainText}</text>
                <text
                  className="sequence-source"
                  x={sameLane ? x1 + 8 : (x1 + x2) / 2}
                  y={sameLane ? sequenceSelfSourceY(index) : y + 22}
                  textAnchor={sameLane ? "start" : "middle"}
                >{compactText(sourceText, sameLane ? 36 : 52)}</text>
              </g>
            );
          })}
          {data.steps.length === 0 && (
            <text className="sequence-empty" x={width / 2} y={48} textAnchor="middle">当前入口在过滤条件下没有可展开的调用。</text>
          )}
        </svg>
      </div>
    </div>
  );
}
