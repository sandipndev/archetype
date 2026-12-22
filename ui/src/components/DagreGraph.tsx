import { For, Show, createMemo, createSignal } from "solid-js";
import dagre from "@dagrejs/dagre";
import { Maximize2, ZoomIn, ZoomOut } from "lucide-solid";
import type { DiffState } from "../helpers";

export interface GraphNodeSpec {
  id: string;
  label: string;
  sublabel?: string;
  kind?: "entity" | "event" | "public_event" | "effect" | "plan" | "route";
  diffState?: DiffState | null;
}

export interface GraphEdgeSpec {
  from: string;
  to: string;
  label?: string;
  diffState?: DiffState | null;
}

interface Props {
  nodes: GraphNodeSpec[];
  edges: GraphEdgeSpec[];
  rankdir?: "LR" | "TB";
  height?: number;
  onSelectNode?: (node: GraphNodeSpec) => void;
}

const NODE_W = 220;
const NODE_H = 54;

export function DagreGraph(props: Props) {
  const [scale, setScale] = createSignal(1);
  const [pan, setPan] = createSignal({ x: 24, y: 24 });
  const [dragging, setDragging] = createSignal(false);
  const [dragStart, setDragStart] = createSignal({ x: 0, y: 0 });

  const layout = createMemo(() => {
    const g = new dagre.graphlib.Graph();
    g.setGraph({
      rankdir: props.rankdir ?? "LR",
      nodesep: 28,
      ranksep: 64,
      marginx: 24,
      marginy: 24,
    });
    g.setDefaultEdgeLabel(() => ({}));

    const nodeMap = new Map<string, GraphNodeSpec>();
    for (const n of props.nodes) {
      nodeMap.set(n.id, n);
      g.setNode(n.id, { width: NODE_W, height: NODE_H });
    }
    for (const e of props.edges) {
      if (nodeMap.has(e.from) && nodeMap.has(e.to)) {
        g.setEdge(e.from, e.to, { label: e.label ?? "", diffState: e.diffState });
      }
    }

    dagre.layout(g);

    const laidNodes = props.nodes.map((n) => {
      const pos = g.node(n.id);
      return {
        spec: n,
        x: (pos?.x ?? 0) - NODE_W / 2,
        y: (pos?.y ?? 0) - NODE_H / 2,
      };
    });

    const laidEdges = props.edges
      .filter((e) => nodeMap.has(e.from) && nodeMap.has(e.to))
      .map((e) => {
        const edgeData = g.edge(e.from, e.to);
        const pts: { x: number; y: number }[] = edgeData?.points ?? [];
        const d =
          pts.length >= 2
            ? pts.map((p, idx) => `${idx === 0 ? "M" : "L"} ${p.x.toFixed(1)} ${p.y.toFixed(1)}`).join(" ")
            : "";
        const mid = pts[Math.floor(pts.length / 2)] ?? { x: 0, y: 0 };
        return { spec: e, d, mid };
      });

    const graphMeta = g.graph();
    return {
      width: Math.max((graphMeta?.width ?? 600) + 48, 600),
      height: Math.max((graphMeta?.height ?? 360) + 48, 360),
      nodes: laidNodes,
      edges: laidEdges,
    };
  });

  const resetView = () => {
    setScale(1);
    setPan({ x: 16, y: 16 });
  };

  const nodeStyle = (n: GraphNodeSpec) => {
    if (n.diffState === "added") {
      return {
        fill: "var(--success-soft)",
        stroke: "var(--success)",
        dash: undefined,
        opacity: 1,
        strike: false,
      };
    }
    if (n.diffState === "removed") {
      return {
        fill: "var(--destructive-soft)",
        stroke: "var(--destructive)",
        dash: "5 3",
        opacity: 0.9,
        strike: true,
      };
    }
    if (n.diffState === "modified") {
      return {
        fill: "var(--info-soft)",
        stroke: "var(--info)",
        dash: undefined,
        opacity: 1,
        strike: false,
      };
    }
    if (n.diffState === "blast") {
      return {
        fill: "var(--warning-soft)",
        stroke: "var(--warning)",
        dash: "6 3",
        opacity: 1,
        strike: false,
      };
    }
    return {
      fill: "var(--card)",
      stroke: "var(--border)",
      dash: undefined,
      opacity: 1,
      strike: false,
    };
  };

  const edgeColor = (state?: DiffState | null) => {
    if (state === "added") return "var(--success)";
    if (state === "removed") return "var(--destructive)";
    if (state === "modified") return "var(--info)";
    if (state === "blast") return "var(--warning)";
    return "var(--muted-foreground)";
  };

  return (
    <div class="relative rounded-lg border bg-[var(--sidebar)] overflow-hidden">
      <div class="absolute top-2 right-2 z-10 flex items-center gap-1 rounded-md border bg-[var(--card)]/90 px-1.5 py-1 shadow-xs">
        <button
          type="button"
          class="p-1 rounded hover:bg-[var(--muted)]"
          title="Zoom in"
          onClick={() => setScale((s) => Math.min(2.2, +(s + 0.15).toFixed(2)))}
        >
          <ZoomIn class="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          class="p-1 rounded hover:bg-[var(--muted)]"
          title="Zoom out"
          onClick={() => setScale((s) => Math.max(0.35, +(s - 0.15).toFixed(2)))}
        >
          <ZoomOut class="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          class="p-1 rounded hover:bg-[var(--muted)]"
          title="Reset view"
          onClick={resetView}
        >
          <Maximize2 class="h-3.5 w-3.5" />
        </button>
        <span class="px-1 text-[11px] font-mono text-[var(--muted-foreground)]">
          {Math.round(scale() * 100)}%
        </span>
      </div>

      <Show
        when={props.nodes.length > 0}
        fallback={
          <div class="flex h-64 items-center justify-center text-sm text-[var(--muted-foreground)]">
            No graph nodes match the current filter.
          </div>
        }
      >
        <svg
          class="w-full select-none"
          style={{ height: `${props.height ?? 540}px`, cursor: dragging() ? "grabbing" : "grab" }}
          onMouseDown={(e) => {
            setDragging(true);
            setDragStart({ x: e.clientX - pan().x, y: e.clientY - pan().y });
          }}
          onMouseMove={(e) => {
            if (!dragging()) return;
            setPan({ x: e.clientX - dragStart().x, y: e.clientY - dragStart().y });
          }}
          onMouseUp={() => setDragging(false)}
          onMouseLeave={() => setDragging(false)}
          onWheel={(e) => {
            e.preventDefault();
            const delta = e.deltaY < 0 ? 0.08 : -0.08;
            setScale((s) => Math.max(0.35, Math.min(2.2, +(s + delta).toFixed(2))));
          }}
        >
          <defs>
            <marker
              id="arrow-default"
              viewBox="0 0 10 10"
              refX="8"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto-start-reverse"
            >
              <path d="M 0 1 L 10 5 L 0 9 z" fill="var(--muted-foreground)" />
            </marker>
            <marker
              id="arrow-added"
              viewBox="0 0 10 10"
              refX="8"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto-start-reverse"
            >
              <path d="M 0 1 L 10 5 L 0 9 z" fill="var(--success)" />
            </marker>
            <marker
              id="arrow-removed"
              viewBox="0 0 10 10"
              refX="8"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto-start-reverse"
            >
              <path d="M 0 1 L 10 5 L 0 9 z" fill="var(--destructive)" />
            </marker>
            <marker
              id="arrow-blast"
              viewBox="0 0 10 10"
              refX="8"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto-start-reverse"
            >
              <path d="M 0 1 L 10 5 L 0 9 z" fill="var(--warning)" />
            </marker>
          </defs>

          <g transform={`translate(${pan().x}, ${pan().y}) scale(${scale()})`}>
            <For each={layout().edges}>
              {(edge) => {
                const marker =
                  edge.spec.diffState === "added"
                    ? "url(#arrow-added)"
                    : edge.spec.diffState === "removed"
                      ? "url(#arrow-removed)"
                      : edge.spec.diffState === "blast"
                        ? "url(#arrow-blast)"
                        : "url(#arrow-default)";
                return (
                  <g>
                    <path
                      d={edge.d}
                      fill="none"
                      stroke={edgeColor(edge.spec.diffState)}
                      stroke-width={edge.spec.diffState ? 2 : 1.3}
                      stroke-dasharray={
                        edge.spec.diffState === "removed" || edge.spec.diffState === "blast"
                          ? "5 3"
                          : undefined
                      }
                      marker-end={marker}
                      opacity={edge.spec.diffState ? 0.95 : 0.65}
                    />
                    <Show when={edge.spec.label}>
                      <text
                        x={edge.mid.x}
                        y={edge.mid.y - 5}
                        text-anchor="middle"
                        class="text-[10px] font-mono fill-[var(--muted-foreground)]"
                      >
                        {edge.spec.label!.length > 26
                          ? `${edge.spec.label!.slice(0, 24)}…`
                          : edge.spec.label}
                      </text>
                    </Show>
                  </g>
                );
              }}
            </For>

            <For each={layout().nodes}>
              {(node) => {
                const st = nodeStyle(node.spec);
                const shortLabel =
                  node.spec.label.length > 28
                    ? `${node.spec.label.slice(0, 26)}…`
                    : node.spec.label;
                const shortSub =
                  node.spec.sublabel && node.spec.sublabel.length > 32
                    ? `${node.spec.sublabel.slice(0, 30)}…`
                    : node.spec.sublabel;
                return (
                  <g
                    transform={`translate(${node.x}, ${node.y})`}
                    class="cursor-pointer"
                    opacity={st.opacity}
                    onClick={(e) => {
                      e.stopPropagation();
                      props.onSelectNode?.(node.spec);
                    }}
                  >
                    <rect
                      width={NODE_W}
                      height={NODE_H}
                      rx="8"
                      ry="8"
                      fill={st.fill}
                      stroke={st.stroke}
                      stroke-width={node.spec.diffState ? 2 : 1.2}
                      stroke-dasharray={st.dash}
                    />
                    <text
                      x="12"
                      y={shortSub ? 22 : 31}
                      class="text-[12px] font-medium fill-[var(--foreground)]"
                      text-decoration={st.strike ? "line-through" : undefined}
                    >
                      {shortLabel}
                    </text>
                    <Show when={shortSub}>
                      <text
                        x="12"
                        y="39"
                        class="text-[10px] font-mono fill-[var(--muted-foreground)]"
                      >
                        {shortSub}
                      </text>
                    </Show>
                  </g>
                );
              }}
            </For>
          </g>
        </svg>
      </Show>
    </div>
  );
}
