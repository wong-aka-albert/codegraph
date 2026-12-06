import type {
  ArchParams,
  ArchitectureView,
  AuditOverlay,
  ButterflyParams,
  ButterflyView,
  ClientCapabilities,
  ContractParams,
  ContractsView,
  DataClient,
  DataModelParams,
  DataModelView,
  DomainModelView,
  DomainParams,
  DsmParams,
  DsmView,
  EntryFlowView,
  FlowParams,
  GitDiff,
  ImpactOverlay,
  IndexStatus,
  PathParams,
  PathSubgraph,
  Relation,
  SourceResponse,
  SymbolHit,
  TreemapView,
  ViewFilters,
} from "./types";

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
}

function parse<T>(text: string): T {
  return JSON.parse(text) as T;
}

export class WasmClient implements DataClient {
  readonly mode = "wasm" as const;
  readonly capabilities: ClientCapabilities = { source: false, gitDiff: false };

  private constructor(private readonly engine: WasmEngine) {}

  static async load(options: WasmLoadOptions = {}): Promise<WasmClient> {
    const graphUrl = options.graphUrl ?? "/graph.json";
    const manifestUrl = options.manifestUrl ?? "/manifest.json";
    const wasmJsUrl = options.wasmJsUrl ?? "/wasm/codegraph_viz_web.js";
    const wasmUrl = options.wasmUrl ?? "/wasm/codegraph_viz_web_bg.wasm";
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
    return new WasmClient(engine);
  }

  status(): Promise<IndexStatus> {
    return Promise.resolve(parse(this.engine.status()));
  }

  search(query: string, kind?: string, limit = 20): Promise<{ hits: SymbolHit[] }> {
    return Promise.resolve(parse(this.engine.search(query, kind, limit)));
  }

  arch(params: ArchParams): Promise<ArchitectureView> {
    return Promise.resolve(parse(this.engine.arch(JSON.stringify({
      filters: filtersOf(params),
      expanded_containers: params.expanded,
      reduce: params.reduce,
      expand_cross_edges: params.expand_cross,
    }))));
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
    return Promise.resolve(parse(this.engine.dsm(JSON.stringify({
      filters: filtersOf(params),
      granularity: params.granularity,
      limit: params.limit,
    }))));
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
    void end;
    return Promise.resolve({
      available: false,
      file,
      start,
      end: start - 1,
      total_lines: 0,
      truncated: false,
      lines: [],
      text: "",
    });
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
  return WasmClient.load({
    graphUrl: params.get("graph") ?? undefined,
    manifestUrl: params.get("manifest") ?? undefined,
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
