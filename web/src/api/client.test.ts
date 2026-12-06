import { afterEach, describe, expect, it, vi } from "vitest";
import type { ContractParams, ContractsView, DataModelParams, DataModelView } from "./types";
import {
  HttpBridgeClient,
  contractOptions,
  contractQuery,
  dataModelFromWasm,
  dataModelOptions,
  dataModelQuery,
} from "./client";

const view: ContractsView = {
  summary: {
    total_endpoints: 0,
    connected_count: 0,
    dangling_client_count: 0,
    orphan_server_count: 0,
  },
  client_groups: [],
  server_groups: [],
  endpoints: [],
  parties: [],
  edges: [],
  truncated: false,
  total_count: 0,
};

function params(overrides: Partial<ContractParams> = {}): ContractParams {
  return {
    hide_tests: false,
    extracted_only: true,
    relations: ["calls_endpoint", "handled_by"],
    protocols: ["http", "mcp"],
    health: ["connected", "dangling_client"],
    scope: "crates/codegraph-viz-server",
    path_prefix: "/api/",
    limit: 40,
    ...overrides,
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("HttpBridgeClient.contracts", () => {
  it("查询串与 Bridge /api/view/contracts 口径一致", async () => {
    const urls: string[] = [];
    vi.stubGlobal("fetch", async (input: RequestInfo | URL) => {
      urls.push(String(input));
      return new Response(JSON.stringify(view), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    });

    const client = new HttpBridgeClient();
    await expect(client.contracts(params())).resolves.toEqual(view);
    expect(urls).toHaveLength(1);

    const url = new URL(urls[0]!, "http://localhost");
    expect(url.pathname).toBe("/api/view/contracts");
    expect(url.searchParams.get("protocols")).toBe("http,mcp");
    expect(url.searchParams.get("health")).toBe("connected,dangling_client");
    expect(url.searchParams.get("scope")).toBe("crates/codegraph-viz-server");
    expect(url.searchParams.get("path_prefix")).toBe("/api/");
    expect(url.searchParams.get("limit")).toBe("40");
    expect(url.searchParams.get("hide_tests")).toBe("false");
    expect(url.searchParams.get("extracted_only")).toBe("true");
    expect(url.searchParams.get("relations")).toBe("calls_endpoint,handled_by");
  });

  it("空协议/健康态与空 scope 不写进 URL，limit 默认仍显式传递", async () => {
    const urls: string[] = [];
    vi.stubGlobal("fetch", async (input: RequestInfo | URL) => {
      urls.push(String(input));
      return new Response(JSON.stringify(view), { status: 200 });
    });
    const client = new HttpBridgeClient();
    await client.contracts(params({
      protocols: [],
      health: [],
      scope: null,
      path_prefix: null,
      limit: 100,
    }));
    const url = new URL(urls[0]!, "http://localhost");
    expect(url.searchParams.has("protocols")).toBe(false);
    expect(url.searchParams.has("health")).toBe(false);
    expect(url.searchParams.has("scope")).toBe(false);
    expect(url.searchParams.has("path_prefix")).toBe(false);
    expect(url.searchParams.get("limit")).toBe("100");
  });
});

describe("WASM ContractOptions 口径", () => {
  it("组装 core ContractOptions 的 filters/protocols/health/scope/path_prefix/limit", () => {
    const source = params();
    expect(contractOptions(source)).toEqual({
      filters: {
        hide_tests: false,
        extracted_only: true,
        relations: ["calls_endpoint", "handled_by"],
      },
      protocols: ["http", "mcp"],
      health: ["connected", "dangling_client"],
      scope: "crates/codegraph-viz-server",
      path_prefix: "/api/",
      limit: 40,
    });
  });

  it("不把协议/健康态数组共享给引擎，也不混入 Bridge 专用扁平字段", () => {
    const source = params();
    const options = contractOptions(source);
    options.protocols.push("rpc");
    options.health.push("orphan_server");
    expect(source.protocols).toEqual(["http", "mcp"]);
    expect(source.health).toEqual(["connected", "dangling_client"]);
    expect(Object.keys(options).sort()).toEqual([
      "filters",
      "health",
      "limit",
      "path_prefix",
      "protocols",
      "scope",
    ]);
  });

  it("Bridge 扁平查询与 WASM 嵌套 options 来自同一份参数", () => {
    const source = params({ protocols: [], health: [], scope: null, path_prefix: null });
    const query = contractQuery(source);
    expect(query.protocols).toEqual([]);
    expect(query.health).toEqual([]);
    expect(query.scope).toBeNull();
    expect(query.path_prefix).toBeNull();
    expect(query.limit).toBe(40);
    expect(contractOptions(source).filters).toEqual({
      hide_tests: source.hide_tests,
      extracted_only: source.extracted_only,
      relations: source.relations,
    });
  });
});

describe("HttpBridgeClient.dataModel", () => {
  function dataParams(overrides: Partial<DataModelParams> = {}): DataModelParams {
    return {
      hide_tests: true,
      extracted_only: false,
      relations: ["reads_table", "writes_table", "foreign_key"],
      mode: "erd",
      focus_table: "table:orders",
      scope: "crates/orders",
      shared_writes_only: true,
      erd_hops: 2,
      limit: 80,
      ...overrides,
    };
  }

  function dataView(): DataModelView {
    return {
      mode: "ownership",
      erd_hops: 1,
      summary: {
        total_tables: 1,
        shared_write_count: 1,
        implicit_count: 0,
        single_owner_count: 0,
        read_only_count: 0,
        foreign_key_count: 0,
      },
      containers: [],
      tables: [],
      parties: [],
      edges: [],
      truncated: false,
      total_count: 1,
      hints: [],
    };
  }

  it("查询串与 Bridge /api/view/data 口径一致，返回正式 DataModelView", async () => {
    const urls: string[] = [];
    const payload = dataView();
    vi.stubGlobal("fetch", async (input: RequestInfo | URL) => {
      urls.push(String(input));
      return new Response(JSON.stringify(payload), {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    });

    const client = new HttpBridgeClient();
    await expect(client.dataModel(dataParams())).resolves.toEqual(payload);
    const url = new URL(urls[0]!, "http://localhost");
    expect(url.pathname).toBe("/api/view/data");
    expect(url.searchParams.get("mode")).toBe("erd");
    expect(url.searchParams.get("focus_table")).toBe("table:orders");
    expect(url.searchParams.get("scope")).toBe("crates/orders");
    expect(url.searchParams.get("shared_writes_only")).toBe("true");
    expect(url.searchParams.get("erd_hops")).toBe("2");
    expect(url.searchParams.get("limit")).toBe("80");
    expect(url.searchParams.get("hide_tests")).toBe("true");
    expect(url.searchParams.get("extracted_only")).toBe("false");
    expect(url.searchParams.get("relations")).toBe(
      "reads_table,writes_table,foreign_key",
    );
  });

  it("默认口径（ownership / 无焦点 / 无 scope / 不只看共写）不写入空参数", async () => {
    const urls: string[] = [];
    vi.stubGlobal("fetch", async (input: RequestInfo | URL) => {
      urls.push(String(input));
      return new Response(JSON.stringify(dataView()), { status: 200 });
    });
    const client = new HttpBridgeClient();
    await client.dataModel(dataParams({
      mode: "ownership",
      focus_table: null,
      scope: null,
      shared_writes_only: false,
      erd_hops: 1,
      limit: 80,
    }));
    const url = new URL(urls[0]!, "http://localhost");
    expect(url.searchParams.get("mode")).toBe("ownership");
    expect(url.searchParams.has("focus_table")).toBe(false);
    expect(url.searchParams.has("scope")).toBe(false);
    expect(url.searchParams.get("shared_writes_only")).toBe("false");
    expect(url.searchParams.get("erd_hops")).toBe("1");
    expect(url.searchParams.get("limit")).toBe("80");
  });
});

describe("WASM DataModelOptions 口径", () => {
  it("组装 core DataModelOptions 的 filters/mode/focus_table/scope/shared_writes_only/erd_hops/limit", () => {
    const source: DataModelParams = {
      hide_tests: true,
      extracted_only: true,
      relations: ["reads_table", "writes_table", "foreign_key"],
      mode: "ownership",
      focus_table: null,
      scope: "web",
      shared_writes_only: false,
      erd_hops: 1,
      limit: 60,
    };
    expect(dataModelOptions(source)).toEqual({
      filters: {
        hide_tests: true,
        extracted_only: true,
        relations: ["reads_table", "writes_table", "foreign_key"],
      },
      mode: "ownership",
      focus_table: null,
      scope: "web",
      shared_writes_only: false,
      erd_hops: 1,
      limit: 60,
    });
  });

  it("不把关系数组共享给引擎，也不混入 Bridge 专用扁平字段", () => {
    const source: DataModelParams = {
      hide_tests: false,
      extracted_only: false,
      relations: ["reads_table"],
      mode: "erd",
      focus_table: "table:orders",
      scope: null,
      shared_writes_only: true,
      erd_hops: 2,
      limit: 10,
    };
    const options = dataModelOptions(source);
    options.filters.relations.push("foreign_key");
    options.scope = "changed";
    expect(source.relations).toEqual(["reads_table"]);
    expect(source.scope).toBeNull();
    expect(Object.keys(options).sort()).toEqual([
      "erd_hops",
      "filters",
      "focus_table",
      "limit",
      "mode",
      "scope",
      "shared_writes_only",
    ]);
  });

  it("Bridge 扁平查询与 WASM 嵌套 options 来自同一份参数", () => {
    const source: DataModelParams = {
      hide_tests: true,
      extracted_only: false,
      relations: ["reads_table", "writes_table", "foreign_key"],
      mode: "erd",
      focus_table: "table:orders",
      scope: null,
      shared_writes_only: false,
      erd_hops: 2,
      limit: 80,
    };
    const query = dataModelQuery(source);
    const options = dataModelOptions(source);
    expect(query.mode).toBe(options.mode);
    expect(query.focus_table).toBe(options.focus_table);
    expect(query.scope).toBeNull();
    expect(query.shared_writes_only).toBe(false);
    expect(query.erd_hops).toBe(2);
    expect(query.limit).toBe(80);
    expect(options.filters).toEqual({
      hide_tests: source.hide_tests,
      extracted_only: source.extracted_only,
      relations: source.relations,
    });
  });

  it("WASM 侧调用真实的 data_model 导出，参数结构与 core DataModelOptions 一致", () => {
    const payload: DataModelView = {
      mode: "erd",
      erd_hops: 2,
      summary: {
        total_tables: 0,
        shared_write_count: 0,
        implicit_count: 0,
        single_owner_count: 0,
        read_only_count: 0,
        foreign_key_count: 0,
      },
      containers: [],
      tables: [],
      parties: [],
      edges: [],
      truncated: false,
      total_count: 0,
      hints: ["焦点表 table:ghosts 不在索引里;当前图共有 0 张表。"],
    };
    const calls: string[] = [];
    const engine = {
      data_model: (options: string) => {
        calls.push(options);
        return JSON.stringify(payload);
      },
    };
    const source: DataModelParams = {
      hide_tests: true,
      extracted_only: false,
      relations: ["reads_table", "writes_table", "foreign_key"],
      mode: "erd",
      focus_table: "table:ghosts",
      scope: null,
      shared_writes_only: false,
      erd_hops: 2,
      limit: 40,
    };
    expect(dataModelFromWasm(engine, source)).toEqual(payload);
    expect(calls).toHaveLength(1);
    expect(JSON.parse(calls[0]!)).toEqual(dataModelOptions(source));
    // 参数结构逐字段对齐 core：不夹带 Bridge 的扁平字段。
    expect(Object.keys(JSON.parse(calls[0]!) as object).sort()).toEqual([
      "erd_hops",
      "filters",
      "focus_table",
      "limit",
      "mode",
      "scope",
      "shared_writes_only",
    ]);
  });
});