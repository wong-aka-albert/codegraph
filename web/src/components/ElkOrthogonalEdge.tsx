import {
  BaseEdge,
  EdgeLabelRenderer,
  getBezierPath,
  getSmoothStepPath,
  type Edge,
  type EdgeProps,
} from "@xyflow/react";
import type { LayoutEdgeRoute, LayoutPoint } from "../layout/types";
import {
  arrowHeadPath,
  diamondBack,
  diamondHeadPath,
  makeArrowHead,
  shrinkLastSegment,
  splitArrowEnd,
  targetDirection,
} from "./arrowGeometry";

export interface RoutedEdgeData extends Record<string, unknown> {
  route?: LayoutEdgeRoute;
  /** 节点拖动期间使用动态路由，而非旧 ELK 走廊。 */
  dynamic?: boolean;
  /** 焦点蝴蝶流等横向路径视图采用三次贝塞尔曲线。 */
  curved?: boolean;
  /** 领域语义端点；默认仍是普通实心三角。 */
  arrow?: "filled" | "hollow" | "diamond";
  /**
   * 边标签的语义 class。
   *
   * 标签通过 EdgeLabelRenderer 渲染在独立的 label 层，不在 edge 元素内部——
   * 所以 `.data-edge-writes_table .elk-edge-label` 这类祖先选择器永远匹配不到；
   * 语义色必须由标签自己携带。
   */
  labelClass?: string;
}

function withoutDuplicates(points: LayoutPoint[]): LayoutPoint[] {
  return points.filter((point, index) => index === 0 || point.x !== points[index - 1]!.x || point.y !== points[index - 1]!.y);
}

export function roundedOrthogonalPath(input: LayoutPoint[], radius = 8): string {
  const points = withoutDuplicates(input);
  const first = points[0];
  const last = points.at(-1);
  if (!first || !last) return "";
  let path = `M ${first.x},${first.y}`;
  for (let index = 1; index < points.length - 1; index += 1) {
    const previous = points[index - 1]!;
    const corner = points[index]!;
    const next = points[index + 1]!;
    const incoming = Math.hypot(previous.x - corner.x, previous.y - corner.y);
    const outgoing = Math.hypot(next.x - corner.x, next.y - corner.y);
    if (incoming === 0 || outgoing === 0) continue;
    const offset = Math.min(radius, incoming / 2, outgoing / 2);
    const before = {
      x: corner.x + (previous.x - corner.x) / incoming * offset,
      y: corner.y + (previous.y - corner.y) / incoming * offset,
    };
    const after = {
      x: corner.x + (next.x - corner.x) / outgoing * offset,
      y: corner.y + (next.y - corner.y) / outgoing * offset,
    };
    path += ` L ${before.x},${before.y} Q ${corner.x},${corner.y} ${after.x},${after.y}`;
  }
  return `${path} L ${last.x},${last.y}`;
}

export function ElkOrthogonalEdge(props: EdgeProps<Edge<RoutedEdgeData>>) {
  const { data, style, label, selected } = props;
  const curved = data?.curved === true;
  const arrow = data?.arrow ?? "filled";
  const route = !curved && data?.route && !data.dynamic ? data.route : undefined;
  const strokeWidth = typeof style?.strokeWidth === "number" ? style.strokeWidth : 1.4;
  const opacity = typeof style?.opacity === "number" ? style.opacity : 1;
  const color = typeof style?.stroke === "string" ? style.stroke : "#64748b";
  const routedArrow = route ? splitArrowEnd(route.points, strokeWidth) : null;
  if (routedArrow && arrow === "diamond") {
    routedArrow.shaft[routedArrow.shaft.length - 1] = diamondBack(routedArrow.head);
  }
  const dynamicArrow = route ? null : makeArrowHead(
    { x: props.targetX, y: props.targetY },
    targetDirection(props.targetPosition),
    strokeWidth,
  );
  const dynamicEnd = dynamicArrow
    ? arrow === "diamond" ? diamondBack(dynamicArrow) : dynamicArrow.base
    : null;
  const head = routedArrow?.head ?? dynamicArrow;
  const fallback = route
    ? null
    : curved
      ? getBezierPath({
        sourceX: props.sourceX,
        sourceY: props.sourceY,
        sourcePosition: props.sourcePosition,
        targetX: dynamicEnd?.x ?? props.targetX,
        targetY: dynamicEnd?.y ?? props.targetY,
        targetPosition: props.targetPosition,
      })
      : getSmoothStepPath({
        sourceX: props.sourceX,
        sourceY: props.sourceY,
        sourcePosition: props.sourcePosition,
        targetX: dynamicEnd?.x ?? props.targetX,
        targetY: dynamicEnd?.y ?? props.targetY,
        targetPosition: props.targetPosition,
        borderRadius: 8,
      });
  const path = route
    ? roundedOrthogonalPath(routedArrow?.shaft ?? shrinkLastSegment(route.points))
    : fallback?.[0] ?? "";
  const labelPos = route?.labelPos ?? { x: fallback?.[1] ?? 0, y: fallback?.[2] ?? 0 };
  const showCasing = opacity >= 0.35 && path.length > 0;
  return (
    <>
      {showCasing && (
        <path
          className="elk-edge-casing"
          d={path}
          fill="none"
          stroke="var(--bg-canvas)"
          strokeWidth={strokeWidth + 6}
          strokeLinecap="round"
          strokeLinejoin="round"
          opacity={Math.min(1, opacity + 0.15)}
          pointerEvents="none"
        />
      )}
      <BaseEdge
        id={props.id}
        path={path}
        interactionWidth={14}
        style={{ ...style, strokeLinecap: "butt" }}
        className={`elk-orthogonal-path ${selected ? "selected" : ""}`}
      />
      {head && (
        <path
          className={`elk-arrow-head arrow-${arrow}`}
          d={arrow === "diamond" ? diamondHeadPath(head) : arrowHeadPath(head)}
          fill={arrow === "hollow" ? "var(--bg-card)" : color}
          stroke={arrow === "hollow" ? color : "none"}
          strokeWidth={arrow === "hollow" ? 1.4 : 0}
          opacity={style?.opacity}
          pointerEvents="all"
        />
      )}
      {label !== undefined && label !== "" && (
        <EdgeLabelRenderer>
          <div
            className={`elk-edge-label ${selected ? "selected" : ""} ${data?.labelClass ?? ""}`}
            style={{
              position: "absolute",
              transform: `translate(-50%, -50%) translate(${labelPos.x}px,${labelPos.y}px)`,
              pointerEvents: "all",
            }}
          >{label}</div>
        </EdgeLabelRenderer>
      )}
    </>
  );
}