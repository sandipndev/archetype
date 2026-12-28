import { For, Show } from "solid-js";
import { Link, useLocation, useNavigate } from "@tanstack/solid-router";
import {
  AlertTriangle,
  ChevronRight,
  FileCode2,
  GitBranch,
  Home,
  Layers,
  Network,
  Play,
  Workflow,
  X,
} from "@/components/icons";
import { DomainSymbol, pillarToSymbolKind } from "@/components/DomainSymbol";
import { useWorkbench, type EditorTab } from "@/lib/workbench";
import { PILLAR_META } from "@/lib/pillars";

function middleTruncateTab(text: string, maxLen = 28): string {
  if (text.length <= maxLen) return text;
  const tail = Math.max(12, Math.floor(maxLen * 0.56));
  const head = Math.max(6, maxLen - tail - 1);
  return `${text.slice(0, head)}…${text.slice(text.length - tail)}`;
}

function TabIcon(props: { tab: EditorTab }) {
  if ((props.tab.kind === "spec" || props.tab.kind === "review-diff") && props.tab.pillar) {
    const meta = PILLAR_META[props.tab.pillar];
    return (
      <DomainSymbol
        kind={pillarToSymbolKind(props.tab.pillar)}
        color={meta.color}
        size={13}
      />
    );
  }
  if (props.tab.kind === "atlas-overview") {
    return <Layers class="h-3.5 w-3.5 shrink-0 text-[#4ec9b0]" />;
  }
  if (props.tab.kind === "crates") {
    return <Network class="h-3.5 w-3.5 shrink-0 text-[#d7ba7d]" />;
  }
  if (props.tab.kind === "flow") {
    return <Workflow class="h-3.5 w-3.5 shrink-0 text-[#c586c0]" />;
  }
  if (props.tab.kind === "review-entities") {
    return <Layers class="h-3.5 w-3.5 shrink-0 text-[#4ec9b0]" />;
  }
  if (props.tab.kind === "review-radar") {
    return <AlertTriangle class="h-3.5 w-3.5 shrink-0 text-[#cca700]" />;
  }
  if (props.tab.kind === "review-stacks") {
    return <GitBranch class="h-3.5 w-3.5 shrink-0 text-[#c586c0]" />;
  }
  if (props.tab.kind === "review-raw") {
    return <FileCode2 class="h-3.5 w-3.5 shrink-0 text-[#569cd6]" />;
  }
  if (props.tab.kind === "compile") {
    return <Play class="h-3.5 w-3.5 shrink-0 text-[#569cd6]" />;
  }
  if (props.tab.kind === "welcome") {
    return <Home class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-accent)]" />;
  }
  return <FileCode2 class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />;
}

export function TabBar() {
  const wb = useWorkbench();
  const navigate = useNavigate();
  const location = useLocation({
    select: (loc) => ({
      pathname: loc.pathname,
      searchStr: loc.searchStr,
    }),
  });

  const isTabActive = (tabId: string) => {
    const loc = location();
    if (tabId.includes("?")) {
      return (
        decodeURIComponent(`${loc.pathname}${loc.searchStr || ""}`) ===
        decodeURIComponent(tabId)
      );
    }
    return decodeURIComponent(loc.pathname) === decodeURIComponent(tabId);
  };

  const navigateToTab = (tabId: string) => {
    void navigate({ href: tabId } as any);
  };

  const handleClose = (e: MouseEvent, id: string) => {
    e.preventDefault();
    e.stopPropagation();
    const isCurrent = isTabActive(id);
    const fallback = wb.closeTab(id);
    if (isCurrent) {
      if (fallback) {
        navigateToTab(fallback.id);
      } else {
        void navigate({ to: "/" });
      }
    }
  };

  const breadcrumbs = () => {
    const spec = wb.activeSpec();
    const atlas = wb.activeAtlas();
    if (spec && atlas) {
      return {
        rootLink: `/atlases/${spec.atlasId}`,
        rootLabel: `${atlas.meta.owner}/${atlas.meta.repo}`,
        segments: spec.relPath.split("/"),
      };
    }

    const diffPath = wb.activeDiffPath();
    const rev = wb.activeReview();
    if (diffPath && rev) {
      return {
        rootLink: `/reviews/${rev.meta.id}`,
        rootLabel: `${rev.meta.owner}/${rev.meta.repo}${rev.meta.pr_number ? `#${rev.meta.pr_number}` : ""}`,
        segments: diffPath.split("/"),
      };
    }

    return null;
  };

  return (
    <div class="shrink-0 select-none bg-[var(--vscode-sidebar)]">
      {/* Editor Tab Strip */}
      <Show when={wb.openTabs().length > 0}>
        <div class="flex h-[35px] items-stretch overflow-x-auto border-b border-[var(--vscode-border)]">
          <For each={wb.openTabs()}>
            {(tab) => {
              const active = () => isTabActive(tab.id);
              const qIdx = tab.id.indexOf("?");
              const linkTo = qIdx >= 0 ? tab.id.slice(0, qIdx) : tab.id;
              const linkSearch =
                qIdx >= 0
                  ? Object.fromEntries(new URLSearchParams(tab.id.slice(qIdx + 1)))
                  : undefined;
              return (
                <div
                  onAuxClick={(e) => {
                    if (e.button === 1) handleClose(e, tab.id);
                  }}
                  class={`group relative flex shrink-0 items-center border-r border-[var(--vscode-border)] text-[12px] transition ${
                    active()
                      ? "bg-[var(--vscode-bg)] text-[var(--vscode-fg-bright)]"
                      : "bg-[var(--vscode-sidebar)] text-[var(--vscode-fg-muted)] hover:bg-[#222222] hover:text-[var(--vscode-fg)]"
                  }`}
                >
                  <Show when={active()}>
                    <span class="pointer-events-none absolute inset-x-0 top-0 h-[1.5px] bg-[var(--vscode-accent)]" />
                  </Show>
                  <Link
                    to={linkTo as any}
                    search={linkSearch as any}
                    class="flex h-full items-center gap-1.5 pl-3 pr-1.5"
                    title={tab.sublabel ? `${tab.sublabel}/${tab.label}` : tab.label}
                  >
                    <TabIcon tab={tab} />
                    <span class="max-w-[230px] truncate font-mono text-[12px]">
                      {middleTruncateTab(tab.label, 28)}
                    </span>
                    <Show when={tab.sublabel}>
                      <span class="hidden max-w-[110px] truncate font-mono text-[10.5px] opacity-50 xl:inline">
                        {tab.sublabel}
                      </span>
                    </Show>
                    <Show when={tab.badge}>
                      <span class="font-mono text-[10px] font-semibold text-[#e2c08d]">
                        {tab.badge}
                      </span>
                    </Show>
                  </Link>
                  <button
                    type="button"
                    onClick={(e) => handleClose(e, tab.id)}
                    class={`mr-1.5 rounded p-0.5 transition hover:bg-[var(--vscode-active)] hover:text-white ${
                      active()
                        ? "opacity-70 hover:opacity-100"
                        : "opacity-0 group-hover:opacity-70 hover:!opacity-100"
                    }`}
                    title="Close"
                  >
                    <X class="h-3 w-3" />
                  </button>
                </div>
              );
            }}
          </For>
          <div class="flex flex-1 items-center justify-end pr-2">
            <Show when={wb.openTabs().length > 1}>
              <button
                type="button"
                onClick={() => {
                  wb.closeAllTabs();
                  void navigate({ to: "/" });
                }}
                class="rounded px-1.5 py-0.5 text-[11px] text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
              >
                Close All
              </button>
            </Show>
          </div>
        </div>
      </Show>

      {/* Breadcrumbs bar */}
      <Show when={breadcrumbs()}>
        {(bc) => (
          <div class="flex h-[22px] items-center gap-1 overflow-x-auto border-b border-[var(--vscode-border)] bg-[var(--vscode-bg)] px-3 font-mono text-[11.5px] text-[var(--vscode-fg-muted)]">
            <Link
              to={bc().rootLink as any}
              class="shrink-0 transition hover:text-[var(--vscode-fg-bright)]"
            >
              {bc().rootLabel}
            </Link>
            <For each={bc().segments}>
              {(seg, idx) => (
                <>
                  <ChevronRight class="h-3 w-3 shrink-0 opacity-50" />
                  <span
                    class={
                      idx() === bc().segments.length - 1
                        ? "shrink-0 text-[var(--vscode-fg-bright)]"
                        : "shrink-0"
                    }
                  >
                    {seg}
                  </span>
                </>
              )}
            </For>
          </div>
        )}
      </Show>
    </div>
  );
}
