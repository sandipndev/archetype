import { createEffect, createMemo, createSignal, Match, onCleanup, Show, Switch, untrack } from "solid-js";
import { createFileRoute, useNavigate } from "@tanstack/solid-router";
import { AlertTriangle, Check, Copy, Loader2, Workflow } from "@/components/icons";
import { inferFlowNodeIdFromSpecPath } from "@/lib/flow-slicer";
import { CrateDepsGraph } from "@/components/CrateDepsGraph";
import { EffectVisualDiff } from "@/components/EffectVisualDiff";
import { EntityVisualDiff } from "@/components/EntityVisualDiff";
import { ServiceVisualDiff } from "@/components/ServiceVisualDiff";
import { SpecEditor } from "@/components/SpecEditor";
import { SpecInspector } from "@/components/SpecInspector";
import { api } from "@/lib/api";
import { getFileBaseName, inferPillarFromPath } from "@/lib/pillars";
import { extractOutline } from "@/lib/spec-parser";
import { useWorkbench } from "@/lib/workbench";

interface BaseSpecSearch {
  line?: number;
  view?: "visual" | "spec";
}

function ReviewBaseSpecRoute() {
  const params = Route.useParams();
  const search = Route.useSearch();
  const navigate = useNavigate();
  const wb = useWorkbench();

  const [content, setContent] = createSignal<string | null>(null);
  const [loading, setLoading] = createSignal(true);
  const [error, setError] = createSignal<string | null>(null);
  const [copied, setCopied] = createSignal(false);

  const reviewId = () => params().reviewId;
  const relPath = () => params()._splat || "";

  const pillar = createMemo(() => inferPillarFromPath(relPath()));
  const supportsVisual = createMemo(
    () =>
      pillar() === "entities" ||
      pillar() === "services" ||
      pillar() === "effects" ||
      pillar() === "crates",
  );

  const activeView = createMemo<"visual" | "spec">(() => {
    if (!supportsVisual()) return "spec";
    if (search().view) return search().view!;
    if (search().line) return "spec";
    return "visual";
  });

  const setView = (view: "visual" | "spec") => {
    void navigate({
      to: "/reviews/$reviewId/base/$",
      params: { reviewId: reviewId(), _splat: relPath() },
      search: { view, line: search().line },
      replace: true,
    });
  };

  let lastJumpSeq = 0;
  createEffect(() => {
    const req = wb.jumpToLineRequest();
    if (req && req.seq !== lastJumpSeq && activeView() === "visual") {
      lastJumpSeq = req.seq;
      void navigate({
        to: "/reviews/$reviewId/base/$",
        params: { reviewId: reviewId(), _splat: relPath() },
        search: { view: "spec", line: req.line },
        replace: true,
      });
    }
  });

  createEffect(() => {
    const id = reviewId();
    const path = relPath();
    if (!id || !path) return;

    let cancelled = false;
    setLoading(true);
    setError(null);
    setContent(null);

    wb.setActiveDiffPath(null);
    wb.registerTab({
      id: `/reviews/${id}/base/${path}`,
      label: getFileBaseName(path),
      sublabel: "base",
      pillar: inferPillarFromPath(path),
      kind: "spec",
    });

    api
      .getReviewBaseFile(id, path)
      .then((text) => {
        if (cancelled) return;
        setContent(text);
      })
      .catch((err) => {
        if (cancelled) return;
        setError(err instanceof Error ? err.message : String(err));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    onCleanup(() => {
      cancelled = true;
    });
  });

  const outline = createMemo(() => {
    const text = content();
    return text ? extractOutline(text) : [];
  });

  createEffect(() => {
    const id = reviewId();
    const path = relPath();
    const text = content();
    if (!id || !path || text === null) return;

    const prevLine = untrack(() => wb.activeSpec()?.activeLine);
    const initial = untrack(() => search().line);
    wb.setActiveSpec({
      atlasId: id,
      relPath: path,
      content: text,
      lineCount: text.split("\n").length,
      activeLine: initial ?? prevLine ?? null,
      outline: outline(),
      sourceMatches: [],
      loadingSourceMatches: false,
    });
  });

  const handleLineSelect = (line: number) => {
    if (search().line === line) return;
    void navigate({
      to: "/reviews/$reviewId/base/$",
      params: { reviewId: reviewId(), _splat: relPath() },
      search: { view: activeView(), line },
      replace: true,
    });
  };

  const copyContent = () => {
    const text = content();
    if (!text) return;
    void navigator.clipboard.writeText(text);
    setCopied(true);
    wb.flashStatus(`Copied ${relPath()}`);
    window.setTimeout(() => setCopied(false), 1500);
  };

  const flowNodeId = createMemo(() => inferFlowNodeIdFromSpecPath(relPath()));

  const openInFlowExplorer = () => {
    const nid = flowNodeId();
    if (!nid) return;
    wb.setActiveView("flows");
    wb.setSidebarOpen(true);
    void navigate({
      to: "/reviews/$reviewId/flows",
      params: { reviewId: reviewId() },
      search: { node: nid },
    });
  };

  const viewToggle = () => (
    <div class="mr-1 inline-flex items-center gap-1.5">
      <Show when={flowNodeId()}>
        <button
          type="button"
          onClick={openInFlowExplorer}
          class="inline-flex items-center gap-1 rounded border border-[#c586c0]/40 bg-[#c586c0]/10 px-2 py-[2px] font-mono text-[10.5px] text-[#e5b5e2] transition hover:border-[#c586c0]/70 hover:bg-[#c586c0]/20 hover:text-white"
          title="Trace end-to-end flow in Flow Explorer"
        >
          <Workflow class="h-3 w-3" />
          <span>Flow</span>
        </button>
      </Show>
      <Show when={supportsVisual()}>
        <div class="inline-flex rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] p-[1px] font-mono text-[10.5px]">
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
            onClick={() => setView("spec")}
            class={`rounded-[2px] px-2 py-[1px] transition ${
              activeView() === "spec"
                ? "bg-[var(--vscode-active)] text-white"
                : "text-[var(--vscode-fg-muted)] hover:text-white"
            }`}
          >
            Spec
          </button>
        </div>
      </Show>
    </div>
  );

  return (
    <div class="flex h-full min-h-0 overflow-hidden">
      <div class="min-w-0 flex-1 overflow-hidden">
        <Show
          when={!loading()}
          fallback={
            <div class="flex h-full items-center justify-center gap-2 font-mono text-[12px] text-[var(--vscode-fg-muted)]">
              <Loader2 class="h-4 w-4 animate-spin text-[var(--vscode-accent)]" />
              <span>Loading {relPath()}...</span>
            </div>
          }
        >
          <Show
            when={!error() && content() !== null}
            fallback={
              <div class="flex h-full flex-col items-center justify-center gap-2 p-6 text-center">
                <AlertTriangle class="h-6 w-6 text-[#cca700]" />
                <p class="font-mono text-[12px] text-[var(--vscode-fg-bright)]">
                  Could not load {relPath()}
                </p>
                <p class="max-w-md font-mono text-[11.5px] text-[var(--vscode-fg-muted)]">
                  {error()}
                </p>
              </div>
            }
          >
            <Show
              when={activeView() === "visual"}
              fallback={
                <SpecEditor
                  relPath={relPath()}
                  content={content()!}
                  initialLine={search().line}
                  sourceMatches={[]}
                  onLineSelect={handleLineSelect}
                  viewToggle={viewToggle()}
                />
              }
            >
              <div class="flex h-full flex-col overflow-hidden bg-[var(--vscode-bg)]">
                <div class="flex h-[28px] shrink-0 select-none items-center justify-between border-b border-[var(--vscode-border)] bg-[#1c1c1c] px-3 font-mono text-[11px] text-[var(--vscode-fg-muted)]">
                  <div class="flex items-center gap-3">
                    <span>{content()!.split("\n").length} lines</span>
                    <span class="text-[#4ec9b0]">base</span>
                  </div>
                  <div class="flex items-center gap-1.5">
                    {viewToggle()}
                    <button
                      type="button"
                      onClick={copyContent}
                      class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 transition hover:bg-[var(--vscode-hover)] hover:text-white"
                    >
                      <Show when={copied()} fallback={<Copy class="h-3 w-3" />}>
                        <Check class="h-3 w-3 text-[#3fb950]" />
                      </Show>
                      <span>{copied() ? "Copied" : "Copy"}</span>
                    </button>
                  </div>
                </div>
                <Switch>
                  <Match when={pillar() === "crates"}>
                    <div class="min-h-0 flex-1 overflow-hidden">
                      <CrateDepsGraph content={content()!} mode="snapshot" />
                    </div>
                  </Match>
                  <Match when={pillar() === "services"}>
                    <div class="min-h-0 flex-1 overflow-y-auto">
                      <ServiceVisualDiff
                        relPath={relPath()}
                        content={content()!}
                        mode="snapshot"
                      />
                    </div>
                  </Match>
                  <Match when={pillar() === "effects"}>
                    <div class="min-h-0 flex-1 overflow-y-auto">
                      <EffectVisualDiff
                        relPath={relPath()}
                        content={content()!}
                        mode="snapshot"
                      />
                    </div>
                  </Match>
                  <Match when={pillar() === "entities"}>
                    <div class="min-h-0 flex-1 overflow-y-auto">
                      <EntityVisualDiff
                        relPath={relPath()}
                        content={content()!}
                        mode="snapshot"
                      />
                    </div>
                  </Match>
                </Switch>
              </div>
            </Show>
          </Show>
        </Show>
      </div>

      <Show when={wb.inspectorOpen() && content() !== null}>
        <SpecInspector
          outline={outline()}
          activeLine={wb.activeSpec()?.activeLine ?? null}
        />
      </Show>
    </div>
  );
}

export const Route = createFileRoute("/reviews/$reviewId/base/$")({
  validateSearch: (search: Record<string, unknown>): BaseSpecSearch => {
    const lineNum = Number(search.line);
    const view =
      search.view === "visual" || search.view === "spec" ? search.view : undefined;
    return {
      line: !Number.isNaN(lineNum) && lineNum > 0 ? lineNum : undefined,
      view,
    };
  },
  component: ReviewBaseSpecRoute,
});
