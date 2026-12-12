import type {
  ArchDraft,
  ArchParams,
  ArchitectureView,
  AuditOverlay,
  ButterflyParams,
  ButterflyView,
  ClientCapabilities,
  ClusterParams,
  ClusterView,
  ContractParams,
  ContractsView,
  DataClient,
  DataModelParams,
  DataModelView,
  ExportDocument,
  ExportParams,
  DomainModelView,
  DomainParams,
  DsmParams,
  DsmView,
  EntryFlowView,
  EventBroker,
  EventChannelHealth,
  EventsParams,
  EventsView,
  FlowParams,
  GitDiff,
  ImpactOverlay,
  IndexStatus,
  PathParams,
  PathSubgraph,
  ReflexionParams,
  ReflexionResponse,
  ReflexionView,
  Relation,
  SourceResponse,
  SymbolHit,
  TreemapView,
  ViewFilters,
} from "./types";
import { RemoteSource, normalizeSourceTemplate, unavailableSource } from "./remoteSource";

type QueryValue = string | number | boolean | null | undefined | readonly string[];

function queryString(values: object): string {
  const query = new URLSearchParams();
  for (const [key, value] of Object.entries(values) as [string, QueryValue][]) {
    if (value === undefined || value === null || value === "") continue;
    // 空数组表示「全部/未设置」；写成 `key=` 只会让 URL 变脏，Bridge 语义完全相同。
    if (Array.isArray(value) && value.length === 0) continue;
    query.set(key, Array.isArray(value) ? value.join(",") : String(value));
  }
  return query.toString();
}

/**
 * Bridge 查询串口径。
 *
 * 核心 `ContractOptions` 是 `{ filters, protocols, health, scope, path_prefix, limit }`；
 * HTTP Bridge 把 `filters` 摊平成顶层同名参数，因此这里显式列出全部字段，
 * 既不把空过滤值塞进 URL，也不漏掉 `false` 这类有效值。
 */
export function contractQuery(params: ContractParams): Record<string, QueryValue> {
  return {
    protocols: params.protocols,
    health: params.health,
    scope: params.scope,
    path_prefix: params.path_prefix,
    limit: params.limit,
    hide_tests: params.hide_tests,
    extracted_only: params.extracted_only,
    relations: params.relations,
  };
}

/** WASM 侧口径：组装完整的 core `ArchOptions` JSON（`scope` 为目录作用域）。 */
export function archOptions(params: ArchParams): {
  filters: ViewFilters;
  expanded_containers: string[];
  reduce: boolean;
  expand_cross_edges: boolean;
  scope: string | null;
} {
  return {
    filters: filtersOf(params),
    expanded_containers: params.expanded,
    reduce: params.reduce,
    expand_cross_edges: params.expand_cross,
    scope: params.scope,
  };
}

/**
 * WASM 侧口径：组装完整的 core `DsmOptions` JSON。
 *
 * `limit: 0` 必须原样进入 JSON——那是「全部（不截断）」的合法取值，
 * 不能被 `||` 之类的默认值兜底改写。
 */
export function dsmOptions(params: DsmParams): {
  filters: ViewFilters;
  granularity: DsmParams["granularity"];
  scope: string | null;
  limit: number;
} {
  return {
    filters: filtersOf(params),
    granularity: params.granularity,
    scope: params.scope,
    limit: params.limit,
  };
}

/** WASM 侧口径：组装完整的 core `ContractOptions` JSON。 */
export function contractOptions(params: ContractParams): {
  filters: ViewFilters;
  protocols: ContractParams["protocols"];
  health: ContractParams["health"];
  scope: string | null;
  path_prefix: string | null;
  limit: number;
} {
  return {
    filters: { ...filtersOf(params), relations: [...params.relations] },
    protocols: [...params.protocols],
    health: [...params.health],
    scope: params.scope,
    path_prefix: params.path_prefix,
    limit: params.limit,
  };
}

/**
 * 数据模型视图查询参数（Bridge `GET /api/view/data`）。
 *
 * core `DataModelOptions` 是 `{ filters, mode, focus_table, scope, shared_writes_only,
 * erd_hops, limit }`；Bridge 把 `filters` 摊平成顶层同名参数，因此这里显式列出全部字段，
 * 不把空过滤值塞进 URL，也不漏掉 `false`/`0` 之外的有效值。
 */
export function dataModelQuery(params: DataModelParams): Record<string, QueryValue> {
  return {
    mode: params.mode,
    focus_table: params.focus_table,
    scope: params.scope,
    shared_writes_only: params.shared_writes_only,
    erd_hops: params.erd_hops,
    limit: params.limit,
    hide_tests: params.hide_tests,
    extracted_only: params.extracted_only,
    relations: params.relations,
  };
}

/** WASM 侧口径：组装完整的 core `DataModelOptions` JSON。 */
export function dataModelOptions(params: DataModelParams): {
  filters: ViewFilters;
  mode: DataModelParams["mode"];
  focus_table: string | null;
  scope: string | null;
  shared_writes_only: boolean;
  erd_hops: number;
  limit: number;
} {
  return {
    filters: { ...filtersOf(params), relations: [...params.relations] },
    mode: params.mode,
    focus_table: params.focus_table,
    scope: params.scope,
    shared_writes_only: params.shared_writes_only,
    erd_hops: params.erd_hops,
    limit: params.limit,
  };
}

/** 聚类参数（Bridge `GET /api/view/cluster`）：过滤器摊平，其余字段与 core 同名。 */
export function clusterQuery(params: ClusterParams): Record<string, QueryValue> {
  return {
    resolution: params.resolution,
    hide_isolated: params.hide_isolated,
    min_cluster_size: params.min_cluster_size,
    limit: params.limit,
    hide_tests: params.hide_tests,
    extracted_only: params.extracted_only,
    relations: params.relations,
  };
}

/** WASM 侧口径：组装完整的 core `ClusterOptions` JSON。 */
export function clusterOptions(params: ClusterParams): {
  filters: ViewFilters;
  resolution: number;
  hide_isolated: boolean;
  min_cluster_size: number;
  limit: number;
} {
  return {
    filters: filtersOf(params),
    resolution: params.resolution,
    hide_isolated: params.hide_isolated,
    min_cluster_size: params.min_cluster_size,
    limit: params.limit,
  };
}

/** 逻辑反射参数（Bridge `GET /api/view/reflexion`）。 */
export function reflexionQuery(params: ReflexionParams): Record<string, QueryValue> {
  return {
    scope: params.scope,
    violations_only: params.violations_only,
    limit: params.limit,
    hide_tests: params.hide_tests,
    extracted_only: params.extracted_only,
    relations: params.relations,
  };
}

/** WASM 侧口径：`ArchSpec` 由宿主/前端提供，WASM 不带 TOML 解析。 */
export function reflexionOptions(params: ReflexionParams): {
  filters: ViewFilters;
  scope: string | null;
  violations_only: boolean;
  limit: number;
} {
  return {
    filters: filtersOf(params),
    scope: params.scope,
    violations_only: params.violations_only,
    limit: params.limit,
  };
}

/** 事件流参数（Bridge `GET /api/view/events`）：过滤器摊平，数组用逗号串。 */
export function eventsQuery(params: EventsParams): Record<string, QueryValue> {
  return {
    brokers: params.brokers,
    health: params.health,
    scope: params.scope,
    topic_prefix: params.topic_prefix,
    limit: params.limit,
    hide_tests: params.hide_tests,
    extracted_only: params.extracted_only,
    relations: params.relations,
  };
}

/** WASM 侧口径：组装完整的 core `EventsOptions` JSON。 */
export function eventsOptions(params: EventsParams): {
  filters: ViewFilters;
  brokers: EventBroker[];
  health: EventChannelHealth[];
  scope: string | null;
  topic_prefix: string | null;
  limit: number;
} {
  return {
    filters: filtersOf(params),
    brokers: params.brokers,
    health: params.health,
    scope: params.scope,
    topic_prefix: params.topic_prefix,
    limit: params.limit,
  };
}

/** 导出参数（Bridge `GET /api/export`）：只传非空字段，避免把「未设置」当筛选值。 */
export function exportQuery(params: ExportParams): Record<string, QueryValue> {
  return {
    view: params.view,
    format: params.format,
    focus: params.focus,
    to: params.to,
    scope: params.scope,
    mode: params.mode,
    reduce: params.reduce,
    expand: params.expand,
    topic_prefix: params.topic_prefix,
    depth: params.depth,
    hops_in: params.hops_in,
    hops_out: params.hops_out,
    max_nodes: params.max_nodes,
    max_edges: params.max_edges,
  };
}

async function errorOf(response: Response): Promise<Error> {
  const text = await response.text();
  try {
    const value = JSON.parse(text) as { error?: { message?: string } };
    return new Error(value.error?.message ?? `HTTP ${response.status}`);
  } catch {
    return new Error(text || `HTTP ${response.status}`);
  }
}

export class HttpBridgeClient implements DataClient {
  readonly mode = "http" as const;
  readonly capabilities: ClientCapabilities = { source: true, gitDiff: true };

  constructor(private readonly baseUrl = "") {}

  private async request<T>(path: string, init?: RequestInit): Promise<T> {
    const response = await fetch(`${this.baseUrl}${path}`, init);
    if (!response.ok) throw await errorOf(response);
    return (await response.json()) as T;
  }

  status(): Promise<IndexStatus> {
    return this.request(`/api/status`);
  }

  search(query: string, kind?: string, limit = 20): Promise<{ hits: SymbolHit[] }> {
    return this.request(`/api/search?${queryString({ q: query, kind, limit })}`);
  }

  arch(params: ArchParams): Promise<ArchitectureView> {
    return this.request(
      `/api/view/arch?${queryString({
        expanded: params.expanded,
        reduce: params.reduce,
        expand_cross: params.expand_cross,
        scope: params.scope,
        hide_tests: params.hide_tests,
        extracted_only: params.extracted_only,
        relations: params.relations,
      })}`,
    );
  }

  flow(params: FlowParams): Promise<EntryFlowView> {
    return this.request(`/api/view/flow?${queryString(params)}`);
  }

  domain(params: DomainParams): Promise<DomainModelView> {
    return this.request(`/api/view/domain?${queryString(params)}`);
  }

  contracts(params: ContractParams): Promise<ContractsView> {
    return this.request(`/api/view/contracts?${queryString(contractQuery(params))}`);
  }

  /**
   * 数据模型视图（所有权 / 局部 ERD）。
   *
   * 走 Bridge `GET /api/view/data`，返回 core `DataModelView` 原样投影：
   * 不做本地补边、不猜表名、不在前端重新排序。
   */
  dataModel(params: DataModelParams): Promise<DataModelView> {
    return this.request(`/api/view/data?${queryString(dataModelQuery(params))}`);
  }

  /**
   * 业务域聚类：Bridge 直接返回 core `ClusterView`，不做本地补节点/改名。
   */
  cluster(params: ClusterParams): Promise<ClusterView> {
    return this.request(`/api/view/cluster?${queryString(clusterQuery(params))}`);
  }

  /**
   * 四态逻辑反射：配置由 Bridge 在工作区根读取 `karta.arch.toml`。
   * 缺配置时返回 `configured: false`（不是 404/500），视图据此给诚实空态。
   */
  reflexion(params: ReflexionParams): Promise<ReflexionResponse> {
    return this.request(`/api/view/reflexion?${queryString(reflexionQuery(params))}`);
  }

  /**
   * 异步事件流：Bridge 直接返回 core `EventsView`，不做本地补边或改名。
   */
  events(params: EventsParams): Promise<EventsView> {
    return this.request(`/api/view/events?${queryString(eventsQuery(params))}`);
  }

  /** 导出：Bridge 返回纯文本 DSL，前端负责复制/下载，不写工作区。 */
  exportDiagram(params: ExportParams): Promise<ExportDocument> {
    return this.request(`/api/export?${queryString(exportQuery(params))}`);
  }

  /** `karta.arch.toml` 草案：只读，不写磁盘。 */
  archDraft(params: ClusterParams): Promise<ArchDraft> {
    return this.request(`/api/arch/draft?${queryString({
      resolution: params.resolution,
      min_cluster_size: params.min_cluster_size,
      hide_tests: params.hide_tests,
      relations: params.relations,
    })}`);
  }

  contributing(src: string, dst: string, limit: number): Promise<{ links: import("./types").PathEdge[] }> {
    return this.request(`/api/view/contributing?${queryString({ src, dst, limit })}`);
  }

  butterfly(params: ButterflyParams): Promise<ButterflyView> {
    return this.request(
      `/api/view/butterfly?${queryString({
        target: params.target,
        hops_in: params.hops_in,
        hops_out: params.hops_out,
        limit: params.limit,
        hide_tests: params.hide_tests,
        extracted_only: params.extracted_only,
        relations: params.relations,
        type_only: params.type_only,
      })}`,
    );
  }

  path(params: PathParams): Promise<PathSubgraph> {
    return this.request(`/api/view/path?${queryString(params)}`);
  }

  dsm(params: DsmParams): Promise<DsmView> {
    return this.request(`/api/view/dsm?${queryString(params)}`);
  }

  treemap(params: ViewFilters): Promise<TreemapView> {
    return this.request(`/api/view/treemap?${queryString(params)}`);
  }

  audit(): Promise<AuditOverlay> {
    return this.request(`/api/overlay/audit`);
  }

  impact(targets: string[], depth: number, limit: number): Promise<ImpactOverlay> {
    return this.request(`/api/overlay/impact`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ targets, depth, limit }),
    });
  }

  gitDiff(): Promise<GitDiff> {
    return this.request(`/api/git-diff`);
  }

  async source(file: string, start: number, end: number): Promise<SourceResponse> {
    const result = await this.request<SourceResponse>(
      `/api/source?${queryString({ file, start, end })}`,
    );
    return { ...result, available: true };
  }
}

/** WASM 引擎的最小数据模型口子（wasm-bindgen 导出名就是 `data_model`）。 */
export interface DataModelEngine {
  data_model(options: string): string;
}

/**
 * WASM 侧数据模型投影。
 *
 * 参数结构与 core `DataModelOptions` 一致（`{ filters, mode, focus_table, scope,
 * shared_writes_only, erd_hops, limit }`），返回值就是 core `DataModelView` 的原样 JSON。
 * 单独抽成纯函数，便于用假引擎锁定「调用的是 `data_model` 而不是 camelCase」。
 */
export function dataModelFromWasm(engine: DataModelEngine, params: DataModelParams): DataModelView {
  return parse<DataModelView>(engine.data_model(JSON.stringify(dataModelOptions(params))));
}

/** 离线反射：把宿主给的 ArchSpec JSON 与参数交给引擎，返回 `ReflexionView`。 */
export function reflexionFromWasm(
  engine: WasmEngine,
  specJson: string,
  params: ReflexionParams,
): ReflexionView {
  return parse<ReflexionView>(engine.reflexion(specJson, JSON.stringify(reflexionOptions(params))));
}

/** 离线导出：把 `ExportParams` 原样交给引擎，再解析回 `ExportDocument`。 */
export function exportFromWasm(engine: WasmEngine, params: ExportParams): ExportDocument {
  return parse<ExportDocument>(engine.export_diagram(JSON.stringify(params)));
}

interface WasmEngine {
  status(): string;
  search(query: string, kind: string | undefined, limit: number): string;
  arch(options: string): string;
  flow(entry: string | undefined, options: string): string;
  domain(options: string): string;
  contributing(src: string, dst: string, limit: number): string;
  butterfly(target: string | undefined, options: string): string;
  path(from: string, to: string, depth: number, limit: number, relations: string): string;
  dsm(options: string): string;
  treemap(options: string): string;
  contracts(options: string): string;
  /** wasm-bindgen 按 Rust 方法名导出：`VizEngine::data_model`。 */
  data_model(options: string): string;
  /** 业务域聚类：入参是 core `ClusterOptions` JSON。 */
  cluster(options: string): string;
  /** 逻辑反射：第一个参数是 `ArchSpec` JSON（TOML 解析留在宿主层）。 */
  reflexion(spec: string, options: string): string;
  /** 异步事件流：入参是 core `EventsOptions` JSON。 */
  events(options: string): string;
  /** 导出：入参是 `ExportParams` JSON，返回 `ExportDocument` JSON。 */
  export_diagram(request: string): string;
  audit(): string;
  impact(targets: string, depth: number, limit: number): string;
  free?(): void;
}

interface WasmModule {
  default(options: { module_or_path: string }): Promise<unknown>;
  VizEngine: new (graph: string, manifest?: string) => WasmEngine;
}

export interface WasmLoadOptions {
  graphUrl?: string | undefined;
  manifestUrl?: string | undefined;
  wasmJsUrl?: string | undefined;
  wasmUrl?: string | undefined;
  /** 宿主解析好的 `ArchSpec` JSON（离线反射用）；缺省表示没有规则文件。 */
  archSpec?: string | null;
  /** 远端源码 URL 模板（含 `{path}`，如 raw.githubusercontent 的文件地址）；缺省表示不接源码。 */
  sourceUrl?: string | null;
}

function parse<T>(text: string): T {
  return JSON.parse(text) as T;
}

export class WasmClient implements DataClient {
  readonly mode = "wasm" as const;
  readonly capabilities: ClientCapabilities;
  /** 配置了源站模板才具备源码能力：它是部署事实，不是模式标签。 */
  private readonly remoteSource: RemoteSource | null;

  private constructor(
    private readonly engine: WasmEngine,
    /** 宿主提供的 `ArchSpec` JSON；null 表示离线模式没有规则文件。 */
    private readonly archSpec: string | null = null,
    sourceUrl: string | null = null,
  ) {
    const template = normalizeSourceTemplate(sourceUrl);
    this.remoteSource = template === null ? null : new RemoteSource(template);
    this.capabilities = { source: this.remoteSource !== null, gitDiff: false };
  }

  static async load(options: WasmLoadOptions = {}): Promise<WasmClient> {
    const graphUrl = options.graphUrl ?? "/graph.json";
    const manifestUrl = options.manifestUrl ?? "/manifest.json";
    const wasmJsUrl = options.wasmJsUrl ?? "/wasm/karta_viz_web.js";
    const wasmUrl = options.wasmUrl ?? "/wasm/karta_viz_web_bg.wasm";
    const [graphResponse, manifestResponse] = await Promise.all([
      fetch(graphUrl),
      fetch(manifestUrl),
    ]);
    if (!graphResponse.ok) throw await errorOf(graphResponse);
    const graph = await graphResponse.text();
    const manifest = manifestResponse.ok ? await manifestResponse.text() : undefined;
    const module = (await import(/* @vite-ignore */ wasmJsUrl)) as WasmModule;
    await module.default({ module_or_path: wasmUrl });
    const engine = manifest === undefined
      ? new module.VizEngine(graph)
      : new module.VizEngine(graph, manifest);
    return new WasmClient(engine, options.archSpec ?? null, options.sourceUrl ?? null);
  }

  status(): Promise<IndexStatus> {
    return Promise.resolve(parse(this.engine.status()));
  }

  search(query: string, kind?: string, limit = 20): Promise<{ hits: SymbolHit[] }> {
    return Promise.resolve(parse(this.engine.search(query, kind, limit)));
  }

  arch(params: ArchParams): Promise<ArchitectureView> {
    return Promise.resolve(parse(this.engine.arch(JSON.stringify(archOptions(params)))));
  }

  flow(params: FlowParams): Promise<EntryFlowView> {
    return Promise.resolve(parse(this.engine.flow(params.entry ?? undefined, JSON.stringify({
      filters: filtersOf(params),
      lane_granularity: params.granularity,
      max_depth: params.max_depth,
      max_steps: params.max_steps,
      max_nodes: params.max_nodes,
      max_visited: params.max_visited,
      collapse_same_lane: params.collapse_same_lane,
      collapse_fanout_over: params.collapse_fanout_over,
    }))));
  }

  domain(params: DomainParams): Promise<DomainModelView> {
    return Promise.resolve(parse(this.engine.domain(JSON.stringify({
      filters: filtersOf(params),
      scope: params.scope,
      limit: params.limit,
      hide_isolated: params.hide_isolated,
      hide_scaffolding: params.hide_scaffolding,
      include_signature_refs: params.include_signature_refs,
    }))));
  }

  contributing(src: string, dst: string, limit: number): Promise<{ links: import("./types").PathEdge[] }> {
    return Promise.resolve(parse(this.engine.contributing(src, dst, limit)));
  }

  butterfly(params: ButterflyParams): Promise<ButterflyView> {
    return Promise.resolve(parse(this.engine.butterfly(params.target ?? undefined, JSON.stringify({
      filters: filtersOf(params),
      hops_in: params.hops_in,
      hops_out: params.hops_out,
      limit: params.limit,
      type_model_only: params.type_only,
    }))));
  }

  path(params: PathParams): Promise<PathSubgraph> {
    return Promise.resolve(parse(this.engine.path(
      params.from,
      params.to,
      params.depth,
      params.limit,
      JSON.stringify(params.relations),
    )));
  }

  dsm(params: DsmParams): Promise<DsmView> {
    return Promise.resolve(parse(this.engine.dsm(JSON.stringify(dsmOptions(params)))));
  }

  treemap(params: ViewFilters): Promise<TreemapView> {
    return Promise.resolve(parse(this.engine.treemap(JSON.stringify({ filters: params }))));
  }

  contracts(params: ContractParams): Promise<ContractsView> {
    return Promise.resolve(parse(this.engine.contracts(JSON.stringify(contractOptions(params)))));
  }

  dataModel(params: DataModelParams): Promise<DataModelView> {
    return Promise.resolve(dataModelFromWasm(this.engine, params));
  }

  cluster(params: ClusterParams): Promise<ClusterView> {
    return Promise.resolve(parse(this.engine.cluster(JSON.stringify(clusterOptions(params)))));
  }

  /**
   * 离线 WASM 模式没有工作区文件访问，也没有 `toml` 依赖：
   * 这里返回明确状态而不是伪造/空视图，UI 据此提示改用 Bridge 模式。
   */
  async reflexion(params: ReflexionParams, specJson?: string): Promise<ReflexionResponse> {
    const spec = specJson ?? this.archSpec;
    if (spec === null) {
      return {
        configured: false,
        config_path: "karta.arch.toml",
        view: null,
        error: null,
        hints: [
          "离线模式没有工作区文件：把 ArchSpec 传进来（?archspec=<url> 或在上方粘贴 karta.arch.toml）后即可反射。",
        ],
      };
    }
    // 引擎抛错要变成 rejected promise:`useData` 才能落到错误分支,而不是把渲染打崩。
    return {
      configured: true,
      config_path: specJson === undefined ? "archspec.json" : "粘贴的 karta.arch.toml",
      view: reflexionFromWasm(this.engine, spec, params),
      error: null,
      hints: [],
    };
  }

  events(params: EventsParams): Promise<EventsView> {
    return Promise.resolve(parse(this.engine.events(JSON.stringify(eventsOptions(params)))));
  }

  /**
   * 离线导出：纯内存算完直接返回 DSL 文本，不需要 Bridge。
   * 唯一缺口是 `reflexion`——它要宿主解析好的 `karta.arch.toml`，WASM 里没有 TOML 解析。
   */
  async exportDiagram(params: ExportParams): Promise<ExportDocument> {
    return exportFromWasm(this.engine, params);
  }

  archDraft(_params: ClusterParams): Promise<ArchDraft> {
    return Promise.reject(new Error("离线 WASM 模式不能生成 karta.arch.toml 草案：请用 `karta arch init` 或 Bridge 模式。"));
  }

  audit(): Promise<AuditOverlay> {
    return Promise.resolve(parse(this.engine.audit()));
  }

  impact(targets: string[], depth: number, limit: number): Promise<ImpactOverlay> {
    return Promise.resolve(parse(this.engine.impact(JSON.stringify(targets), depth, limit)));
  }

  gitDiff(): Promise<GitDiff> {
    return Promise.resolve({ files: [], available: false });
  }

  source(file: string, start: number, end: number): Promise<SourceResponse> {
    if (this.remoteSource) return this.remoteSource.source(file, start, end);
    return Promise.resolve(unavailableSource(file, start));
  }

  dispose(): void {
    this.engine.free?.();
  }
}

function filtersOf(params: ViewFilters): ViewFilters {
  return {
    hide_tests: params.hide_tests,
    extracted_only: params.extracted_only,
    relations: params.relations,
  };
}

export async function clientFromLocation(): Promise<DataClient> {
  const params = new URLSearchParams(window.location.search);
  if (params.get("mode") !== "wasm") return new HttpBridgeClient();
  // `?archspec=<url>`:宿主用 `karta arch spec --out archspec.json` 导出的 ArchSpec JSON。
  const archSpecUrl = params.get("archspec");
  let archSpec: string | null = null;
  if (archSpecUrl) {
    const response = await fetch(archSpecUrl);
    if (!response.ok) throw new Error(`读取 ArchSpec 失败:${archSpecUrl} (${response.status})`);
    archSpec = await response.text();
  }
  return WasmClient.load({
    graphUrl: params.get("graph") ?? undefined,
    manifestUrl: params.get("manifest") ?? undefined,
    archSpec,
    // `?src=<含 {path} 的 URL 模板>`：离线 WASM 从源站读源码（需源站允许 CORS）。
    sourceUrl: params.get("src"),
  });
}

export const DEFAULT_RELATIONS: Relation[] = [
  "calls",
  "references",
  "has_field",
  "imports",
  "implements",
  "inherits",
  "uses",
];
