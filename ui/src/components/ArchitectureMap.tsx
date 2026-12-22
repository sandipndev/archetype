import { Show, createMemo, createSignal } from "solid-js";
import type { DomainDiff, InspectorTarget, UiPayload } from "../types";
import { lookupLocs } from "../helpers";
import { buildArchitectureMap } from "../humanize";
import { DagreGraph } from "./DagreGraph";

interface Props {
  payload: UiPayload;
  diff: DomainDiff;
  onInspect: (target: InspectorTarget) => void;
}

export function ArchitectureMap(props: Props) {
  const [viewMode, setViewMode] = createSignal<"before" | "unified" | "after">("unified");

  const map = createMemo(() => buildArchitectureMap(props.diff, viewMode()));

  return (
    <Show when={map().nodes.length > 0 && map().edges.length > 0}>
      <section class="rounded-xl border bg-[var(--card)] overflow-hidden">
        <div class="flex flex-wrap items-center justify-between gap-2 border-b bg-[var(--sidebar)] px-4 py-2.5">
          <div class="flex items-center gap-3">
            <h2 class="text-sm font-semibold text-[var(--foreground)]">How the Flow Changed</h2>
            <div class="hidden sm:flex items-center gap-1.5 text-[11px]">
              <span class="inline-flex items-center gap-1 rounded-full border border-[var(--success)]/30 bg-[var(--success-soft)] px-2 py-0.5 font-medium text-[var(--success)]">
                <span class="h-1.5 w-1.5 rounded-full bg-[var(--success)]" /> New
              </span>
              <span class="inline-flex items-center gap-1 rounded-full border border-[var(--destructive)]/30 bg-[var(--destructive-soft)] px-2 py-0.5 font-medium text-[var(--destructive)]">
                <span class="h-1.5 w-1.5 rounded-full bg-[var(--destructive)]" /> Removed
              </span>
              <span class="inline-flex items-center gap-1 rounded-full border border-[var(--primary)]/30 bg-[var(--info-soft)] px-2 py-0.5 font-medium text-[var(--primary)]">
                <span class="h-1.5 w-1.5 rounded-full bg-[var(--primary)]" /> Changed
              </span>
              <span class="inline-flex items-center gap-1 rounded-full border border-[var(--warning)]/35 bg-[var(--warning-soft)] px-2 py-0.5 font-medium text-[var(--warning)]">
                <span class="h-1.5 w-1.5 rounded-full bg-[var(--warning)]" /> Affected
              </span>
            </div>
          </div>

          <div class="flex items-center gap-0.5 rounded-lg border bg-[var(--card)] p-0.5 text-xs">
            {(
              [
                ["before", "Before"],
                ["unified", "Diff"],
                ["after", "After"],
              ] as const
            ).map(([m, label]) => (
              <button
                type="button"
                class={`rounded-md px-3 py-1 font-medium transition ${
                  viewMode() === m
                    ? "bg-[var(--primary)] text-[var(--primary-foreground)]"
                    : "text-[var(--muted-foreground)] hover:text-[var(--foreground)]"
                }`}
                onClick={() => setViewMode(m)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        <div class="p-3">
          <DagreGraph
            nodes={map().nodes}
            edges={map().edges}
            rankdir="LR"
            height={440}
            onSelectNode={(n) => {
              const rawId = map().nodeSampleIds.get(n.id) ?? n.id;
              props.onInspect({
                nodeId: rawId,
                title: n.label,
                subtitle: n.sublabel,
                badge: "architecture",
                diffState: n.diffState ?? null,
                ...lookupLocs(props.payload, rawId),
              });
            }}
          />
        </div>
      </section>
    </Show>
  );
}
