import { createEffect, createMemo, createSignal, For, Match, onCleanup, Show, Switch } from "solid-js";
import { createFileRoute, useNavigate } from "@tanstack/solid-router";
import {
  Check,
  ChevronDown,
  ChevronUp,
  Copy,
  ExternalLink,
  Workflow,
} from "@/components/icons";
import { inferFlowNodeIdFromSpecPath } from "@/lib/flow-slicer";
import { CrateDepsGraph } from "@/components/CrateDepsGraph";
import { EffectVisualDiff } from "@/components/EffectVisualDiff";
import { EntityVisualDiff } from "@/components/EntityVisualDiff";
import { ServiceVisualDiff } from "@/components/ServiceVisualDiff";
import { navigateToSymbol } from "@/components/SymbolText";
import { api } from "@/lib/api";
import { mergeDiffWithBase, type ContextDiffLine } from "@/lib/diff-context";
import { getFileBaseName, getSpecCrateAndName, inferPillarFromPath } from "@/lib/pillars";
import { tokenizeSpecLine } from "@/lib/spec-parser";
import { useWorkbench } from "@/lib/workbench";

interface DiffSearch {
  view?: "visual" | "diff";
  line?: number;
}

const baseFileCache = new Map<string, string>();

function ReviewDiffRoute() {
  const params = Route.useParams();
  const search = Route.useSearch();
  const navigate = useNavigate();
  const wb = useWorkbench();

  const [copied, setCopied] = createSignal(false);
  const [selectedLine, setSelectedLine] = createSignal<number | null>(null);
  const [showInContext, setShowInContext] = createSignal(false);
  const [baseContent, setBaseContent] = createSignal<string | null>(null);
  const [loadingBase, setLoadingBase] = createSignal(false);
  const [activeHunkIdx, setActiveHunkIdx] = createSignal(0);

  let diffScrollerRef: HTMLDivElement | undefined;

  const reviewId = () => params().reviewId;
  const relPath = () => params()._splat || "";

  const rev = () => wb.activeReview()!;

  const diff = createMemo(() => {
    const path = relPath();
    return rev().bundle.spec_diffs.find((d) => d.rel_path === path) ?? null;
  });

  const supportsVisual = createMemo(() => {
    const d = diff();
    return (
      d?.pillar === "entities" ||
      d?.pillar === "services" ||
      d?.pillar === "effects" ||
      d?.pillar === "crates"
    );
  });

  const activeView = createMemo<"visual" | "diff">(() => {
    if (!supportsVisual()) return "diff";
    return search().view ?? "visual";
  });

  const setView = (view: "visual" | "diff") => {
    void navigate({
      to: "/reviews/$reviewId/diff/$",
      params: { reviewId: reviewId(), _splat: relPath() },
      search: { view },
      replace: true,
    });
  };

  // Load the PR's exact base file so diffs can render in full base context
  createEffect(() => {
    const d = diff();
    const id = reviewId();
    const hasBase = !!rev().meta.has_base;
    const path = relPath();

    setActiveHunkIdx(0);

    if (!d || d.change !== "changed" || !hasBase) {
      setBaseContent(null);
      setLoadingBase(false);
      return;
    }

    const cacheKey = `${id}::${path}`;
    const cached = baseFileCache.get(cacheKey);
    if (cached !== undefined) {
      setBaseContent(cached);
      setLoadingBase(false);
      return;
    }

    let cancelled = false;
    setLoadingBase(true);
    api
      .getReviewBaseFile(id, path)
      .then((text) => {
        if (cancelled) return;
        baseFileCache.set(cacheKey, text);
        setBaseContent(text);
      })
      .catch(() => {
        if (cancelled) return;
        setBaseContent(null);
      })
      .finally(() => {
        if (!cancelled) setLoadingBase(false);
      });

    onCleanup(() => {
      cancelled = true;
    });
  });

  const mergedWithBase = createMemo(() => {
    const d = diff();
    if (!d) return null;
    return mergeDiffWithBase(baseContent(), d.diff_body, d.change);
  });

  const canShowInContext = createMemo(() => !!mergedWithBase()?.hasBaseContext);

  const merged = createMemo(() => {
    const d = diff();
    if (!d) return null;
    if (showInContext() && canShowInContext()) {
      return mergedWithBase()!;
    }
    return mergeDiffWithBase(null, d.diff_body, d.change);
  });

  const renderLines = createMemo<ContextDiffLine[]>(() => merged()?.lines ?? []);

  const scrollToDisplayLine = (lineNum: number, smooth = true) => {
    setSelectedLine(lineNum);
    window.requestAnimationFrame(() => {
      const el = diffScrollerRef?.querySelector(
        `[data-diff-line="${lineNum}"]`,
      ) as HTMLElement | null;
      if (el) {
        el.scrollIntoView({ block: "center", behavior: smooth ? "smooth" : "auto" });
      }
    });
  };

  const stepHunk = (delta: number) => {
    const anchors = merged()?.hunkAnchors ?? [];
    if (anchors.length === 0) return;
    const next = (activeHunkIdx() + delta + anchors.length) % anchors.length;
    setActiveHunkIdx(next);
    scrollToDisplayLine(anchors[next], true);
  };

  // Scroll to ?line=N (when jumped from Visual Ctrl+Click) or to the first change in full-context diff
  let lastAutoScrollKey = "";
  createEffect(() => {
    const view = activeView();
    const path = relPath();
    const m = merged();
    const explicitLine = search().line;
    if (view !== "diff" || !m) return;

    if (explicitLine && explicitLine > 0) {
      // Map hunk-relative line or direct line if possible
      const key = `${path}:explicit:${explicitLine}:${m.hasBaseContext}`;
      if (key !== lastAutoScrollKey) {
        lastAutoScrollKey = key;
        const targetLine =
          m.lines.find((l) => l.newLine === explicitLine || l.oldLine === explicitLine)
            ?.displayLine ?? Math.min(explicitLine, m.lines.length);
        scrollToDisplayLine(targetLine, false);
      }
      return;
    }

    if (m.hasBaseContext && m.hunkAnchors.length > 0) {
      const key = `${path}:first-hunk:${m.hunkAnchors[0]}`;
      if (key !== lastAutoScrollKey) {
        lastAutoScrollKey = key;
        setActiveHunkIdx(0);
        scrollToDisplayLine(m.hunkAnchors[0], false);
      }
    }
  });

  createEffect(() => {
    const id = reviewId();
    const path = relPath();
    const d = diff();
    if (!id || !path) return;

    wb.setActiveSpec(null);
    wb.setActiveDiffPath(path);
    const { crateName } = getSpecCrateAndName(path);
    wb.registerTab({
      id: `/reviews/${id}/diff/${path}`,
      label: getFileBaseName(path),
      sublabel: crateName,
      pillar: inferPillarFromPath(path),
      badge: d ? (d.change === "new" ? "A" : d.change === "removed" ? "D" : "M") : "M",
      kind: "review-diff",
    });
  });

  const copyDiff = () => {
    const d = diff();
    if (!d) return;
    void navigator.clipboard.writeText(d.diff_body);
    setCopied(true);
    wb.flashStatus(`Copied diff for ${d.rel_path}`);
    window.setTimeout(() => setCopied(false), 1500);
  };

  return (
    <Show
      when={diff()}
      fallback={
        <div class="p-6 font-mono text-[12px] text-[var(--vscode-fg-muted)]">
          Diff not found: {relPath()}
        </div>
      }
    >
      {(d) => (
        <div class="flex h-full flex-col overflow-hidden bg-[var(--vscode-bg)]">
          {/* Compact VS Code Editor Action Strip */}
          <div class="flex h-[28px] shrink-0 select-none items-center justify-between border-b border-[var(--vscode-border)] bg-[#1c1c1c] px-3 font-mono text-[11px] text-[var(--vscode-fg-muted)]">
            <div class="flex items-center gap-3">
              <span class="text-[#73c991]">+{d().added_lines}</span>
              <span class="text-[#f85149]">-{d().removed_lines}</span>
              <span>{d().pillar}</span>
              <Show when={merged()?.hasBaseContext}>
                <span class="text-[#4ec9b0]" title={`Base ${rev().meta.base_sha.slice(0, 10)}`}>
                  base {rev().meta.base_sha.slice(0, 7)}
                </span>
              </Show>
              <Show when={loadingBase()}>
                <span class="opacity-60">loading base…</span>
              </Show>
            </div>

            <div class="flex items-center gap-1.5">
              {/* Next/Prev change stepper + Full/Compact toggle (Diff code view) */}
              <Show when={activeView() === "diff" && (merged()?.hunkAnchors.length ?? 0) > 0}>
                <div class="mr-1 flex items-center gap-0.5 text-[10.5px]">
                  <button
                    type="button"
                    onClick={() => stepHunk(-1)}
                    class="rounded p-0.5 hover:bg-[var(--vscode-hover)] hover:text-white"
                    title="Previous change"
                  >
                    <ChevronUp class="h-3.5 w-3.5" />
                  </button>
                  <span class="px-1 tabular-nums">
                    {activeHunkIdx() + 1}/{merged()!.hunkAnchors.length}
                  </span>
                  <button
                    type="button"
                    onClick={() => stepHunk(1)}
                    class="rounded p-0.5 hover:bg-[var(--vscode-hover)] hover:text-white"
                    title="Next change"
                  >
                    <ChevronDown class="h-3.5 w-3.5" />
                  </button>
                </div>
              </Show>

              <Show when={canShowInContext()}>
                <label
                  class="mr-1.5 inline-flex cursor-pointer items-center gap-1.5 rounded px-1.5 py-0.5 text-[10.5px] text-[var(--vscode-fg)] transition hover:bg-[var(--vscode-hover)] hover:text-white"
                  title={`Show diff in full context of base (${rev().meta.base_sha.slice(0, 7)})`}
                >
                  <input
                    type="checkbox"
                    checked={showInContext()}
                    onChange={(e) => setShowInContext(e.currentTarget.checked)}
                    class="h-3 w-3 accent-[var(--vscode-accent)]"
                  />
                  <span>In context</span>
                </label>
              </Show>

              <Show when={rev().meta.has_base && inferFlowNodeIdFromSpecPath(d().rel_path)}>
                {(nid) => (
                  <button
                    type="button"
                    onClick={() => {
                      wb.setActiveView("flows");
                      wb.setSidebarOpen(true);
                      void navigate({
                        to: "/reviews/$reviewId/flows",
                        params: { reviewId: reviewId() },
                        search: { node: nid() },
                      });
                    }}
                    class="mr-1 inline-flex items-center gap-1 rounded border border-[#c586c0]/40 bg-[#c586c0]/10 px-2 py-[2px] font-mono text-[10.5px] text-[#e5b5e2] transition hover:border-[#c586c0]/70 hover:bg-[#c586c0]/20 hover:text-white"
                    title="Trace PR diff flow in Flow Explorer"
                  >
                    <Workflow class="h-3 w-3" />
                    <span>Flow</span>
                  </button>
                )}
              </Show>

              <Show when={supportsVisual()}>
                <div class="mr-1 inline-flex rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] p-[1px] text-[10.5px]">
                  <button
                    type="button"
                    onClick={() => setView("visual")}
                    class={`rounded-[2px] px-2 py-[1px] transition ${
                      activeView() === "visual"
                        ? "bg-[var(--vscode-active)] text-white"
                        : "text-[var(--vscode-fg-muted)] hover:text-white"
                    }`}
                  >
                    Visual
                  </button>
                  <button
                    type="button"
                    onClick={() => setView("diff")}
                    class={`rounded-[2px] px-2 py-[1px] transition ${
                      activeView() === "diff"
                        ? "bg-[var(--vscode-active)] text-white"
                        : "text-[var(--vscode-fg-muted)] hover:text-white"
                    }`}
                  >
                    Diff
                  </button>
                </div>
              </Show>

              <Show when={rev().meta.github_url}>
                {(url) => (
                  <a
                    href={url()}
                    target="_blank"
                    rel="noreferrer"
                    class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 transition hover:bg-[var(--vscode-hover)] hover:text-white"
                  >
                    <ExternalLink class="h-3 w-3" />
                    <span>PR</span>
                  </a>
                )}
              </Show>
              <button
                type="button"
                onClick={copyDiff}
                class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 transition hover:bg-[var(--vscode-hover)] hover:text-white"
              >
                <Show when={copied()} fallback={<Copy class="h-3 w-3" />}>
                  <Check class="h-3 w-3 text-[#3fb950]" />
                </Show>
                <span>{copied() ? "Copied" : "Copy"}</span>
              </button>
            </div>
          </div>

          {/* Editor Viewport: Visual (full base context + diff) or Inline Base-Context Code Diff */}
          <Show
            when={activeView() === "visual"}
            fallback={
              <div
                ref={diffScrollerRef}
                class="min-h-0 flex-1 overflow-auto py-2 font-mono text-[12.5px] leading-[1.55]"
              >
                <div class="min-w-max">
                  <For each={renderLines()}>
                    {(ln) => {
                      const isSelected = () => selectedLine() === ln.displayLine;
                      const tokens = createMemo(() =>
                        ln.op === "@@" ? [] : tokenizeSpecLine(ln.text),
                      );

                      const rowBg = () => {
                        if (isSelected()) return "spec-line-highlight";
                        if (ln.op === "+") return "bg-[#2ea043]/15";
                        if (ln.op === "-") return "bg-[#f85149]/15";
                        if (ln.op === "@@") return "bg-[#0078d4]/15 text-[#79c0ff]";
                        return "hover:bg-[#ffffff]/[0.03]";
                      };

                      const gutterAccent = () =>
                        ln.op === "+"
                          ? "border-l-2 border-[#3fb950] text-[#7ee787]"
                          : ln.op === "-"
                            ? "border-l-2 border-[#f85149] text-[#ffa198]"
                            : "border-l-2 border-transparent text-[#6e7681]";

                      return (
                        <div
                          data-diff-line={ln.displayLine}
                          onClick={() => setSelectedLine(ln.displayLine)}
                          class={`flex whitespace-pre pr-4 ${rowBg()}`}
                        >
                          {/* Dual line number gutter (base | head) + +/- sign */}
                          <span
                            class={`flex shrink-0 select-none items-center text-[11px] tabular-nums ${gutterAccent()}`}
                          >
                            <span class="w-[38px] pr-2 text-right opacity-60">
                              {ln.oldLine ?? ""}
                            </span>
                            <span class="w-[38px] pr-2 text-right opacity-60">
                              {ln.newLine ?? ""}
                            </span>
                            <span class="w-[16px] text-center font-semibold">
                              {ln.op === "+" ? "+" : ln.op === "-" ? "-" : ""}
                            </span>
                          </span>

                          {/* Syntax-highlighted tokens with Ctrl+Click Go-to-Definition -> Base Atlas */}
                          <Show
                            when={ln.op !== "@@"}
                            fallback={<span class="text-[#79c0ff]">{ln.text}</span>}
                          >
                            <span class={ln.op === "-" ? "opacity-85" : undefined}>
                              <For each={tokens()}>
                                {(tok, tokIdx) => {
                                  const isIdent = /^[A-Z][A-Za-z0-9_]*$/.test(tok.text);
                                  const lookupToken = () => {
                                    if (!isIdent) return "";
                                    const arr = tokens();
                                    const i = tokIdx();
                                    if (i >= 2 && arr[i - 1].text === "::") {
                                      const prev = arr[i - 2].text;
                                      const cm = prev.match(/([a-z][a-z0-9_]*)$/);
                                      if (cm) return `${cm[1]}::${tok.text}`;
                                    }
                                    return tok.text;
                                  };
                                  const target = createMemo(() => {
                                    const q = lookupToken();
                                    if (!q) return null;
                                    return wb.resolveSymbolTarget(
                                      q,
                                      d().rel_path,
                                      "review-diff",
                                    );
                                  });
                                  const isLinkActive = () =>
                                    wb.modKeyHeld() && !!target();

                                  return (
                                    <span
                                      style={{
                                        color: isLinkActive()
                                          ? "#4daafc"
                                          : tok.color ??
                                            (ln.op === "+"
                                              ? "#c8f2d1"
                                              : ln.op === "-"
                                                ? "#ffd0cc"
                                                : undefined),
                                        "font-weight": tok.bold ? "600" : undefined,
                                        "font-style": tok.italic ? "italic" : undefined,
                                      }}
                                      class={
                                        isLinkActive()
                                          ? "cursor-pointer underline decoration-[#4daafc]/80"
                                          : undefined
                                      }
                                      title={isLinkActive() ? target()?.tooltip : undefined}
                                      onClick={(e) => {
                                        if (!(e.ctrlKey || e.metaKey)) return;
                                        const t = target();
                                        if (!t) return;
                                        e.preventDefault();
                                        e.stopPropagation();
                                        navigateToSymbol(navigate, t);
                                      }}
                                    >
                                      {tok.text}
                                    </span>
                                  );
                                }}
                              </For>
                            </span>
                          </Show>
                        </div>
                      );
                    }}
                  </For>
                </div>
              </div>
            }
          >
            <Switch>
              <Match when={d().pillar === "crates"}>
                <div class="min-h-0 flex-1 overflow-hidden">
                  <CrateDepsGraph
                    content={mergedWithBase()?.fullUnifiedDiff ?? d().diff_body}
                    mode="diff"
                  />
                </div>
              </Match>
              <Match when={d().pillar === "services"}>
                <div class="min-h-0 flex-1 overflow-y-auto">
                  <ServiceVisualDiff
                    relPath={d().rel_path}
                    content={merged()?.fullUnifiedDiff ?? d().diff_body}
                    fullContent={
                      mergedWithBase()?.hasBaseContext
                        ? mergedWithBase()?.fullUnifiedDiff
                        : undefined
                    }
                    onEnsureFullContext={
                      canShowInContext() ? () => setShowInContext(true) : undefined
                    }
                    mode="diff"
                  />
                </div>
              </Match>
              <Match when={d().pillar === "effects"}>
                <div class="min-h-0 flex-1 overflow-y-auto">
                  <EffectVisualDiff
                    relPath={d().rel_path}
                    content={merged()?.fullUnifiedDiff ?? d().diff_body}
                    fullContent={
                      mergedWithBase()?.hasBaseContext
                        ? mergedWithBase()?.fullUnifiedDiff
                        : undefined
                    }
                    mode="diff"
                  />
                </div>
              </Match>
              <Match when={d().pillar === "entities"}>
                <div class="min-h-0 flex-1 overflow-y-auto">
                  <EntityVisualDiff
                    relPath={d().rel_path}
                    content={merged()?.fullUnifiedDiff ?? d().diff_body}
                    fullContent={
                      mergedWithBase()?.hasBaseContext
                        ? mergedWithBase()?.fullUnifiedDiff
                        : undefined
                    }
                    onEnsureFullContext={
                      canShowInContext() ? () => setShowInContext(true) : undefined
                    }
                    mode="diff"
                  />
                </div>
              </Match>
            </Switch>
          </Show>
        </div>
      )}
    </Show>
  );
}

export const Route = createFileRoute("/reviews/$reviewId/diff/$")({
  validateSearch: (search: Record<string, unknown>): DiffSearch => {
    const lineNum = Number(search.line);
    return {
      view: search.view === "diff" || search.view === "visual" ? search.view : undefined,
      line: !Number.isNaN(lineNum) && lineNum > 0 ? lineNum : undefined,
    };
  },
  component: ReviewDiffRoute,
});
