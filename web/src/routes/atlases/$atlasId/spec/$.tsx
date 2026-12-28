import { createEffect, createMemo, createSignal, Match, onCleanup, Show, Switch, untrack } from "solid-js";
import { createFileRoute, useNavigate } from "@tanstack/solid-router";
import { Check, Copy, Loader2, Workflow } from "@/components/icons";
import { api, type SourceMatch } from "@/lib/api";
import { inferFlowNodeIdFromSpecPath } from "@/lib/flow-slicer";
import { getFileBaseName, getSpecCrateAndName, inferPillarFromPath } from "@/lib/pillars";
import { extractOutline } from "@/lib/spec-parser";
import { CrateDepsGraph } from "@/components/CrateDepsGraph";
import { EffectVisualDiff } from "@/components/EffectVisualDiff";
import { EntityVisualDiff } from "@/components/EntityVisualDiff";
import { ServiceVisualDiff } from "@/components/ServiceVisualDiff";
import { SpecEditor } from "@/components/SpecEditor";
import { SpecInspector } from "@/components/SpecInspector";
import { useWorkbench } from "@/lib/workbench";

interface SpecSearch {
  line?: number;
  view?: "visual" | "spec";
}

function SpecEditorRoute() {
  const params = Route.useParams();
  const search = Route.useSearch();
  const navigate = useNavigate();
  const wb = useWorkbench();

  const [content, setContent] = createSignal("");
  const [loading, setLoading] = createSignal(true);
  const [error, setError] = createSignal<string | null>(null);
  const [sourceMatches, setSourceMatches] = createSignal<SourceMatch[]>([]);
  const [loadingSources, setLoadingSources] = createSignal(false);
  const [copied, setCopied] = createSignal(false);

  const relPath = () => params()._splat || "";
  const atlasId = () => params().atlasId;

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
      to: "/atlases/$atlasId/spec/$",
      params: { atlasId: atlasId(), _splat: relPath() },
      search: { view, line: view === "visual" ? undefined : search().line },
      replace: true,
    });
  };

  // If user clicks an Outline or Source Map line while in Visual view, jump to Spec view automatically
  createEffect(() => {
    const req = wb.jumpToLineRequest();
    if (req && req.line > 0 && untrack(() => activeView()) === "visual") {
      void navigate({
        to: "/atlases/$atlasId/spec/$",
        params: { atlasId: atlasId(), _splat: relPath() },
        search: { view: "spec", line: req.line },
        replace: true,
      });
    }
  });

  const outline = createMemo(() => extractOutline(content()));

  createEffect(() => {
    const id = atlasId();
    const path = relPath();
    if (!id || !path) return;

    let cancelled = false;
    setLoading(true);
    setError(null);
    setSourceMatches([]);

    const { pillar, crateName } = getSpecCrateAndName(path);
    wb.registerTab({
      id: `/atlases/${id}/spec/${path}`,
      label: getFileBaseName(path),
      sublabel: crateName,
      pillar,
      kind: "spec",
    });

    api
      .getAtlasFile(id, path)
      .then((txt) => {
        if (cancelled) return;
        setContent(txt);
      })
      .catch((err) => {
        if (!cancelled) {
          setError(err instanceof Error ? err.message : String(err));
          wb.setActiveSpec(null);
        }
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    setLoadingSources(true);
    api
      .lookupSource("atlas", id, path, 150)
      .then((matches) => {
        if (cancelled) return;
        const exact = matches.filter((m) => m.spec?.startsWith(`${path}:`) || m.spec === path);
        setSourceMatches(exact.length > 0 ? exact : matches);
      })
      .catch(() => {
        if (!cancelled) {
          setSourceMatches([]);
        }
      })
      .finally(() => {
        if (!cancelled) setLoadingSources(false);
      });

    onCleanup(() => {
      cancelled = true;
    });
  });

  createEffect(() => {
    const txt = content();
    const matches = sourceMatches();
    const id = atlasId();
    const path = relPath();
    if (!txt || !id || !path) return;
    const prevLine = untrack(() => wb.activeSpec()?.activeLine);
    const searchLine = untrack(() => search().line);
    wb.setActiveSpec({
      atlasId: id,
      relPath: path,
      content: txt,
      lineCount: txt.split("\n").length,
      activeLine: prevLine ?? searchLine ?? 1,
      outline: outline(),
      sourceMatches: matches,
      loadingSourceMatches: loadingSources(),
    });
  });

  const handleLineSelect = (line: number) => {
    if (search().line === line) return;
    void navigate({
      to: "/atlases/$atlasId/spec/$",
      params: { atlasId: atlasId(), _splat: relPath() },
      search: { view: search().view, line },
      replace: true,
    });
  };

  const copyContent = () => {
    void navigator.clipboard.writeText(content());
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
      to: "/atlases/$atlasId/flows",
      params: { atlasId: atlasId() },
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
    <div class="flex h-full min-h-0 w-full overflow-hidden">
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
            when={!error()}
            fallback={
              <div class="p-6">
                <div class="rounded border border-[#f14c4c]/40 bg-[#f14c4c]/10 p-4 font-mono text-[12px] text-[#f8a1a1]">
                  {error()}
                </div>
              </div>
            }
          >
            <Show
              when={activeView() === "visual"}
              fallback={
                <SpecEditor
                  relPath={relPath()}
                  content={content()}
                  initialLine={search().line}
                  sourceMatches={sourceMatches()}
                  onLineSelect={handleLineSelect}
                  viewToggle={viewToggle()}
                />
              }
            >
              <div class="flex h-full flex-col overflow-hidden bg-[var(--vscode-bg)]">
                {/* Consistent 28px Editor Action Strip */}
                <div class="flex h-[28px] shrink-0 select-none items-center justify-between border-b border-[var(--vscode-border)] bg-[#1c1c1c] px-3 font-mono text-[11px] text-[var(--vscode-fg-muted)]">
                  <div class="flex items-center gap-3">
                    <span>{content().split("\n").length} lines</span>
                  </div>

                  <div class="flex items-center gap-1">
                    {viewToggle()}
                    <button
                      type="button"
                      onClick={copyContent}
                      class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 transition hover:bg-[var(--vscode-hover)] hover:text-white"
                    >
                      <Show when={copied()} fallback={<Copy class="h-3 w-3" />}>
                        <Check class="h-3 w-3 text-[#3fb950]" />
                      </Show>
                      <span class="hidden sm:inline">{copied() ? "Copied" : "Copy"}</span>
                    </button>
                  </div>
                </div>

                <Switch>
                  <Match when={pillar() === "crates"}>
                    <div class="min-h-0 flex-1 overflow-hidden">
                      <CrateDepsGraph content={content()} mode="snapshot" />
                    </div>
                  </Match>
                  <Match when={pillar() === "services"}>
                    <div class="min-h-0 flex-1 overflow-y-auto">
                      <ServiceVisualDiff
                        relPath={relPath()}
                        content={content()}
                        mode="snapshot"
                      />
                    </div>
                  </Match>
                  <Match when={pillar() === "effects"}>
                    <div class="min-h-0 flex-1 overflow-y-auto">
                      <EffectVisualDiff
                        relPath={relPath()}
                        content={content()}
                        mode="snapshot"
                      />
                    </div>
                  </Match>
                  <Match when={pillar() === "entities"}>
                    <div class="min-h-0 flex-1 overflow-y-auto">
                      <EntityVisualDiff
                        relPath={relPath()}
                        content={content()}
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

      <Show when={wb.inspectorOpen() && !loading() && !error()}>
        <SpecInspector
          atlasId={atlasId()}
          relPath={relPath()}
          outline={outline()}
          sourceMatches={sourceMatches()}
          activeLine={wb.activeSpec()?.activeLine ?? null}
        />
      </Show>
    </div>
  );
}

export const Route = createFileRoute("/atlases/$atlasId/spec/$")({
  validateSearch: (search: Record<string, unknown>): SpecSearch => {
    const raw = search.line;
    const parsed =
      typeof raw === "number" ? raw : typeof raw === "string" ? Number(raw) : NaN;
    return {
      line: !Number.isNaN(parsed) && parsed > 0 ? Math.floor(parsed) : undefined,
      view: search.view === "spec" || search.view === "visual" ? search.view : undefined,
    };
  },
  component: SpecEditorRoute,
});
