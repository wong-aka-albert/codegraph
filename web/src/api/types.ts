export type Relation =
  | "contains"
  | "calls"
  | "references"
  | "has_field"
  | "imports"
  | "implements"
  | "inherits"
  | "uses"
  | "defines";

export type Confidence = "EXTRACTED" | "INFERRED";
export type ViewKind = "architecture" | "flow" | "domain" | "butterfly" | "path" | "dsm" | "treemap";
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

export type FlowLaneGranularity = "group" | "file";
export type FlowEdgeKind = "call" | "back_edge" | "revisit";
export type EntryKind = "binary_main" | "handler_pattern" | "public_api_root";

export interface FlowParams extends ViewFilters {
  entry: string | null;
  granularity: FlowLaneGranularity;
  max_depth: number;
  max_steps: number;
  max_nodes: number;
  max_visited: number;
  collapse_same_lane: boolean;
  collapse_fanout_over: number;
}

export interface EntryCandidate {
  id: string;
  label: string;
  kind: string;
  entry_kind: EntryKind;
  file: string;
  line: number;
  group: string;
  signature?: string;
  reachable_groups: number;
  out_degree: number;
}

export interface FlowLane {
  id: string;
  label: string;
  path: string;
  file_count: number;
  step_count: number;
}

export interface FlowNode {
  id: string;
  label: string;
  kind: string;
  lane_id: string;
  file: string;
  line: number;
  end_line: number;
  signature?: string;
  depth: number;
  is_test: boolean;
  is_utility: boolean;
  expanded_children: boolean;
}

export interface FlowStep {
  step_index: number;
  call_order: string;
  depth: number;
  src: string;
  dst: string;
  src_lane: string;
  dst_lane: string;
  cross_lane: boolean;
  edge_kind: FlowEdgeKind;
  confidence: Confidence;
  file: string;
  line: number;
}

export interface EntryFlowView {
  entry: EntryCandidate | null;
  candidates: EntryCandidate[];
  lanes: FlowLane[];
  nodes: FlowNode[];
  steps: FlowStep[];
  truncated: boolean;
  truncate_reason: string | null;
}

export type DomainRole = "port" | "adapter" | "state_enum" | "alias" | "entity";
export type DomainEdgeKind = "has_field" | "implements" | "inherits" | "references";

export interface DomainParams extends ViewFilters {
  scope: string | null;
  limit: number;
  hide_isolated: boolean;
  hide_scaffolding: boolean;
  include_signature_refs: boolean;
}

export interface DomainContainer {
  id: string;
  label: string;
  path: string;
  type_count: number;
}

export interface DomainTypeNode {
  id: string;
  label: string;
  kind: string;
  role: DomainRole;
  container_id: string;
  file: string;
  line: number;
  end_line: number;
  signature?: string;
  group: string;
  method_count: number;
  sample_methods: string[];
  field_out_count: number;
  impl_count: number;
  in_degree: number;
  out_degree: number;
  is_external_to_scope: boolean;
}

export interface DomainEdge {
  src: string;
  dst: string;
  kind: DomainEdgeKind;
  count: number;
  confidence: Confidence;
  sample_locations: PathEdge[];
}

export interface DomainModelView {
  scope: string | null;
  containers: DomainContainer[];
  nodes: DomainTypeNode[];
  edges: DomainEdge[];
  isolated_types: AuditSymbol[];
  truncated: boolean;
  total_type_count: number;
  fallback_from_references: boolean;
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
  flow(params: FlowParams): Promise<EntryFlowView>;
  domain(params: DomainParams): Promise<DomainModelView>;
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
