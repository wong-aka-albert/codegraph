import { useEffect, useRef, useState } from "react";
import type { ElkNode } from "elkjs/lib/elk-api";
import { LatestRequest } from "./race";
import type { LayoutEdgeRoute, LayoutFailure, LayoutPosition, LayoutSuccess } from "./types";

interface LayoutState {
  positions: Record<string, LayoutPosition>;
  edges: Record<string, LayoutEdgeRoute>;
  loading: boolean;
  error: string | null;
}

export function useElkLayout(
  graph: ElkNode | null,
  options: Record<string, string>,
): LayoutState {
  const workerRef = useRef<Worker | null>(null);
  const latestRef = useRef(new LatestRequest());
  const [state, setState] = useState<LayoutState>({
    positions: {},
    edges: {},
    loading: graph !== null,
    error: null,
  });

  useEffect(() => {
    const worker = new Worker(new URL("./elk.worker.ts", import.meta.url), { type: "module" });
    workerRef.current = worker;
    worker.onmessage = (event: MessageEvent<LayoutSuccess | LayoutFailure>) => {
      const response = event.data;
      if (!latestRef.current.isLatest(response.requestId)) return;
      if ("error" in response) {
        setState({ positions: {}, edges: {}, loading: false, error: response.error });
      } else {
        setState({ positions: response.positions, edges: response.edges, loading: false, error: null });
      }
    };
    worker.onerror = (event) => {
      latestRef.current.invalidate();
      setState({ positions: {}, edges: {}, loading: false, error: event.message });
    };
    return () => {
      latestRef.current.invalidate();
      worker.terminate();
      workerRef.current = null;
    };
  }, []);

  useEffect(() => {
    const requestId = latestRef.current.begin();
    if (!graph) {
      setState({ positions: {}, edges: {}, loading: false, error: null });
      return;
    }
    setState((previous) => ({ ...previous, loading: true, error: null }));
    workerRef.current?.postMessage({ requestId, graph, options });
  }, [graph, options]);

  return state;
}
