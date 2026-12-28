import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import dagre from "@dagrejs/dagre";
import {
  ArrowDownLeft,
  ArrowUpRight,
  Maximize2,
  Search,
  X,
  ZoomIn,
  ZoomOut,
} from "@/components/icons";

export interface ParsedWorkspaceCrate {
  name: string;
  path: string;
  layer: string;
  deps: string[];
  status: "added" | "removed" | "unchanged";
  addedDeps: Set<string>;
  removedDeps: Set<string>;
}

const LAYER_ORDER = ["ingress", "app", "domain", "lib", "adapter"];

const LAYER_STYLE: Record<string, { stroke: string; fill: string; text: string; dot: string }> = {
  ingress: {
    stroke: "#f48771",
    fill: "rgba(244, 135, 113, 0.10)",
    text: "#f9b3a4",
    dot: "#f48771",
  },
  app: {
    stroke: "#c586c0",
    fill: "rgba(197, 134, 192, 0.10)",
    text: "#e2b2de",
    dot: "#c586c0",
  },
  domain: {
    stroke: "#4ec9b0",
    fill: "rgba(78, 201, 176, 0.10)",
    text: "#7fe6d1",
    dot: "#4ec9b0",
  },
  lib: {
    stroke: "#569cd6",
    fill: "rgba(86, 156, 214, 0.10)",
    text: "#9cdcfe",
    dot: "#569cd6",
  },
  adapter: {
    stroke: "#d7ba7d",
    fill: "rgba(215, 186, 125, 0.10)",
    text: "#ecd4a2",
    dot: "#d7ba7d",
  },
};

function getLayerStyle(layer: string) {
  return (
    LAYER_STYLE[layer] ?? {
      stroke: "#6e7681",
      fill: "rgba(255,255,255,0.04)",
      text: "#cccccc",
      dot: "#8b8b8b",
    }
  );
}

/**
 * Parse `crates.spec` (snapshot or unified diff) extracting ONLY workspace crate dependencies
 * (`deps:` lines) — external `framework:` dependencies are intentionally ignored.
 */
export function parseCratesSpec(
  content: string,
  mode: "snapshot" | "diff" = "snapshot",
): ParsedWorkspaceCrate[] {
  const byName = new Map<string, ParsedWorkspaceCrate>();
  let currentLayer = "domain";
  let currentCrate: ParsedWorkspaceCrate | null = null;

  for (const rawLine of content.split("\n")) {
    let op: "+" | "-" | " " = " ";
    let text = rawLine;
    if (mode === "diff") {
      if (rawLine.startsWith("@@") || rawLine.startsWith("---") || rawLine.startsWith("+++")) {
        continue;
      }
      if (rawLine.startsWith("+")) {
        op = "+";
        text = rawLine.slice(1);
      } else if (rawLine.startsWith("-")) {
        op = "-";
        text = rawLine.slice(1);
      } else if (rawLine.startsWith(" ")) {
        text = rawLine.slice(1);
      }
    }

    const trimmed = text.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;

    const layerMatch = trimmed.match(/^layer\s+([a-zA-Z0-9_-]+)/);
    if (layerMatch) {
      currentLayer = layerMatch[1];
      currentCrate = null;
      continue;
    }

    const crateMatch = trimmed.match(/^crate\s+([a-zA-Z0-9_-]+)\s*\(([^)]+)\):?/);
    if (crateMatch) {
      const name = crateMatch[1];
      const path = crateMatch[2].trim();
      const existing = byName.get(name);
      if (existing) {
        currentCrate = existing;
        if (op === "+") existing.status = "unchanged";
      } else {
        const entry: ParsedWorkspaceCrate = {
          name,
          path,
          layer: currentLayer,
          deps: [],
          status: op === "+" ? "added" : op === "-" ? "removed" : "unchanged",
          addedDeps: new Set(),
          removedDeps: new Set(),
        };
        byName.set(name, entry);
        currentCrate = entry;
      }
      continue;
    }

    if (currentCrate && trimmed.startsWith("deps:")) {
      const list = trimmed
        .slice("deps:".length)
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean);
      if (op === "-") {
        for (const dep of list) {
          currentCrate.removedDeps.add(dep);
          if (!currentCrate.deps.includes(dep)) currentCrate.deps.push(dep);
        }
      } else if (op === "+") {
        for (const dep of list) {
          if (currentCrate.removedDeps.has(dep)) {
            currentCrate.removedDeps.delete(dep);
          } else {
            currentCrate.addedDeps.add(dep);
          }
          if (!currentCrate.deps.includes(dep)) currentCrate.deps.push(dep);
        }
      } else {
        for (const dep of list) {
          if (!currentCrate.deps.includes(dep)) currentCrate.deps.push(dep);
        }
      }
    }
  }

  // Keep only edges targeting workspace crates that exist in the graph
  const validNames = new Set(byName.keys());
  for (const c of byName.values()) {
    c.deps = c.deps.filter((d) => validNames.has(d) && d !== c.name);
  }

  return Array.from(byName.values());
}

function buildSmoothPath(points: { x: number; y: number }[]): string {
  if (points.length === 0) return "";
  if (points.length === 1) return `M ${points[0].x} ${points[0].y}`;
  if (points.length === 2) {
    return `M ${points[0].x} ${points[0].y} L ${points[1].x} ${points[1].y}`;
  }
  let d = `M ${points[0].x} ${points[0].y}`;
  for (let i = 1; i < points.length - 1; i++) {
    const prev = points[i - 1];
    const curr = points[i];
    const next = points[i + 1];
    const v1x = curr.x - prev.x;
    const v1y = curr.y - prev.y;
    const len1 = Math.hypot(v1x, v1y) || 1;
    const v2x = next.x - curr.x;
    const v2y = next.y - curr.y;
    const len2 = Math.hypot(v2x, v2y) || 1;
    const r = Math.min(12, len1 / 2, len2 / 2);
    d += ` L ${curr.x - (v1x / len1) * r} ${curr.y - (v1y / len1) * r} Q ${curr.x} ${curr.y} ${curr.x + (v2x / len2) * r} ${curr.y + (v2y / len2) * r}`;
  }
  const last = points[points.length - 1];
  d += ` L ${last.x} ${last.y}`;
  return d;
}

interface ViewportProps {
  graphWidth: number;
  graphHeight: number;
  isFullscreen: boolean;
  onRequestFullscreen?: () => void;
  onCloseFullscreen?: () => void;
  children: any;
}

function DepsViewport(props: ViewportProps) {
  let containerRef: HTMLDivElement | undefined;
  const [scale, setScale] = createSignal(1);
  const [tx, setTx] = createSignal(0);
  const [ty, setTy] = createSignal(0);
  const [panning, setPanning] = createSignal(false);
  const [hasInteracted, setHasInteracted] = createSignal(false);
  const [viewportSize, setViewportSize] = createSignal({ w: 0, h: 0 });
  let dragStart = { x: 0, y: 0, tx: 0, ty: 0 };

  const MIN_SCALE = 0.08;
  const MAX_SCALE = 3.0;
  const clamp = (s: number) => Math.min(MAX_SCALE, Math.max(MIN_SCALE, s));

  const fitToContainer = () => {
    const el = containerRef;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const w = rect.width;
    const h = rect.height;
    if (w <= 0 || h <= 0) return;
    const pad = 28;
    const fitS = clamp(
      Math.min(
        (w - pad * 2) / Math.max(1, props.graphWidth),
        (h - pad * 2) / Math.max(1, props.graphHeight),
        1,
      ),
    );
    setScale(fitS);
    setTx((w - props.graphWidth * fitS) / 2);
    setTy((h - props.graphHeight * fitS) / 2);
  };

  const reset100 = () => {
    const el = containerRef;
    const w = el?.clientWidth ?? 900;
    const h = el?.clientHeight ?? 560;
    setScale(1);
    setTx((w - props.graphWidth) / 2);
    setTy(Math.max(20, (h - props.graphHeight) / 2));
    setHasInteracted(true);
  };

  const zoomAt = (nextRaw: number, cx: number, cy: number) => {
    const prev = scale();
    const next = clamp(nextRaw);
    if (next === prev) return;
    const ratio = next / prev;
    setTx(cx - (cx - tx()) * ratio);
    setTy(cy - (cy - ty()) * ratio);
    setScale(next);
    setHasInteracted(true);
  };

  const zoomByCenter = (factor: number) => {
    const el = containerRef;
    zoomAt(scale() * factor, (el?.clientWidth ?? 800) / 2, (el?.clientHeight ?? 520) / 2);
  };

  createEffect(() => {
    const el = containerRef;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      for (const entry of entries) {
        const { width, height } = entry.contentRect;
        if (width > 0 && height > 0) setViewportSize({ w: width, h: height });
      }
    });
    ro.observe(el);
    onCleanup(() => ro.disconnect());
  });

  createEffect(() => {
    const gw = props.graphWidth;
    const gh = props.graphHeight;
    const vs = viewportSize();
    if (gw > 0 && gh > 0 && vs.w > 0 && vs.h > 0 && !hasInteracted()) {
      fitToContainer();
    }
  });

  // Reset view automatically whenever graph dimensions change significantly (e.g. layer filter)
  let lastDims = "";
  createEffect(() => {
    const key = `${Math.round(props.graphWidth)}x${Math.round(props.graphHeight)}`;
    if (lastDims && key !== lastDims) {
      setHasInteracted(false);
    }
    lastDims = key;
  });

  createEffect(() => {
    const el = containerRef;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      e.stopPropagation();
      const rect = el.getBoundingClientRect();
      const cx = e.clientX - rect.left;
      const cy = e.clientY - rect.top;
      const factor = Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0022));
      zoomAt(scale() * factor, cx, cy);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    onCleanup(() => el.removeEventListener("wheel", onWheel));
  });

  const onPointerDown = (e: PointerEvent) => {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement | null)?.closest("[data-graph-node], [data-graph-toolbar], button")) {
      return;
    }
    setPanning(true);
    setHasInteracted(true);
    dragStart = { x: e.clientX, y: e.clientY, tx: tx(), ty: ty() };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  };

  const onPointerMove = (e: PointerEvent) => {
    if (!panning()) return;
    setTx(dragStart.tx + (e.clientX - dragStart.x));
    setTy(dragStart.ty + (e.clientY - dragStart.y));
  };

  const onPointerUp = (e: PointerEvent) => {
    if (!panning()) return;
    setPanning(false);
    try {
      (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
  };

  return (
    <div
      class={
        props.isFullscreen
          ? "fixed inset-0 z-50 flex flex-col bg-[#141414]"
          : "relative flex min-h-0 flex-1 flex-col overflow-hidden rounded border border-[var(--vscode-border)] bg-[#161616]"
      }
    >
      <Show when={props.isFullscreen}>
        <div class="flex h-[36px] shrink-0 select-none items-center justify-between border-b border-[var(--vscode-border)] bg-[#181818] px-4 font-mono text-[11.5px]">
          <div class="flex items-center gap-2">
            <span class="font-semibold text-[var(--vscode-fg-bright)]">crates.spec</span>
            <span class="text-[var(--vscode-fg-subtle)]">Workspace Dependencies</span>
          </div>
          <div class="flex items-center gap-1">
            <button
              type="button"
              onClick={() => zoomByCenter(1 / 1.25)}
              class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
              title="Zoom out"
            >
              <ZoomOut class="h-3.5 w-3.5" />
            </button>
            <span class="min-w-[40px] text-center text-[10.5px] tabular-nums text-[var(--vscode-fg-muted)]">
              {Math.round(scale() * 100)}%
            </span>
            <button
              type="button"
              onClick={() => zoomByCenter(1.25)}
              class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
              title="Zoom in"
            >
              <ZoomIn class="h-3.5 w-3.5" />
            </button>
            <button
              type="button"
              onClick={() => {
                setHasInteracted(false);
                fitToContainer();
              }}
              class="ml-1 rounded border border-[var(--vscode-border)] px-1.5 py-0.5 text-[10.5px] text-[var(--vscode-fg-muted)] hover:border-[var(--vscode-border-strong)] hover:text-white"
            >
              Fit
            </button>
            <button
              type="button"
              onClick={reset100}
              class="rounded border border-[var(--vscode-border)] px-1.5 py-0.5 text-[10.5px] text-[var(--vscode-fg-muted)] hover:border-[var(--vscode-border-strong)] hover:text-white"
            >
              100%
            </button>
            <button
              type="button"
              onClick={props.onCloseFullscreen}
              class="ml-2 rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
              title="Close (Esc)"
            >
              <X class="h-4 w-4" />
            </button>
          </div>
        </div>
      </Show>

      <div
        ref={containerRef}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
        class={`relative min-h-0 flex-1 select-none overflow-hidden ${
          panning() ? "cursor-grabbing" : "cursor-grab"
        }`}
        style={{ "touch-action": "none" }}
      >
        <Show when={!props.isFullscreen}>
          <div
            data-graph-toolbar="1"
            onPointerDown={(e) => e.stopPropagation()}
            class="absolute top-2 right-2 z-10 flex items-center gap-0.5 rounded border border-[var(--vscode-border)] bg-[#181818]/90 px-1 py-0.5 font-mono text-[10.5px] backdrop-blur-sm"
          >
            <button
              type="button"
              onClick={() => zoomByCenter(1 / 1.25)}
              class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
              title="Zoom out"
            >
              <ZoomOut class="h-3 w-3" />
            </button>
            <span class="min-w-[34px] text-center text-[10px] tabular-nums text-[var(--vscode-fg-muted)]">
              {Math.round(scale() * 100)}%
            </span>
            <button
              type="button"
              onClick={() => zoomByCenter(1.25)}
              class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
              title="Zoom in"
            >
              <ZoomIn class="h-3 w-3" />
            </button>
            <button
              type="button"
              onClick={() => {
                setHasInteracted(false);
                fitToContainer();
              }}
              class="rounded px-1.5 py-0.5 text-[10px] text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
            >
              Fit
            </button>
            <button
              type="button"
              onClick={reset100}
              class="rounded px-1.5 py-0.5 text-[10px] text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
            >
              100%
            </button>
            <Show when={props.onRequestFullscreen}>
              <button
                type="button"
                onClick={props.onRequestFullscreen}
                class="ml-0.5 border-l border-[var(--vscode-border)] py-0.5 pr-0.5 pl-1.5 text-[var(--vscode-fg-muted)] hover:text-white"
                title="Fullscreen"
              >
                <Maximize2 class="h-3 w-3" />
              </button>
            </Show>
          </div>
        </Show>

        <div
          style={{
            transform: `translate3d(${tx()}px, ${ty()}px, 0) scale(${scale()})`,
            "transform-origin": "0 0",
            width: `${props.graphWidth}px`,
            height: `${props.graphHeight}px`,
          }}
        >
          {props.children}
        </div>
      </div>
    </div>
  );
}

interface CrateDepsGraphProps {
  content: string;
  mode: "snapshot" | "diff";
}

export function CrateDepsGraph(props: CrateDepsGraphProps) {
  const [layerFilter, setLayerFilter] = createSignal<string | null>(null);
  const [searchQuery, setSearchQuery] = createSignal("");
  const [selectedCrate, setSelectedCrate] = createSignal<string | null>(null);
  const [isolateSelected, setIsolateSelected] = createSignal(false);
  const [hoveredCrate, setHoveredCrate] = createSignal<string | null>(null);
  const [fullscreen, setFullscreen] = createSignal(false);

  const allCrates = createMemo(() => parseCratesSpec(props.content, props.mode));

  const crateByName = createMemo(() => {
    const m = new Map<string, ParsedWorkspaceCrate>();
    for (const c of allCrates()) m.set(c.name, c);
    return m;
  });

  // Reverse workspace dependency map (who depends on X)
  const dependentsMap = createMemo(() => {
    const rev = new Map<string, string[]>();
    for (const c of allCrates()) {
      for (const dep of c.deps) {
        const arr = rev.get(dep);
        if (arr) arr.push(c.name);
        else rev.set(dep, [c.name]);
      }
    }
    for (const arr of rev.values()) arr.sort();
    return rev;
  });

  const layerCounts = createMemo(() => {
    const counts = new Map<string, number>();
    for (const c of allCrates()) {
      counts.set(c.layer, (counts.get(c.layer) ?? 0) + 1);
    }
    return Array.from(counts.entries()).sort(([a], [b]) => {
      const ia = LAYER_ORDER.indexOf(a);
      const ib = LAYER_ORDER.indexOf(b);
      return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
    });
  });

  // Filtered crates visible in the graph
  const visibleData = createMemo(() => {
    const layer = layerFilter();
    const q = searchQuery().trim().toLowerCase();
    const sel = selectedCrate();
    const isolated = isolateSelected() && !!sel;
    const crates = allCrates();

    let keptNames: Set<string>;
    if (isolated && sel) {
      keptNames = new Set<string>([sel]);
      const sc = crateByName().get(sel);
      for (const d of sc?.deps ?? []) keptNames.add(d);
      for (const rev of dependentsMap().get(sel) ?? []) keptNames.add(rev);
    } else if (!layer && !q) {
      keptNames = new Set(crates.map((c) => c.name));
    } else {
      keptNames = new Set<string>();
      const primary = crates.filter((c) => {
        if (layer && c.layer !== layer) return false;
        if (q && !c.name.toLowerCase().includes(q) && !c.path.toLowerCase().includes(q)) {
          return false;
        }
        return true;
      });
      for (const c of primary) keptNames.add(c.name);
      // When searching by name, include direct workspace deps & dependents for immediate context
      if (q && primary.length <= 12) {
        for (const c of primary) {
          for (const d of c.deps) keptNames.add(d);
          for (const rev of dependentsMap().get(c.name) ?? []) keptNames.add(rev);
        }
      }
    }

    const nodes = crates.filter((c) => keptNames.has(c.name));
    const edges: {
      id: string;
      from: string;
      to: string;
      status: "added" | "removed" | "unchanged";
    }[] = [];
    for (const c of nodes) {
      for (const dep of c.deps) {
        if (!keptNames.has(dep)) continue;
        const status: "added" | "removed" | "unchanged" = c.addedDeps.has(dep)
          ? "added"
          : c.removedDeps.has(dep)
            ? "removed"
            : "unchanged";
        edges.push({ id: `${c.name}->${dep}`, from: c.name, to: dep, status });
      }
    }
    return { nodes, edges };
  });

  const layout = createMemo(() => {
    const { nodes, edges } = visibleData();
    type PosNode = { crate: ParsedWorkspaceCrate; x: number; y: number; w: number; h: number };
    type PosEdge = {
      id: string;
      from: string;
      to: string;
      status: "added" | "removed" | "unchanged";
      path: string;
    };
    type LayerBand = { layer: string; count: number; x: number; y: number; w: number; h: number };

    if (nodes.length === 0) {
      return {
        nodes: [] as PosNode[],
        edges: [] as PosEdge[],
        bands: [] as LayerBand[],
        isBanded: false,
        width: 400,
        height: 200,
      };
    }

    const NODE_H = 28;

    // For large workspace views (> 28 crates), lay out cleanly in wrapped layer swimlanes
    // so every single crate label stays legible (~75-90% zoom) instead of shrinking to 8%!
    if (nodes.length > 28) {
      const byLayer = new Map<string, ParsedWorkspaceCrate[]>();
      for (const c of nodes) {
        const list = byLayer.get(c.layer) ?? [];
        list.push(c);
        byLayer.set(c.layer, list);
      }
      const orderedLayers = Array.from(byLayer.keys()).sort((a, b) => {
        const ia = LAYER_ORDER.indexOf(a);
        const ib = LAYER_ORDER.indexOf(b);
        return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
      });

      const MAX_ROW_W = 1280;
      const GAP_X = 12;
      const GAP_Y = 12;
      const BAND_PAD_X = 18;
      const BAND_HEADER_H = 24;
      const BAND_PAD_BOTTOM = 16;
      const BAND_GAP_Y = 26;
      const OUTER_X = 24;
      let cursorY = 22;

      const posNodes: PosNode[] = [];
      const nodePosByName = new Map<string, PosNode>();
      const bands: LayerBand[] = [];
      let maxBandW = 0;

      for (const layer of orderedLayers) {
        const list = byLayer.get(layer)!.slice().sort((a, b) => a.name.localeCompare(b.name));
        // Pack rows cleanly within MAX_ROW_W
        const rows: { crate: ParsedWorkspaceCrate; w: number }[][] = [];
        let curRow: { crate: ParsedWorkspaceCrate; w: number }[] = [];
        let curW = 0;
        for (const c of list) {
          const w = Math.max(106, Math.min(210, c.name.length * 7.0 + 26));
          if (curRow.length > 0 && curW + GAP_X + w > MAX_ROW_W - BAND_PAD_X * 2) {
            rows.push(curRow);
            curRow = [{ crate: c, w }];
            curW = w;
          } else {
            curRow.push({ crate: c, w });
            curW = curRow.length === 1 ? w : curW + GAP_X + w;
          }
        }
        if (curRow.length > 0) rows.push(curRow);

        const bandW = Math.min(
          MAX_ROW_W,
          Math.max(
            320,
            ...rows.map(
              (r) => r.reduce((s, item) => s + item.w, 0) + (r.length - 1) * GAP_X + BAND_PAD_X * 2,
            ),
          ),
        );
        maxBandW = Math.max(maxBandW, bandW);
        const bandH =
          BAND_HEADER_H + rows.length * NODE_H + (rows.length - 1) * GAP_Y + BAND_PAD_BOTTOM;

        bands.push({ layer, count: list.length, x: OUTER_X, y: cursorY, w: bandW, h: bandH });

        let rowY = cursorY + BAND_HEADER_H;
        for (const row of rows) {
          let x = OUTER_X + BAND_PAD_X;
          for (const item of row) {
            const pn: PosNode = { crate: item.crate, x, y: rowY, w: item.w, h: NODE_H };
            posNodes.push(pn);
            nodePosByName.set(item.crate.name, pn);
            x += item.w + GAP_X;
          }
          rowY += NODE_H + GAP_Y;
        }
        cursorY += bandH + BAND_GAP_Y;
      }

      // Normalize all bands to same width for crisp visual alignment
      for (const b of bands) b.w = maxBandW;

      const posEdges: PosEdge[] = [];
      for (const e of edges) {
        const src = nodePosByName.get(e.from);
        const dst = nodePosByName.get(e.to);
        if (!src || !dst) continue;
        const sx = src.x + src.w / 2;
        const dx = dst.x + dst.w / 2;
        if (Math.abs(src.y - dst.y) < 4) {
          // Same-row arc slightly above/below
          const sy = src.y;
          const dy = dst.y;
          const arcY = sy - Math.min(28, 12 + Math.abs(dx - sx) * 0.04);
          posEdges.push({
            ...e,
            path: `M ${sx} ${sy} Q ${(sx + dx) / 2} ${arcY} ${dx} ${dy}`,
          });
        } else if (src.y < dst.y) {
          const sy = src.y + src.h;
          const dy = dst.y;
          const midY = (sy + dy) / 2;
          posEdges.push({
            ...e,
            path: `M ${sx} ${sy} C ${sx} ${midY}, ${dx} ${midY}, ${dx} ${dy}`,
          });
        } else {
          // Upward edge (rare)
          const sy = src.y;
          const dy = dst.y + dst.h;
          const midY = (sy + dy) / 2;
          posEdges.push({
            ...e,
            path: `M ${sx} ${sy} C ${sx} ${midY}, ${dx} ${midY}, ${dx} ${dy}`,
          });
        }
      }

      return {
        nodes: posNodes,
        edges: posEdges,
        bands,
        isBanded: true,
        width: maxBandW + OUTER_X * 2,
        height: cursorY + 8,
      };
    }

    // Small focused / filtered graph (<= 28 crates): Dagre TB hierarchy
    const g = new dagre.graphlib.Graph();
    g.setGraph({
      rankdir: "TB",
      nodesep: 20,
      ranksep: 58,
      edgesep: 12,
      marginx: 28,
      marginy: 28,
    });
    g.setDefaultEdgeLabel(() => ({}));

    const widthMap = new Map<string, number>();
    for (const c of nodes) {
      const w = Math.max(108, Math.min(220, c.name.length * 7.2 + 28));
      widthMap.set(c.name, w);
      g.setNode(c.name, { width: w, height: NODE_H });
    }
    for (const e of edges) {
      g.setEdge(e.from, e.to);
    }

    dagre.layout(g);

    const posNodes = nodes
      .map((c) => {
        const p = g.node(c.name);
        if (!p) return null;
        const w = widthMap.get(c.name) ?? 140;
        return { crate: c, x: p.x - w / 2, y: p.y - NODE_H / 2, w, h: NODE_H };
      })
      .filter((x): x is NonNullable<typeof x> => x !== null);

    const posEdges = edges
      .map((e) => {
        const p = g.edge(e.from, e.to);
        if (!p?.points?.length) return null;
        return { ...e, path: buildSmoothPath(p.points) };
      })
      .filter((x): x is NonNullable<typeof x> => x !== null);

    const graphMeta = g.graph();
    return {
      nodes: posNodes,
      edges: posEdges,
      bands: [] as LayerBand[],
      isBanded: false,
      width: Math.max(400, (graphMeta?.width ?? 600) + 24),
      height: Math.max(240, (graphMeta?.height ?? 400) + 24),
    };
  });

  const activeCrate = () => hoveredCrate() ?? selectedCrate();

  // Direct dependencies (outgoing) + direct dependents (incoming) of focused crate
  const focusSets = createMemo(() => {
    const focus = activeCrate();
    if (!focus) return null;
    const c = crateByName().get(focus);
    const deps = new Set<string>(c?.deps ?? []);
    const dependents = new Set<string>(dependentsMap().get(focus) ?? []);
    const all = new Set<string>([focus, ...deps, ...dependents]);
    return { focus, deps, dependents, all };
  });

  createEffect(() => {
    if (!fullscreen()) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setFullscreen(false);
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => window.removeEventListener("keydown", onKey));
  });

  const selectedObj = createMemo(() => {
    const name = selectedCrate();
    return name ? crateByName().get(name) ?? null : null;
  });

  const renderSvg = (idPrefix: string) => {
    const l = layout();
    return (
      <svg
        width={l.width}
        height={l.height}
        viewBox={`0 0 ${l.width} ${l.height}`}
        class="block overflow-visible"
      >
        <defs>
          <marker
            id={`${idPrefix}-arr-muted`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="5.5"
            markerHeight="5.5"
            orient="auto"
          >
            <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="#4e5661" />
          </marker>
          <marker
            id={`${idPrefix}-arr-out`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="6"
            markerHeight="6"
            orient="auto"
          >
            <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="#569cd6" />
          </marker>
          <marker
            id={`${idPrefix}-arr-in`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="6"
            markerHeight="6"
            orient="auto"
          >
            <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="#4ec9b0" />
          </marker>
          <marker
            id={`${idPrefix}-arr-add`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="6"
            markerHeight="6"
            orient="auto"
          >
            <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="#3fb950" />
          </marker>
          <marker
            id={`${idPrefix}-arr-rem`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="6"
            markerHeight="6"
            orient="auto"
          >
            <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="#f85149" />
          </marker>
        </defs>

        {/* Layer swimlane bands (in full workspace overview) */}
        <Show when={l.bands.length > 0}>
          <g>
            <For each={l.bands}>
              {(band) => {
                const st = getLayerStyle(band.layer);
                return (
                  <g>
                    <rect
                      x={band.x}
                      y={band.y}
                      width={band.w}
                      height={band.h}
                      rx={7}
                      fill="rgba(255,255,255,0.015)"
                      stroke="rgba(255,255,255,0.06)"
                      stroke-width={1}
                    />
                    <circle
                      cx={band.x + 14}
                      cy={band.y + 12}
                      r={3}
                      fill={st.dot}
                      opacity={0.85}
                    />
                    <text
                      x={band.x + 23}
                      y={band.y + 15.5}
                      class="font-mono text-[10px] font-semibold uppercase tracking-wider"
                      fill="#8b949e"
                    >
                      {band.layer} ({band.count})
                    </text>
                  </g>
                );
              }}
            </For>
          </g>
        </Show>

        {/* Workspace dependency edges */}
        <g>
          <For each={l.edges}>
            {(edge) => {
              const fs = () => focusSets();
              const isOutgoing = () => fs()?.focus === edge.from;
              const isIncoming = () => fs()?.focus === edge.to;
              const isHi = () => isOutgoing() || isIncoming();
              const isDim = () => !!fs() && !isHi();
              const baseOpacity = () => (l.isBanded ? 0.08 : 0.45);

              const stroke = () => {
                if (isOutgoing()) return "#569cd6";
                if (isIncoming()) return "#4ec9b0";
                if (edge.status === "added") return "#3fb950";
                if (edge.status === "removed") return "#f85149";
                return "#3e444e";
              };
              const marker = () => {
                if (isOutgoing()) return `url(#${idPrefix}-arr-out)`;
                if (isIncoming()) return `url(#${idPrefix}-arr-in)`;
                if (edge.status === "added") return `url(#${idPrefix}-arr-add)`;
                if (edge.status === "removed") return `url(#${idPrefix}-arr-rem)`;
                return l.isBanded ? undefined : `url(#${idPrefix}-arr-muted)`;
              };

              return (
                <path
                  d={edge.path}
                  fill="none"
                  stroke={stroke()}
                  stroke-width={isHi() ? 1.8 : 1.0}
                  stroke-dasharray={edge.status === "removed" ? "4 3" : undefined}
                  opacity={isDim() ? 0.03 : isHi() ? 0.95 : baseOpacity()}
                  marker-end={marker()}
                />
              );
            }}
          </For>
        </g>

        {/* Crate nodes */}
        <g>
          <For each={l.nodes}>
            {(pn) => {
              const st = getLayerStyle(pn.crate.layer);
              const fs = () => focusSets();
              const isFocused = () => fs()?.focus === pn.crate.name;
              const isDep = () => !!fs()?.deps.has(pn.crate.name);
              const isDependent = () => !!fs()?.dependents.has(pn.crate.name);
              const isDim = () => !!fs() && !fs()!.all.has(pn.crate.name);

              const strokeColor = () => {
                if (isFocused()) return "#ffffff";
                if (isDep()) return "#569cd6";
                if (isDependent()) return "#4ec9b0";
                if (pn.crate.status === "added") return "#3fb950";
                if (pn.crate.status === "removed") return "#f85149";
                return st.stroke;
              };

              return (
                <g
                  data-graph-node="1"
                  class="cursor-pointer"
                  opacity={isDim() ? 0.2 : 1}
                  onMouseEnter={() => setHoveredCrate(pn.crate.name)}
                  onMouseLeave={() => setHoveredCrate(null)}
                  onClick={(e) => {
                    e.stopPropagation();
                    setSelectedCrate((prev) =>
                      prev === pn.crate.name ? null : pn.crate.name,
                    );
                  }}
                >
                  <title>
                    {`${pn.crate.name} (${pn.crate.layer} · ${pn.crate.path})\n${pn.crate.deps.length} workspace deps · ${(dependentsMap().get(pn.crate.name) ?? []).length} dependents`}
                  </title>
                  <rect
                    x={pn.x}
                    y={pn.y}
                    width={pn.w}
                    height={pn.h}
                    rx={5}
                    fill={isFocused() ? "#252932" : st.fill}
                    stroke={strokeColor()}
                    stroke-width={isFocused() ? 1.8 : isDep() || isDependent() ? 1.4 : 1}
                    stroke-dasharray={pn.crate.status === "removed" ? "4 3" : undefined}
                  />
                  <circle
                    cx={pn.x + 11}
                    cy={pn.y + pn.h / 2}
                    r={3}
                    fill={st.dot}
                  />
                  <text
                    x={pn.x + 20}
                    y={pn.y + pn.h / 2 + 4}
                    class="font-mono text-[11px] font-medium"
                    fill={isFocused() ? "#ffffff" : st.text}
                    text-decoration={
                      pn.crate.status === "removed" ? "line-through" : undefined
                    }
                  >
                    {pn.crate.name.length > 24
                      ? `${pn.crate.name.slice(0, 23)}…`
                      : pn.crate.name}
                  </text>
                </g>
              );
            }}
          </For>
        </g>
      </svg>
    );
  };

  return (
    <div class="flex h-full min-h-0 flex-col gap-2.5 px-5 py-3">
      {/* Compact Toolbar: Layer Filters + Search + Legend */}
      <div class="flex shrink-0 flex-wrap items-center justify-between gap-2">
        <div class="flex flex-wrap items-center gap-1 font-mono text-[11px]">
          <button
            type="button"
            onClick={() => setLayerFilter(null)}
            class={`rounded px-2 py-0.5 transition ${
              layerFilter() === null
                ? "bg-[var(--vscode-accent)] text-white"
                : "bg-[var(--vscode-elevated)] text-[var(--vscode-fg-muted)] hover:text-white"
            }`}
          >
            All ({allCrates().length})
          </button>
          <For each={layerCounts()}>
            {([layer, count]) => {
              const st = getLayerStyle(layer);
              return (
                <button
                  type="button"
                  onClick={() =>
                    setLayerFilter((prev) => (prev === layer ? null : layer))
                  }
                  class={`inline-flex items-center gap-1.5 rounded px-2 py-0.5 transition ${
                    layerFilter() === layer
                      ? "bg-[var(--vscode-accent)] text-white"
                      : "bg-[var(--vscode-elevated)] text-[var(--vscode-fg-muted)] hover:text-white"
                  }`}
                >
                  <span
                    class="h-1.5 w-1.5 rounded-full"
                    style={{ background: st.dot }}
                  />
                  <span>
                    {layer} ({count})
                  </span>
                </button>
              );
            }}
          </For>
        </div>

        <div class="flex items-center gap-3">
          <span class="hidden font-mono text-[10.5px] text-[var(--vscode-fg-subtle)] lg:inline">
            {visibleData().nodes.length} crates · {visibleData().edges.length} workspace deps
          </span>
          <div class="relative">
            <Search class="pointer-events-none absolute top-1.5 left-2 h-3.5 w-3.5 text-[var(--vscode-fg-muted)]" />
            <input
              type="text"
              value={searchQuery()}
              onInput={(e) => setSearchQuery(e.currentTarget.value)}
              placeholder="Filter crate..."
              class="w-44 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-input)] py-0.5 pr-6 pl-7 font-mono text-[11.5px] text-white placeholder-[var(--vscode-fg-muted)] outline-none focus:border-[var(--vscode-accent)]"
            />
            <Show when={searchQuery().length > 0}>
              <button
                type="button"
                onClick={() => setSearchQuery("")}
                class="absolute top-1.5 right-1.5 text-[var(--vscode-fg-muted)] hover:text-white"
              >
                <X class="h-3 w-3" />
              </button>
            </Show>
          </div>
        </div>
      </div>

      {/* Interactive Workspace Dependency Graph */}
      <DepsViewport
        graphWidth={layout().width}
        graphHeight={layout().height}
        isFullscreen={false}
        onRequestFullscreen={() => setFullscreen(true)}
      >
        {renderSvg("crate-inline")}
      </DepsViewport>

      {/* Selected Crate Focus Strip */}
      <Show when={selectedObj()}>
        {(sc) => {
          const deps = () => sc().deps;
          const dependents = () => dependentsMap().get(sc().name) ?? [];
          const st = () => getLayerStyle(sc().layer);
          return (
            <div class="shrink-0 rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] px-3.5 py-2.5 font-mono text-[11.5px]">
              <div class="flex items-center justify-between gap-2">
                <div class="flex flex-wrap items-center gap-2">
                  <span
                    class="h-2 w-2 rounded-full"
                    style={{ background: st().dot }}
                  />
                  <span class="font-semibold text-[var(--vscode-fg-bright)]">
                    {sc().name}
                  </span>
                  <span
                    class="rounded px-1.5 py-0.5 text-[10px] uppercase"
                    style={{ color: st().text, background: "rgba(255,255,255,0.06)" }}
                  >
                    {sc().layer}
                  </span>
                  <span class="text-[11px] text-[var(--vscode-fg-muted)]">
                    {sc().path}
                  </span>
                </div>
                <div class="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => setIsolateSelected((v) => !v)}
                    class={`rounded border px-2 py-0.5 text-[10.5px] transition ${
                      isolateSelected()
                        ? "border-[var(--vscode-accent)] bg-[var(--vscode-accent)] text-white"
                        : "border-[var(--vscode-border-strong)] bg-[var(--vscode-bg)] text-[var(--vscode-fg)] hover:border-[var(--vscode-accent)] hover:text-white"
                    }`}
                  >
                    {isolateSelected() ? "Show all" : "Isolate graph"}
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setIsolateSelected(false);
                      setSelectedCrate(null);
                    }}
                    class="rounded p-0.5 text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
                    title="Clear selection"
                  >
                    <X class="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>

              <div class="mt-2 grid gap-2 md:grid-cols-2">
                <div class="flex flex-wrap items-center gap-1">
                  <span class="mr-1 inline-flex items-center gap-1 text-[10.5px] text-[#569cd6]">
                    <ArrowUpRight class="h-3 w-3" />
                    deps ({deps().length})
                  </span>
                  <For each={deps()}>
                    {(d) => (
                      <button
                        type="button"
                        onClick={() => setSelectedCrate(d)}
                        class="rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-bg)] px-1.5 py-[1px] text-[10.5px] text-[#9cdcfe] hover:border-[var(--vscode-accent)] hover:text-white"
                      >
                        {d}
                      </button>
                    )}
                  </For>
                  <Show when={deps().length === 0}>
                    <span class="text-[10.5px] text-[var(--vscode-fg-subtle)]">none</span>
                  </Show>
                </div>

                <div class="flex flex-wrap items-center gap-1">
                  <span class="mr-1 inline-flex items-center gap-1 text-[10.5px] text-[#4ec9b0]">
                    <ArrowDownLeft class="h-3 w-3" />
                    used by ({dependents().length})
                  </span>
                  <For each={dependents()}>
                    {(d) => (
                      <button
                        type="button"
                        onClick={() => setSelectedCrate(d)}
                        class="rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-bg)] px-1.5 py-[1px] text-[10.5px] text-[#4ec9b0] hover:border-[var(--vscode-accent)] hover:text-white"
                      >
                        {d}
                      </button>
                    )}
                  </For>
                  <Show when={dependents().length === 0}>
                    <span class="text-[10.5px] text-[var(--vscode-fg-subtle)]">none</span>
                  </Show>
                </div>
              </div>
            </div>
          );
        }}
      </Show>

      <Show when={fullscreen()}>
        <DepsViewport
          graphWidth={layout().width}
          graphHeight={layout().height}
          isFullscreen={true}
          onCloseFullscreen={() => setFullscreen(false)}
        >
          {renderSvg("crate-modal")}
        </DepsViewport>
      </Show>
    </div>
  );
}
