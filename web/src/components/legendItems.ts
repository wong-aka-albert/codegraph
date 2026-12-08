/**
 * 三个画布的只读图例文案。
 *
 * 约定：`LegendItem.label` 只写语义，**不要**在开头重复拼 swatch 已经渲染的图形/符号
 * （`◆`、`△`、`↺`、`↗`…），否则界面上会出现 `◆ ◆ 字段组合` 这样的双图标。
 */

import type { LegendItem } from "./CanvasLegend";

/** 分层架构：方向、线型、选中/环回配色。 */
export const ARCH_LEGEND_ITEMS: readonly LegendItem[] = [
  { swatch: "text", symbol: "→", label: "指向 = 被依赖方（A → B 即 A 依赖 B）" },
  { swatch: "solid", label: "实线 = 源码直连" },
  { swatch: "dashed", label: "虚线 = 跨边界（接口 / 表 / 事件）" },
  { swatch: "solid", color: "var(--sem-fn)", label: "橙色 = 选中出边" },
  { swatch: "solid", color: "var(--sem-trait)", label: "青色 = 选中入边" },
  // 循环依赖在画布上是红色边框/红线，用红色实线色条而不是 ↺ 符号。
  { swatch: "solid", color: "var(--sem-risk)", label: "红色 = 循环依赖" },
];

/** 执行流：解析置信度与三类停展标记。 */
export const FLOW_LEGEND_ITEMS: readonly LegendItem[] = [
  { swatch: "solid", label: "实线 = 源码直连" },
  { swatch: "dashed", label: "虚线 = 跨文件解析" },
  { swatch: "cycle", color: "var(--sem-risk)", label: "递归 / 环回" },
  { swatch: "text", symbol: "↗", color: "var(--sem-fn)", label: "已在前面步骤展开" },
  { swatch: "diamond", color: "var(--text-muted)", label: "公共工具停展" },
];

/** 领域模型：四种结构关系。 */
export const DOMAIN_LEGEND_ITEMS: readonly LegendItem[] = [
  { swatch: "diamond", color: "var(--sem-struct)", label: "字段组合" },
  { swatch: "hollow", color: "var(--sem-trait)", label: "接口实现" },
  { swatch: "hollow", color: "var(--sem-mod)", label: "类型继承" },
  { swatch: "text", symbol: "⋯", color: "var(--text-muted)", label: "签名引用" },
];
/** 业务域聚类：节点含义、边粗细分、内聚条与「可能放错」角标。 */
export const CLUSTER_LEGEND_ITEMS: readonly LegendItem[] = [
  { swatch: "text", symbol: "▭", label: "节点 = 一个业务域（文件多的排前面）" },
  { swatch: "solid", label: "实线 = 跨域依赖，越粗引用越多" },
  { swatch: "text", symbol: "▬", color: "var(--sem-fn)", label: "内聚 = 域内部权重占比" },
  { swatch: "text", symbol: "⚠", color: "var(--sem-risk)", label: "可能放错目录的文件数" },
];

/** 逻辑反射：三种四态线型。 */
export const REFLEX_LEGEND_ITEMS: readonly LegendItem[] = [
  { swatch: "solid", color: "var(--sem-trait)", label: "青色 = 一致（规则允许的依赖）" },
  { swatch: "solid", color: "var(--sem-risk)", label: "红色 = 违规越界（带 file:line 证据）" },
  { swatch: "dashed", color: "var(--sem-external)", label: "虚线 = 缺失（规则允许但代码里没有）" },
];

/** 依赖矩阵：编号口径、环块、颜色与下钻手势。 */
export const DSM_LEGEND_ITEMS: readonly LegendItem[] = [
  { swatch: "text", symbol: "↕", label: "编号 = 拓扑序：被依赖的在前，同环成员连号" },
  { swatch: "text", symbol: "▣", color: "var(--sem-risk)", label: "对角红框 = 循环依赖（互相依赖；Rust 纯 mod 声明不算）" },
  { swatch: "solid", label: "色块深浅 = 该格引用条数" },
  { swatch: "text", symbol: "↘", label: "双击行头 = 下钻目录 / 分组" },
];
