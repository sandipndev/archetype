import { Show } from "solid-js";
import { Link } from "@tanstack/solid-router";
import {
  Boxes,
  ExternalLink,
  GitBranch,
  GitPullRequest,
  Moon,
  PanelBottom,
  PanelLeft,
  PanelRight,
  Plus,
  Search,
  Sun,
} from "@/components/icons";
import { useWorkbench } from "@/lib/workbench";

export function TitleBar() {
  const wb = useWorkbench();

  const isReviewMode = () =>
    wb.workspaceMode() === "review" && !!wb.activeReview();
  const isAtlasMode = () =>
    wb.workspaceMode() === "atlas" && !!wb.activeAtlas();

  return (
    <header class="flex h-[36px] shrink-0 select-none items-center justify-between gap-2 border-b border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] px-2 text-[12px]">
      {/* Left: Brand + Active Context Pill (read-only, no indexed history dropdown) */}
      <div class="flex min-w-0 items-center gap-2">
        <Link
          to="/"
          class="flex shrink-0 items-center gap-1.5 rounded px-1.5 py-0.5 text-[var(--vscode-fg-bright)] transition hover:bg-[var(--vscode-hover)]"
          title="Archetype | Domain IDE"
        >
          <Boxes class="h-3.5 w-3.5 text-[var(--vscode-accent)]" />
          <span class="font-semibold tracking-tight">Archetype</span>
          <span class="hidden text-[var(--vscode-fg-subtle)] lg:inline">|</span>
          <span class="hidden text-[11.5px] font-normal text-[var(--vscode-fg-muted)] lg:inline">
            Domain IDE
          </span>
        </Link>

        {/* Active Review Context Pill */}
        <Show when={isReviewMode() ? wb.activeReview() : null}>
          {(rev) => (
            <div
              class={`flex h-[25px] max-w-[440px] items-center gap-1.5 rounded-[5px] border px-2 font-mono text-[11.5px] ${
                wb.theme() === "light"
                  ? "border-[#8250df]/45 bg-[#8250df]/10 text-[#4c1d95]"
                  : "border-[#a35bc7]/55 bg-[#68217a]/22 text-[#f0d8fa]"
              }`}
              title={rev().meta.title || rev().meta.id}
            >
              <GitPullRequest
                class={`h-3.5 w-3.5 shrink-0 ${
                  wb.theme() === "light" ? "text-[#8250df]" : "text-[#d89ce0]"
                }`}
              />
              <span
                class={`shrink-0 rounded px-1 py-[0.5px] text-[9.5px] font-semibold uppercase tracking-wide ${
                  wb.theme() === "light"
                    ? "bg-[#8250df]/15 text-[#6639ba]"
                    : "bg-[#893ca8]/45 text-[#f0c8f5]"
                }`}
              >
                Diff
              </span>
              <span class="shrink-0 font-semibold text-[var(--vscode-fg-bright)]">
                {rev().meta.pr_number
                  ? `#${rev().meta.pr_number}`
                  : `${rev().meta.base_sha.slice(0, 6)}..${rev().meta.head_sha.slice(0, 6)}`}
              </span>
              <span class="hidden truncate text-[11px] opacity-80 md:inline">
                {rev().meta.title || rev().meta.repo}
              </span>
              <Show when={rev().meta.github_url}>
                {(url) => (
                  <a
                    href={url()}
                    target="_blank"
                    rel="noreferrer"
                    class="ml-0.5 shrink-0 rounded p-0.5 opacity-75 transition hover:opacity-100"
                    title="Open on GitHub"
                  >
                    <ExternalLink class="h-3 w-3" />
                  </a>
                )}
              </Show>
            </div>
          )}
        </Show>

        {/* Active Repo Context Pill */}
        <Show when={!isReviewMode() && isAtlasMode() ? wb.activeAtlas() : null}>
          {(a) => (
            <div
              class={`flex h-[25px] max-w-[440px] items-center gap-1.5 rounded-[5px] border px-2 font-mono text-[11.5px] ${
                wb.theme() === "light"
                  ? "border-[#005fb8]/40 bg-[#005fb8]/10 text-[#0b3b6e]"
                  : "border-[#007acc]/50 bg-[#007acc]/15 text-[#d7eeff]"
              }`}
              title={`${a().meta.owner}/${a().meta.repo} @ ${a().meta.sha}`}
            >
              <GitBranch
                class={`h-3.5 w-3.5 shrink-0 ${
                  wb.theme() === "light" ? "text-[#0969da]" : "text-[#4fc1ff]"
                }`}
              />
              <span
                class={`shrink-0 rounded px-1 py-[0.5px] text-[9.5px] font-semibold uppercase tracking-wide ${
                  wb.theme() === "light"
                    ? "bg-[#005fb8]/15 text-[#005fb8]"
                    : "bg-[#007acc]/35 text-[#9cdcfe]"
                }`}
              >
                Repo
              </span>
              <span class="truncate font-medium text-[var(--vscode-fg-bright)]">
                {a().meta.owner}/{a().meta.repo}
              </span>
              <span class="shrink-0 text-[10.5px] opacity-75">
                @{a().meta.sha.slice(0, 7)}
              </span>
              <Show when={a().meta.github_url}>
                {(url) => (
                  <a
                    href={url()}
                    target="_blank"
                    rel="noreferrer"
                    class="ml-0.5 shrink-0 rounded p-0.5 opacity-75 transition hover:opacity-100"
                    title="Open on GitHub"
                  >
                    <ExternalLink class="h-3 w-3" />
                  </a>
                )}
              </Show>
            </div>
          )}
        </Show>
      </div>

      {/* Right: Quick Search + Open Link + Theme + Panel Toggles */}
      <div class="flex shrink-0 items-center gap-1.5">
        <button
          type="button"
          onClick={() => wb.openCommandPalette("")}
          class="flex h-[24px] w-[170px] items-center justify-between gap-2 rounded-[5px] border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] px-2 text-[11.5px] text-[var(--vscode-fg-muted)] transition hover:border-[#555555] hover:bg-[#2c2c2e] hover:text-[var(--vscode-fg)] md:w-[220px]"
          title="Quick Open (⌘P)"
        >
          <span class="flex min-w-0 items-center gap-1.5 truncate">
            <Search class="h-3.5 w-3.5 shrink-0 opacity-75" />
            <span class="truncate font-mono text-[11px]">Quick open...</span>
          </span>
          <kbd class="hidden shrink-0 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] px-1 font-mono text-[10px] text-[var(--vscode-fg-muted)] sm:inline">
            ⌘P
          </kbd>
        </button>

        <Link
          to="/"
          class="inline-flex h-[23px] items-center gap-1 rounded bg-[var(--vscode-accent)] px-2 text-[11px] font-medium text-white transition hover:bg-[var(--vscode-accent-hover)]"
          title="Open a GitHub PR, commit, or repo link"
        >
          <Plus class="h-3 w-3" />
          <span class="hidden sm:inline">Open</span>
        </Link>

        <div class="mx-0.5 h-3.5 w-[1px] bg-[var(--vscode-border-strong)]" />

        <button
          type="button"
          onClick={() => wb.toggleTheme()}
          class="rounded p-1 text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
          title={
            wb.theme() === "dark"
              ? "Switch to Light Theme"
              : "Switch to Dark Theme"
          }
        >
          <Show
            when={wb.theme() === "dark"}
            fallback={<Moon class="h-3.5 w-3.5" />}
          >
            <Sun class="h-3.5 w-3.5" />
          </Show>
        </button>

        <div class="mx-0.5 h-3.5 w-[1px] bg-[var(--vscode-border-strong)]" />

        <button
          type="button"
          onClick={() => wb.setSidebarOpen(!wb.sidebarOpen())}
          class={`rounded p-1 transition ${
            wb.sidebarOpen()
              ? "text-[var(--vscode-fg-bright)] hover:bg-[var(--vscode-hover)]"
              : "text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg)]"
          }`}
          title="Toggle Side Bar (⌘B)"
        >
          <PanelLeft class="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={() => wb.setBottomPanelOpen(!wb.bottomPanelOpen())}
          class={`rounded p-1 transition ${
            wb.bottomPanelOpen()
              ? "text-[var(--vscode-fg-bright)] hover:bg-[var(--vscode-hover)]"
              : "text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg)]"
          }`}
          title="Toggle Panel (⌘J)"
        >
          <PanelBottom class="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={() => wb.setInspectorOpen(!wb.inspectorOpen())}
          class={`rounded p-1 transition ${
            wb.inspectorOpen()
              ? "text-[var(--vscode-fg-bright)] hover:bg-[var(--vscode-hover)]"
              : "text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg)]"
          }`}
          title="Toggle Inspector"
        >
          <PanelRight class="h-3.5 w-3.5" />
        </button>
      </div>
    </header>
  );
}
