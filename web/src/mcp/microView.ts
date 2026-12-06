interface MicroNode {
  id: string;
  label: string;
  kind: string;
  file: string;
  line: number;
  depth: number;
  side: "inbound" | "focus" | "outbound" | "hub";
}

interface MicroEdge {
  src: string;
  dst: string;
  relation: string;
  file?: string;
  line?: number;
}

interface MicroPayload {
  version: 1;
  kind: string;
  title: string;
  nodes: MicroNode[];
  edges: MicroEdge[];
  truncated: boolean;
  recipe: Record<string, unknown>;
}

interface JsonRpcMessage {
  jsonrpc?: string;
  id?: number | string;
  method?: string;
  params?: unknown;
  result?: unknown;
}

const graph = document.querySelector<SVGSVGElement>("#graph")!;
const empty = document.querySelector<HTMLDivElement>("#empty")!;
const title = document.querySelector<HTMLElement>("#title")!;
const budget = document.querySelector<HTMLElement>("#budget")!;
const detail = document.querySelector<HTMLDivElement>("#detail")!;
const truncated = document.querySelector<HTMLElement>("#truncated")!;
let current: MicroPayload | null = null;
let workbenchUrl: string | null = null;
let nextId = 1;
const initializeId = nextId++;

function post(method: string, params: unknown, id?: number): void {
  const message: JsonRpcMessage = { jsonrpc: "2.0", method, params, ...(id === undefined ? {} : { id }) };
  window.parent.postMessage(message, "*");
}

function escape(value: unknown): string {
  return String(value).replace(/[&<>"']/g, (character) => ({
    "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;",
  })[character] ?? character);
}

function isPayload(value: unknown): value is MicroPayload {
  if (!value || typeof value !== "object") return false;
  const candidate = value as Partial<MicroPayload>;
  return Array.isArray(candidate.nodes) && Array.isArray(candidate.edges) && typeof candidate.title === "string";
}

function extractPayload(message: JsonRpcMessage): MicroPayload | null {
  if (!message.method?.includes("tool-result")) return null;
  const params = message.params as { structuredContent?: unknown; result?: { structuredContent?: unknown } } | undefined;
  const candidates = [params?.structuredContent, params?.result?.structuredContent];
  return candidates.find(isPayload) ?? null;
}

function recipeHash(recipe: Record<string, unknown>): string {
  const params = new URLSearchParams();
  const entries = Object.entries(recipe).sort(([left], [right]) => left.localeCompare(right));
  for (const [key, value] of entries) {
    if (value === null || value === undefined) continue;
    params.set(key, typeof value === "object" ? JSON.stringify(value) : String(value));
  }
  return params.toString();
}

function render(payload: MicroPayload): void {
  current = payload;
  title.textContent = payload.title;
  budget.textContent = `${payload.nodes.length} / 20 节点`;
  truncated.textContent = payload.truncated ? "已按微视图预算截断" : "";
  empty.hidden = payload.nodes.length > 0;
  const columns = new Map<string, number>();
  const ordered = [...payload.nodes].sort((left, right) => left.side.localeCompare(right.side) || left.depth - right.depth || left.id.localeCompare(right.id));
  const positions = new Map<string, { x: number; y: number; column: number }>();
  for (const node of ordered) {
    const column = node.side === "inbound" ? 0 : node.side === "focus" ? 1 : node.side === "outbound" ? 2 : 1;
    const row = columns.get(node.side) ?? 0;
    columns.set(node.side, row + 1);
    positions.set(node.id, { x: 20 + column * 250, y: 20 + row * 54, column });
  }
  const height = Math.max(180, ...ordered.map((node) => (positions.get(node.id)?.y ?? 0) + 60));
  graph.setAttribute("viewBox", `0 0 770 ${height}`);
  graph.style.height = `${Math.min(520, height)}px`;
  const markers = `<defs><marker id="arrow" markerWidth="8" markerHeight="8" refX="7" refY="3" orient="auto"><path d="M0,0 L0,6 L7,3 z" fill="#71859a"/></marker></defs>`;
  const lines = payload.edges.filter((edge) => positions.has(edge.src) && positions.has(edge.dst)).slice(0, 40).map((edge) => {
    const source = positions.get(edge.src)!;
    const target = positions.get(edge.dst)!;
    return `<path class="edge" d="M${source.x + 200},${source.y + 20} C${source.x + 225},${source.y + 20} ${target.x - 25},${target.y + 20} ${target.x},${target.y + 20}"><title>${escape(edge.relation)} ${escape(edge.file ?? "")}:${edge.line ?? 0}</title></path>`;
  }).join("");
  const nodes = ordered.map((node) => {
    const position = positions.get(node.id)!;
    return `<g class="node ${escape(node.side)}" data-id="${escape(node.id)}" transform="translate(${position.x},${position.y})"><rect width="200" height="42"/><text x="9" y="17">${escape(node.label)}</text><text class="sub" x="9" y="32">${escape(node.kind)} · d${node.depth}</text><title>${escape(node.id)}\n${escape(node.file)}:${node.line}</title></g>`;
  }).join("");
  graph.innerHTML = markers + lines + nodes;
  graph.querySelectorAll<SVGGElement>("g.node").forEach((element) => {
    element.addEventListener("click", () => {
      const node = payload.nodes.find((candidate) => candidate.id === element.dataset.id);
      if (node) detail.textContent = `${node.label} · ${node.kind}\n${node.file}:${node.line}\n${node.id}`;
    });
  });
}

window.addEventListener("message", (event: MessageEvent<JsonRpcMessage>) => {
  const message = event.data;
  if (!message || typeof message !== "object") return;
  if (message.id === initializeId && message.result && typeof message.result === "object") {
    const result = message.result as { workbenchUrl?: unknown };
    if (typeof result.workbenchUrl === "string") workbenchUrl = result.workbenchUrl;
  }
  const payload = extractPayload(message);
  if (payload) render(payload);
});

document.querySelector<HTMLButtonElement>("#open")!.addEventListener("click", () => {
  if (!current) return;
  const hash = recipeHash(current.recipe);
  const base = workbenchUrl ?? "codegraph://workbench/";
  const url = `${base.split("#")[0]}#${hash}`;
  post("ui/open-link", { url, recipe: current.recipe }, nextId++);
});

post("ui/initialize", { appInfo: { name: "codegraph-micro-view", version: "1" }, capabilities: {} }, initializeId);
