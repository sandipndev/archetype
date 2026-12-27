import { Show } from "solid-js";
import { useNavigate } from "@tanstack/solid-router";
import {
  AlertTriangle,
  CheckCircle2,
  GitBranch,
  GitPullRequest,
  Layers,
  ShieldAlert,
  Terminal,
} from "@/components/icons";
import { useWorkbench } from "@/lib/workbench";
import { inferPillarFromPath, PILLAR_META } from "@/lib/pillars";

export function StatusBar() {
  const wb = useWorkbench();
  const navigate = useNavigate();

  const mcpUrl = () =>
    typeof window !== "undefined" ? `${window.location.origin}/mcp` : "/mcp";

  const copyMcp = () => {
    void navigator.clipboard.writeText(mcpUrl());
    wb.flashStatus(`Copied ${mcpUrl()}`);
  };

  const activeSpecPillar = () => {
    const spec = wb.activeSpec();
    if (!spec) return null;
    return PILLAR_META[inferPillarFromPath(spec.relPath)];
  };

  const isReviewMode = () => wb.workspaceMode() === "review" && !!wb.activeReview();

  return (
    <footer class="flex h-[22px] shrink-0 select-none items-center justify-between border-t border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] text-[11px] text-[var(--vscode-fg-muted)]">
      {/* Left */}
      <div class="flex h-full min-w-0 items-center">
        <Show
          when={isReviewMode()}
          fallback={
            <button
              type="button"
              onClick={() => {
                const id = wb.activeAtlasId();
                if (id) {
                  void navigate({ to: "/atlases/$atlasId", params: { atlasId: id } });
                } else {
                  void navigate({ to: "/atlases" });
                }
              }}
              class="flex h-full items-center gap-1.5 bg-[var(--vscode-accent)] px-2.5 font-medium text-white transition hover:bg-[var(--vscode-accent-hover)]"
            >
              <Layers class="h-3 w-3 shrink-0" />
              <Show when={wb.activeAtlas()} fallback={<span>Archetype</span>}>
                {(atlas) => (
                  <span class="max-w-[190px] truncate">
                    {atlas().meta.owner}/{atlas().meta.repo}
                  </span>
                )}
              </Show>
            </button>
          }
        >
          <button
            type="button"
            onClick={() => {
              const id = wb.activeReviewId();
              if (id) {
                void navigate({ to: "/reviews/$reviewId", params: { reviewId: id } });
              }
            }}
            class="flex h-full items-center gap-1.5 bg-[#68217a] px-2.5 font-medium text-white transition hover:bg-[#7b2a90]"
          >
            <GitPullRequest class="h-3 w-3 shrink-0" />
            <span class="max-w-[200px] truncate">
              {wb.activeReview()!.meta.owner}/{wb.activeReview()!.meta.repo}
              {wb.activeReview()!.meta.pr_number
                ? `#${wb.activeReview()!.meta.pr_number}`
                : ""}
            </span>
          </button>
        </Show>

        <Show
          when={isReviewMode()}
          fallback={
            <Show when={wb.activeAtlas()}>
              {(atlas) => (
                <button
                  type="button"
                  onClick={() => wb.openCommandPalette("")}
                  class="flex h-full items-center gap-1 px-2 font-mono transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
                >
                  <GitBranch class="h-3 w-3" />
                  <span>{atlas().meta.git_ref}</span>
                  <span class="opacity-60">{atlas().meta.sha.slice(0, 7)}</span>
                </button>
              )}
            </Show>
          }
        >
          <span class="flex h-full items-center gap-1 px-2 font-mono">
            <GitBranch class="h-3 w-3" />
            <span>
              {wb.activeReview()!.meta.base_sha.slice(0, 7)}..
              {wb.activeReview()!.meta.head_sha.slice(0, 7)}
            </span>
          </span>
          <button
            type="button"
            onClick={() => {
              wb.setBottomTab("problems");
              wb.setBottomPanelOpen(true);
            }}
            class="flex h-full items-center gap-2 px-2 transition hover:bg-[var(--vscode-hover)]"
            title="Problems / Omission Radar"
          >
            <span class="flex items-center gap-1 text-[#f14c4c]">
              <ShieldAlert class="h-3 w-3" />
              {wb.activeReview()!.bundle.summary.high_alerts}
            </span>
            <span class="flex items-center gap-1 text-[#cca700]">
              <AlertTriangle class="h-3 w-3" />
              {wb.activeReview()!.bundle.summary.warn_alerts}
            </span>
          </button>
        </Show>

        <Show when={wb.statusMessage()}>
          {(msg) => (
            <div class="flex h-full items-center gap-1 px-2 text-[#4ec9b0]">
              <CheckCircle2 class="h-3 w-3" />
              <span class="truncate">{msg()}</span>
            </div>
          )}
        </Show>
      </div>

      {/* Right */}
      <div class="flex h-full shrink-0 items-center">
        <Show when={wb.activeSpec()}>
          {(spec) => (
            <>
              <button
                type="button"
                onClick={() => wb.openCommandPalette("@")}
                class="flex h-full items-center px-2 font-mono transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
              >
                Ln {spec().activeLine ?? 1}/{spec().lineCount}
              </button>
              <Show when={activeSpecPillar()}>
                {(p) => (
                  <span
                    class="hidden h-full items-center px-2 font-mono sm:flex"
                    style={{ color: p().color }}
                  >
                    {p().label}
                  </span>
                )}
              </Show>
            </>
          )}
        </Show>

        <button
          type="button"
          onClick={copyMcp}
          class="flex h-full items-center gap-1 px-2.5 font-mono transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
          title={`Copy ${mcpUrl()}`}
        >
          <Terminal class="h-3 w-3 text-[#4ec9b0]" />
          <span>MCP</span>
        </button>
      </div>
    </footer>
  );
}
