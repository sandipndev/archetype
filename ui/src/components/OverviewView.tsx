import { For, Show, createMemo } from "solid-js";
import { AlertTriangle, ArrowRight, Flame, ShieldAlert, Sparkles } from "lucide-solid";
import type { DiffItem, InspectorTarget, Layer, UiPayload } from "../types";
import { analyzeRisks, diffBadgeClass, diffPrefix, lookupLocs } from "../helpers";

interface Props {
  payload: UiPayload;
  onInspect: (target: InspectorTarget) => void;
  onSelectCrate: (crateName: string, tab?: "entities" | "accounting" | "flows" | "boundaries") => void;
}

const LAYER_ORDER: { key: Layer; label: string; desc: string }[] = [
  { key: "ingress", label: "Ingress Layer", desc: "GraphQL servers, MCP, CLI entry points" },
  { key: "app", label: "Application Layer", desc: "Cross-domain composition, EOD/PII plans, relays" },
  { key: "domain", label: "Domain Layer (Core)", desc: "Event-sourced entities, invariants, ledger, policies" },
  { key: "lib", label: "Shared Libraries", desc: "Effects, use-case, text/money policy, guards" },
  { key: "adapter", label: "External Adapters", desc: "Outbound I/O clients behind IoPermit" },
];

export function OverviewView(props: Props) {
  const risks = createMemo(() => analyzeRisks(props.payload.diff));

  const totals = createMemo(() => {
    const crates = Object.values(props.payload.atlas.crates);
    return {
      crates: crates.length,
      entities: crates.reduce((a, c) => a + Object.keys(c.entities).length, 0),
      effects: crates.reduce((a, c) => a + Object.keys(c.effects).length, 0),
      triggers: crates.reduce((a, c) => a + Object.keys(c.triggers).length, 0),
      templates: crates.reduce((a, c) => a + Object.keys(c.ledger_templates).length, 0),
      rejections: crates.reduce((a, c) => a + Object.keys(c.rejections).length, 0),
      routes: props.payload.atlas.routes.length,
    };
  });

  const cratesByLayer = createMemo(() => {
    const grouped = new Map<Layer, string[]>();
    for (const [name, cm] of Object.entries(props.payload.atlas.crates)) {
      const list = grouped.get(cm.layer) ?? [];
      list.push(name);
      grouped.set(cm.layer, list);
    }
    for (const list of grouped.values()) list.sort();
    return grouped;
  });

  const inspectDiffItem = (item: DiffItem) => {
    const locs = lookupLocs(props.payload, item.node_id);
    props.onInspect({
      nodeId: item.node_id,
      title: item.summary,
      subtitle: item.crate_name,
      badge: item.crate_name,
      diffState: item.kind,
      details: item.details,
      ...locs,
    });
  };

  const renderBucket = (title: string, items: DiffItem[]) => (
    <Show when={items.length > 0}>
      <section class="rounded-lg border bg-[var(--card)] overflow-hidden">
        <div class="flex items-center justify-between border-b bg-[var(--sidebar)] px-4 py-2.5">
          <h3 class="text-xs font-semibold uppercase tracking-wider text-[var(--muted-foreground)]">
            {title}
          </h3>
          <span class="rounded-full bg-[var(--muted)] px-2 py-0.5 text-[11px] font-mono">
            {items.length}
          </span>
        </div>
        <div class="divide-y">
          <For each={items}>
            {(item) => (
              <button
                type="button"
                class="flex w-full flex-col gap-1 px-4 py-2.5 text-left hover:bg-[var(--muted)]/50"
                onClick={() => inspectDiffItem(item)}
              >
                <div class="flex items-center gap-2">
                  <span
                    class={`inline-flex shrink-0 items-center rounded border px-1.5 py-0.5 text-[10px] font-mono font-semibold ${diffBadgeClass(item.kind)}`}
                  >
                    {diffPrefix(item.kind)}
                  </span>
                  <span class="rounded bg-[var(--muted)] px-1.5 py-0.5 text-[10px] font-mono text-[var(--muted-foreground)]">
                    {item.crate_name}
                  </span>
                  <span class="text-sm font-medium">{item.summary}</span>
                </div>
                <Show when={item.details.length > 0}>
                  <div class="ml-7 flex flex-wrap gap-1.5 pt-0.5">
                    <For each={item.details}>
                      {(d) => (
                        <span
                          class={`rounded border px-1.5 py-0.5 font-mono text-[11px] ${
                            d.startsWith("- ")
                              ? diffBadgeClass("removed")
                              : d.startsWith("+ ")
                                ? diffBadgeClass("added")
                                : "bg-[var(--sidebar)] text-[var(--muted-foreground)]"
                          }`}
                        >
                          {d}
                        </span>
                      )}
                    </For>
                  </div>
                </Show>
              </button>
            )}
          </For>
        </div>
      </section>
    </Show>
  );

  return (
    <div class="space-y-6">
      <Show
        when={props.payload.mode === "diff" && props.payload.diff}
        fallback={
          <>
            <div class="grid grid-cols-2 gap-3 sm:grid-cols-4 lg:grid-cols-7">
              {[
                ["Crates", totals().crates],
                ["Entities", totals().entities],
                ["Effects / Jobs", totals().effects],
                ["OBIX Triggers", totals().triggers],
                ["Ledger Templates", totals().templates],
                ["Rejections", totals().rejections],
                ["Ingress Routes", totals().routes],
              ].map(([label, count]) => (
                <div class="rounded-lg border bg-[var(--card)] px-3.5 py-3">
                  <div class="text-[11px] font-medium text-[var(--muted-foreground)]">{label}</div>
                  <div class="mt-1 text-2xl font-semibold tabular-nums">{count}</div>
                </div>
              ))}
            </div>

            <div class="space-y-4">
              <For each={LAYER_ORDER}>
                {(layer) => {
                  const list = () => cratesByLayer().get(layer.key) ?? [];
                  return (
                    <Show when={list().length > 0}>
                      <section class="rounded-lg border bg-[var(--card)] p-4">
                        <div class="flex items-baseline justify-between gap-2 mb-3">
                          <div>
                            <h3 class="text-sm font-semibold">{layer.label}</h3>
                            <p class="text-xs text-[var(--muted-foreground)]">{layer.desc}</p>
                          </div>
                          <span class="font-mono text-xs text-[var(--muted-foreground)]">
                            {list().length} crates
                          </span>
                        </div>
                        <div class="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
                          <For each={list()}>
                            {(cname) => {
                              const cm = props.payload.atlas.crates[cname];
                              const ents = Object.keys(cm.entities).length;
                              const effs = Object.keys(cm.effects).length;
                              const tpls = Object.keys(cm.ledger_templates).length;
                              return (
                                <button
                                  type="button"
                                  class="group flex flex-col justify-between rounded-md border bg-[var(--sidebar)] p-3 text-left transition hover:border-[var(--primary)]"
                                  onClick={() =>
                                    props.onSelectCrate(
                                      cname,
                                      ents > 0 ? "entities" : tpls > 0 ? "accounting" : "boundaries",
                                    )
                                  }
                                >
                                  <div class="flex items-center justify-between gap-2">
                                    <span class="font-mono text-xs font-semibold group-hover:text-[var(--primary)]">
                                      {cname}
                                    </span>
                                    <ArrowRight class="h-3.5 w-3.5 opacity-0 transition group-hover:opacity-100 text-[var(--primary)]" />
                                  </div>
                                  <div class="mt-2 flex flex-wrap gap-1.5 text-[10px] font-mono text-[var(--muted-foreground)]">
                                    <Show when={ents > 0}>
                                      <span class="rounded bg-[var(--card)] px-1.5 py-0.5 border">
                                        {ents} ent
                                      </span>
                                    </Show>
                                    <Show when={effs > 0}>
                                      <span class="rounded bg-[var(--card)] px-1.5 py-0.5 border">
                                        {effs} eff
                                      </span>
                                    </Show>
                                    <Show when={tpls > 0}>
                                      <span class="rounded bg-[var(--card)] px-1.5 py-0.5 border">
                                        {tpls} ledger
                                      </span>
                                    </Show>
                                    <Show when={cm.escape_hatches.length > 0}>
                                      <span class="rounded border px-1.5 py-0.5 bg-[var(--warning-soft)] text-[var(--warning)]">
                                        {cm.escape_hatches.length} hatch
                                      </span>
                                    </Show>
                                  </div>
                                </button>
                              );
                            }}
                          </For>
                        </div>
                      </section>
                    </Show>
                  );
                }}
              </For>
            </div>
          </>
        }
      >
        {/* DIFF MODE OVERVIEW */}
        {(diff) => (
          <>
            {/* High-Risk Reviewer Callout Strip */}
            <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-5">
              <div
                class={`rounded-lg border p-3.5 ${
                  risks().removedGuards.length > 0
                    ? "bg-[var(--destructive-soft)] border-[var(--destructive)]/40"
                    : "bg-[var(--card)]"
                }`}
              >
                <div class="flex items-center gap-1.5 text-xs font-semibold">
                  <ShieldAlert class="h-4 w-4 text-[var(--destructive)]" />
                  Removed Guards / Rejections
                </div>
                <div class="mt-1 text-2xl font-semibold tabular-nums">
                  {risks().removedGuards.length}
                </div>
              </div>

              <div
                class={`rounded-lg border p-3.5 ${
                  risks().visibilityWidenings.length > 0
                    ? "bg-[var(--warning-soft)] border-[var(--warning)]/40"
                    : "bg-[var(--card)]"
                }`}
              >
                <div class="flex items-center gap-1.5 text-xs font-semibold">
                  <AlertTriangle class="h-4 w-4 text-[var(--warning)]" />
                  Visibility → pub
                </div>
                <div class="mt-1 text-2xl font-semibold tabular-nums">
                  {risks().visibilityWidenings.length}
                </div>
              </div>

              <div
                class={`rounded-lg border p-3.5 ${
                  risks().capabilityUpgrades.length > 0
                    ? "bg-[var(--warning-soft)] border-[var(--warning)]/40"
                    : "bg-[var(--card)]"
                }`}
              >
                <div class="flex items-center gap-1.5 text-xs font-semibold">
                  <Flame class="h-4 w-4 text-[var(--warning)]" />
                  DbOnly → WithIo
                </div>
                <div class="mt-1 text-2xl font-semibold tabular-nums">
                  {risks().capabilityUpgrades.length}
                </div>
              </div>

              <div
                class={`rounded-lg border p-3.5 ${
                  risks().newEscapeHatches.length > 0
                    ? "bg-[var(--destructive-soft)] border-[var(--destructive)]/40"
                    : "bg-[var(--card)]"
                }`}
              >
                <div class="flex items-center gap-1.5 text-xs font-semibold">
                  <AlertTriangle class="h-4 w-4 text-[var(--destructive)]" />
                  New Escape Hatches
                </div>
                <div class="mt-1 text-2xl font-semibold tabular-nums">
                  {risks().newEscapeHatches.length}
                </div>
              </div>

              <div
                class={`rounded-lg border p-3.5 ${
                  risks().blastRadiusCount > 0
                    ? "bg-[var(--warning-soft)] border-[var(--warning)]/40 border-dashed"
                    : "bg-[var(--card)]"
                }`}
              >
                <div class="flex items-center gap-1.5 text-xs font-semibold">
                  <Sparkles class="h-4 w-4 text-[var(--warning)]" />
                  Unchanged Blast Radius
                </div>
                <div class="mt-1 text-2xl font-semibold tabular-nums">
                  {risks().blastRadiusCount}
                </div>
              </div>
            </div>

            <Show when={diff().blast_radius.length > 0}>
              <section class="rounded-lg border border-dashed border-[var(--warning)]/60 bg-[var(--warning-soft)] p-4">
                <h3 class="text-xs font-semibold uppercase tracking-wider text-[var(--warning)] mb-2">
                  ! Unchanged Downstream Blast Radius ({diff().blast_radius.length})
                </h3>
                <div class="space-y-1.5">
                  <For each={diff().blast_radius}>
                    {(b) => (
                      <div class="flex flex-wrap items-center gap-2 rounded border border-[var(--warning)]/30 bg-[var(--card)]/85 px-3 py-1.5 font-mono text-xs">
                        <span class="font-semibold">{b.touched_node}</span>
                        <span class="text-[var(--warning)]">--{b.relation}--&gt;</span>
                        <span class="font-semibold">{b.impacted_node}</span>
                        <span class="text-[var(--muted-foreground)]">({b.note})</span>
                      </div>
                    )}
                  </For>
                </div>
              </section>
            </Show>

            <Show
              when={
                diff().invariants.length +
                  diff().ledger.length +
                  diff().events_and_effects.length +
                  diff().boundaries_and_authz.length +
                  diff().plans.length +
                  diff().escape_hatches.length >
                0
              }
              fallback={
                <div class="rounded-lg border bg-[var(--card)] p-8 text-center text-sm text-[var(--muted-foreground)]">
                  No domain model changes detected between{" "}
                  <code class="font-mono">{diff().base_ref}</code> and{" "}
                  <code class="font-mono">{diff().head_ref}</code>.
                </div>
              }
            >
              <div class="space-y-4">
                {renderBucket("Invariants, Entities & Rejections", diff().invariants)}
                {renderBucket("Accounting & Ledger (Cala)", diff().ledger)}
                {renderBucket("Events, Triggers & Effects", diff().events_and_effects)}
                {renderBucket("Boundaries, Layering, Visibility & Authz", diff().boundaries_and_authz)}
                {renderBucket("Scheduled Plans (EOD & PII)", diff().plans)}
                {renderBucket("Escape Hatches", diff().escape_hatches)}
              </div>
            </Show>
          </>
        )}
      </Show>
    </div>
  );
}
