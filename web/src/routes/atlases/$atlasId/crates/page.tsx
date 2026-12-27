import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import { createFileRoute, Link, useNavigate } from "@tanstack/solid-router";
import { ArrowDownLeft, ArrowUpRight, FileCode2, Network, Package, Search } from "@/components/icons";
import type { CrateEntry } from "@/lib/api";
import { getFileBaseName, inferPillarFromPath, PILLAR_META } from "@/lib/pillars";
import { useWorkbench } from "@/lib/workbench";

interface CratesSearch {
  layer?: string;
  crate?: string;
}

const LAYER_COLORS: Record<string, string> = {
  ingress: "#f48771",
  app: "#c586c0",
  domain: "#4ec9b0",
  lib: "#569cd6",
  adapter: "#d7ba7d",
};

function CratesPage() {
  const wb = useWorkbench();
  const navigate = useNavigate();
  const search = Route.useSearch();
  const [filter, setFilter] = createSignal("");

  const atlas = () => wb.activeAtlas()!;

  createEffect(() => {
    const a = wb.activeAtlas();
    if (!a) return;
    wb.setActiveSpec(null);
    wb.setActiveReview(null);
    wb.registerTab({
      id: `/atlases/${a.meta.id}/crates`,
      label: "crates.graph",
      sublabel: a.meta.repo,
      kind: "crates",
    });
  });

  const cratesMap = createMemo<Record<string, CrateEntry>>(
    () => atlas().index.crates ?? {},
  );

  // Reverse dependency map: crate -> crates that depend on it
  const reverseDeps = createMemo(() => {
    const rev = new Map<string, string[]>();
    for (const [name, c] of Object.entries(cratesMap())) {
      for (const dep of c.workspace_deps) {
        const arr = rev.get(dep);
        if (arr) arr.push(name);
        else rev.set(dep, [name]);
      }
    }
    for (const arr of rev.values()) arr.sort();
    return rev;
  });

  const layers = createMemo(() => {
    const counts = new Map<string, number>();
    for (const c of Object.values(cratesMap())) {
      counts.set(c.layer, (counts.get(c.layer) ?? 0) + 1);
    }
    const order = ["ingress", "app", "domain", "lib", "adapter"];
    return Array.from(counts.entries()).sort(([a], [b]) => {
      const ia = order.indexOf(a);
      const ib = order.indexOf(b);
      return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
    });
  });

  const filteredCrates = createMemo(() => {
    const activeLayer = search().layer;
    const q = filter().trim().toLowerCase();
    return Object.values(cratesMap())
      .filter((c) => {
        if (activeLayer && c.layer !== activeLayer) return false;
        if (q && !c.name.toLowerCase().includes(q) && !c.path.toLowerCase().includes(q)) {
          return false;
        }
        return true;
      })
      .sort((a, b) => a.name.localeCompare(b.name));
  });

  const selectedCrate = createMemo<CrateEntry | null>(() => {
    const name = search().crate;
    if (name && cratesMap()[name]) return cratesMap()[name];
    return filteredCrates()[0] ?? null;
  });

  // All `.spec` files belonging to the selected crate
  const crateSpecFiles = createMemo(() => {
    const sc = selectedCrate();
    if (!sc) return [];
    const name = sc.name;
    return atlas().allFiles.filter((relPath) => {
      const parts = relPath.split("/");
      if (parts.length >= 3 && parts[1] === name) return true;
      if (parts.length === 2 && parts[1] === `${name}.spec`) return true;
      return false;
    });
  });

  const selectCrate = (name: string) => {
    void navigate({
      to: "/atlases/$atlasId/crates",
      params: { atlasId: atlas().meta.id },
      search: (prev) => ({ ...prev, crate: name }),
    });
  };

  const selectLayer = (layer: string | undefined) => {
    void navigate({
      to: "/atlases/$atlasId/crates",
      params: { atlasId: atlas().meta.id },
      search: (prev) => ({ ...prev, layer }),
    });
  };

  return (
    <div class="flex h-full flex-col overflow-hidden">
      {/* Top Toolbar */}
      <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-[var(--vscode-border)] bg-[#1c1c1c] px-4 py-2">
        <div class="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            onClick={() => selectLayer(undefined)}
            class={`rounded px-2 py-0.5 font-mono text-[11.5px] transition ${
              !search().layer
                ? "bg-[var(--vscode-accent)] text-white"
                : "bg-[var(--vscode-elevated)] text-[var(--vscode-fg-muted)] hover:text-white"
            }`}
          >
            all ({Object.keys(cratesMap()).length})
          </button>
          <For each={layers()}>
            {([layer, count]) => (
              <button
                type="button"
                onClick={() => selectLayer(layer)}
                class={`flex items-center gap-1.5 rounded px-2 py-0.5 font-mono text-[11.5px] transition ${
                  search().layer === layer
                    ? "bg-[var(--vscode-accent)] text-white"
                    : "bg-[var(--vscode-elevated)] text-[var(--vscode-fg-muted)] hover:text-white"
                }`}
              >
                <span
                  class="h-1.5 w-1.5 rounded-full"
                  style={{ background: LAYER_COLORS[layer] ?? "#8b8b8b" }}
                />
                <span>
                  {layer} ({count})
                </span>
              </button>
            )}
          </For>
        </div>

        <div class="flex items-center gap-2">
          <div class="relative">
            <Search class="pointer-events-none absolute top-1.5 left-2 h-3.5 w-3.5 text-[var(--vscode-fg-muted)]" />
            <input
              type="text"
              value={filter()}
              onInput={(e) => setFilter(e.currentTarget.value)}
              placeholder="Filter crates..."
              class="w-48 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-input)] py-1 pr-2 pl-7 font-mono text-[11.5px] text-white outline-none focus:border-[var(--vscode-accent)]"
            />
          </div>
          <Link
            to="/atlases/$atlasId/spec/$"
            params={{ atlasId: atlas().meta.id, _splat: "crates.spec" }}
            class="rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] px-2 py-1 font-mono text-[11px] text-[var(--vscode-fg)] hover:border-[var(--vscode-accent)] hover:text-white"
          >
            Open crates.spec
          </Link>
        </div>
      </div>

      {/* Split View: Crate List + Selected Crate Inspector */}
      <div class="flex min-h-0 flex-1 overflow-hidden">
        {/* Left Crate List */}
        <div class="w-[290px] shrink-0 overflow-y-auto border-r border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] py-1">
          <For each={filteredCrates()}>
            {(c) => {
              const active = () => selectedCrate()?.name === c.name;
              const revCount = () => reverseDeps().get(c.name)?.length ?? 0;
              return (
                <button
                  type="button"
                  onClick={() => selectCrate(c.name)}
                  class={`flex w-full items-center justify-between gap-2 px-3 py-1.5 text-left font-mono text-[12px] transition ${
                    active()
                      ? "bg-[var(--vscode-selection)] text-white"
                      : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                  }`}
                >
                  <span class="flex min-w-0 items-center gap-1.5 truncate">
                    <span
                      class="h-2 w-2 shrink-0 rounded-full"
                      style={{ background: LAYER_COLORS[c.layer] ?? "#8b8b8b" }}
                    />
                    <span class="truncate">{c.name}</span>
                  </span>
                  <span class="shrink-0 text-[10.5px] opacity-65 tabular-nums">
                    {c.workspace_deps.length}↗ {revCount()}↙
                  </span>
                </button>
              );
            }}
          </For>
        </div>

        {/* Right Crate Detail */}
        <div class="min-w-0 flex-1 overflow-y-auto p-6">
          <Show
            when={selectedCrate()}
            fallback={
              <div class="text-[13px] text-[var(--vscode-fg-muted)]">
                Select a crate to inspect its dependencies and compiled spec files.
              </div>
            }
          >
            {(crate) => {
              const dependents = () => reverseDeps().get(crate().name) ?? [];
              const externalDeps = () => Object.entries(crate().external_deps ?? {});
              return (
                <div class="mx-auto max-w-[860px] space-y-6">
                  {/* Crate Header */}
                  <div class="border-b border-[var(--vscode-border)] pb-4">
                    <div class="flex flex-wrap items-center gap-2 font-mono">
                      <Network class="h-5 w-5 text-[#d7ba7d]" />
                      <h1 class="text-[18px] font-semibold text-[var(--vscode-fg-bright)]">
                        {crate().name}
                      </h1>
                      <span
                        class="rounded px-2 py-0.5 text-[11px] font-semibold uppercase"
                        style={{
                          color: LAYER_COLORS[crate().layer] ?? "#ccc",
                          background: "rgba(255,255,255,0.06)",
                        }}
                      >
                        {crate().layer}
                      </span>
                    </div>
                    <div class="mt-1 font-mono text-[12px] text-[var(--vscode-fg-muted)]">
                      {crate().path}
                    </div>
                  </div>

                  {/* Specs belonging to this crate */}
                  <section>
                    <h2 class="mb-2 text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
                      Compiled Domain Specs ({crateSpecFiles().length})
                    </h2>
                    <Show
                      when={crateSpecFiles().length > 0}
                      fallback={
                        <div class="text-[12px] text-[var(--vscode-fg-muted)]">None</div>
                      }
                    >
                      <div class="grid gap-1.5 sm:grid-cols-2">
                        <For each={crateSpecFiles()}>
                          {(relPath) => {
                            const pm = PILLAR_META[inferPillarFromPath(relPath)];
                            return (
                              <Link
                                to="/atlases/$atlasId/spec/$"
                                params={{ atlasId: atlas().meta.id, _splat: relPath }}
                                class="flex items-center justify-between gap-2 rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] px-3 py-1.5 font-mono text-[11.5px] text-[var(--vscode-fg)] transition hover:border-[var(--vscode-accent)] hover:text-white"
                              >
                                <span class="flex min-w-0 items-center gap-1.5 truncate">
                                  <FileCode2
                                    class="h-3.5 w-3.5 shrink-0"
                                    style={{ color: pm.color }}
                                  />
                                  <span class="truncate">{getFileBaseName(relPath)}</span>
                                </span>
                                <span
                                  class="shrink-0 rounded px-1 py-0.5 text-[9.5px]"
                                  style={{ color: pm.color, background: pm.bgTint }}
                                >
                                  {pm.shortLabel}
                                </span>
                              </Link>
                            );
                          }}
                        </For>
                      </div>
                    </Show>
                  </section>

                  {/* Dependencies & Dependents */}
                  <div class="grid gap-4 md:grid-cols-2">
                    <section class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] p-3.5">
                      <h2 class="mb-2 flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
                        <ArrowUpRight class="h-3.5 w-3.5 text-[#569cd6]" />
                        <span>Workspace Dependencies ({crate().workspace_deps.length})</span>
                      </h2>
                      <Show
                        when={crate().workspace_deps.length > 0}
                        fallback={
                          <div class="text-[12px] text-[var(--vscode-fg-muted)]">None</div>
                        }
                      >
                        <div class="flex flex-wrap gap-1.5">
                          <For each={crate().workspace_deps}>
                            {(dep) => (
                              <button
                                type="button"
                                onClick={() => selectCrate(dep)}
                                class="rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-bg)] px-2 py-0.5 font-mono text-[11.5px] text-[#9cdcfe] transition hover:border-[var(--vscode-accent)] hover:text-white"
                              >
                                {dep}
                              </button>
                            )}
                          </For>
                        </div>
                      </Show>
                    </section>

                    <section class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] p-3.5">
                      <h2 class="mb-2 flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
                        <ArrowDownLeft class="h-3.5 w-3.5 text-[#4ec9b0]" />
                        <span>Depended On By ({dependents().length})</span>
                      </h2>
                      <Show
                        when={dependents().length > 0}
                        fallback={
                          <div class="text-[12px] text-[var(--vscode-fg-muted)]">None</div>
                        }
                      >
                        <div class="flex flex-wrap gap-1.5">
                          <For each={dependents()}>
                            {(dep) => (
                              <button
                                type="button"
                                onClick={() => selectCrate(dep)}
                                class="rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-bg)] px-2 py-0.5 font-mono text-[11.5px] text-[#4ec9b0] transition hover:border-[var(--vscode-accent)] hover:text-white"
                              >
                                {dep}
                              </button>
                            )}
                          </For>
                        </div>
                      </Show>
                    </section>
                  </div>

                  {/* External Framework Crates */}
                  <Show when={externalDeps().length > 0}>
                    <section class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] p-3.5">
                      <h2 class="mb-2 flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
                        <Package class="h-3.5 w-3.5 text-[#ce9178]" />
                        <span>Key Framework Dependencies ({externalDeps().length})</span>
                      </h2>
                      <div class="flex flex-wrap gap-2 font-mono text-[11.5px]">
                        <For each={externalDeps()}>
                          {([pkg, ver]) => (
                            <span class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-bg)] px-2 py-0.5 text-[var(--vscode-fg)]">
                              {pkg}
                              <span class="ml-1 text-[var(--vscode-fg-muted)]">={ver}</span>
                            </span>
                          )}
                        </For>
                      </div>
                    </section>
                  </Show>
                </div>
              );
            }}
          </Show>
        </div>
      </div>
    </div>
  );
}

export const Route = createFileRoute("/atlases/$atlasId/crates/")({
  validateSearch: (search: Record<string, unknown>): CratesSearch => ({
    layer: typeof search.layer === "string" ? search.layer : undefined,
    crate: typeof search.crate === "string" ? search.crate : undefined,
  }),
  component: CratesPage,
});
