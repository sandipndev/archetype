import { Show, createSignal, onCleanup, onMount } from "solid-js";
import {
  BookOpen,
  Boxes,
  GitCompareArrows,
  LayoutDashboard,
  Moon,
  Network,
  Search,
  Shield,
  Sun,
} from "lucide-solid";
import type { InspectorTarget, UiPayload } from "./types";
import { OverviewView } from "./components/OverviewView";
import { EntitiesView } from "./components/EntitiesView";
import { AccountingView } from "./components/AccountingView";
import { FlowsView } from "./components/FlowsView";
import { BoundariesView } from "./components/BoundariesView";
import { InspectorDrawer } from "./components/InspectorDrawer";
import { CommandPalette, type SearchHit } from "./components/CommandPalette";
import { formatGitRef, lookupLocs } from "./helpers";

type TabKey = "overview" | "entities" | "accounting" | "flows" | "boundaries";

function readEmbeddedPayload(): UiPayload | null {
  const el = document.getElementById("archetype-data");
  if (!el) return null;
  const raw = el.textContent?.trim() ?? "";
  if (!raw || raw === "__ARCHETYPE_PAYLOAD__") return null;
  try {
    return JSON.parse(raw) as UiPayload;
  } catch {
    return null;
  }
}

export function App() {
  const [payload] = createSignal<UiPayload | null>(readEmbeddedPayload());
  const [tab, setTab] = createSignal<TabKey>("overview");
  const [dark, setDark] = createSignal(false);
  const [paletteOpen, setPaletteOpen] = createSignal(false);
  const [inspector, setInspector] = createSignal<InspectorTarget | null>(null);
  const [selectedCrate, setSelectedCrate] = createSignal<string | null>(null);
  const [selectedEntity, setSelectedEntity] = createSignal<string | null>(null);

  const toggleDark = () => {
    const next = !dark();
    setDark(next);
    document.documentElement.classList.toggle("dark", next);
  };

  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((v) => !v);
      } else if (e.key === "Escape") {
        setPaletteOpen(false);
        setInspector(null);
      }
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => window.removeEventListener("keydown", onKey));
  });

  const handleSearchPick = (hit: SearchHit) => {
    setSelectedCrate(hit.crateName ?? null);
    setSelectedEntity(hit.entityName ?? null);
    setTab(hit.tab);
    const p = payload();
    if (p) {
      setInspector({
        nodeId: hit.nodeId,
        title: hit.label,
        subtitle: hit.sub,
        badge: hit.kind,
        ...lookupLocs(p, hit.nodeId),
      });
    }
  };

  return (
    <Show
      when={payload()}
      fallback={
        <div class="flex min-h-screen items-center justify-center p-6">
          <div class="max-w-md rounded-xl border bg-[var(--card)] p-6 text-center space-y-2">
            <h1 class="text-lg font-bold">Archetype UI</h1>
            <p class="text-sm text-[var(--muted-foreground)]">
              Generate a self-contained report with:
            </p>
            <pre class="rounded border bg-[var(--sidebar)] p-3 text-left font-mono text-xs">
              archetype /path/to/repo -o atlas.html{"\n"}archetype diff main..HEAD /path/to/repo -o
              diff.html
            </pre>
          </div>
        </div>
      }
    >
      {(p) => (
        <div class="min-h-screen flex flex-col">
          {/* Top Navigation Bar */}
          <header class="sticky top-0 z-20 flex h-12 items-center justify-between gap-3 border-b bg-[var(--card)]/95 px-4 backdrop-blur">
            <div class="flex items-center gap-3 min-w-0 shrink-0">
              <div class="flex items-center gap-2 font-semibold text-sm shrink-0">
                <span class="flex h-6 w-6 items-center justify-center rounded-md bg-[var(--primary)] text-[var(--primary-foreground)] text-xs font-bold">
                  A
                </span>
                <span>archetype</span>
              </div>
              <span
                class="hidden sm:inline-flex items-center gap-1.5 rounded-full border bg-[var(--sidebar)] px-2.5 py-0.5 font-mono text-[11px] whitespace-nowrap"
                title={
                  p().mode === "diff" && p().diff
                    ? `${p().atlas.repo_name}: ${p().diff!.base_ref} .. ${p().diff!.head_ref}`
                    : `${p().atlas.repo_name} @ ${p().atlas.git_ref}`
                }
              >
                <Show
                  when={p().mode === "diff" && p().diff}
                  fallback={
                    <>
                      <span class="font-semibold">{p().atlas.repo_name}</span>
                      <span class="text-[var(--muted-foreground)]">
                        @ {formatGitRef(p().atlas.git_ref)}
                      </span>
                    </>
                  }
                >
                  <GitCompareArrows class="h-3 w-3 shrink-0 text-[var(--primary)]" />
                  <span class="font-semibold">{p().atlas.repo_name}</span>
                  <span class="text-[var(--muted-foreground)]">
                    {formatGitRef(p().diff!.base_ref)} → {formatGitRef(p().diff!.head_ref)}
                  </span>
                </Show>
              </span>
            </div>

            <nav class="flex items-center gap-1 shrink-0">
              {(
                [
                  ["overview", p().mode === "diff" ? "Diff Overview" : "Overview", LayoutDashboard],
                  ["entities", "Entities", Boxes],
                  ["accounting", "Accounting", BookOpen],
                  ["flows", "Flows & Graphs", Network],
                  ["boundaries", "Boundaries", Shield],
                ] as const
              ).map(([key, label, Icon]) => (
                <button
                  type="button"
                  class={`inline-flex items-center gap-1.5 whitespace-nowrap rounded-md px-2.5 py-1.5 text-xs font-medium transition ${
                    tab() === key
                      ? "bg-[var(--primary)] text-[var(--primary-foreground)]"
                      : "text-[var(--muted-foreground)] hover:bg-[var(--muted)] hover:text-[var(--foreground)]"
                  }`}
                  onClick={() => setTab(key)}
                >
                  <Icon class="h-3.5 w-3.5 shrink-0" />
                  <span class="hidden md:inline">{label}</span>
                </button>
              ))}
            </nav>

            <div class="flex items-center gap-1.5">
              <button
                type="button"
                class="inline-flex items-center gap-1.5 rounded-md border bg-[var(--sidebar)] px-2.5 py-1 text-xs text-[var(--muted-foreground)] hover:border-[var(--primary)]"
                onClick={() => setPaletteOpen(true)}
              >
                <Search class="h-3.5 w-3.5" />
                <span class="hidden sm:inline">Search</span>
                <kbd class="rounded border bg-[var(--card)] px-1 font-mono text-[10px]">⌘K</kbd>
              </button>
              <button
                type="button"
                class="rounded-md border p-1.5 hover:bg-[var(--muted)]"
                onClick={toggleDark}
                title="Toggle dark mode"
              >
                <Show when={dark()} fallback={<Moon class="h-3.5 w-3.5" />}>
                  <Sun class="h-3.5 w-3.5" />
                </Show>
              </button>
            </div>
          </header>

          {/* Main Content */}
          <main class={`flex-1 p-5 transition-all ${inspector() ? "lg:mr-96" : ""}`}>
            <div class="mx-auto max-w-7xl">
              <Show when={tab() === "overview"}>
                <OverviewView
                  payload={p()}
                  onInspect={setInspector}
                  onSelectCrate={(cname, nextTab, entityName) => {
                    setSelectedCrate(cname);
                    setSelectedEntity(entityName ?? null);
                    setTab(nextTab ?? "entities");
                  }}
                />
              </Show>
              <Show when={tab() === "entities"}>
                <EntitiesView
                  payload={p()}
                  initialCrate={selectedCrate()}
                  initialEntity={selectedEntity()}
                  onInspect={setInspector}
                />
              </Show>
              <Show when={tab() === "accounting"}>
                <AccountingView
                  payload={p()}
                  initialCrate={selectedCrate()}
                  onInspect={setInspector}
                />
              </Show>
              <Show when={tab() === "flows"}>
                <FlowsView payload={p()} onInspect={setInspector} />
              </Show>
              <Show when={tab() === "boundaries"}>
                <BoundariesView
                  payload={p()}
                  initialCrate={selectedCrate()}
                  onInspect={setInspector}
                />
              </Show>
            </div>
          </main>

          <InspectorDrawer
            payload={p()}
            target={inspector()}
            onClose={() => setInspector(null)}
          />
          <CommandPalette
            open={paletteOpen()}
            payload={p()}
            onClose={() => setPaletteOpen(false)}
            onPick={handleSearchPick}
          />
        </div>
      )}
    </Show>
  );
}
