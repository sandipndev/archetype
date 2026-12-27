import { createEffect, For, Show } from "solid-js";
import { createFileRoute } from "@tanstack/solid-router";
import { GitBranch } from "@/components/icons";
import { useWorkbench } from "@/lib/workbench";

function ReviewStacksRoute() {
  const params = Route.useParams();
  const wb = useWorkbench();

  const rev = () => wb.activeReview()!;

  createEffect(() => {
    const id = params().reviewId;
    if (!id) return;
    wb.setActiveSpec(null);
    wb.setActiveDiffPath(null);
    wb.registerTab({
      id: `/reviews/${id}/stacks`,
      label: "touched-stacks",
      kind: "review-stacks",
    });
  });

  const stacks = () => rev().bundle.stacks;
  const hasAny = () =>
    stacks().api_stacks.length > 0 ||
    stacks().trigger_stacks.length > 0 ||
    stacks().plan_chains.length > 0 ||
    Object.keys(stacks().unchanged_contracts).length > 0;

  return (
    <div class="h-full overflow-y-auto bg-[var(--vscode-bg)] p-4">
      <Show
        when={hasAny()}
        fallback={
          <div class="font-mono text-[12px] text-[var(--vscode-fg-muted)]">
            No touched stacks.
          </div>
        }
      >
        <div class="space-y-4">
          <Show when={stacks().api_stacks.length > 0}>
            <StackSection title="API Call Stacks">
              <For each={stacks().api_stacks}>
                {([header, chains]) => (
                  <div class="space-y-0.5">
                    <div class="font-semibold text-[#569cd6]">{header}</div>
                    <For each={chains}>
                      {(c) => <div class="pl-4 text-[var(--vscode-fg)]">→ {c}</div>}
                    </For>
                  </div>
                )}
              </For>
            </StackSection>
          </Show>

          <Show when={stacks().trigger_stacks.length > 0}>
            <StackSection title="Trigger → Job Stacks">
              <For each={stacks().trigger_stacks}>
                {(line) => <div class="whitespace-pre">{line}</div>}
              </For>
            </StackSection>
          </Show>

          <Show when={stacks().plan_chains.length > 0}>
            <StackSection title="Plan Chains">
              <For each={stacks().plan_chains}>
                {(line) => <div class="whitespace-pre">{line}</div>}
              </For>
            </StackSection>
          </Show>

          <Show when={Object.keys(stacks().unchanged_contracts).length > 0}>
            <StackSection title="Unchanged Downstream Contracts">
              <For each={Object.entries(stacks().unchanged_contracts)}>
                {([sym, notes]) => (
                  <div class="space-y-0.5">
                    <div class="font-semibold text-[#cca700]">{sym}</div>
                    <For each={notes}>
                      {(n) => <div class="pl-4 text-[var(--vscode-fg-muted)]">{n}</div>}
                    </For>
                  </div>
                )}
              </For>
            </StackSection>
          </Show>
        </div>
      </Show>
    </div>
  );
}

function StackSection(props: { title: string; children: any }) {
  return (
    <div class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] p-3.5">
      <div class="mb-2 flex items-center gap-1.5 text-[11.5px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
        <GitBranch class="h-3.5 w-3.5 text-[#c586c0]" />
        <span>{props.title}</span>
      </div>
      <div class="space-y-2 overflow-x-auto font-mono text-[12px] leading-5">
        {props.children}
      </div>
    </div>
  );
}

export const Route = createFileRoute("/reviews/$reviewId/stacks/")({
  component: ReviewStacksRoute,
});
