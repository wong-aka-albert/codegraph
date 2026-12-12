import { describe, expect, it, vi } from "vitest";
import {
  MAX_SOURCE_WINDOW_LINES,
  RemoteSource,
  normalizeSourceTemplate,
  remoteSourceUrl,
  sliceWindow,
  splitLines,
} from "./remoteSource";

const TEMPLATE = "https://raw.githubusercontent.com/o/r/refs/heads/main/{path}";

function fetchOf(routes: Record<string, string | { status: number; body?: string }>) {
  const calls: string[] = [];
  const impl = vi.fn(async (input: RequestInfo | URL) => {
    const url = String(input);
    calls.push(url);
    const route = routes[url];
    if (route === undefined) return new Response("not found", { status: 404 });
    if (typeof route === "string") {
      return new Response(route, {
        status: 200,
        headers: { "content-length": String(route.length) },
      });
    }
    return new Response(route.body ?? "", { status: route.status });
  });
  return { calls, impl: impl as unknown as typeof fetch };
}

describe("remoteSourceUrl / normalizeSourceTemplate", () => {
  it("把 file 填进 {path}，保留斜杠", () => {
    expect(remoteSourceUrl(TEMPLATE, "crates/a/src/main.rs")).toBe(
      "https://raw.githubusercontent.com/o/r/refs/heads/main/crates/a/src/main.rs",
    );
  });

  it("空格、#、? 与 Windows 反斜杠都被正确处理", () => {
    expect(remoteSourceUrl(TEMPLATE, "docs/my file#1?.rs")).toBe(
      "https://raw.githubusercontent.com/o/r/refs/heads/main/docs/my%20file%231%3F.rs",
    );
    expect(remoteSourceUrl(TEMPLATE, "crates\\a\\main.rs")).toContain("/crates/a/main.rs");
  });

  it("模板必须含 {path}，否则视为未配置", () => {
    expect(normalizeSourceTemplate(null)).toBeNull();
    expect(normalizeSourceTemplate("  ")).toBeNull();
    expect(normalizeSourceTemplate("https://example.com/raw/main")).toBeNull();
    expect(normalizeSourceTemplate(`  ${TEMPLATE}  `)).toBe(TEMPLATE);
  });
});

describe("splitLines", () => {
  it("与 Rust str::lines() 对齐：结尾换行不多算一行", () => {
    expect(splitLines("a\nb\n")).toEqual(["a", "b"]);
    expect(splitLines("a\r\nb")).toEqual(["a", "b"]);
    expect(splitLines("a\n\n")).toEqual(["a", ""]);
    expect(splitLines("")).toEqual([]);
    expect(splitLines("a")).toEqual(["a"]);
  });
});

describe("sliceWindow", () => {
  const all = ["l1", "l2", "l3"];

  it("行号 1 基、窗口端点与 truncated 与 Bridge 一致", () => {
    const result = sliceWindow("a.rs", all, 1, 2);
    expect(result.lines).toEqual([
      { number: 1, text: "l1" },
      { number: 2, text: "l2" },
    ]);
    expect(result).toMatchObject({
      available: true,
      start: 1,
      end: 2,
      total_lines: 3,
      truncated: true,
      text: "l1\nl2",
    });
    expect(sliceWindow("a.rs", all, 2, 99)).toMatchObject({
      start: 2,
      end: 3,
      truncated: false,
    });
  });

  it("起点越过文件尾：空窗口且不报 truncated", () => {
    const result = sliceWindow("a.rs", all, 99, 120);
    expect(result.lines).toEqual([]);
    expect(result).toMatchObject({ end: 3, total_lines: 3, truncated: false, text: "" });
  });

  it("单次窗口不超过 2000 行", () => {
    const many = Array.from({ length: 3000 }, (_, index) => `line ${index + 1}`);
    const result = sliceWindow("a.rs", many, 1, 100_000);
    expect(result.lines).toHaveLength(MAX_SOURCE_WINDOW_LINES);
    expect(result.end).toBe(MAX_SOURCE_WINDOW_LINES);
    expect(result.truncated).toBe(true);
  });
});

describe("RemoteSource", () => {
  it("同一文件的多个窗口只抓一次；切走再切回命中切片缓存", async () => {
    const { calls, impl } = fetchOf({
      [remoteSourceUrl(TEMPLATE, "a.rs")]: "a1\na2\na3\na4\n",
      [remoteSourceUrl(TEMPLATE, "b.rs")]: "b1\n",
    });
    const remote = new RemoteSource(TEMPLATE, undefined, impl);

    await expect(remote.source("a.rs", 1, 2)).resolves.toMatchObject({
      available: true,
      total_lines: 4,
      start: 1,
      end: 2,
    });
    await expect(remote.source("a.rs", 3, 4)).resolves.toMatchObject({ start: 3, end: 4 });
    expect(calls).toHaveLength(1);

    await remote.source("b.rs", 1, 1);
    expect(calls).toHaveLength(2);

    // 回到 a.rs 的已看窗口：走切片缓存，不再发请求。
    await remote.source("a.rs", 1, 2);
    expect(calls).toHaveLength(2);
  });

  it("404 降级为 available:false，且失败不进缓存可重试", async () => {
    const { calls, impl } = fetchOf({});
    const remote = new RemoteSource(TEMPLATE, undefined, impl);

    const missing = await remote.source("ghost.rs", 1, 10);
    expect(missing.available).toBe(false);
    expect(missing.lines).toEqual([]);
    expect(missing.total_lines).toBe(0);

    await remote.source("ghost.rs", 1, 10);
    expect(calls).toHaveLength(2);
  });

  it("声明体积超限即放弃内联，不给「只给窗口」的半状态", async () => {
    const impl = vi.fn(async () => new Response("tiny", {
      status: 200,
      headers: { "content-length": String(4 * 1024 * 1024) },
    }));
    const remote = new RemoteSource(TEMPLATE, undefined, impl as unknown as typeof fetch);
    const result = await remote.source("huge.rs", 1, 10);
    expect(result.available).toBe(false);
    expect(result.lines).toEqual([]);
  });
});

// 在线验证：默认跳过，`KARTA_LIVE=1 pnpm test` 时打真实 GitHub。
describe.runIf(process.env.KARTA_LIVE === "1")("在线：wong-aka-albert/karta 真实文件", () => {
  const LIVE = "https://raw.githubusercontent.com/wong-aka-albert/karta/refs/heads/main/{path}";

  it("抓到 Cargo.toml，与直接下载逐行一致，且支持跨域", async () => {
    const url = remoteSourceUrl(LIVE, "Cargo.toml");
    const direct = await fetch(url);
    expect(direct.ok).toBe(true);
    expect(direct.headers.get("access-control-allow-origin")).toBe("*");
    const expected = splitLines(await direct.text());
    expect(expected.length).toBeGreaterThan(10);

    let requests = 0;
    const counting = (async (...args: Parameters<typeof fetch>) => {
      requests += 1;
      return fetch(...args);
    }) as typeof fetch;
    const remote = new RemoteSource(LIVE, undefined, counting);

    const head = await remote.source("Cargo.toml", 1, 5);
    expect(head.available).toBe(true);
    expect(head.total_lines).toBe(expected.length);
    expect(head.lines.map((line) => line.text)).toEqual(expected.slice(0, 5));

    // 上下文窗口：同一文件不再发请求，行号与内容都对得上。
    const tail = await remote.source("Cargo.toml", 6, 12);
    expect(tail.lines.map((line) => line.number)).toEqual([6, 7, 8, 9, 10, 11, 12]);
    expect(tail.lines.map((line) => line.text)).toEqual(expected.slice(5, 12));
    expect(requests).toBe(1);
  }, 30_000);

  it("仓库里不存在的路径按降级处理", async () => {
    // 先证明真的打到了源站：否则网络错误也会被降级成 available:false，用例会假通过。
    const direct = await fetch(remoteSourceUrl(LIVE, "crates/does-not-exist/ghost.rs"));
    expect(direct.status).toBe(404);
    const remote = new RemoteSource(LIVE);
    const missing = await remote.source("crates/does-not-exist/ghost.rs", 1, 5);
    expect(missing.available).toBe(false);
  }, 30_000);
});
