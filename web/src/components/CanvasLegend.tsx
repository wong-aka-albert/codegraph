/**
 * 画布只读图例：把原先混排在工具栏里的方向/线型说明收进一个可折叠角标。
 *
 * 约束:
 * - 纯展示：列表项用 `<li>`，**没有**可点按的假按钮；
 * - 默认收起，只占一个紧凑切换按钮，避免遮挡右上角的画布内容；
 * - 由各视图自己的 `position: relative` 画布容器承载（避开左下角缩放条与右下角 attribution）。
 */

import { useState } from "react";

export interface LegendItem {
  swatch: "solid" | "dashed" | "cycle" | "diamond" | "hollow" | "text";
  color?: string;
  symbol?: string;
  label: string;
}

interface Props {
  items: readonly LegendItem[];
  defaultOpen?: boolean;
  title?: string;
}

export function CanvasLegend({ items, defaultOpen = false, title = "图例" }: Props) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <div className="canvas-legend">
      <button
        type="button"
        className={`canvas-legend-toggle${open ? " open" : ""}`}
        aria-expanded={open}
        title={title}
        onClick={() => setOpen((value) => !value)}
      >? 图例</button>
      {open && (
        <ul className="canvas-legend-list" role="note" aria-label={title}>
          {items.map((item) => (
            <li key={`${item.swatch}:${item.label}`}>
              <span
                className={`legend-swatch ${item.swatch}`}
                aria-hidden="true"
                {...(item.color ? { style: { color: item.color } } : {})}
              >{item.swatch === "text" || item.swatch === "cycle" || item.swatch === "diamond" || item.swatch === "hollow"
                ? (item.symbol ?? defaultSymbol(item.swatch))
                : ""}</span>
              <span className="legend-label">{item.label}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function defaultSymbol(swatch: LegendItem["swatch"]): string {
  switch (swatch) {
    case "cycle": return "↺";
    case "diamond": return "◆";
    case "hollow": return "△";
    case "text": return "·";
    default: return "";
  }
}