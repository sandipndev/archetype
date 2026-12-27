import { createEffect, For, Show } from "solid-js";
import { createFileRoute, Link, useNavigate } from "@tanstack/solid-router";
import { ArrowRight, GitPullRequest, Layers, Network } from "@/components/icons";
import { CompileForm } from "@/components/CompileForm";
import { useWorkbench } from "@/lib/workbench";

function WelcomePage() {
  const wb = useWorkbench();
  const navigate = useNavigate();

  createEffect(() => {
    wb.setActiveSpec(null);
    wb.setActiveReview(null);
  });

  return (
    <div class="h-full overflow-y-auto p-6">
      <div class="mx-auto grid max-w-[980px] gap-6 lg:grid-cols-[1.2fr_1fr]">
        {/* Left: Cached Atlases & Reviews */}
        <div class="space-y-5">
          <section>
            <div class="mb-2 flex items-center justify-between text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              <span class="flex items-center gap-1.5">
                <Layers class="h-3.5 w-3.5 text-[#4ec9b0]" />
                Repos ({wb.history().atlases.length})
              </span>
              <Link to="/atlases" class="font-normal normal-case text-[var(--vscode-accent)] hover:underline">
                All
              </Link>
            </div>

            <Show
              when={wb.history().atlases.length > 0}
              fallback={
                <div class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] px-3 py-2.5 text-[12px] text-[var(--vscode-fg-muted)]">
                  None
                </div>
              }
            >
              <div class="divide-y divide-[var(--vscode-border)] overflow-hidden rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)]">
                <For each={wb.history().atlases}>
                  {(atlas) => (
                    <div class="flex items-center justify-between gap-2 px-3 py-2 transition hover:bg-[var(--vscode-hover)]">
                      <Link
                        to="/atlases/$atlasId"
                        params={{ atlasId: atlas.id }}
                        class="min-w-0 flex-1"
                      >
                        <div class="flex items-center gap-2 font-mono text-[12.5px] text-[var(--vscode-fg-bright)]">
                          <span class="truncate text-[#4ec9b0]">
                            {atlas.owner}/{atlas.repo}
                          </span>
                          <span class="text-[11px] text-[var(--vscode-fg-muted)]">
                            {atlas.sha.slice(0, 7)}
                          </span>
                        </div>
                        <div class="mt-0.5 font-mono text-[11px] text-[var(--vscode-fg-muted)]">
                          {atlas.stats.total_files} specs
                        </div>
                      </Link>

                      <div class="flex shrink-0 items-center gap-1.5">
                        <Link
                          to="/atlases/$atlasId/crates"
                          params={{ atlasId: atlas.id }}
                          class="inline-flex items-center gap-1 rounded border border-[var(--vscode-border-strong)] px-2 py-1 text-[11px] text-[var(--vscode-fg)] hover:border-[var(--vscode-accent)] hover:text-white"
                        >
                          <Network class="h-3 w-3 text-[#d7ba7d]" />
                          Crates
                        </Link>
                        <Link
                          to="/atlases/$atlasId"
                          params={{ atlasId: atlas.id }}
                          class="inline-flex items-center gap-1 rounded bg-[var(--vscode-accent)] px-2 py-1 text-[11px] font-medium text-white hover:bg-[var(--vscode-accent-hover)]"
                        >
                          Open
                          <ArrowRight class="h-3 w-3" />
                        </Link>
                      </div>
                    </div>
                  )}
                </For>
              </div>
            </Show>
          </section>

          <section>
            <div class="mb-2 flex items-center justify-between text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              <span class="flex items-center gap-1.5">
                <GitPullRequest class="h-3.5 w-3.5 text-[#c586c0]" />
                Reviews ({wb.history().reviews.length})
              </span>
              <Link to="/reviews" class="font-normal normal-case text-[var(--vscode-accent)] hover:underline">
                All
              </Link>
            </div>

            <Show
              when={wb.history().reviews.length > 0}
              fallback={
                <div class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] px-3 py-2.5 text-[12px] text-[var(--vscode-fg-muted)]">
                  None
                </div>
              }
            >
              <div class="divide-y divide-[var(--vscode-border)] overflow-hidden rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)]">
                <For each={wb.history().reviews}>
                  {(rev) => (
                    <Link
                      to="/reviews/$reviewId"
                      params={{ reviewId: rev.id }}
                      class="flex items-center justify-between gap-2 px-3 py-2 transition hover:bg-[var(--vscode-hover)]"
                    >
                      <div class="min-w-0">
                        <div class="truncate text-[12.5px] text-[var(--vscode-fg-bright)]">
                          {rev.title || rev.id}
                        </div>
                        <div class="mt-0.5 font-mono text-[11px] text-[var(--vscode-fg-muted)]">
                          {rev.owner}/{rev.repo}
                          {rev.pr_number ? `#${rev.pr_number}` : ""}
                        </div>
                      </div>
                      <div class="flex shrink-0 items-center gap-1 font-mono text-[11px]">
                        <Show when={rev.summary.high_alerts > 0}>
                          <span class="rounded bg-[#f14c4c]/20 px-1.5 py-0.5 text-[#f14c4c]">
                            {rev.summary.high_alerts}H
                          </span>
                        </Show>
                        <Show when={rev.summary.warn_alerts > 0}>
                          <span class="rounded bg-[#cca700]/20 px-1.5 py-0.5 text-[#cca700]">
                            {rev.summary.warn_alerts}W
                          </span>
                        </Show>
                      </div>
                    </Link>
                  )}
                </For>
              </div>
            </Show>
          </section>
        </div>

        {/* Right: Compile + Shortcuts */}
        <div class="space-y-5">
          <section class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] p-3.5">
            <div class="mb-2.5 text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              Compile
            </div>
            <CompileForm
              compact
              onCompiled={(kind, id) => {
                void wb.refreshHistory();
                if (kind === "atlas") {
                  wb.setActiveAtlasId(id);
                  void navigate({ to: "/atlases/$atlasId", params: { atlasId: id } });
                } else {
                  void navigate({ to: "/reviews/$reviewId", params: { reviewId: id } });
                }
              }}
            />
          </section>

          <section class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] p-3.5">
            <div class="mb-2 text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              Shortcuts
            </div>
            <div class="space-y-1 text-[11.5px]">
              <ShortcutRow keys="⌘P" desc="Quick Open" />
              <ShortcutRow keys="⌘⇧P" desc="Commands (>)" />
              <ShortcutRow keys="@" desc="Outline symbols" />
              <ShortcutRow keys="#" desc="Rust sourcemap" />
              <ShortcutRow keys="⌘F" desc="Find in file" />
              <ShortcutRow keys="⌘B" desc="Sidebar" />
              <ShortcutRow keys="⌘J" desc="Bottom panel" />
            </div>
          </section>
        </div>
      </div>
    </div>
  );
}

function ShortcutRow(props: { keys: string; desc: string }) {
  return (
    <div class="flex items-center justify-between gap-2">
      <span class="text-[var(--vscode-fg-muted)]">{props.desc}</span>
      <kbd class="rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-bg)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--vscode-fg)]">
        {props.keys}
      </kbd>
    </div>
  );
}

export const Route = createFileRoute("/")({
  component: WelcomePage,
});
