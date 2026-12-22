import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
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

const NODE_H = 60;

function measureNodeWidth(n: GraphNodeSpec): number {
  const titleW = n.label.length * 8.2;
  const subW = (n.sublabel?.length ?? 0) * 6.4;
  return Math.max(132, Math.min(260, Math.round(Math.max(titleW, subW) + 34)));
}

function buildSmoothPath(pts: { x: number; y: number }[]): string {
  if (pts.length < 2) return "";
  if (pts.length === 2) {
    const [a, b] = pts;
    const dx = (b.x - a.x) * 0.45;
    return `M ${a.x.toFixed(1)} ${a.y.toFixed(1)} C ${(a.x + dx).toFixed(1)} ${a.y.toFixed(1)}, ${(b.x - dx).toFixed(1)} ${b.y.toFixed(1)}, ${b.x.toFixed(1)} ${b.y.toFixed(1)}`;
  }
  // Smooth Catmull-Rom / quadratic spline through Dagre waypoints
  let d = `M ${pts[0].x.toFixed(1)} ${pts[0].y.toFixed(1)}`;
  for (let i = 1; i < pts.length - 1; i++) {
    const curr = pts[i];
    const next = pts[i + 1];
    const midX = (curr.x + next.x) / 2;
    const midY = (curr.y + next.y) / 2;
    d += ` Q ${curr.x.toFixed(1)} ${curr.y.toFixed(1)}, ${midX.toFixed(1)} ${midY.toFixed(1)}`;
  }
  const last = pts[pts.length - 1];
  d += ` L ${last.x.toFixed(1)} ${last.y.toFixed(1)}`;
  return d;
}

export function DagreGraph(props: Props) {
  let svgRef: SVGSVGElement | undefined;
  const [scale, setScale] = createSignal(1);
  const [pan, setPan] = createSignal({ x: 24, y: 24 });
  const [dragging, setDragging] = createSignal(false);
  const [dragStart, setDragStart] = createSignal({ x: 0, y: 0 });
  const [hoveredNode, setHoveredNode] = createSignal<string | null>(null);

  const layout = createMemo(() => {
    const g = new dagre.graphlib.Graph();
    const maxEdgeLabel = props.edges.reduce((m, e) => Math.max(m, e.label?.length ?? 0), 0);
    g.setGraph({
      rankdir: props.rankdir ?? "LR",
      nodesep: 24,
      ranksep: maxEdgeLabel > 10 ? 96 : maxEdgeLabel > 0 ? 78 : 64,
      edgesep: 16,
      marginx: 24,
      marginy: 24,
      acyclicer: "greedy",
      ranker: "network-simplex",
    });
    g.setDefaultEdgeLabel(() => ({}));

    const nodeMap = new Map<string, { spec: GraphNodeSpec; width: number }>();
    for (const n of props.nodes) {
      const width = measureNodeWidth(n);
      nodeMap.set(n.id, { spec: n, width });
      g.setNode(n.id, { width, height: NODE_H });
    }
    for (const e of props.edges) {
      if (nodeMap.has(e.from) && nodeMap.has(e.to)) {
        g.setEdge(e.from, e.to, { label: e.label ?? "", diffState: e.diffState });
      }
    }

    dagre.layout(g);

    const laidNodes = props.nodes.map((n) => {
      const pos = g.node(n.id);
      const width = nodeMap.get(n.id)!.width;
      return {
        spec: n,
        width,
        x: (pos?.x ?? 0) - width / 2,
        y: (pos?.y ?? 0) - NODE_H / 2,
      };
    });

    const laidEdges = props.edges
      .filter((e) => nodeMap.has(e.from) && nodeMap.has(e.to))
      .map((e) => {
        const edgeData = g.edge(e.from, e.to);
        const pts: { x: number; y: number }[] = edgeData?.points ?? [];
        const d = buildSmoothPath(pts);
        const first = pts[0] ?? { x: 0, y: 0 };
        const last = pts[pts.length - 1] ?? first;
        const mid =
          pts.length === 2
            ? { x: (first.x + last.x) / 2, y: (first.y + last.y) / 2 }
            : pts[Math.floor(pts.length / 2)] ?? first;
        return { spec: e, d, mid };
      });

    const minX = laidNodes.length ? Math.min(...laidNodes.map((n) => n.x)) : 0;
    const minY = laidNodes.length ? Math.min(...laidNodes.map((n) => n.y)) : 0;
    const maxX = laidNodes.length ? Math.max(...laidNodes.map((n) => n.x + n.width)) : 600;
    const maxY = laidNodes.length ? Math.max(...laidNodes.map((n) => n.y + NODE_H)) : 320;
    return {
      minX,
      minY,
      maxX,
      maxY,
      nodes: laidNodes,
      edges: laidEdges,
    };
  });

  const fitToView = () => {
    const l = layout();
    const boxW = svgRef?.clientWidth || 1120;
    const boxH = props.height ?? 440;
    const contentW = Math.max(l.maxX - l.minX + 48, 1);
    const contentH = Math.max(l.maxY - l.minY + 48, 1);
    // Keep text readable: prefer fitting cleanly up to 100%, floor at 72% so labels stay sharp
    const rawFit = Math.min((boxW - 24) / contentW, (boxH - 24) / contentH);
    const nextScale = Math.max(0.72, Math.min(1.0, +rawFit.toFixed(2)));
    const offsetX =
      contentW * nextScale <= boxW
        ? (boxW - contentW * nextScale) / 2 - (l.minX - 24) * nextScale
        : 24 - l.minX * nextScale;
    const offsetY =
      contentH * nextScale <= boxH
        ? (boxH - contentH * nextScale) / 2 - (l.minY - 24) * nextScale
        : 24 - l.minY * nextScale;
    setScale(nextScale);
    setPan({ x: Math.round(offsetX), y: Math.round(offsetY) });
  };

  createEffect(() => {
    void layout();
    requestAnimationFrame(() => fitToView());
  });

  const nodeStyle = (n: GraphNodeSpec) => {
    if (n.diffState === "added") {
      return {
        bg: "var(--card)",
        tint: "var(--success-soft)",
        accent: "var(--success)",
        border: "var(--success)",
        dash: undefined,
        strike: false,
      };
    }
    if (n.diffState === "removed") {
      return {
        bg: "var(--card)",
        tint: "var(--destructive-soft)",
        accent: "var(--destructive)",
        border: "var(--destructive)",
        dash: "5 3",
        strike: true,
      };
    }
    if (n.diffState === "modified") {
      return {
        bg: "var(--card)",
        tint: "var(--info-soft)",
        accent: "var(--primary)",
        border: "var(--primary)",
        dash: undefined,
        strike: false,
      };
    }
    if (n.diffState === "blast") {
      return {
        bg: "var(--card)",
        tint: "var(--warning-soft)",
        accent: "var(--warning)",
        border: "var(--warning)",
        dash: "4 3",
        strike: false,
      };
    }
    return {
      bg: "var(--card)",
      tint: "var(--card)",
      accent: "var(--border)",
      border: "var(--border)",
      dash: undefined,
      strike: false,
    };
  };

  const edgeColor = (state?: DiffState | null) => {
    if (state === "added") return "var(--success)";
    if (state === "removed") return "var(--destructive)";
    if (state === "modified") return "var(--primary)";
    if (state === "blast") return "var(--warning)";
    return "#94a3b8";
  };

  return (
    <div class="relative rounded-xl border bg-[var(--sidebar)]/60 overflow-hidden">
      {/* Subtle dot grid background */}
      <div
        class="pointer-events-none absolute inset-0 opacity-40"
        style={{
          "background-image": "radial-gradient(var(--border) 1px, transparent 1px)",
          "background-size": "18px 18px",
        }}
      />

      <div class="absolute top-2.5 right-2.5 z-10 flex items-center gap-0.5 rounded-lg border bg-[var(--card)]/95 px-1.5 py-1 shadow-xs backdrop-blur">
        <button
          type="button"
          class="p-1 rounded hover:bg-[var(--muted)]"
          title="Zoom in"
          onClick={() => setScale((s) => Math.min(2.0, +(s + 0.15).toFixed(2)))}
        >
          <ZoomIn class="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          class="p-1 rounded hover:bg-[var(--muted)]"
          title="Zoom out"
          onClick={() => setScale((s) => Math.max(0.4, +(s - 0.15).toFixed(2)))}
        >
          <ZoomOut class="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          class="p-1 rounded hover:bg-[var(--muted)]"
          title="Fit to view"
          onClick={fitToView}
        >
          <Maximize2 class="h-3.5 w-3.5" />
        </button>
        <span class="px-1.5 text-[11px] font-mono text-[var(--muted-foreground)]">
          {Math.round(scale() * 100)}%
        </span>
      </div>

      <Show
        when={props.nodes.length > 0}
        fallback={
          <div class="flex h-64 items-center justify-center text-sm text-[var(--muted-foreground)]">
            No flow diagram for this view.
          </div>
        }
      >
        <svg
          ref={svgRef}
          class="relative w-full select-none"
          style={{ height: `${props.height ?? 440}px`, cursor: dragging() ? "grabbing" : "grab" }}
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
            setScale((s) => Math.max(0.4, Math.min(2.0, +(s + delta).toFixed(2))));
          }}
        >
          <defs>
            <filter id="node-shadow" x="-10%" y="-12%" width="120%" height="135%">
              <feDropShadow dx="0" dy="2" stdDeviation="3" flood-color="#0f172a" flood-opacity="0.07" />
            </filter>
            {(
              [
                ["default", "#94a3b8"],
                ["added", "var(--success)"],
                ["removed", "var(--destructive)"],
                ["modified", "var(--primary)"],
                ["blast", "var(--warning)"],
              ] as const
            ).map(([id, color]) => (
              <marker
                id={`arrow-${id}`}
                viewBox="0 0 10 10"
                refX="8.5"
                refY="5"
                markerWidth="6.5"
                markerHeight="6.5"
                orient="auto-start-reverse"
              >
                <path d="M 0 1.2 L 9.5 5 L 0 8.8 z" fill={color} />
              </marker>
            ))}
          </defs>

          <g transform={`translate(${pan().x}, ${pan().y}) scale(${scale()})`}>
            {/* Edges */}
            <For each={layout().edges}>
              {(edge) => {
                const isConnected = () =>
                  !hoveredNode() ||
                  hoveredNode() === edge.spec.from ||
                  hoveredNode() === edge.spec.to;
                const marker =
                  edge.spec.diffState === "added"
                    ? "url(#arrow-added)"
                    : edge.spec.diffState === "removed"
                      ? "url(#arrow-removed)"
                      : edge.spec.diffState === "modified"
                        ? "url(#arrow-modified)"
                        : edge.spec.diffState === "blast"
                          ? "url(#arrow-blast)"
                          : "url(#arrow-default)";
                const isHighlight = edge.spec.diffState === "added" || edge.spec.diffState === "removed";
                return (
                  <g opacity={isConnected() ? 1 : 0.22}>
                    <path
                      d={edge.d}
                      fill="none"
                      stroke={edgeColor(edge.spec.diffState)}
                      stroke-width={isHighlight ? 2.4 : edge.spec.diffState ? 1.8 : 1.4}
                      stroke-dasharray={
                        edge.spec.diffState === "removed" ? "6 4" : undefined
                      }
                      marker-end={marker}
                    />
                    <Show when={edge.spec.label}>
                      {(() => {
                        const text = edge.spec.label!;
                        const pillW = Math.max(44, text.length * 6.8 + 16);
                        const pillFill =
                          edge.spec.diffState === "added"
                            ? "var(--success)"
                            : edge.spec.diffState === "removed"
                              ? "var(--destructive)"
                              : "var(--card)";
                        const pillText =
                          edge.spec.diffState === "added" || edge.spec.diffState === "removed"
                            ? "#ffffff"
                            : "var(--muted-foreground)";
                        return (
                          <g transform={`translate(${edge.mid.x}, ${edge.mid.y})`}>
                            <rect
                              x={-pillW / 2}
                              y={-10}
                              width={pillW}
                              height={20}
                              rx="10"
                              fill={pillFill}
                              stroke={
                                isHighlight ? "none" : "var(--border)"
                              }
                              stroke-width="1"
                            />
                            <text
                              x="0"
                              y="3.5"
                              text-anchor="middle"
                              fill={pillText}
                              style={{
                                "font-size": "10.5px",
                                "font-weight": isHighlight ? "700" : "500",
                              }}
                            >
                              {text}
                            </text>
                          </g>
                        );
                      })()}
                    </Show>
                  </g>
                );
              }}
            </For>

            {/* Nodes */}
            <For each={layout().nodes}>
              {(node) => {
                const st = nodeStyle(node.spec);
                const isDimmed = () => {
                  const h = hoveredNode();
                  if (!h || h === node.spec.id) return false;
                  return !layout().edges.some(
                    (e) =>
                      (e.spec.from === h && e.spec.to === node.spec.id) ||
                      (e.spec.to === h && e.spec.from === node.spec.id),
                  );
                };
                const shortLabel =
                  node.spec.label.length > 30
                    ? `${node.spec.label.slice(0, 28)}…`
                    : node.spec.label;
                const shortSub =
                  node.spec.sublabel && node.spec.sublabel.length > 34
                    ? `${node.spec.sublabel.slice(0, 32)}…`
                    : node.spec.sublabel;
                return (
                  <g
                    transform={`translate(${node.x}, ${node.y})`}
                    class="cursor-pointer"
                    opacity={isDimmed() ? 0.3 : 1}
                    filter="url(#node-shadow)"
                    onMouseEnter={() => setHoveredNode(node.spec.id)}
                    onMouseLeave={() => setHoveredNode(null)}
                    onClick={(e) => {
                      e.stopPropagation();
                      props.onSelectNode?.(node.spec);
                    }}
                  >
                    {/* Card background */}
                    <rect
                      width={node.width}
                      height={NODE_H}
                      rx="10"
                      ry="10"
                      fill={st.tint}
                      stroke={st.border}
                      stroke-width={node.spec.diffState ? 1.6 : 1.1}
                      stroke-dasharray={st.dash}
                    />
                    {/* Crisp left accent bar */}
                    <Show when={node.spec.diffState}>
                      <rect
                        x="0"
                        y="6"
                        width="4"
                        height={NODE_H - 12}
                        rx="2"
                        fill={st.accent}
                      />
                    </Show>
                    <text
                      x="15"
                      y={shortSub ? 25 : 35}
                      fill="var(--foreground)"
                      text-decoration={st.strike ? "line-through" : undefined}
                      style={{ "font-size": "13px", "font-weight": "600" }}
                    >
                      {shortLabel}
                    </text>
                    <Show when={shortSub}>
                      <text
                        x="15"
                        y="44"
                        fill="var(--muted-foreground)"
                        style={{ "font-size": "11px", "font-weight": "400" }}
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
