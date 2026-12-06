export type Relation =
  | "contains"
  | "calls"
  | "references"
  | "imports"
  | "implements"
  | "inherits"
  | "uses"
  | "defines";

export type Confidence = "EXTRACTED" | "INFERRED";
export type ViewKind = "architecture" | "butterfly" | "path" | "dsm" | "treemap";
export type ContextSide = "inbound" | "focus" | "outbound";

export interface GraphNode {
  id: string;
  label: string;
  kind: string;
  file: string;
  line: number;
  end_line: number;
  signature?: string;
}

export interface SymbolHit extends GraphNode {
  score: number;
}

export interface PathEdge {
  src: string;
  dst: string;
  relation: Relation;
  confidence: Confidence;
  file?: string;
  line: number;
}

export interface ViewFilters {
  hide_tests: boolean;
  extracted_only: boolean;
  relations: Relation[];
}

export interface ArchParams extends ViewFilters {
  expanded: string[];
  reduce: boolean;
  expand_cross: boolean;
}

export interface ArchNode {
  id: string;
  label: string;
  path: string;
  kind: "group" | "directory" | "file";
  parent?: string;
  expanded: boolean;
  file_count: number;
  directory_count: number;
  symbol_count: number;
  loc: number;
  scc_id: number | null;
  topo_layer: number;
  has_cycle: boolean;
  in_degree: number;
  out_degree: number;
  is_test: boolean;
  file?: string;
}

export interface ArchEdge {
  src: string;
  dst: string;
  ref_count: number;
  relation_counts: Record<string, number>;
  sample_callsites: PathEdge[];
  is_feedback_cycle: boolean;
  is_transitive_redundant: boolean;
}

export interface ArchitectureView {
  nodes: ArchNode[];
  edges: ArchEdge[];
  isolated_groups: ArchNode[];
  expanded_containers: string[];
}

export interface ContextNode {
  id: string;
  label: string;
  kind: string;
  file: string;
  line: number;
  end_line: number;
  signature?: string;
  parent_scope?: string;
  in_degree: number;
  out_degree: number;
  side: ContextSide;
  depth: number;
}

export interface CodeMapEntry {
  id: string;
  label: string;
  kind: string;
  file: string;
  line: number;
  degree: number;
}

export interface ButterflyParams extends ViewFilters {
  target: string | null;
  hops_in: number;
  hops_out: number;
  limit: number;
  type_only: boolean;
}

export interface ButterflyView {
  target: string | null;
  recommendations: CodeMapEntry[];
  nodes: ContextNode[];
  edges: PathEdge[];
  truncated: boolean;
}

export interface PathParams {
  from: string;
  to: string;
  depth: number;
  limit: number;
  relations: Relation[];
}

export interface PathSubgraph {
  from: string;
  to: string;
  reachable: boolean;
  paths: string[][];
  nodes: GraphNode[];
  edges: PathEdge[];
  truncated: boolean;
}

export interface DsmParams extends ViewFilters {
  granularity: "group" | "file";
  limit: number;
}

export interface DsmItem {
  id: string;
  label: string;
  path: string;
  kind: "group" | "file";
  file_count: number;
  symbol_count: number;
  loc: number;
  scc_id: number | null;
  topo_layer: number;
  is_cycle: boolean;
}

export interface DsmCell {
  row: number;
  column: number;
  count: number;
  is_cycle: boolean;
  in_upper_triangle: boolean;
  sample_callsites: PathEdge[];
}

export interface DsmView {
  items: DsmItem[];
  cells: DsmCell[];
  cycle_blocks: { scc_id: number; start: number; end: number; items: string[] }[];
  truncated: boolean;
}

export interface TreemapNode {
  id: string;
  label: string;
  path: string;
  kind: "directory" | "file";
  children: TreemapNode[];
  loc: number;
  symbol_count: number;
  cross_coupling: number;
  unresolved_count: number;
  isolated_symbol_count: number;
  file?: string;
}

export interface TreemapView {
  roots: TreemapNode[];
  total_files: number;
  total_loc: number;
  truncated: boolean;
}

export interface Coverage {
  files: number;
  extracted: number;
}

export interface IndexStatus {
  state: "ready" | "missing" | "failed";
  root: string;
  files: number;
  nodes: number;
  edges: number;
  coverage: Record<string, Coverage>;
  warnings: string[];
  stale?: { changed: number; removed: number; sample: string[] };
}

export interface UnresolvedRef {
  src: string;
  relation: Relation;
  name: string;
  qualifier?: string;
  file: string;
  line: number;
}

export interface AuditSymbol {
  id: string;
  label: string;
  kind: string;
  file: string;
  line: number;
}

export interface AuditOverlay {
  coverage: Record<string, Coverage>;
  unresolved: UnresolvedRef[];
  isolated_symbols: AuditSymbol[];
  warnings: string[];
  source_available: boolean;
  audit: {
    checked: number;
    located: number;
    explained: number;
    issues: { src: string; dst: string; file: string; line: number; reason: string }[];
    unreadable: string[];
  };
}

export interface ImpactNode {
  id: string;
  label: string;
  kind: string;
  file: string;
  line: number;
  depth: number;
}

export interface ImpactOverlay {
  targets: string[];
  nodes: ImpactNode[];
  files: { file: string; sites: number }[];
  truncated: boolean;
}

export interface SourceLine {
  number: number;
  text: string;
}

export interface SourceResponse {
  available: boolean;
  file: string;
  start: number;
  end: number;
  total_lines: number;
  truncated: boolean;
  lines: SourceLine[];
  text: string;
}

export interface GitDiff {
  files: string[];
  available: boolean;
}

export interface ClientCapabilities {
  source: boolean;
  gitDiff: boolean;
}

export interface DataClient {
  readonly mode: "http" | "wasm";
  readonly capabilities: ClientCapabilities;
  status(): Promise<IndexStatus>;
  search(query: string, kind?: string, limit?: number): Promise<{ hits: SymbolHit[] }>;
  arch(params: ArchParams): Promise<ArchitectureView>;
  contributing(src: string, dst: string, limit: number): Promise<{ links: PathEdge[] }>;
  butterfly(params: ButterflyParams): Promise<ButterflyView>;
  path(params: PathParams): Promise<PathSubgraph>;
  dsm(params: DsmParams): Promise<DsmView>;
  treemap(params: ViewFilters): Promise<TreemapView>;
  audit(): Promise<AuditOverlay>;
  impact(targets: string[], depth: number, limit: number): Promise<ImpactOverlay>;
  gitDiff(): Promise<GitDiff>;
  source(file: string, start: number, end: number): Promise<SourceResponse>;
}
