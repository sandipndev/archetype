import { Show } from "solid-js";
import { Link } from "@tanstack/solid-router";
import {
  Boxes,
  PanelBottom,
  PanelLeft,
  PanelRight,
  Plus,
  Search,
} from "@/components/icons";
import { useWorkbench } from "@/lib/workbench";

export function TitleBar() {
  const wb = useWorkbench();

  const workspaceTitle = () => {
    if (wb.workspaceMode() === "review" && wb.activeReview()) {
      const m = wb.activeReview()!.meta;
      return `${m.owner}/${m.repo}${m.pr_number ? `#${m.pr_number}` : ""}`;
    }
    if (wb.activeAtlas()) {
      const m = wb.activeAtlas()!.meta;
      return `${m.owner}/${m.repo}`;
    }
    return null;
  };

  return (
    <header class="flex h-[35px] shrink-0 select-none items-center justify-between border-b border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] px-2 text-[12px]">
      {/* Left: Brand */}
      <div class="flex min-w-0 items-center">
        <Link
          to="/"
          class="flex items-center gap-1.5 rounded px-1.5 py-0.5 text-[var(--vscode-fg-bright)] transition hover:bg-[var(--vscode-hover)]"
          title="Archetype | Domain IDE"
        >
          <Boxes class="h-3.5 w-3.5 text-[var(--vscode-accent)]" />
          <span class="font-semibold tracking-tight">Archetype</span>
          <span class="text-[var(--vscode-fg-subtle)]">|</span>
          <span class="hidden text-[11.5px] font-normal text-[var(--vscode-fg-muted)] sm:inline">
            Domain IDE
          </span>
        </Link>
      </div>

      {/* Center: VS Code Command Center */}
      <button
        type="button"
        onClick={() => wb.openCommandPalette("")}
        class="mx-2 flex h-[24px] w-full max-w-[440px] items-center justify-between gap-2 rounded-[5px] border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] px-2.5 text-[12px] text-[var(--vscode-fg-muted)] transition hover:border-[#555555] hover:bg-[#2c2c2e] hover:text-[var(--vscode-fg)]"
        title="Quick Open (⌘P)"
      >
        <span class="flex min-w-0 items-center gap-1.5 truncate">
          <Search class="h-3.5 w-3.5 shrink-0 opacity-75" />
          <span class="truncate font-mono text-[11.5px]">
            <Show when={workspaceTitle()} fallback="Search...">
              {(title) => <span class="text-[var(--vscode-fg)]">{title()}</span>}
            </Show>
          </span>
        </span>
        <kbd class="hidden shrink-0 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] px-1 font-mono text-[10px] text-[var(--vscode-fg-muted)] sm:inline">
          ⌘P
        </kbd>
      </button>

      {/* Right: Compile + Panel Toggles */}
      <div class="flex shrink-0 items-center gap-1">
        <Link
          to="/compile"
          class="inline-flex h-[22px] items-center gap-1 rounded bg-[var(--vscode-accent)] px-2 text-[11px] font-medium text-white transition hover:bg-[var(--vscode-accent-hover)]"
        >
          <Plus class="h-3 w-3" />
          <span class="hidden sm:inline">Compile</span>
        </Link>

        <div class="mx-1 h-3.5 w-[1px] bg-[var(--vscode-border-strong)]" />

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
