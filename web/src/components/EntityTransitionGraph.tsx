import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import dagre from "@dagrejs/dagre";
import { Maximize2, X, ZoomIn, ZoomOut } from "@/components/icons";
import type {
  DiffStatus,
  ParsedCreateSpec,
  ParsedEventItem,
  ParsedTerminalState,
  ParsedTransitionEdge,
} from "@/lib/entity-diff-parser";

interface EntityTransitionGraphProps {
  title?: string;
  events: ParsedEventItem[];
  transitions: ParsedTransitionEdge[];
  terminals: ParsedTerminalState[];
  createSpec?: ParsedCreateSpec | null;
  highlightedCommand?: string | null;
  onHoverCommand?: (cmd: string | null) => void;
  onSelectCommand?: (cmd: string) => void;
}

interface CreatedMarker {
  conditional: boolean;
  tooltip: string;
}

interface LayoutNode {
  id: string;
  label: string;
  tooltip?: string;
  kind: "state" | "any" | "command";
  command?: string;
  fromAny?: boolean;
  status: DiffStatus;
  created?: CreatedMarker;
  terminal?: "added" | "removed" | "unchanged";
  x: number;
  y: number;
  w: number;
  h: number;
}

interface RenderEdge {
  id: string;
  fromId: string;
  toId: string;
  label: string;
  tooltip: string;
  command: string;
  fromAny?: boolean;
  status: DiffStatus;
  path: string;
  labelX: number;
  labelY: number;
  labelW: number;
}

const STATE_H = 30;
const ANY_H = 26;
const CMD_NODE_H = 22;
const LABEL_H = 20;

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
    const p1x = curr.x - (v1x / len1) * r;
    const p1y = curr.y - (v1y / len1) * r;
    const p2x = curr.x + (v2x / len2) * r;
    const p2y = curr.y + (v2y / len2) * r;

    d += ` L ${p1x} ${p1y} Q ${curr.x} ${curr.y} ${p2x} ${p2y}`;
  }

  const last = points[points.length - 1];
  d += ` L ${last.x} ${last.y}`;
  return d;
}

function shortCmdName(cmd: string): string {
  return cmd.length > 28 ? `${cmd.slice(0, 26)}…` : cmd;
}

interface InteractiveViewportProps {
  graphWidth: number;
  graphHeight: number;
  isFullscreen: boolean;
  onRequestFullscreen?: () => void;
  onCloseFullscreen?: () => void;
  title?: string;
  renderContent: () => any;
}

function InteractiveViewport(props: InteractiveViewportProps) {
  const [canvasEl, setCanvasEl] = createSignal<HTMLDivElement | null>(null);
  const [zoom, setZoom] = createSignal(1);
  const [pan, setPan] = createSignal({ x: 0, y: 0 });
  const [dragging, setDragging] = createSignal(false);

  let dragStart = { x: 0, y: 0, panX: 0, panY: 0 };

  const fitView = () => {
    const el = canvasEl();
    if (!el) return;
    const vw = el.clientWidth || 800;
    const vh = el.clientHeight || 300;
    const pad = props.isFullscreen ? 48 : 24;
    const rawScale = Math.min(
      (vw - pad) / Math.max(1, props.graphWidth),
      (vh - pad) / Math.max(1, props.graphHeight),
    );
    const scale = props.isFullscreen
      ? Math.min(1.15, Math.max(0.2, rawScale))
      : Math.min(1, Math.max(0.35, rawScale));
    setZoom(scale);
    setPan({
      x: (vw - props.graphWidth * scale) / 2,
      y: (vh - props.graphHeight * scale) / 2,
    });
  };

  const reset100 = () => {
    const el = canvasEl();
    if (!el) return;
    const vw = el.clientWidth || 800;
    const vh = el.clientHeight || 300;
    setZoom(1);
    setPan({
      x: Math.max(16, (vw - props.graphWidth) / 2),
      y: Math.max(12, (vh - props.graphHeight) / 2),
    });
  };

  const zoomAtPoint = (cx: number, cy: number, factor: number) => {
    const prevZ = zoom();
    const nextZ = Math.min(4, Math.max(0.15, prevZ * factor));
    const ratio = nextZ / prevZ;
    const p = pan();
    setZoom(nextZ);
    setPan({
      x: cx - (cx - p.x) * ratio,
      y: cy - (cy - p.y) * ratio,
    });
  };

  const stepZoom = (factor: number) => {
    const el = canvasEl();
    const vw = el?.clientWidth ?? 800;
    const vh = el?.clientHeight ?? 300;
    zoomAtPoint(vw / 2, vh / 2, factor);
  };

  const onMouseDown = (e: MouseEvent) => {
    if (e.button !== 0) return;
    setDragging(true);
    const p = pan();
    dragStart = { x: e.clientX, y: e.clientY, panX: p.x, panY: p.y };
    const onMove = (ev: MouseEvent) => {
      setPan({
        x: dragStart.panX + (ev.clientX - dragStart.x),
        y: dragStart.panY + (ev.clientY - dragStart.y),
      });
    };
    const onUp = () => {
      setDragging(false);
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  createEffect(() => {
    const el = canvasEl();
    const gw = props.graphWidth;
    const gh = props.graphHeight;
    if (!el || !gw || !gh) return;
    window.requestAnimationFrame(() => {
      fitView();
    });
  });

  createEffect(() => {
    const el = canvasEl();
    if (!el) return;

    const onWheel = (e: WheelEvent) => {
      const isPinch = e.ctrlKey || e.metaKey;
      if (!props.isFullscreen && !isPinch && Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
        e.preventDefault();
        const p = pan();
        setPan({ x: p.x - e.deltaX, y: p.y });
        return;
      }

      e.preventDefault();
      const rect = el.getBoundingClientRect();
      const cx = e.clientX - rect.left;
      const cy = e.clientY - rect.top;
      const dy =
        e.deltaMode === 1 ? e.deltaY * 16 : e.deltaMode === 2 ? e.deltaY * 120 : e.deltaY;
      const sensitivity = isPinch ? 0.012 : 0.0028;
      const factor = Math.exp(-dy * sensitivity);
      zoomAtPoint(cx, cy, factor);
    };

    let lastGestureScale = 1;
    const onGestureStart = (e: Event) => {
      e.preventDefault();
      lastGestureScale = (e as any).scale || 1;
    };
    const onGestureChange = (e: Event) => {
      e.preventDefault();
      const ge = e as any;
      const nextScale = ge.scale || 1;
      const factor = nextScale / (lastGestureScale || 1);
      lastGestureScale = nextScale;
      const rect = el.getBoundingClientRect();
      const cx =
        typeof ge.clientX === "number" ? ge.clientX - rect.left : el.clientWidth / 2;
      const cy =
        typeof ge.clientY === "number" ? ge.clientY - rect.top : el.clientHeight / 2;
      zoomAtPoint(cx, cy, factor);
    };

    let lastTouchDist: number | null = null;
    let lastTouchCenter: { x: number; y: number } | null = null;

    const getTouchMetrics = (touches: TouchList) => {
      if (touches.length === 1) {
        return { dist: null, x: touches[0].clientX, y: touches[0].clientY };
      }
      const dx = touches[0].clientX - touches[1].clientX;
      const dy = touches[0].clientY - touches[1].clientY;
      return {
        dist: Math.hypot(dx, dy),
        x: (touches[0].clientX + touches[1].clientX) / 2,
        y: (touches[0].clientY + touches[1].clientY) / 2,
      };
    };

    const onTouchStart = (e: TouchEvent) => {
      if (e.touches.length === 0) return;
      const m = getTouchMetrics(e.touches);
      lastTouchDist = m.dist;
      lastTouchCenter = { x: m.x, y: m.y };
    };

    const onTouchMove = (e: TouchEvent) => {
      if (e.touches.length === 0) return;
      e.preventDefault();
      const m = getTouchMetrics(e.touches);
      if (lastTouchCenter) {
        const p = pan();
        setPan({ x: p.x + (m.x - lastTouchCenter.x), y: p.y + (m.y - lastTouchCenter.y) });
      }
      if (m.dist && lastTouchDist && lastTouchDist > 0) {
        const rect = el.getBoundingClientRect();
        zoomAtPoint(m.x - rect.left, m.y - rect.top, m.dist / lastTouchDist);
      }
      lastTouchDist = m.dist;
      lastTouchCenter = { x: m.x, y: m.y };
    };

    const onTouchEnd = (e: TouchEvent) => {
      if (e.touches.length === 0) {
        lastTouchDist = null;
        lastTouchCenter = null;
      } else {
        const m = getTouchMetrics(e.touches);
        lastTouchDist = m.dist;
        lastTouchCenter = { x: m.x, y: m.y };
      }
    };

    const onKey = (e: KeyboardEvent) => {
      if (!props.isFullscreen) return;
      if (e.key === "Escape") {
        e.preventDefault();
        props.onCloseFullscreen?.();
      } else if (e.key === "+" || e.key === "=") {
        stepZoom(1.2);
      } else if (e.key === "-") {
        stepZoom(1 / 1.2);
      } else if (e.key === "0") {
        fitView();
      }
    };

    el.addEventListener("wheel", onWheel, { passive: false });
    el.addEventListener("gesturestart", onGestureStart, { passive: false } as AddEventListenerOptions);
    el.addEventListener("gesturechange", onGestureChange, { passive: false } as AddEventListenerOptions);
    el.addEventListener("touchstart", onTouchStart, { passive: false });
    el.addEventListener("touchmove", onTouchMove, { passive: false });
    el.addEventListener("touchend", onTouchEnd);
    window.addEventListener("keydown", onKey);

    onCleanup(() => {
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("gesturestart", onGestureStart);
      el.removeEventListener("gesturechange", onGestureChange);
      el.removeEventListener("touchstart", onTouchStart);
      el.removeEventListener("touchmove", onTouchMove);
      el.removeEventListener("touchend", onTouchEnd);
      window.removeEventListener("keydown", onKey);
    });
  });

  const inlineHeight = () => Math.min(390, Math.max(220, props.graphHeight + 24));

  const controls = () => (
    <div class="flex items-center gap-1 font-mono text-[10.5px]">
      <button
        type="button"
        onClick={() => stepZoom(1 / 1.2)}
        class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-white"
        title="Zoom Out"
      >
        <ZoomOut class="h-3.5 w-3.5" />
      </button>
      <span class="min-w-[38px] text-center text-[var(--vscode-fg)] tabular-nums">
        {Math.round(zoom() * 100)}%
      </span>
      <button
        type="button"
        onClick={() => stepZoom(1.2)}
        class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-white"
        title="Zoom In"
      >
        <ZoomIn class="h-3.5 w-3.5" />
      </button>
      <button
        type="button"
        onClick={fitView}
        class="rounded border border-[var(--vscode-border-strong)] px-1.5 py-0.5 text-[10px] text-[var(--vscode-fg)] hover:border-[var(--vscode-accent)] hover:text-white"
        title="Fit"
      >
        Fit
      </button>
      <button
        type="button"
        onClick={reset100}
        class="rounded border border-[var(--vscode-border-strong)] px-1.5 py-0.5 text-[10px] text-[var(--vscode-fg)] hover:border-[var(--vscode-accent)] hover:text-white"
      >
        100%
      </button>
      <Show
        when={props.isFullscreen}
        fallback={
          <button
            type="button"
            onClick={() => props.onRequestFullscreen?.()}
            class="ml-0.5 rounded border border-[var(--vscode-border-strong)] p-1 text-[var(--vscode-fg-muted)] hover:border-[var(--vscode-accent)] hover:text-white"
            title="Fullscreen"
          >
            <Maximize2 class="h-3 w-3" />
          </button>
        }
      >
        <div class="mx-1 h-3.5 w-[1px] bg-[var(--vscode-border-strong)]" />
        <button
          type="button"
          onClick={() => props.onCloseFullscreen?.()}
          class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-white"
          title="Close (Esc)"
        >
          <X class="h-4 w-4" />
        </button>
      </Show>
    </div>
  );

  return (
    <Show
      when={props.isFullscreen}
      fallback={
        <div class="relative overflow-hidden rounded border border-[var(--vscode-border)] bg-[#181818]">
          <div class="absolute top-1.5 right-1.5 z-10 rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)]/90 px-1 py-0.5 backdrop-blur-sm">
            {controls()}
          </div>
          <div
            ref={(node) => setCanvasEl(node)}
            onMouseDown={onMouseDown}
            style={{ height: `${inlineHeight()}px` }}
            class={`relative w-full touch-none overflow-hidden ${
              dragging() ? "cursor-grabbing" : "cursor-grab"
            }`}
          >
            <div
              style={{
                transform: `translate(${pan().x}px, ${pan().y}px) scale(${zoom()})`,
                "transform-origin": "0 0",
                width: `${props.graphWidth}px`,
                height: `${props.graphHeight}px`,
              }}
            >
              {props.renderContent()}
            </div>
          </div>
        </div>
      }
    >
      <div class="fixed inset-0 z-50 flex flex-col bg-[#161616]">
        <div class="flex h-[36px] shrink-0 select-none items-center justify-between border-b border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] px-3 text-[12px]">
          <div class="flex items-center gap-2 font-mono">
            <span class="font-semibold text-[var(--vscode-fg-bright)]">
              {props.title ?? "Entity"}
            </span>
            <span class="text-[var(--vscode-fg-subtle)]">Lifecycle</span>
          </div>
          {controls()}
        </div>

        <div
          ref={(node) => setCanvasEl(node)}
          onMouseDown={onMouseDown}
          class={`relative min-h-0 flex-1 touch-none overflow-hidden ${
            dragging() ? "cursor-grabbing" : "cursor-grab"
          }`}
        >
          <div
            style={{
              transform: `translate(${pan().x}px, ${pan().y}px) scale(${zoom()})`,
              "transform-origin": "0 0",
              width: `${props.graphWidth}px`,
              height: `${props.graphHeight}px`,
            }}
          >
            {props.renderContent()}
          </div>
        </div>
      </div>
    </Show>
  );
}

export function EntityTransitionGraph(props: EntityTransitionGraphProps) {
  const [fullscreen, setFullscreen] = createSignal(false);

  const layout = createMemo(() => {
    const eventStatus = new Map<string, DiffStatus>();
    for (const ev of props.events) eventStatus.set(ev.name, ev.status);

    const terminalMap = new Map<string, "added" | "removed" | "unchanged">();
    for (const t of props.terminals) terminalMap.set(t.name, t.status);

    // 1. Mark creation-emitted events with ● (solid = always, hollow = conditional)
    const createdMap = new Map<string, CreatedMarker>();
    if (props.createSpec && props.createSpec.emits.length > 0) {
      for (const em of props.createSpec.emits) {
        if (em.status === "removed") continue;
        const whenIdx = em.payload.indexOf("when ");
        const conditional = whenIdx !== -1;
        const condText = conditional ? em.payload.slice(whenIdx).trim() : "";
        createdMap.set(em.eventName, {
          conditional,
          tooltip: conditional
            ? `Created by ${props.createSpec.name} (${condText})`
            : `Created by ${props.createSpec.name}`,
        });
      }
    } else {
      const hasInit =
        props.events.some((e) => e.name === "Initialized") ||
        props.transitions.some(
          (t) => t.from.includes("Initialized") || t.to.includes("Initialized"),
        );
      if (hasInit) {
        createdMap.set("Initialized", {
          conditional: false,
          tooltip: "Initial state (create)",
        });
      }
    }

    // 2. Group real command transitions by command name (deduplicating diff lines so
    //    each command appears ONCE, with per-source and per-target edge diff statuses).
    interface CmdTransitionGroup {
      command: string;
      status: DiffStatus;
      sources: { id: string; status: "added" | "removed" | "unchanged" }[];
      targets: { id: string; status: "added" | "removed" | "unchanged" }[];
    }

    interface CmdAcc {
      command: string;
      inOld: boolean;
      inNew: boolean;
      oldSources: Set<string>;
      newSources: Set<string>;
      sourceOrder: string[];
      oldTargets: Set<string>;
      newTargets: Set<string>;
      targetOrder: string[];
    }

    const byCmd = new Map<string, CmdAcc>();
    for (const tr of props.transitions) {
      if (tr.to.length === 0) continue;
      for (const cmd of tr.commands) {
        if (!cmd || cmd === "create") continue;
        let acc = byCmd.get(cmd);
        if (!acc) {
          acc = {
            command: cmd,
            inOld: false,
            inNew: false,
            oldSources: new Set(),
            newSources: new Set(),
            sourceOrder: [],
            oldTargets: new Set(),
            newTargets: new Set(),
            targetOrder: [],
          };
          byCmd.set(cmd, acc);
        }
        const addToOld = tr.status === "removed" || tr.status === "unchanged";
        const addToNew = tr.status === "added" || tr.status === "unchanged";
        if (addToOld) acc.inOld = true;
        if (addToNew) acc.inNew = true;

        for (const s of tr.from) {
          if (!acc.sourceOrder.includes(s)) acc.sourceOrder.push(s);
          if (addToOld) acc.oldSources.add(s);
          if (addToNew) acc.newSources.add(s);
        }
        for (const t of tr.to) {
          if (!acc.targetOrder.includes(t)) acc.targetOrder.push(t);
          if (addToOld) acc.oldTargets.add(t);
          if (addToNew) acc.newTargets.add(t);
        }
      }
    }

    const cmdGroups: CmdTransitionGroup[] = [];
    for (const acc of byCmd.values()) {
      const status: DiffStatus =
        acc.inNew && !acc.inOld
          ? "added"
          : acc.inOld && !acc.inNew
            ? "removed"
            : "unchanged";
      const sources = acc.sourceOrder.map((id) => {
        const o = acc.oldSources.has(id);
        const n = acc.newSources.has(id);
        const st: "added" | "removed" | "unchanged" =
          n && !o ? "added" : o && !n ? "removed" : "unchanged";
        return { id, status: st };
      });
      const targets = acc.targetOrder.map((id) => {
        const o = acc.oldTargets.has(id);
        const n = acc.newTargets.has(id);
        const st: "added" | "removed" | "unchanged" =
          n && !o ? "added" : o && !n ? "removed" : "unchanged";
        return { id, status: st };
      });
      cmdGroups.push({ command: acc.command, status, sources, targets });
    }

    // 3. Collect states and collapse wide 5+-source fan-ins into one subtle italicized `any state` source
    const stateIds = new Set<string>();
    const anyMembers = new Set<string>();
    let usedAny = false;

    for (const cg of cmdGroups) {
      if (cg.sources.length >= 5) {
        usedAny = true;
        for (const s of cg.sources) anyMembers.add(s.id);
      } else {
        for (const s of cg.sources) stateIds.add(s.id);
      }
      for (const t of cg.targets) stateIds.add(t.id);
    }

    for (const k of createdMap.keys()) stateIds.add(k);
    if (props.events.length <= 12) {
      for (const ev of props.events) stateIds.add(ev.name);
    }

    if (stateIds.size === 0 && !usedAny) {
      return {
        nodes: [] as LayoutNode[],
        edges: [] as RenderEdge[],
        width: 320,
        height: 80,
      };
    }

    const measureStateNode = (id: string) => {
      const status = eventStatus.get(id) ?? "unchanged";
      const displayLabel =
        status === "added" ? `+ ${id}` : status === "modified" ? `~ ${id}` : id;
      const extraPad = (createdMap.has(id) ? 16 : 0) + (terminalMap.has(id) ? 16 : 0);
      return Math.max(96, displayLabel.length * 7.4 + 24 + extraPad);
    };

    const g = new dagre.graphlib.Graph({ multigraph: true });
    g.setGraph({
      rankdir: "TB",
      nodesep: 28,
      ranksep: 44,
      edgesep: 20,
      marginx: 24,
      marginy: 22,
    });
    g.setDefaultEdgeLabel(() => ({}));

    const anyLabel = `any state (${anyMembers.size})`;
    const anyWidth = Math.max(108, anyLabel.length * 6.8 + 26);
    if (usedAny) {
      g.setNode("__any__", { width: anyWidth, height: ANY_H });
    }

    for (const id of stateIds) {
      g.setNode(id, { width: measureStateNode(id), height: STATE_H });
    }

    const cmdMeta = new Map<
      string,
      {
        label: string;
        command: string;
        status: DiffStatus;
        w: number;
        fromAny: boolean;
      }
    >();
    const edgeRecs: {
      name: string;
      from: string;
      to: string;
      command: string;
      status: DiffStatus;
      label: string;
      labelW: number;
      fromAny: boolean;
    }[] = [];

    let seq = 0;
    let eIdx = 0;
    for (const cg of cmdGroups) {
      const fromAny = cg.sources.length >= 5;
      const effectiveSources = fromAny
        ? [{ id: "__any__", status: cg.status as "added" | "removed" | "unchanged" }]
        : cg.sources;
      const short = shortCmdName(cg.command);
      const isPureSelfLoop =
        effectiveSources.length === 1 &&
        cg.targets.length === 1 &&
        effectiveSources[0].id === cg.targets[0].id;
      const useJunction =
        effectiveSources.length >= 2 || cg.targets.length >= 2 || isPureSelfLoop;

      if (useJunction) {
        const cid = `__cmd_${seq++}_${cg.command}`;
        const cw = Math.max(46, short.length * 6.5 + 18);
        cmdMeta.set(cid, {
          label: short,
          command: cg.command,
          status: cg.status,
          w: cw,
          fromAny,
        });
        g.setNode(cid, { width: cw, height: CMD_NODE_H });

        for (const s of effectiveSources) {
          const name = `e${eIdx++}`;
          g.setEdge(s.id, cid, { width: 0, height: 0 }, name);
          edgeRecs.push({
            name,
            from: s.id,
            to: cid,
            command: cg.command,
            status: s.status,
            label: "",
            labelW: 0,
            fromAny,
          });
        }
        for (const t of cg.targets) {
          const name = `e${eIdx++}`;
          g.setEdge(cid, t.id, { width: 0, height: 0 }, name);
          edgeRecs.push({
            name,
            from: cid,
            to: t.id,
            command: cg.command,
            status: t.status,
            label: "",
            labelW: 0,
            fromAny,
          });
        }
      } else if (effectiveSources.length === 1 && cg.targets.length === 1) {
        const labelW = Math.max(36, short.length * 6.5 + 16);
        const name = `e${eIdx++}`;
        const edgeSt =
          cg.status !== "unchanged"
            ? cg.status
            : effectiveSources[0].status !== "unchanged"
              ? effectiveSources[0].status
              : cg.targets[0].status;
        g.setEdge(
          effectiveSources[0].id,
          cg.targets[0].id,
          { width: labelW, height: LABEL_H, labelpos: "c" },
          name,
        );
        edgeRecs.push({
          name,
          from: effectiveSources[0].id,
          to: cg.targets[0].id,
          command: cg.command,
          status: edgeSt,
          label: short,
          labelW,
          fromAny,
        });
      }
    }

    dagre.layout(g);

    const nodes: LayoutNode[] = [];
    if (usedAny) {
      const pos = g.node("__any__");
      if (pos) {
        const sortedMembers = Array.from(anyMembers).sort();
        nodes.push({
          id: "__any__",
          label: anyLabel,
          tooltip: `Any of these ${sortedMembers.length} states: ${sortedMembers.join(", ")}`,
          kind: "any",
          status: "unchanged",
          x: pos.x - anyWidth / 2,
          y: pos.y - ANY_H / 2,
          w: anyWidth,
          h: ANY_H,
        });
      }
    }

    for (const id of stateIds) {
      const pos = g.node(id);
      if (!pos) continue;
      const w = measureStateNode(id);
      nodes.push({
        id,
        label: id,
        kind: "state",
        status: eventStatus.get(id) ?? "unchanged",
        created: createdMap.get(id),
        terminal: terminalMap.get(id),
        x: pos.x - w / 2,
        y: pos.y - STATE_H / 2,
        w,
        h: STATE_H,
      });
    }

    for (const [cid, cm] of cmdMeta.entries()) {
      const pos = g.node(cid);
      if (!pos) continue;
      nodes.push({
        id: cid,
        label: cm.label,
        tooltip: cm.command,
        kind: "command",
        command: cm.command,
        fromAny: cm.fromAny,
        status: cm.status,
        x: pos.x - cm.w / 2,
        y: pos.y - CMD_NODE_H / 2,
        w: cm.w,
        h: CMD_NODE_H,
      });
    }

    const edges: RenderEdge[] = [];
    for (const rec of edgeRecs) {
      const e = g.edge(rec.from, rec.to, rec.name);
      if (!e || !e.points || e.points.length === 0) continue;
      const mid = e.points[Math.floor(e.points.length / 2)];
      edges.push({
        id: rec.name,
        fromId: rec.from,
        toId: rec.to,
        label: rec.label,
        tooltip: rec.command,
        command: rec.command,
        fromAny: rec.fromAny,
        status: rec.status,
        path: buildSmoothPath(e.points),
        labelX: typeof e.x === "number" ? e.x : mid.x,
        labelY: typeof e.y === "number" ? e.y : mid.y,
        labelW: rec.labelW,
      });
    }

    const dim = g.graph();
    return {
      nodes,
      edges,
      width: Math.max(360, Math.ceil((dim.width ?? 400) + 12)),
      height: Math.max(110, Math.ceil((dim.height ?? 140) + 12)),
    };
  });

  const edgeStroke = (status: RenderEdge["status"]) =>
    status === "added"
      ? "#3fb950"
      : status === "removed"
        ? "#f85149"
        : "#555a60";

  const renderSvg = (idPrefix: string, isModal: boolean) => {
    const marker = (status: RenderEdge["status"], highlighted = false) =>
      highlighted
        ? `url(#${idPrefix}-arrow-highlight)`
        : status === "added"
          ? `url(#${idPrefix}-arrow-added)`
          : status === "removed"
            ? `url(#${idPrefix}-arrow-removed)`
            : `url(#${idPrefix}-arrow-neutral)`;

    const highlightedFromAny = () => {
      const hc = props.highlightedCommand;
      if (!hc) return false;
      return (
        layout().nodes.some((n) => n.kind === "command" && n.command === hc && n.fromAny) ||
        layout().edges.some((e) => e.command === hc && e.fromAny)
      );
    };

    return (
      <svg
        width={layout().width}
        height={layout().height}
        viewBox={`0 0 ${layout().width} ${layout().height}`}
        class="block select-none"
      >
        <defs>
          <marker
            id={`${idPrefix}-arrow-neutral`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="5.5"
            markerHeight="5.5"
            orient="auto-start-reverse"
          >
            <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#6e7681" />
          </marker>
          <marker
            id={`${idPrefix}-arrow-added`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="5.5"
            markerHeight="5.5"
            orient="auto-start-reverse"
          >
            <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#3fb950" />
          </marker>
          <marker
            id={`${idPrefix}-arrow-removed`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="5.5"
            markerHeight="5.5"
            orient="auto-start-reverse"
          >
            <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#f85149" />
          </marker>
          <marker
            id={`${idPrefix}-arrow-highlight`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="5.5"
            markerHeight="5.5"
            orient="auto-start-reverse"
          >
            <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="#0078d4" />
          </marker>
        </defs>

        {/* 1. Edge paths (every edge belongs to a real command) */}
        <For each={layout().edges}>
          {(edge) => {
            const isHighlighted = () =>
              !!props.highlightedCommand &&
              edge.command === props.highlightedCommand;
            const dimmed = () =>
              !!props.highlightedCommand &&
              edge.command !== props.highlightedCommand;
            return (
              <path
                d={edge.path}
                fill="none"
                stroke={isHighlighted() ? "#0078d4" : edgeStroke(edge.status)}
                stroke-width={isHighlighted() ? 2 : 1.25}
                stroke-dasharray={edge.status === "removed" ? "4 3" : undefined}
                opacity={dimmed() ? 0.2 : 1}
                marker-end={marker(edge.status, isHighlighted())}
              />
            );
          }}
        </For>

        {/* 2. Nodes (real states, subtle italicized "any state" source, & clickable command pills) */}
        <For each={layout().nodes}>
          {(node) => {
            if (node.kind === "any") {
              return (
                <g>
                  <title>{node.tooltip}</title>
                  <rect
                    x={node.x}
                    y={node.y}
                    width={node.w}
                    height={node.h}
                    rx={13}
                    fill="rgba(255, 255, 255, 0.02)"
                    stroke={highlightedFromAny() ? "#0078d4" : "#4a5260"}
                    stroke-width={highlightedFromAny() ? 1.4 : 1}
                    stroke-dasharray="3 3"
                  />
                  <text
                    x={node.x + node.w / 2}
                    y={node.y + node.h / 2 + 3.5}
                    text-anchor="middle"
                    class="text-[11px] italic"
                    fill={highlightedFromAny() ? "#79c0ff" : "#9aa4b2"}
                  >
                    {node.label}
                  </text>
                </g>
              );
            }

            if (node.kind === "command") {
              const isHighlighted = () =>
                !!props.highlightedCommand &&
                node.command === props.highlightedCommand;
              const dimmed = () =>
                !!props.highlightedCommand &&
                node.command !== props.highlightedCommand;
              return (
                <g
                  class="cursor-pointer"
                  opacity={dimmed() ? 0.25 : 1}
                  onMouseEnter={() => props.onHoverCommand?.(node.command ?? null)}
                  onMouseLeave={() => props.onHoverCommand?.(null)}
                  onClick={(e) => {
                    if (!node.command) return;
                    e.stopPropagation();
                    if (isModal) setFullscreen(false);
                    props.onSelectCommand?.(node.command);
                  }}
                >
                  <title>{node.tooltip ?? node.label}</title>
                  <rect
                    x={node.x}
                    y={node.y}
                    width={node.w}
                    height={node.h}
                    rx={4}
                    fill={
                      node.status === "added"
                        ? "#162b1c"
                        : node.status === "removed"
                          ? "#2d1818"
                          : "#232528"
                    }
                    stroke={
                      isHighlighted()
                        ? "#0078d4"
                        : node.status === "added"
                          ? "#3fb950"
                          : node.status === "removed"
                            ? "#f85149"
                            : "#454a52"
                    }
                    stroke-width={1}
                  />
                  <text
                    x={node.x + node.w / 2}
                    y={node.y + node.h / 2 + 3.5}
                    text-anchor="middle"
                    class="font-mono text-[10.5px]"
                    fill={
                      node.status === "added"
                        ? "#7ee787"
                        : node.status === "removed"
                          ? "#ffa198"
                          : "#dcdcaa"
                    }
                    text-decoration={
                      node.status === "removed" ? "line-through" : undefined
                    }
                  >
                    {node.label}
                  </text>
                </g>
              );
            }

            const fill =
              node.status === "added"
                ? "rgba(63, 185, 80, 0.12)"
                : node.status === "removed"
                  ? "rgba(248, 81, 73, 0.1)"
                  : node.status === "modified"
                    ? "rgba(226, 192, 141, 0.08)"
                    : "#1f1f1f";
            const stroke =
              node.status === "added"
                ? "#3fb950"
                : node.status === "removed"
                  ? "#f85149"
                  : node.status === "modified"
                    ? "#cca700"
                    : "#3c3c3c";
            const textFill =
              node.status === "added"
                ? "#7ee787"
                : node.status === "removed"
                  ? "#ffa198"
                  : node.status === "modified"
                    ? "#e2c08d"
                    : "#e2e6eb";
            const termColor =
              node.terminal === "added"
                ? "#3fb950"
                : node.terminal === "removed"
                  ? "#f85149"
                  : "#6e7681";
            const createHighlighted = () =>
              !!node.created && props.highlightedCommand === "create";

            const leftShift = node.created ? 7 : 0;
            const rightShift = node.terminal ? 7 : 0;
            const textCenterX = node.x + node.w / 2 + leftShift - rightShift;

            return (
              <g>
                <rect
                  x={node.x}
                  y={node.y}
                  width={node.w}
                  height={node.h}
                  rx={6}
                  fill={fill}
                  stroke={createHighlighted() ? "#4ec9b0" : stroke}
                  stroke-width={createHighlighted() ? 1.5 : 1.2}
                  stroke-dasharray={node.status === "removed" ? "4 3" : undefined}
                />

                {/* Creation / initial marker (●) on left — clickable to jump to Create */}
                <Show when={node.created}>
                  {(cr) => (
                    <g
                      class="cursor-pointer"
                      onMouseEnter={() => props.onHoverCommand?.("create")}
                      onMouseLeave={() => props.onHoverCommand?.(null)}
                      onClick={(e) => {
                        e.stopPropagation();
                        if (isModal) setFullscreen(false);
                        props.onSelectCommand?.("create");
                      }}
                    >
                      <title>{cr().tooltip}</title>
                      <circle
                        cx={node.x + 12}
                        cy={node.y + node.h / 2}
                        r={8}
                        fill="transparent"
                      />
                      <circle
                        cx={node.x + 12}
                        cy={node.y + node.h / 2}
                        r={3.5}
                        fill={cr().conditional ? "none" : "#4ec9b0"}
                        stroke="#4ec9b0"
                        stroke-width={1.3}
                      />
                    </g>
                  )}
                </Show>

                <text
                  x={textCenterX}
                  y={node.y + node.h / 2 + 4}
                  text-anchor="middle"
                  class="font-mono text-[11.5px] font-medium"
                  fill={textFill}
                  text-decoration={
                    node.status === "removed" ? "line-through" : undefined
                  }
                >
                  {node.status === "added"
                    ? `+ ${node.label}`
                    : node.status === "modified"
                      ? `~ ${node.label}`
                      : node.label}
                </text>

                {/* Terminal marker (◎) on right */}
                <Show when={node.terminal}>
                  <g>
                    <title>Terminal state</title>
                    <circle
                      cx={node.x + node.w - 13}
                      cy={node.y + node.h / 2}
                      r={5}
                      fill="none"
                      stroke={termColor}
                      stroke-width={1.1}
                    />
                    <circle
                      cx={node.x + node.w - 13}
                      cy={node.y + node.h / 2}
                      r={2.4}
                      fill={termColor}
                    />
                  </g>
                </Show>
              </g>
            );
          }}
        </For>

        {/* 3. Single-edge clickable command pills */}
        <For each={layout().edges}>
          {(edge) => {
            if (!edge.label) return null;
            const isHighlighted = () =>
              !!props.highlightedCommand &&
              edge.command === props.highlightedCommand;
            const dimmed = () =>
              !!props.highlightedCommand &&
              edge.command !== props.highlightedCommand;
            return (
              <g
                class="cursor-pointer"
                opacity={dimmed() ? 0.25 : 1}
                onMouseEnter={() => props.onHoverCommand?.(edge.command)}
                onMouseLeave={() => props.onHoverCommand?.(null)}
                onClick={(e) => {
                  e.stopPropagation();
                  if (isModal) setFullscreen(false);
                  props.onSelectCommand?.(edge.command);
                }}
              >
                <title>{edge.tooltip}</title>
                <rect
                  x={edge.labelX - edge.labelW / 2}
                  y={edge.labelY - 9}
                  width={edge.labelW}
                  height={18}
                  rx={4}
                  fill={
                    edge.status === "added"
                      ? "#162b1c"
                      : edge.status === "removed"
                        ? "#2d1818"
                        : "#232528"
                  }
                  stroke={
                    isHighlighted()
                      ? "#0078d4"
                      : edge.status === "added"
                        ? "#3fb950"
                        : edge.status === "removed"
                          ? "#f85149"
                          : "#454a52"
                  }
                  stroke-width={1}
                />
                <text
                  x={edge.labelX}
                  y={edge.labelY + 3.5}
                  text-anchor="middle"
                  class="font-mono text-[10.5px]"
                  fill={
                    edge.status === "added"
                      ? "#7ee787"
                      : edge.status === "removed"
                        ? "#ffa198"
                        : "#dcdcaa"
                  }
                  text-decoration={
                    edge.status === "removed" ? "line-through" : undefined
                  }
                >
                  {edge.label}
                </text>
              </g>
            );
          }}
        </For>
      </svg>
    );
  };

  return (
    <Show when={layout().nodes.length > 0}>
      <InteractiveViewport
        graphWidth={layout().width}
        graphHeight={layout().height}
        isFullscreen={false}
        onRequestFullscreen={() => setFullscreen(true)}
        renderContent={() => renderSvg("inline", false)}
      />

      <Show when={fullscreen()}>
        <InteractiveViewport
          graphWidth={layout().width}
          graphHeight={layout().height}
          isFullscreen={true}
          title={props.title}
          onCloseFullscreen={() => setFullscreen(false)}
          renderContent={() => renderSvg("modal", true)}
        />
      </Show>
    </Show>
  );
}
