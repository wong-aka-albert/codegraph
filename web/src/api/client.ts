import type {
  ArchParams,
  ArchitectureView,
  AuditOverlay,
  ButterflyParams,
  ButterflyView,
  ClientCapabilities,
  DataClient,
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
    query.set(key, Array.isArray(value) ? value.join(",") : String(value));
  }
  return query.toString();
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
