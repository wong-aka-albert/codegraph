import { describe, expect, it } from "vitest";
import type {
  ContractEdge,
  ContractEndpointCard,
  ContractPartyNode,
  ContractsView,
} from "../api/types";
import {
  CONTRACTS_EDGE_BUDGET,
  CONTRACTS_NODE_BUDGET,
  callersForEndpoint,
  contractActiveNodeCount,
  contractBudgetError,
  contractContainerKey,
  contractEdgeTitle,
  contractEndpointTitle,
  contractHealthLabel,
  contractPartyKey,
  contractProtocolLabel,
  handlersForEndpoint,
  hasContractFilters,
  healthFilterOf,
  healthOfFilter,
  inspectorFromEndpoint,
  inspectorFromParty,
  isFlowEntryHandler,
  pathEdgeFromContractEdge,
  toggleProtocol,
} from "./contractsShared";

const endpoint: ContractEndpointCard = {
  id: "endpoint:http:GET:/api/view/arch",
  protocol: "http",
  method: "GET",
  path: "/api/view/arch",
  label: "GET /api/view/arch",
  health: "connected",
  file: "crates/codegraph-viz-server/src/api.rs",
  line: 10,
  caller_count: 1,
  handler_count: 1,
};

const client: ContractPartyNode = {
  side: "client",
  container_id: "container:web",
  id: "web/src/api/client.ts::HttpBridgeClient::arch",
  label: "HttpBridgeClient::arch",
  kind: "method",
  file: "web/src/api/client.ts",
  line: 38,
};

const server: ContractPartyNode = {
  side: "server",
  container_id: "container:crates/codegraph-viz-server",
  id: "crates/codegraph-viz-server/src/api.rs::Bridge::api",
  label: "Bridge::api",
  kind: "function",
  file: "crates/codegraph-viz-server/src/api.rs",
  line: 12,
};

const callEdge: ContractEdge = {
  src: client.id,
  dst: endpoint.id,
  relation: "calls_endpoint",
  confidence: "EXTRACTED",
  file: "web/src/api/client.ts",
  line: 39,
};

const handleEdge: ContractEdge = {
  src: endpoint.id,
  dst: server.id,
  relation: "handled_by",
  confidence: "EXTRACTED",
  file: "crates/codegraph-viz-server/src/api.rs",
  line: 11,
};

function view(overrides: Partial<ContractsView> = {}): ContractsView {
  return {
    summary: {
      total_endpoints: 1,
      connected_count: 1,
      dangling_client_count: 0,
      orphan_server_count: 0,
    },
    client_groups: [{ id: "container:web", label: "web", path: "web", endpoint_count: 1, party_count: 1 }],
    server_groups: [{
      id: "container:crates/codegraph-viz-server",
      label: "codegraph-viz-server",
      path: "crates/codegraph-viz-server",
      endpoint_count: 1,
      party_count: 1,
    }],
    endpoints: [endpoint],
    parties: [client, server],
    edges: [callEdge, handleEdge],
    truncated: false,
    total_count: 1,
    ...overrides,
  };
}

describe("契约协议与健康态文案", () => {
  it("协议徽章与健康态颜色语义稳定", () => {
    expect(contractProtocolLabel("http")).toBe("HTTP");
    expect(contractProtocolLabel("rpc")).toBe("RPC");
    expect(contractProtocolLabel("mcp")).toBe("MCP");
    expect(contractHealthLabel("connected")).toEqual({
      icon: "✓",
      text: "已联通",
      className: "connected",
    });
    expect(contractHealthLabel("dangling_client")).toEqual({
      icon: "⚠",
      text: "悬空调用",
      className: "dangling_client",
    });
    expect(contractHealthLabel("orphan_server")).toEqual({
      icon: "○",
      text: "无站内调用方",
      className: "orphan_server",
    });
    expect(contractEndpointTitle(endpoint)).toBe("GET /api/view/arch");
    expect(contractEndpointTitle({ path: "tools/list" })).toBe("tools/list");
  });
});

describe("契约健康态与协议筛选", () => {
  it("全部/仅已联通/仅漂移或孤立 与 core health 数组一一对应", () => {
    expect(healthFilterOf([])).toBe("all");
    expect(healthFilterOf(["connected"])).toBe("connected");
    expect(healthFilterOf(["orphan_server", "dangling_client"])).toBe("drift");
    expect(healthFilterOf(["orphan_server"])).toBe("all");
    expect(healthOfFilter("all")).toEqual([]);
    expect(healthOfFilter("connected")).toEqual(["connected"]);
    expect(healthOfFilter("drift")).toEqual(["dangling_client", "orphan_server"]);
  });

  it("协议胶囊：全部→单选→多选→取消，选满三协议规范化为全部", () => {
    expect(toggleProtocol([], "http")).toEqual(["http"]);
    expect(toggleProtocol(["http"], "http")).toEqual([]);
    expect(toggleProtocol(["http"], "mcp")).toEqual(["http", "mcp"]);
    expect(toggleProtocol(["rpc"], "http")).toEqual(["http", "rpc"]);
    expect(toggleProtocol(["http", "rpc"], "mcp")).toEqual([]);
    expect(toggleProtocol(["http", "mcp"], "mcp")).toEqual(["http"]);
    expect(toggleProtocol(["rpc"], "rpc")).toEqual([]);
  });

  it("工具栏能区分「没有契约」与「筛掉了」", () => {
    const base = {
      contractProtocols: [] as const,
      contractHealth: [] as const,
      contractScope: null,
      contractPathPrefix: null,
    };
    expect(hasContractFilters({ ...base, contractProtocols: [] })).toBe(false);
    expect(hasContractFilters({ ...base, contractProtocols: ["mcp"] })).toBe(true);
    expect(hasContractFilters({ ...base, contractHealth: ["connected"] })).toBe(true);
    expect(hasContractFilters({ ...base, contractScope: "web" })).toBe(true);
    expect(hasContractFilters({ ...base, contractPathPrefix: "/api/" })).toBe(true);
  });
});

describe("契约参与者与 Handler 联动", () => {
  it("左右两侧同名模块通过命名空间隔离", () => {
    expect(contractPartyKey(client)).toBe(`client:${client.id}`);
    expect(contractPartyKey(server)).toBe(`server:${server.id}`);
    expect(contractContainerKey("client", "container:web")).toBe("client:container:web");
    expect(contractContainerKey("server", "container:web")).toBe("server:container:web");
  });

  it("由真实边反推调用方与处理方，空结果不伪造", () => {
    expect(callersForEndpoint(view(), endpoint.id)).toEqual([client]);
    expect(handlersForEndpoint(view(), endpoint.id)).toEqual([server]);
    expect(callersForEndpoint(view(), "endpoint:http:GET:/api/missing")).toEqual([]);
    expect(handlersForEndpoint(view({ edges: [callEdge] }), endpoint.id)).toEqual([]);
    expect(handlersForEndpoint(view({ parties: [client] }), endpoint.id)).toEqual([]);
  });

  it("只有服务端函数/方法可以展开执行流", () => {
    expect(isFlowEntryHandler(server)).toBe(true);
    expect(isFlowEntryHandler({ ...server, kind: "method" })).toBe(true);
    expect(isFlowEntryHandler({ ...server, kind: "file" })).toBe(false);
    expect(isFlowEntryHandler(client)).toBe(false);
  });

  it("端点/参与方 Inspector 与边证据映射到真实 file:line", () => {
    expect(inspectorFromEndpoint(endpoint)).toEqual({
      id: endpoint.id,
      label: endpoint.label,
      kind: "api_endpoint",
      file: endpoint.file,
      line: endpoint.line,
      end_line: endpoint.line,
    });
    expect(inspectorFromParty(server)).toEqual({
      id: server.id,
      label: server.label,
      kind: server.kind,
      file: server.file,
      line: server.line,
      end_line: server.line,
    });
    expect(pathEdgeFromContractEdge(callEdge)).toEqual({
      src: client.id,
      dst: endpoint.id,
      relation: "calls_endpoint",
      confidence: "EXTRACTED",
      file: "web/src/api/client.ts",
      line: 39,
    });
    const noFile = pathEdgeFromContractEdge({
      src: callEdge.src,
      dst: callEdge.dst,
      relation: callEdge.relation,
      confidence: callEdge.confidence,
      line: callEdge.line,
    });
    expect("file" in noFile).toBe(false);
    expect(contractEdgeTitle(callEdge)).toContain("客户端调用");
    expect(contractEdgeTitle(handleEdge)).toContain("路由绑定");
  });
});

describe("契约视图预算护栏", () => {
  it("节点与边超预算时给出明确拒绝原因", () => {
    const base = view();
    expect(contractActiveNodeCount(base)).toBe(6);
    expect(contractBudgetError(base)).toBeNull();

    const manyParties = Array.from(
      { length: CONTRACTS_NODE_BUDGET },
      (_, index): ContractPartyNode => ({
        ...client,
        id: `web/src/api/client.ts::fn${index}`,
        label: `fn${index}`,
      }),
    );
    const tooManyNodes = view({ parties: manyParties });
    expect(contractActiveNodeCount(tooManyNodes)).toBeGreaterThan(CONTRACTS_NODE_BUDGET);
    expect(contractBudgetError(tooManyNodes)).toContain("活跃节点");

    const tooManyEdges = view({
      edges: Array.from({ length: CONTRACTS_EDGE_BUDGET + 1 }, () => callEdge),
    });
    expect(contractBudgetError(tooManyEdges)).toContain("契约边");
  });
});