/**
 * 视图 10:业务域聚类与逻辑反射。
 *
 * 本文件包含:
 * - [`ReflexionView`] —双模式画布（聚类卡片 / 逻辑模块四态卡片）与草案导出;
 * - [`ClusterCard`]/[`ModuleCard`]/[`UnmappedCard`] —三类节点卡片;
 * - [`DraftDialog`] —`codegraph.arch.toml` 草案预览（复制/下载，不写磁盘）。
 *
 * 硬约束:
 * - 事实全部来自 core 投影：聚类走 `GET /api/view/cluster`，四态走
 *   `GET /api/view/reflexion`（Bridge 读工作区根的 `codegraph.arch.toml`）；
 *   前端不补边、不改名、不伪造规则命中;
 * - ELK 只在 Worker 里跑，布局输入由 `layout/reflexionLayout.ts` 纯函数给出;
 * - 零配置仓库直接进聚类模式；`configured: false` 是正常状态，给可操作空态而不是报错;
 * - 参数（分辨率/最小域/隐藏孤立/只返回违规/作用域）全部在左栏 `LeftSidebar`，
 *   工具栏只留模式切换、摘要与一次性动作。
 */

import { useEffect, useMemo, useState, type ReactNode } from "react";
import {
  Background,
  Controls,
  Handle,
  Position,
  ReactFlow,
  type Edge,
  type Node,
  type NodeProps,
} from "@xyflow/react";
import { clusterParams, reflexionParams } from "../api/params";
import type {
  ArchDraft,
  ClusterNode,
  DataClient,
  PathEdge,
  ReflexionModule,
  ReflexionResponse,
} from "../api/types";
import { ElkOrthogonalEdge, type RoutedEdgeData } from "../components/ElkOrthogonalEdge";
import { shortPath, type InspectorNode } from "../components/ui";
import { useInteractiveGraph, layoutSignature } from "../hooks/useInteractiveGraph";
import { useData } from "../hooks/useData";
import { LayoutFitController } from "./dataModelFit";
import {
  CLUSTER_FILE_ROWS,
  REFLEXION_LAYOUT_OPTIONS,
  UNMAPPED_FILE_ROWS,
  clusterLayoutGraph,
  clusterLinks,
  reflexionLayoutGraph,
  reflexionLinks,
  unmappedNodeSize,
  type ReflexionLink,
} from "../layout/reflexionLayout";
import { useElkLayout } from "../layout/useElkLayout";
import { parseArchSpec } from "../state/archSpec";
import type { ViewRecipe } from "../state/recipe";
import { ReflexionToolbar } from "./ReflexionToolbar";
import {
  UNMAPPED_NODE_ID,
  clusterBudgetError,
  clusterEdgeTitle,
  cohesionPercent,
  divergentClass,
  inspectorFromCluster,
  inspectorFromClusterFile,
  inspectorFromReflexionModule,
  inspectorFromUnmapped,
  heterogeneousLabel,
  misplacedLabel,
  moduleNodeId,
  reflexionEdgeTitle,
  reflexionModuleVerdict,
} from "./reflexionShared";

type ClusterCardNode = Node<
  {
    cluster: ClusterNode;
    onFile(file: string): void;
    /** 点「⚠ N 错位」时把明细摊开在右侧检视器。 */
    onInspect(): void;
  } & Record<string, unknown>,
  "clusterCard"
>;
type ModuleCardNode = Node<
  { module: ReflexionModule; divergent: number; convergent: number } & Record<string, unknown>,
  "moduleCard"
>;
type UnmappedCardNode = Node<
  { count: number; files: string[]; onFile(file: string): void } & Record<string, unknown>,
  "unmappedCard"
>;
type GraphNode = Node<Record<string, unknown>>;
type ReflexionFlowEdge = Edge<RoutedEdgeData>;

function ClusterCard({ data, selected }: NodeProps<ClusterCardNode>) {
  const cluster = data.cluster;
  const misplaced = misplacedLabel(cluster);
  const heterogeneous = heterogeneousLabel(cluster);
  return (
    <div className={`reflexion-card cluster-card ${selected ? "selected" : ""}`}>
      <Handle type="target" position={Position.Left} />
      <div className="card-kicker">
        <span>DOMAIN</span>
        <span className="tabular">{cluster.file_count} 文件 · {cluster.symbol_count} 符号</span>
      </div>
      <div className="symbol-title"><strong title={cluster.label}>{cluster.label}</strong></div>
      <div className="reflexion-metrics tabular">
        <span title="内部权重 / (内部 + 跨域) 权重">内聚 {cohesionPercent(cluster)}</span>
        <span title="跨域依赖边数">耦合 {cluster.coupling}</span>
        {misplaced && (
          <button
            type="button"
            className="misplaced-badge nodrag"
            title={`看 ${cluster.misplaced_count} 个错位文件：与这个域的耦合强于自身物理目录`}
            onClick={(event) => {
              event.stopPropagation();
              data.onInspect();
            }}
          >{misplaced}</button>
        )}
        {!misplaced && heterogeneous && (
          <span className="heterogeneous-badge" title="占优物理分组不足 60%，横跨多个 crate；不做错位诊断">
            {heterogeneous}
          </span>
        )}
      </div>
      <div className="cohesion-bar" title={`内聚 ${cohesionPercent(cluster)}`}>
        <span style={{ width: cohesionPercent(cluster) }} />
      </div>
      <div className="card-path" title={`${cluster.dominant_group} · ${Math.round(cluster.dominant_ratio * 100)}%`}>
        {shortPath(cluster.dominant_group, 34)} · {Math.round(cluster.dominant_ratio * 100)}%
      </div>
      <ul className="reflexion-files">
        {cluster.files.slice(0, CLUSTER_FILE_ROWS).map((file) => (
          <li key={file.file}>
            <button
              type="button"
              className="nodrag"
              title={`${file.file} · 域内权重 ${file.weight}`}
              onClick={(event) => {
                event.stopPropagation();
                data.onFile(file.file);
              }}
            >{shortPath(file.file, 30)}</button>
          </li>
        ))}
      </ul>
      <Handle type="source" position={Position.Right} />
    </div>
  );
}

function ModuleCard({ data, selected }: NodeProps<ModuleCardNode>) {
  const module = data.module;
  return (
    <div className={`reflexion-card module-card ${data.divergent > 0 ? "has-violation" : ""} ${selected ? "selected" : ""}`}>
      <Handle type="target" position={Position.Left} />
      <div className="card-kicker">
        <span>MODULE</span>
        <span className="tabular">{module.file_count} 文件 · {module.symbol_count} 符号</span>
      </div>
      <div className="symbol-title"><strong title={module.label}>{module.label}</strong></div>
      <div className="reflexion-metrics tabular">
        <span className="convergent" title="已声明/放行的跨模块依赖">一致 {data.convergent}</span>
        <span className={divergentClass(data.divergent)} title="命中 forbid 或 allowlist 未声明">违规 {data.divergent}</span>
      </div>
      <div className="card-path" title={module.id}>{module.id}</div>
      <Handle type="source" position={Position.Right} />
    </div>
  );
}

function UnmappedCard({ data }: NodeProps<UnmappedCardNode>) {
  return (
    <div className="reflexion-card unmapped-card">
      <div className="card-kicker"><span>UNMAPPED</span><span className="tabular">{data.count} 文件</span></div>
      <strong>未归档文件</strong>
      <div className="card-path">不在任何 [[modules]] 的 include 范围内</div>
      <ul className="reflexion-files">
        {data.files.slice(0, UNMAPPED_FILE_ROWS).map((file) => (
          <li key={file}>
            <button
              type="button"
              className="nodrag"
              title={file}
              onClick={(event) => {
                event.stopPropagation();
                data.onFile(file);
              }}
            >{shortPath(file, 30)}</button>
          </li>
        ))}
      </ul>
    </div>
  );
}

const nodeTypes = {
  clusterCard: ClusterCard,
  moduleCard: ModuleCard,
  unmappedCard: UnmappedCard,
};
const edgeTypes = { elk: ElkOrthogonalEdge };

const LINK_STYLE: Record<ReflexionLink["kind"], { stroke: string; strokeWidth: number; strokeDasharray?: string }> = {
  cluster: { stroke: "var(--sem-fn)", strokeWidth: 1.5 },
  convergent: { stroke: "var(--sem-trait)", strokeWidth: 1.6 },
  divergent: { stroke: "var(--sem-risk)", strokeWidth: 2.4 },
  absent: { stroke: "var(--sem-external)", strokeWidth: 1.2, strokeDasharray: "6 5" },
};

const LINK_LABEL: Partial<Record<ReflexionLink["kind"], string>> = {
  divergent: "违规",
  absent: "缺失",
};

/** 边标题与证据；`absent` 规则没有证据，只给结论。 */
function describeLink(link: ReflexionLink): { title: string; links: PathEdge[] } {
  if (link.kind === "absent") {
    return { title: "缺失规则（代码里没有这条边）", links: [] };
  }
  if (link.kind === "cluster") {
    return { title: clusterEdgeTitle(link.edge), links: link.edge.sample_callsites };
  }
  return { title: reflexionEdgeTitle(link.edge), links: link.edge.sample_callsites };
}

function DraftDialog({ draft, onClose }: { draft: ArchDraft; onClose(): void }) {
  const [copied, setCopied] = useState(false);
  const download = () => {
    const blob = new Blob([draft.content], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = "codegraph.arch.toml";
    anchor.click();
    URL.revokeObjectURL(url);
  };
  return (
    <>
      <div className="draft-scrim" aria-hidden="true" onClick={onClose} />
      <div className="draft-dialog" role="dialog" aria-modal="true" aria-label="codegraph.arch.toml 草案">
        <div className="draft-dialog-head">
          <strong>codegraph.arch.toml 草案</strong>
          <span className="tabular">{draft.modules} 个模块</span>
          <button type="button" onClick={onClose} aria-label="关闭">×</button>
        </div>
        <pre className="draft-dialog-body">{draft.content}</pre>
        <div className="draft-dialog-actions">
          <button
            type="button"
            className="summary-pill"
            onClick={() => {
              const text = draft.content;
              if (navigator.clipboard) {
                void navigator.clipboard.writeText(text).then(() => setCopied(true)).catch(() => setCopied(false));
              }
            }}
          >{copied ? "已复制" : "复制"}</button>
          <button type="button" className="summary-pill" onClick={download}>下载</button>
          <span className="muted">也可以运行 `codegraph arch init` 原子写入工作区根。</span>
        </div>
      </div>
    </>
  );
}

interface Props {
  client: DataClient;
  recipe: ViewRecipe;
  onRecipe(recipe: ViewRecipe): void;
  onNode(node: InspectorNode): void;
  onEdge(title: string, links: PathEdge[]): void;
  onBusinessEmpty(empty: boolean): void;
}

export function ReflexionView({ client, recipe, onRecipe, onNode, onEdge, onBusinessEmpty }: Props) {
  const mode = recipe.reflexionMode;
  const clusterQueryParams = useMemo(() => clusterParams(recipe), [recipe]);
  const reflectQueryParams = useMemo(() => reflexionParams(recipe), [recipe]);
  // 稳定序列化做请求身份：Audit/Blast 等无关 recipe 字段变化不重发查询。
  const clusterKey = JSON.stringify(clusterQueryParams);
  const reflectKey = JSON.stringify(reflectQueryParams);
  const clusterQuery = useData(
    () => (mode === "cluster" ? client.cluster(clusterQueryParams) : Promise.resolve(null)),
    [client, mode, clusterKey],
  );
  // 离线模式可以粘贴规则文件:解析成 ArchSpec JSON 后交给 WASM 引擎算四态。
  const [specDraft, setSpecDraft] = useState("");
  const [specError, setSpecError] = useState<string | null>(null);
  const [pastedSpec, setPastedSpec] = useState<string | null>(null);
  const reflexionQuery = useData(
    () => (mode === "reflect"
      ? client.reflexion(reflectQueryParams, pastedSpec ?? undefined)
      : Promise.resolve(null)),
    [client, mode, reflectKey, pastedSpec],
  );
  const cluster = clusterQuery.data;
  const reflexion: ReflexionResponse | null = reflexionQuery.data;
  const projection = reflexion?.view ?? null;

  const [draft, setDraft] = useState<ArchDraft | null>(null);
  const [draftBusy, setDraftBusy] = useState(false);
  const [draftError, setDraftError] = useState<string | null>(null);

  // 左栏据此在「没有可聚类数据 / 没有规则文件」时收起无效参数。
  const empty = mode === "cluster"
    ? cluster !== null && cluster.clusters.length === 0
    : reflexion !== null && (!reflexion.configured || (projection?.modules.length ?? 0) === 0);
  useEffect(() => {
    onBusinessEmpty(empty);
  }, [empty, onBusinessEmpty]);

  const budgetError = cluster ? clusterBudgetError(cluster) : null;
  const clusterGraph = useMemo(
    () => (mode === "cluster" && cluster && !budgetError && cluster.clusters.length > 0
      ? clusterLayoutGraph(cluster)
      : null),
    [budgetError, cluster, mode],
  );
  const ruleGraph = useMemo(
    () => (mode === "reflect" && projection && projection.modules.length > 0
      ? reflexionLayoutGraph(projection)
      : null),
    [mode, projection],
  );
  const clusterLayout = useElkLayout(clusterGraph, REFLEXION_LAYOUT_OPTIONS);
  const ruleLayout = useElkLayout(ruleGraph, REFLEXION_LAYOUT_OPTIONS);
  const layout = mode === "cluster" ? clusterLayout : ruleLayout;

  const links = useMemo<ReflexionLink[]>(() => {
    if (mode === "cluster") return cluster ? clusterLinks(cluster) : [];
    return projection ? reflexionLinks(projection) : [];
  }, [cluster, mode, projection]);

  const baseNodes = useMemo<GraphNode[]>(() => {
    const result: GraphNode[] = [];
    if (mode === "cluster" && cluster && !budgetError) {
      for (const clusterNode of cluster.clusters) {
        const position = clusterLayout.positions[clusterNode.id];
        if (!position) continue;
        result.push({
          id: clusterNode.id,
          type: "clusterCard",
          position: { x: position.x, y: position.y },
          width: position.width,
          height: position.height,
          data: {
            cluster: clusterNode,
            onFile: (file: string) => onNode(inspectorFromClusterFile(file)),
            onInspect: () => onNode(inspectorFromCluster(clusterNode)),
          },
        });
      }
      return result;
    }
    if (mode === "reflect" && projection) {
      for (const module of projection.modules) {
        const id = moduleNodeId(module.id);
        const position = ruleLayout.positions[id];
        if (!position) continue;
        const verdict = reflexionModuleVerdict(module.id, projection);
        result.push({
          id,
          type: "moduleCard",
          position: { x: position.x, y: position.y },
          width: position.width,
          height: position.height,
          data: { module, ...verdict },
        });
      }
      const unmappedPosition = ruleLayout.positions[UNMAPPED_NODE_ID];
      if (unmappedPosition && projection.unmapped_files.length > 0) {
        result.push({
          id: UNMAPPED_NODE_ID,
          type: "unmappedCard",
          position: { x: unmappedPosition.x, y: unmappedPosition.y },
          width: unmappedNodeSize(projection.unmapped_files.length).width,
          height: unmappedNodeSize(projection.unmapped_files.length).height,
          data: {
            count: projection.summary.unmapped_files,
            files: projection.unmapped_files.map((file) => file.file),
            onFile: (file: string) => onNode(inspectorFromUnmapped({
              file,
              group: file.split("/")[0] ?? "",
              link_count: 0,
            })),
          },
        });
      }
    }
    return result;
  }, [budgetError, cluster, clusterLayout.positions, mode, onNode, projection, ruleLayout.positions]);

  const baseEdges = useMemo<ReflexionFlowEdge[]>(() => {
    return links.map((link) => {
      const route = layout.edges[link.id];
      const label = LINK_LABEL[link.kind];
      return {
        id: link.id,
        type: "elk",
        source: link.source,
        target: link.target,
        ...(label ? { label } : {}),
        data: { ...(route ? { route } : {}), labelClass: `reflexion-edge-${link.kind}` },
        style: LINK_STYLE[link.kind],
      };
    });
  }, [layout.edges, links]);

  const interaction = useInteractiveGraph(baseNodes, baseEdges);

  const resetFilters = () => onRecipe({
    ...recipe,
    reflexionScope: null,
    reflexionViolationsOnly: false,
    clusterResolution: 1,
    clusterHideIsolated: true,
    clusterMinSize: 2,
  });

  const loadDraft = () => {
    if (mode !== "cluster") return;
    setDraftBusy(true);
    setDraftError(null);
    void client.archDraft(clusterQueryParams).then((value) => {
      setDraft(value);
      setDraftBusy(false);
    }).catch((error: unknown) => {
      setDraftError(error instanceof Error ? error.message : String(error));
      setDraftBusy(false);
    });
  };

  const error = mode === "cluster" ? clusterQuery.error : reflexionQuery.error;
  const loading = mode === "cluster" ? clusterQuery.loading : reflexionQuery.loading;
  // 首次进入(以及切换聚类/反射模式)必须等测量完成再适配一次视口:
  // 否则按半布局边界结算,右侧那一列卡片会被裁在画布外。
  const [fitRequest, setFitRequest] = useState(0);
  const fitIdentity = useMemo(
    () => (baseNodes.length > 0 ? `${mode}::${layoutSignature(baseNodes)}` : null),
    [baseNodes, mode],
  );

  const flow = (
    <ReactFlow
      nodes={interaction.nodes}
      edges={interaction.edges}
      nodeTypes={nodeTypes}
      edgeTypes={edgeTypes}
      onNodesChange={interaction.onNodesChange}
      elevateNodesOnSelect={false}
      minZoom={0.08}
      maxZoom={1.8}
      nodesDraggable
      nodesConnectable={false}
      onPaneClick={() => interaction.clearSelection()}
      onNodeClick={(_, node) => {
        interaction.selectNode(node.id);
        const payload = node.data as { cluster?: ClusterNode; module?: ReflexionModule };
        if (payload.cluster) onNode(inspectorFromCluster(payload.cluster));
        else if (payload.module) onNode(inspectorFromReflexionModule(payload.module));
      }}
      onNodeMouseEnter={(_, node) => interaction.hoverNode(node.id)}
      onNodeMouseLeave={() => interaction.hoverNode(null)}
      onEdgeMouseEnter={(_, edge) => interaction.hoverEdge(edge.id)}
      onEdgeMouseLeave={() => interaction.hoverEdge(null)}
      onEdgeClick={(_, edge) => {
        interaction.selectEdge(edge.id);
        const link = links.find((candidate) => candidate.id === edge.id);
        if (!link) return;
        const described = describeLink(link);
        onEdge(described.title, described.links);
      }}
    >
      <Background gap={24} size={1} color="var(--grid-dot)" />
      <LayoutFitController
        identity={fitIdentity}
        nodeCount={baseNodes.length}
        request={fitRequest}
      />
      <Controls showInteractive={false} />
    </ReactFlow>
  );

  let stage: ReactNode;
  if (error) {
    stage = <div className="view-message error">架构视图查询失败：{error}</div>;
  } else if (loading) {
    stage = <div className="view-message"><span className="spinner" />正在投影业务域…</div>;
  } else if (mode === "cluster") {
    if (budgetError) stage = <div className="view-message error">{budgetError}</div>;
    else if (!cluster || cluster.clusters.length === 0) {
      stage = (
        <div className="view-message">
          当前过滤口径下没有可聚类的业务域：要么仓库没有跨文件依赖，要么最小域文件数把结果全过滤了。
          可调低「最小域文件数」或关闭「隐藏孤立文件」。
        </div>
      );
    } else if (clusterLayout.loading) {
      stage = <div className="view-message"><span className="spinner" />正在布局业务域…</div>;
    } else if (clusterLayout.error) {
      stage = <div className="view-message error">ELK 布局失败：{clusterLayout.error}</div>;
    } else {
      stage = flow;
    }
  } else if (!reflexion) {
    stage = <div className="view-message"><span className="spinner" />正在读取 codegraph.arch.toml…</div>;
  } else if (!reflexion.configured) {
    stage = (
      <div className="view-message reflexion-empty">
        <strong>逻辑反射需要工作区根的 codegraph.arch.toml</strong>
        <span>{reflexion.hints[0] ?? "先运行 `codegraph arch init` 生成草案。"}</span>
        {client.mode === "wasm" ? (
          <div className="reflexion-spec-input">
            <textarea
              value={specDraft}
              spellCheck={false}
              placeholder={[
                "# 粘贴 codegraph.arch.toml",
                "version = 1",
                "mode = \"allowlist\"",
                "",
                "[[modules]]",
                "id = \"core\"",
                "include = [\"crates/core/**\"]",
              ].join("\n")}
              onChange={(event) => {
                setSpecDraft(event.target.value);
                setSpecError(null);
              }}
            />
            <button
              type="button"
              className="primary-button"
              disabled={specDraft.trim() === ""}
              onClick={() => {
                try {
                  setPastedSpec(JSON.stringify(parseArchSpec(specDraft)));
                  setSpecError(null);
                } catch (error) {
                  setSpecError(error instanceof Error ? error.message : String(error));
                }
              }}
            >用这份规则反射</button>
            {specError && <span className="error">{specError}</span>}
            <span className="muted">
              也可以让宿主先跑 `codegraph arch spec --out archspec.json`，再用 `?archspec=archspec.json` 打开。
            </span>
          </div>
        ) : (
          <span className="muted">没有配置文件时用「业务域聚类」模式即可开箱使用。</span>
        )}
      </div>
    );
  } else if (!projection || projection.modules.length === 0) {
    stage = <div className="view-message">规则文件里没有可展示的模块。</div>;
  } else if (ruleLayout.loading) {
    stage = <div className="view-message"><span className="spinner" />正在布局逻辑模块…</div>;
  } else if (ruleLayout.error) {
    stage = <div className="view-message error">ELK 布局失败：{ruleLayout.error}</div>;
  } else {
    stage = flow;
  }

  return (
    <div className="reflexion-view">
      <ReflexionToolbar
        recipe={recipe}
        cluster={cluster}
        reflexion={reflexion}
        draftBusy={draftBusy}
        onRecipe={onRecipe}
        onDraft={loadDraft}
        onResetFilters={resetFilters}
        onResetLayout={() => {
          interaction.resetLayout();
          setFitRequest((previous) => previous + 1);
        }}
        canResetLayout={interaction.canReset}
      />
      {mode === "cluster" && cluster && cluster.clusters.length > 0 && (
        <div className="contracts-legend reflexion-legend">
          <span>业务域 = 确定性加权 Leiden 聚类 · 节点按文件数降序</span>
          <span>→ 跨域依赖（粗细随引用数）</span>
          <span>内聚 = 内部权重占比 · ⚠ = 物理目录错位候选</span>
          <span className="tabular">活跃 {interaction.nodes.length} 节点 / {links.length} 边</span>
        </div>
      )}
      {mode === "reflect" && projection && (
        <div className="contracts-legend reflexion-legend">
          <span className="convergent">— 一致（已声明）</span>
          <span className="divergent">— 违规越界（带 file:line）</span>
          <span className="absent">- - 缺失（规则允许但代码里没有）</span>
          <span className="tabular">活跃 {interaction.nodes.length} 节点 / {links.length} 边</span>
        </div>
      )}
      {draftError && <div className="view-message error">草案生成失败：{draftError}</div>}
      <div className="contracts-canvas reflexion-canvas">{stage}</div>
      {projection && (projection.warnings.length > 0 || projection.summary.unmapped_files > 0) && (
        <div className="reflexion-notes">
          {projection.summary.unmapped_files > 0 && (
            <span>⚠ {projection.summary.unmapped_files} 个文件未归档到任何模块</span>
          )}
          {projection.warnings.slice(0, 3).map((warning) => (
            <span key={warning} className="muted">{warning}</span>
          ))}
        </div>
      )}
      {draft && <DraftDialog draft={draft} onClose={() => setDraft(null)} />}
    </div>
  );
}