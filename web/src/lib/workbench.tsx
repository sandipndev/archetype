import {
  createContext,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  onMount,
  useContext,
  type Accessor,
  type ParentProps,
} from "solid-js";
import {
  api,
  type AtlasIndex,
  type AtlasMeta,
  type FlowGraph,
  type HealthResponse,
  type HistoryResponse,
  type PrReviewBundle,
  type ReviewMeta,
  type SourceMatch,
} from "./api";
import { buildFlowIndex, type FlowIndex } from "./flow-slicer";
import type { PillarKey } from "./pillars";
import type { OutlineItem } from "./spec-parser";
import {
  buildSymbolIndex,
  findSymbolInReviewDiffs,
  resolveSymbolInAtlas,
  type SymbolIndex,
} from "./symbol-index";

export type SymbolOrigin =
  | "atlas-visual"
  | "atlas-spec"
  | "review-visual"
  | "review-diff";

export interface ResolvedSymbolTarget {
  mode: "atlas-spec" | "review-diff" | "review-base";
  atlasId?: string;
  reviewId?: string;
  relPath: string;
  line: number;
  /** Opens Visual view with `#hash` highlight for entities, value objects, DTOs, rejections, and constructors */
  view?: "visual" | "spec" | "diff";
  hash?: string;
  tooltip: string;
}

export type ActivityView =
  | "explorer"
  | "flows"
  | "search"
  | "reviews"
  | "compile";

export type WorkspaceMode = "atlas" | "review";
export type ThemeMode = "dark" | "light";
export type BottomPanelTab = "sourcemap" | "problems" | "mcp";
export type InspectorTab = "outline" | "references" | "sourcemap";

export interface EditorTab {
  id: string;
  label: string;
  sublabel?: string;
  pillar?: PillarKey;
  badge?: string;
  kind:
    | "spec"
    | "flow"
    | "atlas-overview"
    | "crates"
    | "review-entities"
    | "review-diff"
    | "review-radar"
    | "review-stacks"
    | "review-raw"
    | "compile"
    | "welcome";
}

export interface LoadedAtlas {
  meta: AtlasMeta;
  index: AtlasIndex;
  allFiles: string[];
  allFilesSet: Set<string>;
}

export interface ActiveSpecState {
  atlasId: string;
  relPath: string;
  content: string;
  lineCount: number;
  activeLine: number | null;
  outline: OutlineItem[];
  sourceMatches: SourceMatch[];
  loadingSourceMatches: boolean;
}

export interface ActiveReviewState {
  meta: ReviewMeta;
  bundle: PrReviewBundle;
  rawSpec: string;
}

interface WorkbenchContextValue {
  health: Accessor<HealthResponse | null>;
  history: Accessor<HistoryResponse>;
  refreshHistory: () => Promise<void>;

  workspaceMode: Accessor<WorkspaceMode>;
  setWorkspaceMode: (mode: WorkspaceMode) => void;

  theme: Accessor<ThemeMode>;
  setTheme: (theme: ThemeMode) => void;
  toggleTheme: () => void;

  activeView: Accessor<ActivityView>;
  setActiveView: (view: ActivityView) => void;
  toggleActivityView: (view: ActivityView) => void;

  sidebarOpen: Accessor<boolean>;
  setSidebarOpen: (open: boolean) => void;
  sidebarWidth: Accessor<number>;
  setSidebarWidth: (w: number) => void;

  bottomPanelOpen: Accessor<boolean>;
  setBottomPanelOpen: (open: boolean) => void;
  bottomPanelHeight: Accessor<number>;
  setBottomPanelHeight: (h: number) => void;
  bottomTab: Accessor<BottomPanelTab>;
  setBottomTab: (tab: BottomPanelTab) => void;

  inspectorOpen: Accessor<boolean>;
  setInspectorOpen: (open: boolean) => void;
  inspectorTab: Accessor<InspectorTab>;
  setInspectorTab: (tab: InspectorTab) => void;

  commandPaletteOpen: Accessor<boolean>;
  commandPalettePrefix: Accessor<string>;
  openCommandPalette: (prefix?: string) => void;
  closeCommandPalette: () => void;

  activeAtlasId: Accessor<string | null>;
  setActiveAtlasId: (id: string | null) => void;
  activeAtlas: Accessor<LoadedAtlas | null>;
  atlasLoading: Accessor<boolean>;
  atlasError: Accessor<string | null>;
  ensureAtlasLoaded: (id: string) => Promise<LoadedAtlas | null>;

  activeReviewId: Accessor<string | null>;
  setActiveReviewId: (id: string | null) => void;
  activeReview: Accessor<ActiveReviewState | null>;
  activeReviewBaseAtlas: Accessor<LoadedAtlas | null>;
  reviewLoading: Accessor<boolean>;
  reviewError: Accessor<string | null>;
  ensureReviewLoaded: (id: string) => Promise<ActiveReviewState | null>;
  setActiveReview: (review: ActiveReviewState | null) => void;

  activeFlowIndex: Accessor<FlowIndex | null>;
  flowLoading: Accessor<boolean>;
  flowError: Accessor<string | null>;
  ensureAtlasFlowsLoaded: (atlasId: string) => Promise<FlowIndex | null>;
  ensureReviewFlowsLoaded: (reviewId: string) => Promise<FlowIndex | null>;

  openTabs: Accessor<EditorTab[]>;
  registerTab: (tab: EditorTab) => void;
  closeTab: (id: string) => EditorTab | null;
  closeAllTabs: () => void;

  activeSpec: Accessor<ActiveSpecState | null>;
  setActiveSpec: (spec: ActiveSpecState | null) => void;
  setActiveSpecLine: (line: number | null) => void;

  activeDiffPath: Accessor<string | null>;
  setActiveDiffPath: (path: string | null) => void;

  jumpToLineRequest: Accessor<{ line: number; seq: number } | null>;
  requestJumpToLine: (line: number) => void;

  statusMessage: Accessor<string | null>;
  flashStatus: (msg: string) => void;

  modKeyHeld: Accessor<boolean>;
  resolveSymbolTarget: (
    rawToken: string,
    contextRelPath: string,
    origin: SymbolOrigin,
  ) => ResolvedSymbolTarget | null;
}

const WorkbenchContext = createContext<WorkbenchContextValue>();

export function WorkbenchProvider(props: ParentProps) {
  const [health, setHealth] = createSignal<HealthResponse | null>(null);
  const [history, setHistory] = createSignal<HistoryResponse>({
    atlases: [],
    reviews: [],
  });

  const [workspaceMode, setWorkspaceMode] = createSignal<WorkspaceMode>("atlas");
  const initialTheme: ThemeMode =
    typeof window !== "undefined" &&
    window.localStorage.getItem("archetype-theme") === "light"
      ? "light"
      : "dark";
  const [theme, setThemeSignal] = createSignal<ThemeMode>(initialTheme);

  const setTheme = (next: ThemeMode) => {
    setThemeSignal(next);
    if (typeof document !== "undefined") {
      document.documentElement.dataset.theme = next;
    }
    try {
      window.localStorage.setItem("archetype-theme", next);
    } catch {
      // ignore
    }
  };

  const toggleTheme = () => setTheme(theme() === "dark" ? "light" : "dark");

  createEffect(() => {
    if (typeof document !== "undefined") {
      document.documentElement.dataset.theme = theme();
    }
  });
  const [activeView, setActiveView] = createSignal<ActivityView>("explorer");
  const [sidebarOpen, setSidebarOpen] = createSignal(true);
  const [sidebarWidth, setSidebarWidth] = createSignal(276);

  const [bottomPanelOpen, setBottomPanelOpen] = createSignal(false);
  const [bottomPanelHeight, setBottomPanelHeight] = createSignal(220);
  const [bottomTab, setBottomTab] = createSignal<BottomPanelTab>("sourcemap");

  const [inspectorOpen, setInspectorOpen] = createSignal(true);
  const [inspectorTab, setInspectorTab] = createSignal<InspectorTab>("outline");

  const [commandPaletteOpen, setCommandPaletteOpen] = createSignal(false);
  const [commandPalettePrefix, setCommandPalettePrefix] = createSignal("");

  const [activeAtlasId, setActiveAtlasId] = createSignal<string | null>(null);
  const [atlasCache, setAtlasCache] = createSignal<Record<string, LoadedAtlas>>(
    {},
  );
  const [atlasLoading, setAtlasLoading] = createSignal(false);
  const [atlasError, setAtlasError] = createSignal<string | null>(null);

  const [activeReviewId, setActiveReviewId] = createSignal<string | null>(null);
  const [reviewCache, setReviewCache] = createSignal<
    Record<string, ActiveReviewState>
  >({});
  const [reviewLoading, setReviewLoading] = createSignal(false);
  const [reviewError, setReviewError] = createSignal<string | null>(null);

  const [openTabs, setOpenTabs] = createSignal<EditorTab[]>([]);
  const [activeSpec, setActiveSpec] = createSignal<ActiveSpecState | null>(null);
  const [activeDiffPath, setActiveDiffPath] = createSignal<string | null>(null);

  const [jumpToLineRequest, setJumpToLineRequest] = createSignal<{
    line: number;
    seq: number;
  } | null>(null);
  let jumpSeq = 0;

  const [statusMessage, setStatusMessage] = createSignal<string | null>(null);
  let statusTimer: number | undefined;

  const [modKeyHeld, setModKeyHeld] = createSignal(false);
  const [symbolIndexCache, setSymbolIndexCache] = createSignal<
    Record<string, SymbolIndex>
  >({});
  const inFlightSymbolIndex = new Map<string, Promise<SymbolIndex | null>>();
  const [reviewBaseCache, setReviewBaseCache] = createSignal<
    Record<string, LoadedAtlas>
  >({});
  const inFlightReviewBase = new Map<string, Promise<LoadedAtlas | null>>();

  const [flowCache, setFlowCache] = createSignal<Record<string, FlowIndex>>({});
  const [flowLoading, setFlowLoading] = createSignal(false);
  const [flowError, setFlowError] = createSignal<string | null>(null);
  const inFlightFlows = new Map<string, Promise<FlowIndex | null>>();

  const ensureAtlasFlowsLoaded = async (
    atlasId: string,
  ): Promise<FlowIndex | null> => {
    const key = `atlas:${atlasId}`;
    const existing = flowCache()[key];
    if (existing) {
      setFlowError(null);
      return existing;
    }
    const inflight = inFlightFlows.get(key);
    if (inflight) return inflight;

    setFlowLoading(true);
    setFlowError(null);
    const p = api
      .getAtlasFlows(atlasId)
      .then((g: FlowGraph) => {
        const idx = buildFlowIndex(g);
        setFlowCache((prev) => ({ ...prev, [key]: idx }));
        return idx;
      })
      .catch((err) => {
        setFlowError(err instanceof Error ? err.message : String(err));
        return null;
      })
      .finally(() => {
        inFlightFlows.delete(key);
        setFlowLoading(false);
      });
    inFlightFlows.set(key, p);
    return p;
  };

  const ensureReviewFlowsLoaded = async (
    reviewId: string,
  ): Promise<FlowIndex | null> => {
    const key = `review:${reviewId}`;
    const existing = flowCache()[key];
    if (existing) {
      setFlowError(null);
      return existing;
    }
    const inflight = inFlightFlows.get(key);
    if (inflight) return inflight;

    setFlowLoading(true);
    setFlowError(null);
    const p = api
      .getReviewFlows(reviewId)
      .then((g: FlowGraph) => {
        const idx = buildFlowIndex(g);
        setFlowCache((prev) => ({ ...prev, [key]: idx }));
        return idx;
      })
      .catch((err) => {
        setFlowError(err instanceof Error ? err.message : String(err));
        return null;
      })
      .finally(() => {
        inFlightFlows.delete(key);
        setFlowLoading(false);
      });
    inFlightFlows.set(key, p);
    return p;
  };

  const ensureSymbolIndexLoaded = async (
    atlasId: string,
  ): Promise<SymbolIndex | null> => {
    const key = `atlas:${atlasId}`;
    const existing = symbolIndexCache()[key];
    if (existing) return existing;
    const inflight = inFlightSymbolIndex.get(key);
    if (inflight) return inflight;

    const p = api
      .getAtlasSourceMap(atlasId)
      .then((sm) => {
        const idx = buildSymbolIndex(sm);
        setSymbolIndexCache((prev) => ({ ...prev, [key]: idx }));
        return idx;
      })
      .catch(() => null)
      .finally(() => {
        inFlightSymbolIndex.delete(key);
      });
    inFlightSymbolIndex.set(key, p);
    return p;
  };

  const ensureReviewBaseSymbolIndexLoaded = async (
    reviewId: string,
  ): Promise<SymbolIndex | null> => {
    const key = `review-base:${reviewId}`;
    const existing = symbolIndexCache()[key];
    if (existing) return existing;
    const inflight = inFlightSymbolIndex.get(key);
    if (inflight) return inflight;

    const p = api
      .getReviewBaseSourceMap(reviewId)
      .then((sm) => {
        const idx = buildSymbolIndex(sm);
        setSymbolIndexCache((prev) => ({ ...prev, [key]: idx }));
        return idx;
      })
      .catch(() => null)
      .finally(() => {
        inFlightSymbolIndex.delete(key);
      });
    inFlightSymbolIndex.set(key, p);
    return p;
  };

  const ensureReviewBaseLoaded = async (
    reviewId: string,
  ): Promise<LoadedAtlas | null> => {
    const existing = reviewBaseCache()[reviewId];
    if (existing) return existing;
    const inflight = inFlightReviewBase.get(reviewId);
    if (inflight) return inflight;

    const p = api
      .getReviewBase(reviewId)
      .then((res) => {
        const allFiles = Object.values(res.index.files).flat().sort();
        const loaded: LoadedAtlas = {
          meta: res.meta,
          index: res.index,
          allFiles,
          allFilesSet: new Set(allFiles),
        };
        setReviewBaseCache((prev) => ({ ...prev, [reviewId]: loaded }));
        return loaded;
      })
      .catch(() => null)
      .finally(() => {
        inFlightReviewBase.delete(reviewId);
      });
    inFlightReviewBase.set(reviewId, p);
    return p;
  };

  const flashStatus = (msg: string) => {
    setStatusMessage(msg);
    if (statusTimer) window.clearTimeout(statusTimer);
    statusTimer = window.setTimeout(() => setStatusMessage(null), 2200);
  };

  const inFlightAtlas = new Map<string, Promise<LoadedAtlas | null>>();
  const inFlightReview = new Map<string, Promise<ActiveReviewState | null>>();

  const ensureAtlasLoaded = async (id: string): Promise<LoadedAtlas | null> => {
    const existing = atlasCache()[id];
    if (existing) {
      setAtlasError(null);
      return existing;
    }
    const inflight = inFlightAtlas.get(id);
    if (inflight) return inflight;

    setAtlasLoading(true);
    setAtlasError(null);
    const p = api
      .getAtlas(id)
      .then((res) => {
        const allFiles = Object.values(res.index.files).flat().sort();
        const loaded: LoadedAtlas = {
          meta: res.meta,
          index: res.index,
          allFiles,
          allFilesSet: new Set(allFiles),
        };
        setAtlasCache((prev) => ({ ...prev, [id]: loaded }));
        return loaded;
      })
      .catch((err) => {
        setAtlasError(err instanceof Error ? err.message : String(err));
        return null;
      })
      .finally(() => {
        inFlightAtlas.delete(id);
        setAtlasLoading(false);
      });

    inFlightAtlas.set(id, p);
    return p;
  };

  const ensureReviewLoaded = async (
    id: string,
  ): Promise<ActiveReviewState | null> => {
    const existing = reviewCache()[id];
    if (existing) {
      setReviewError(null);
      return existing;
    }
    const inflight = inFlightReview.get(id);
    if (inflight) return inflight;

    setReviewLoading(true);
    setReviewError(null);
    const p = Promise.all([api.getReview(id), api.getReviewSpec(id)])
      .then(([res, rawSpec]) => {
        const loaded: ActiveReviewState = {
          meta: res.meta,
          bundle: res.bundle,
          rawSpec,
        };
        setReviewCache((prev) => ({ ...prev, [id]: loaded }));
        return loaded;
      })
      .catch((err) => {
        setReviewError(err instanceof Error ? err.message : String(err));
        return null;
      })
      .finally(() => {
        inFlightReview.delete(id);
        setReviewLoading(false);
      });

    inFlightReview.set(id, p);
    return p;
  };

  const refreshHistory = async () => {
    try {
      const h = await api.health();
      setHealth(h);
    } catch {
      // keep previous state on transient failure
    }
  };

  onMount(() => {
    void refreshHistory();

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Control" || e.key === "Meta") {
        setModKeyHeld(true);
      }
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        openCommandPalette(e.shiftKey ? ">" : "");
      } else if (mod && e.key.toLowerCase() === "p") {
        e.preventDefault();
        openCommandPalette(e.shiftKey ? ">" : "");
      } else if (mod && e.key.toLowerCase() === "b") {
        e.preventDefault();
        setSidebarOpen((v) => !v);
      } else if (mod && e.key.toLowerCase() === "j") {
        e.preventDefault();
        setBottomPanelOpen((v) => !v);
      } else if (mod && e.shiftKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        setActiveView("search");
        setSidebarOpen(true);
      } else if (mod && e.shiftKey && e.key.toLowerCase() === "e") {
        e.preventDefault();
        setActiveView("explorer");
        setSidebarOpen(true);
      } else if (mod && e.shiftKey && e.key.toLowerCase() === "g") {
        e.preventDefault();
        setActiveView("flows");
        setSidebarOpen(true);
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (e.key === "Control" || e.key === "Meta") {
        setModKeyHeld(e.ctrlKey || e.metaKey);
      }
    };
    const onBlur = () => setModKeyHeld(false);

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", onBlur);
    onCleanup(() => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", onBlur);
      if (statusTimer) window.clearTimeout(statusTimer);
    });
  });

  createEffect(() => {
    const id = activeAtlasId();
    if (id && !atlasCache()[id]) {
      void ensureAtlasLoaded(id);
    }
  });

  createEffect(() => {
    const id = activeReviewId();
    if (id && workspaceMode() === "review" && !reviewCache()[id]) {
      void ensureReviewLoaded(id);
    }
  });

  const activeAtlas = createMemo(() => {
    const id = activeAtlasId();
    if (!id) return null;
    return atlasCache()[id] ?? null;
  });

  const activeReview = createMemo(() => {
    const id = activeReviewId();
    if (!id) return null;
    return reviewCache()[id] ?? null;
  });

  // Atlas ID used for symbol Go-to-Definition in repo mode (or fallback when a review has no embedded base)
  const symbolAtlasId = createMemo(() => {
    if (workspaceMode() === "review") {
      const rev = activeReview();
      const atlases = history().atlases;
      if (rev && atlases.length > 0) {
        const match = atlases.find(
          (a) => a.owner === rev.meta.owner && a.repo === rev.meta.repo,
        );
        if (match) return match.id;
      }
      return activeAtlasId() ?? atlases[0]?.id ?? null;
    }
    return activeAtlasId() ?? history().atlases[0]?.id ?? null;
  });

  const activeReviewBaseAtlas = createMemo(() => {
    const rev = activeReview();
    if (!rev?.meta.has_base) return null;
    return reviewBaseCache()[rev.meta.id] ?? null;
  });

  const activeFlowIndex = createMemo(() => {
    if (workspaceMode() === "review") {
      const rev = activeReview();
      if (rev?.meta.has_base) {
        return flowCache()[`review:${rev.meta.id}`] ?? null;
      }
      const aid = symbolAtlasId();
      return aid ? (flowCache()[`atlas:${aid}`] ?? null) : null;
    }
    const aid = activeAtlasId();
    return aid ? (flowCache()[`atlas:${aid}`] ?? null) : null;
  });

  createEffect(() => {
    if (activeView() !== "flows") return;
    if (workspaceMode() === "review") {
      const rev = activeReview();
      if (rev?.meta.has_base) {
        if (!flowCache()[`review:${rev.meta.id}`]) {
          void ensureReviewFlowsLoaded(rev.meta.id);
        }
        return;
      }
      const aid = symbolAtlasId();
      if (aid && !flowCache()[`atlas:${aid}`]) {
        void ensureAtlasFlowsLoaded(aid);
      }
    } else {
      const aid = activeAtlasId();
      if (aid && !flowCache()[`atlas:${aid}`]) {
        void ensureAtlasFlowsLoaded(aid);
      }
    }
  });

  createEffect(() => {
    const rev = activeReview();
    if (rev?.meta.has_base) {
      if (!reviewBaseCache()[rev.meta.id]) {
        void ensureReviewBaseLoaded(rev.meta.id);
      }
      if (!symbolIndexCache()[`review-base:${rev.meta.id}`]) {
        void ensureReviewBaseSymbolIndexLoaded(rev.meta.id);
      }
    }
  });

  createEffect(() => {
    const aid = symbolAtlasId();
    if (aid && !symbolIndexCache()[`atlas:${aid}`]) {
      void ensureSymbolIndexLoaded(aid);
    }
  });

  const resolveSymbolTarget = (
    rawToken: string,
    contextRelPath: string,
    origin: SymbolOrigin,
  ): ResolvedSymbolTarget | null => {
    const aid = symbolAtlasId();
    const rev = activeReview();
    const useReviewBase =
      (origin === "review-diff" || origin === "review-visual") &&
      !!rev?.meta.has_base;

    const symIdx = useReviewBase
      ? (symbolIndexCache()[`review-base:${rev!.meta.id}`] ??
        (aid ? symbolIndexCache()[`atlas:${aid}`] : null) ??
        null)
      : (aid ? (symbolIndexCache()[`atlas:${aid}`] ?? null) : null);

    const atlasDef = resolveSymbolInAtlas(symIdx, rawToken, contextRelPath);

    const shouldOpenVisual = (relPath: string) => {
      if (
        !relPath.startsWith("entities/") &&
        !relPath.startsWith("services/") &&
        !relPath.startsWith("effects/")
      ) {
        return false;
      }
      // Clicking a symbol in the SAME file while already in Visual jumps to its Spec/code line!
      if ((origin === "atlas-visual" || origin === "review-visual") && relPath === contextRelPath) {
        return false;
      }
      return true;
    };

    const makeBaseTarget = (prefix: string): ResolvedSymbolTarget | null => {
      if (!atlasDef) return null;
      const openVisual = shouldOpenVisual(atlasDef.relPath);
      const hash = openVisual ? atlasDef.name : undefined;
      if (useReviewBase && rev) {
        return {
          mode: "review-base",
          reviewId: rev.meta.id,
          relPath: atlasDef.relPath,
          line: atlasDef.line,
          view: openVisual ? "visual" : "spec",
          hash,
          tooltip: `${prefix}${atlasDef.name} (${atlasDef.kind}) — ${atlasDef.relPath}${hash ? `#${hash}` : `:${atlasDef.line}`}`,
        };
      }
      if (aid) {
        return {
          mode: "atlas-spec",
          atlasId: aid,
          relPath: atlasDef.relPath,
          line: atlasDef.line,
          view: openVisual ? "visual" : "spec",
          hash,
          tooltip: `${prefix}${atlasDef.name} (${atlasDef.kind}) — ${atlasDef.relPath}${hash ? `#${hash}` : `:${atlasDef.line}`}`,
        };
      }
      return null;
    };

    if (origin === "atlas-visual" || origin === "atlas-spec") {
      if (!atlasDef || !aid) return null;
      const openVisual = shouldOpenVisual(atlasDef.relPath);
      const hash = openVisual ? atlasDef.name : undefined;
      return {
        mode: "atlas-spec",
        atlasId: aid,
        relPath: atlasDef.relPath,
        line: atlasDef.line,
        view: openVisual ? "visual" : "spec",
        hash,
        tooltip: `${atlasDef.name} (${atlasDef.kind}) — ${atlasDef.relPath}${hash ? `#${hash}` : `:${atlasDef.line}`}`,
      };
    }

    if (origin === "review-diff") {
      const baseTarget = makeBaseTarget("Base: ");
      if (baseTarget) return baseTarget;
      if (rev) {
        const diffHit = findSymbolInReviewDiffs(rev.bundle.spec_diffs, rawToken);
        if (diffHit) {
          const openVisual = shouldOpenVisual(diffHit.relPath);
          const symName = rawToken.split("::").pop() ?? rawToken;
          return {
            mode: "review-diff",
            reviewId: rev.meta.id,
            relPath: diffHit.relPath,
            line: diffHit.line,
            view: openVisual ? "visual" : "diff",
            hash: openVisual ? symName : undefined,
            tooltip: `PR Diff (new): ${symName} — ${diffHit.relPath}${openVisual ? `#${symName}` : `:${diffHit.line}`}`,
          };
        }
      }
      return null;
    }

    // origin === "review-visual":
    if (rev) {
      const lookupName = atlasDef?.name ?? rawToken.split("::").pop() ?? rawToken;
      const diffHit = findSymbolInReviewDiffs(
        rev.bundle.spec_diffs,
        lookupName,
        atlasDef?.relPath,
      );
      if (diffHit && diffHit.relPath !== contextRelPath) {
        const openVisual = shouldOpenVisual(diffHit.relPath);
        return {
          mode: "review-diff",
          reviewId: rev.meta.id,
          relPath: diffHit.relPath,
          line: diffHit.line,
          view: openVisual ? "visual" : "diff",
          hash: openVisual ? lookupName : undefined,
          tooltip: `PR Diff: ${lookupName} — ${diffHit.relPath}${openVisual ? `#${lookupName}` : `:${diffHit.line}`}`,
        };
      }
      const baseTarget = makeBaseTarget("Base: ");
      if (baseTarget) return baseTarget;
      if (diffHit) {
        const openVisual = shouldOpenVisual(diffHit.relPath);
        return {
          mode: "review-diff",
          reviewId: rev.meta.id,
          relPath: diffHit.relPath,
          line: diffHit.line,
          view: openVisual ? "visual" : "diff",
          hash: openVisual ? lookupName : undefined,
          tooltip: `PR Diff: ${lookupName} — ${diffHit.relPath}${openVisual ? `#${lookupName}` : `:${diffHit.line}`}`,
        };
      }
    }

    return makeBaseTarget("Repo: ");
  };

  const setActiveReview = (review: ActiveReviewState | null) => {
    if (!review) {
      setActiveDiffPath(null);
      return;
    }
    setActiveReviewId(review.meta.id);
    setReviewCache((prev) => ({ ...prev, [review.meta.id]: review }));
  };

  const toggleActivityView = (view: ActivityView) => {
    if (activeView() === view && sidebarOpen()) {
      setSidebarOpen(false);
    } else {
      setActiveView(view);
      setSidebarOpen(true);
    }
  };

  const openCommandPalette = (prefix = "") => {
    setCommandPalettePrefix(prefix);
    setCommandPaletteOpen(true);
  };

  const closeCommandPalette = () => {
    setCommandPaletteOpen(false);
  };

  const registerTab = (tab: EditorTab) => {
    setOpenTabs((prev) => {
      const idx = prev.findIndex((t) => t.id === tab.id);
      if (idx !== -1) {
        const copy = prev.slice();
        copy[idx] = tab;
        return copy;
      }
      // Reuse the active Flow tab (VS Code preview-tab style) so browsing flows in
      // Flow Explorer doesn't spam 10 identical-looking tabs across the tab strip.
      if (tab.kind === "flow") {
        const flowIdx = prev.findIndex((t) => t.kind === "flow");
        if (flowIdx !== -1) {
          const copy = prev.slice();
          copy[flowIdx] = tab;
          return copy;
        }
      }
      const next = [...prev, tab];
      return next.length > 18 ? next.slice(next.length - 18) : next;
    });
  };

  const closeTab = (id: string): EditorTab | null => {
    let fallback: EditorTab | null = null;
    setOpenTabs((prev) => {
      const idx = prev.findIndex((t) => t.id === id);
      if (idx === -1) return prev;
      const next = prev.filter((t) => t.id !== id);
      fallback = next[Math.min(idx, next.length - 1)] ?? null;
      return next;
    });
    return fallback;
  };

  const closeAllTabs = () => {
    setOpenTabs([]);
  };

  const setActiveSpecLine = (line: number | null) => {
    setActiveSpec((prev) =>
      prev && prev.activeLine !== line ? { ...prev, activeLine: line } : prev,
    );
  };

  const requestJumpToLine = (line: number) => {
    jumpSeq += 1;
    setJumpToLineRequest({ line, seq: jumpSeq });
  };

  return (
    <WorkbenchContext.Provider
      value={{
        health,
        history,
        refreshHistory,
        workspaceMode,
        setWorkspaceMode,
        theme,
        setTheme,
        toggleTheme,
        activeView,
        setActiveView,
        toggleActivityView,
        sidebarOpen,
        setSidebarOpen,
        sidebarWidth,
        setSidebarWidth,
        bottomPanelOpen,
        setBottomPanelOpen,
        bottomPanelHeight,
        setBottomPanelHeight,
        bottomTab,
        setBottomTab,
        inspectorOpen,
        setInspectorOpen,
        inspectorTab,
        setInspectorTab,
        commandPaletteOpen,
        commandPalettePrefix,
        openCommandPalette,
        closeCommandPalette,
        activeAtlasId,
        setActiveAtlasId,
        activeAtlas,
        atlasLoading,
        atlasError,
        ensureAtlasLoaded,
        activeReviewId,
        setActiveReviewId,
        activeReview,
        activeReviewBaseAtlas,
        reviewLoading,
        reviewError,
        ensureReviewLoaded,
        setActiveReview,
        activeFlowIndex,
        flowLoading,
        flowError,
        ensureAtlasFlowsLoaded,
        ensureReviewFlowsLoaded,
        openTabs,
        registerTab,
        closeTab,
        closeAllTabs,
        activeSpec,
        setActiveSpec,
        setActiveSpecLine,
        activeDiffPath,
        setActiveDiffPath,
        jumpToLineRequest,
        requestJumpToLine,
        statusMessage,
        flashStatus,
        modKeyHeld,
        resolveSymbolTarget,
      }}
    >
      {props.children}
    </WorkbenchContext.Provider>
  );
}

export function useWorkbench(): WorkbenchContextValue {
  const ctx = useContext(WorkbenchContext);
  if (!ctx) {
    throw new Error("useWorkbench must be used inside WorkbenchProvider");
  }
  return ctx;
}
