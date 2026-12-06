import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { AuditOverlay, DataClient, DsmCell, ImpactOverlay, PathEdge, ViewFilters } from "../api/types";
import { useData } from "../hooks/useData";
import { auditFlag, impactClass, impactDepth } from "./overlayStyle";
import { visibleRange } from "./dsmVirtual";

const CELL = 28;
const ROW_HEADER = 220;
const COL_HEADER = 38;

interface Props {
  client: DataClient;
  filters: ViewFilters;
  audit: AuditOverlay | null;
  impact: ImpactOverlay | null;
  onEdge(title: string, links: PathEdge[]): void;
  onOpenInArch(paths: string[]): void;
}

function cellLevelClass(cell: DsmCell | undefined): string {
  if (!cell) return "";
  if (cell.is_cycle || cell.in_upper_triangle) {
    return cell.count >= 10 ? "occupied occ-cycle-hi" : "occupied occ-cycle";
  }
  if (cell.count >= 16) return "occupied occ-3";
  if (cell.count >= 4) return "occupied occ-2";
  return "occupied occ-1";
}

export function DsmView({ client, filters, audit, impact, onEdge, onOpenInArch }: Props) {
  const [granularity, setGranularity] = useState<"group" | "file">("group");
  const [limit, setLimit] = useState(50);
  const params = useMemo(() => ({ ...filters, granularity, limit }), [filters, granularity, limit]);
  const query = useData(() => client.dsm(params), [client, params]);
  const [scroll, setScroll] = useState({ top: 0, left: 0 });
  const [viewport, setViewport] = useState({ width: 800, height: 600 });
  const [hover, setHover] = useState<{ row: number; col: number } | null>(null);
  const [selectedCell, setSelectedCell] = useState<{ row: number; col: number } | null>(null);
  const [cycleIndex, setCycleIndex] = useState(0);
  const scrollRef = useRef<HTMLDivElement>(null);
  const data = query.data;
  const cells = useMemo(() => {
    const map = new Map<string, DsmCell>();
    for (const cell of data?.cells ?? []) map.set(`${cell.row}:${cell.column}`, cell);
    return map;
  }, [data]);

  useEffect(() => {
    const element = scrollRef.current;
    if (!element) return;
    const resize = () => setViewport({ width: element.clientWidth, height: element.clientHeight });
    resize();
    const observer = new ResizeObserver(resize);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const count = data?.items.length ?? 0;

  const jumpNextCycle = useCallback(() => {
    const blocks = data?.cycle_blocks ?? [];
    const block = blocks[cycleIndex % Math.max(1, blocks.length)];
    if (!block || !scrollRef.current) return;
    scrollRef.current.scrollTo({
      top: Math.max(0, COL_HEADER + block.start * CELL - CELL),
      left: Math.max(0, ROW_HEADER + block.start * CELL - CELL),
      behavior: "smooth",
    });
    setCycleIndex((index) => (index + 1) % blocks.length);
  }, [data?.cycle_blocks, cycleIndex]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "F2" && (data?.cycle_blocks.length ?? 0) > 0) {
        event.preventDefault();
        jumpNextCycle();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [jumpNextCycle, data?.cycle_blocks.length]);

  const rows = visibleRange(scroll.top, viewport.height, CELL, count, COL_HEADER);
  const columns = visibleRange(scroll.left, viewport.width, CELL, count, ROW_HEADER);
  const rowIndices = Array.from({ length: rows.end - rows.start }, (_, index) => rows.start + index);
  const columnIndices = Array.from({ length: columns.end - columns.start }, (_, index) => columns.start + index);
  const axisDepth = (row: number) => {
    const axis = data?.items[row];
    return axis ? impactDepth(impact, axis.id, axis.kind === "file" ? axis.path : null, axis.path) : null;
  };
  const axisFlag = (row: number) => {
    const axis = data?.items[row];
    return axis ? auditFlag(audit, axis.id, axis.kind === "file" ? axis.path : null, axis.path) : false;
  };
  const selectedRowItem = selectedCell ? data?.items[selectedCell.row] : undefined;
  const selectedColItem = selectedCell ? data?.items[selectedCell.col] : undefined;

  return (
    <div className="dsm-view">
      <div className="dsm-toolbar">
        <strong>依赖矩阵</strong>
        <span className="tabular">{count} × {count} · {data?.cells.length ?? 0} 非空</span>
        <label>粒度 <select value={granularity} onChange={(event) => {
          setGranularity(event.target.value as "group" | "file");
          setScroll({ top: 0, left: 0 });
          setSelectedCell(null);
        }}><option value="group">分组</option><option value="file">文件</option></select></label>
        <label>上限 <select value={limit} onChange={(event) => setLimit(Number(event.target.value))}>
          {[25, 50, 100, 200].map((value) => <option key={value} value={value}>{value}</option>)}
        </select></label>
        <button className="next-cycle" disabled={!data?.cycle_blocks.length} onClick={jumpNextCycle}>
          下一循环 <kbd>F2</kbd> {data?.cycle_blocks.length ? `(${cycleIndex % data.cycle_blocks.length + 1}/${data.cycle_blocks.length})` : ""}
        </button>
        {selectedRowItem && selectedColItem && (
          <button
            className="dsm-drill"
            onClick={() => onOpenInArch([selectedRowItem.path, selectedColItem.path])}
          >在分层图中展开此耦合 ↗</button>
        )}
        <span className="dsm-legend tabular">行 依赖 列 · 渲染 {rowIndices.length * columnIndices.length} 格</span>
      </div>
      {query.error && <div className="view-message error">{query.error}</div>}
      {query.loading && !data && <div className="view-message"><span className="spinner" />正在计算 SCC 块与稀疏矩阵…</div>}
      {data && (
        <div
          className="dsm-scroll"
          ref={scrollRef}
          onScroll={(event) => setScroll({ top: event.currentTarget.scrollTop, left: event.currentTarget.scrollLeft })}
        >
          <div className="dsm-space" style={{ width: ROW_HEADER + count * CELL, height: COL_HEADER + count * CELL }}>
            <div className="dsm-corner" style={{ height: COL_HEADER, transform: `translate(${scroll.left}px, ${scroll.top}px)` }}>
              行(依赖方) ↓ / 列 →
            </div>
            {columnIndices.map((col) => {
              const axis = data.items[col]!;
              const depth = axisDepth(col);
              return <div
                key={`col-${axis.id}`}
                className={`dsm-column-header compact ${impactClass(depth)} ${axisFlag(col) ? "audit-flag" : ""} ${hover?.col === col ? "crosshair-dst" : ""}`}
                style={{ height: COL_HEADER, transform: `translate(${ROW_HEADER + col * CELL}px, ${scroll.top}px)` }}
                title={`${col + 1}. ${axis.path}`}
              >
                <span className="tabular">{col + 1}</span>
              </div>;
            })}
            {rowIndices.map((row) => {
              const axis = data.items[row]!;
              const depth = axisDepth(row);
              return <div
                key={`row-${axis.id}`}
                className={`dsm-row-header ${impactClass(depth)} ${axisFlag(row) ? "audit-flag" : ""} ${hover?.row === row ? "crosshair-src" : ""}`}
                style={{ transform: `translate(${scroll.left}px, ${COL_HEADER + row * CELL}px)` }}
                title={`${row + 1}. ${axis.path} · ${axis.file_count} 文件 · ${axis.symbol_count} 符号`}
              >
                <i className="dsm-seq tabular">{row + 1}</i>
                <strong>{axis.label}</strong>
                {axis.is_cycle && <span>环</span>}
              </div>;
            })}
            {rowIndices.flatMap((row) => columnIndices.map((col) => {
              const cell = cells.get(`${row}:${col}`);
              const isDiag = row === col;
              const diagonal = data.items[row]?.scc_id !== null
                && data.items[row]?.scc_id !== undefined
                && data.items[row]?.scc_id === data.items[col]?.scc_id;
              const isMirror = Boolean(hover && hover.row !== hover.col && hover.row === col && hover.col === row);
              const isSelected = Boolean(selectedCell && selectedCell.row === row && selectedCell.col === col);
              const depth = [axisDepth(row), axisDepth(col)].filter((value): value is number => value !== null).sort()[0] ?? null;
              return <button
                key={`${row}:${col}`}
                className={`dsm-cell tabular ${isDiag ? "diag" : ""} ${cellLevelClass(cell)} ${cell?.is_cycle ? "feedback" : ""} ${cell?.in_upper_triangle ? "upper" : ""} ${diagonal ? "scc-block" : ""} ${hover?.row === row || hover?.col === col ? "crosshair" : ""} ${isMirror ? "mirror-cell" : ""} ${isSelected ? "selected-cell" : ""} ${impactClass(depth)}`}
                style={{ transform: `translate(${ROW_HEADER + col * CELL}px, ${COL_HEADER + row * CELL}px)` }}
                title={cell ? `${data.items[row]?.path} → ${data.items[col]?.path} · ${cell.count} 条` : `${data.items[row]?.path} → ${data.items[col]?.path} · 0`}
                onMouseEnter={() => setHover({ row, col })}
                onMouseLeave={() => setHover(null)}
                onClick={() => {
                  if (cell) {
                    setSelectedCell({ row, col });
                    onEdge(`DSM · ${data.items[row]?.path} → ${data.items[col]?.path}`, cell.sample_callsites);
                  }
                }}
              >{isDiag ? "·" : cell ? (cell.count > 99 ? "99+" : cell.count) : ""}</button>;
            }))}
          </div>
        </div>
      )}
    </div>
  );
}