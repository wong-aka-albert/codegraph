import { describe, expect, it } from "vitest";
import type { EventsView } from "../api/types";
import {
  EVENT_BUS_ID,
  EVENT_CHANNEL_SIZE,
  EVENT_PARTY_SIZE,
  eventsEdgeLinks,
  eventsLayoutGraph,
} from "./eventsLayout";

const view: EventsView = {
  summary: {
    total_channels: 2,
    connected_count: 1,
    unconsumed_count: 0,
    orphan_consumer_count: 1,
    publisher_count: 1,
    consumer_count: 2,
  },
  publisher_groups: [
    { id: "publisher:crates/a", label: "crates/a", path: "crates/a", channel_count: 1, party_count: 1 },
  ],
  consumer_groups: [
    { id: "consumer:crates/b", label: "crates/b", path: "crates/b", channel_count: 1, party_count: 1 },
    { id: "consumer:crates/c", label: "crates/c", path: "crates/c", channel_count: 1, party_count: 1 },
  ],
  channels: [
    {
      id: "event:kafka:order.created",
      broker: "kafka",
      topic: "order.created",
      label: "kafka:order.created",
      health: "connected",
      file: "docs/asyncapi.json",
      line: 4,
      signature: "publish",
      publisher_count: 1,
      consumer_count: 1,
    },
    {
      id: "event:bus:audit",
      broker: "bus",
      topic: "audit",
      label: "bus:audit",
      health: "unconsumed",
      file: "src/audit.rs",
      line: 8,
      publisher_count: 0,
      consumer_count: 0,
    },
  ],
  parties: [
    {
      side: "publisher",
      container_id: "publisher:crates/a",
      id: "crates/a/src/publish.rs::send",
      label: "send",
      kind: "function",
      file: "crates/a/src/publish.rs",
      line: 12,
    },
    {
      side: "consumer",
      container_id: "consumer:crates/b",
      id: "crates/b/src/consume.rs::handle",
      label: "handle",
      kind: "function",
      file: "crates/b/src/consume.rs",
      line: 22,
    },
    {
      side: "consumer",
      container_id: "consumer:crates/c",
      id: "crates/c/src/legacy.rs::on_old",
      label: "on_old",
      kind: "function",
      file: "crates/c/src/legacy.rs",
      line: 30,
    },
  ],
  edges: [
    {
      src: "crates/a/src/publish.rs::send",
      dst: "event:kafka:order.created",
      relation: "publishes_event",
      confidence: "EXTRACTED",
      file: "crates/a/src/publish.rs",
      line: 12,
    },
    {
      src: "event:kafka:order.created",
      dst: "crates/b/src/consume.rs::handle",
      relation: "subscribes_event",
      confidence: "EXTRACTED",
      file: "crates/b/src/consume.rs",
      line: 22,
    },
    // 两端缺一:通道不存在 → 丢。
    {
      src: "event:kafka:ghost",
      dst: "crates/b/src/consume.rs::handle",
      relation: "subscribes_event",
      confidence: "EXTRACTED",
      file: "crates/b/src/consume.rs",
      line: 23,
    },
    // 参与方不在 parties 里 → 丢。
    {
      src: "event:bus:audit",
      dst: "crates/c/src/legacy.rs::ghost",
      relation: "subscribes_event",
      confidence: "EXTRACTED",
      file: "crates/c/src/legacy.rs",
      line: 31,
    },
  ],
  truncated: false,
  total_count: 2,
  hints: [],
};

describe("视图 11 布局输入", () => {
  it("只保留两端都存在的事件边,命名空间按侧别隔离", () => {
    const links = eventsEdgeLinks(view);
    expect(links).toHaveLength(2);
    expect(links[0]).toMatchObject({
      source: "pub:crates/a/src/publish.rs::send",
      target: "event:kafka:order.created",
    });
    expect(links[1]).toMatchObject({
      source: "event:kafka:order.created",
      target: "sub:crates/b/src/consume.rs::handle",
    });
  });

  it("根图是三列:发布方容器 + 通道总线 + 消费方容器", () => {
    const graph = eventsLayoutGraph(view);
    const ids = graph.children?.map((child) => child.id) ?? [];
    expect(ids).toEqual([
      "pub-container:publisher:crates/a",
      EVENT_BUS_ID,
      "sub-container:consumer:crates/b",
      "sub-container:consumer:crates/c",
    ]);
    const bus = graph.children?.find((child) => child.id === EVENT_BUS_ID);
    expect(bus?.children).toHaveLength(2);
    expect(bus?.children?.[0]).toMatchObject({
      id: "event:kafka:order.created",
      width: EVENT_CHANNEL_SIZE.width,
      height: EVENT_CHANNEL_SIZE.height,
    });
    const publisher = graph.children?.[0];
    expect(publisher?.children?.[0]).toMatchObject({
      id: "pub:crates/a/src/publish.rs::send",
      width: EVENT_PARTY_SIZE.width,
    });
  });

  it("根图边与链接一一对应", () => {
    const graph = eventsLayoutGraph(view);
    expect(graph.edges).toHaveLength(2);
    expect(graph.edges?.[0]).toMatchObject({
      id: "e0",
      sources: ["pub:crates/a/src/publish.rs::send"],
      targets: ["event:kafka:order.created"],
    });
  });
});