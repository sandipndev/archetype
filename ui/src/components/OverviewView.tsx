import { For, Show, createMemo, createSignal } from "solid-js";
import {
  AlertTriangle,
  ArrowRight,
  ChevronDown,
  ChevronRight,
  ShieldAlert,
} from "lucide-solid";
import type { InspectorTarget, Layer, UiPayload, UseCaseImpact } from "../types";
import { analyzeRisks, diffBadgeClass, lookupLocs } from "../helpers";
import {
  buildChangeStories,
  buildHeadlineSummary,
  cleanPathStep,
  humanizeCrate,
  humanizeNodeDisplay,
  type ChangeStory,
} from "../humanize";
import { ArchitectureMap } from "./ArchitectureMap";

interface Props {
  payload: UiPayload;
  onInspect: (target: InspectorTarget) => void;
  onSelectCrate: (
    crateName: string,
    tab?: "entities" | "accounting" | "flows" | "boundaries",
    entityName?: string,
  ) => void;
}

const LAYER_ORDER: { key: Layer; label: string; desc: string }[] = [
  { key: "ingress", label: "Ingress Layer", desc: "GraphQL servers, MCP, CLI entry points" },
  { key: "app", label: "Application Layer", desc: "Cross-domain composition, EOD/PII plans, relays" },
  {
    key: "domain",
    label: "Domain Layer (Core)",
    desc: "Event-sourced entities, invariants, ledger, policies",
  },
  { key: "lib", label: "Shared Libraries", desc: "Effects, use-case, text/money policy, guards" },
  { key: "adapter", label: "External Adapters", desc: "Outbound I/O clients behind IoPermit" },
];

function storyAccent(tone: ChangeStory["tone"]): { bar: string; badge: string } {
  switch (tone) {
    case "added":
      return {
        bar: "border-l-4 border-l-[var(--success)]",
        badge: diffBadgeClass("added"),
      };
    case "removed":
      return {
        bar: "border-l-4 border-l-[var(--destructive)]",
        badge: diffBadgeClass("removed"),
      };
    case "rerouted":
      return {
        bar: "border-l-4 border-l-[var(--primary)]",
        badge: "bg-[var(--primary)]/10 text-[var(--primary)] border-[var(--primary)]/30",
      };
    case "internal":
      return {
        bar: "border-l-4 border-l-[var(--warning)]",
        badge: diffBadgeClass("blast"),
      };
    default:
      return {
        bar: "border-l-4 border-l-[var(--info)]",
        badge: diffBadgeClass("modified"),
      };
  }
}

export function OverviewView(props: Props) {
  const risks = createMemo(() => analyzeRisks(props.payload.diff));
  const stories = createMemo(() =>
    props.payload.diff ? buildChangeStories(props.payload.diff) : [],
  );
  const headline = createMemo(() =>
    props.payload.diff ? buildHeadlineSummary(props.payload.diff) : "",
  );

  const [expandedFlows, setExpandedFlows] = createSignal<Record<string, boolean>>({});
  const [expandedFlowPaths, setExpandedFlowPaths] = createSignal<Record<string, boolean>>({});

  const toggleFlows = (storyId: string) =>
    setExpandedFlows((prev) => ({ ...prev, [storyId]: !prev[storyId] }));
  const toggleFlowPath = (entryId: string) =>
    setExpandedFlowPaths((prev) => ({ ...prev, [entryId]: !prev[entryId] }));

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

  const inspectFlow = (uc: UseCaseImpact) => {
    const h = humanizeNodeDisplay(uc.display);
    props.onInspect({
      nodeId: uc.entry_id,
      title: h.title,
      subtitle: `${humanizeCrate(uc.crate_name)} · ${h.kind} (${h.code})`,
      badge: uc.crate_name,
      diffState:
        uc.impact === "added"
          ? "added"
          : uc.impact === "removed"
            ? "removed"
            : uc.impact === "transitive"
              ? "blast"
              : "modified",
      details: uc.witness_paths.map((p) => p.map((s) => cleanPathStep(s).text).join(" → ")),
      ...lookupLocs(props.payload, uc.entry_id),
    });
  };

  return (
    <div class="space-y-6">
      <Show
        when={props.payload.mode === "diff" && props.payload.diff}
        fallback={
          /* ATLAS MODE */
          <>
            <div class="grid grid-cols-2 gap-3 sm:grid-cols-4 lg:grid-cols-7">
              {[
                ["Crates", totals().crates],
                ["Entities", totals().entities],
                ["Jobs & Commands", totals().effects],
                ["Event Triggers", totals().triggers],
                ["Ledger Templates", totals().templates],
                ["Rejections", totals().rejections],
                ["API Routes", totals().routes],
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
                                      ents > 0
                                        ? "entities"
                                        : tpls > 0
                                          ? "accounting"
                                          : "boundaries",
                                    )
                                  }
                                >
                                  <div class="flex items-center justify-between gap-2">
                                    <span class="text-xs font-semibold group-hover:text-[var(--primary)]">
                                      {humanizeCrate(cname)}
                                    </span>
                                    <ArrowRight class="h-3.5 w-3.5 opacity-0 transition group-hover:opacity-100 text-[var(--primary)]" />
                                  </div>
                                  <div class="mt-1.5 flex flex-wrap gap-1.5 text-[10px] font-mono text-[var(--muted-foreground)]">
                                    <Show when={ents > 0}>
                                      <span class="rounded bg-[var(--card)] px-1.5 py-0.5 border">
                                        {ents} entities
                                      </span>
                                    </Show>
                                    <Show when={effs > 0}>
                                      <span class="rounded bg-[var(--card)] px-1.5 py-0.5 border">
                                        {effs} jobs
                                      </span>
                                    </Show>
                                    <Show when={tpls > 0}>
                                      <span class="rounded bg-[var(--card)] px-1.5 py-0.5 border">
                                        {tpls} ledger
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
        {/* DIFF MODE — CALM, PLAIN-ENGLISH FIRST */}
        {(diff) => (
          <>
            {/* 1. Plain-English Summary Header + Only Real Risk Flags */}
            <header class="flex flex-wrap items-center justify-between gap-3 rounded-xl border bg-[var(--card)] px-5 py-4">
              <div>
                <h1 class="text-base font-semibold text-[var(--foreground)]">
                  Summary of Changes
                </h1>
                <p class="mt-0.5 text-sm text-[var(--muted-foreground)]">{headline()}</p>
              </div>

              <div class="flex flex-wrap items-center gap-2">
                <Show when={risks().removedGuards.length > 0}>
                  <span class="inline-flex items-center gap-1.5 rounded-full border border-[var(--destructive)]/40 bg-[var(--destructive-soft)] px-3 py-1 text-xs font-semibold text-[var(--destructive)]">
                    <ShieldAlert class="h-3.5 w-3.5" />
                    {risks().removedGuards.length} guard{risks().removedGuards.length === 1 ? "" : "s"} removed
                  </span>
                </Show>
                <Show when={risks().visibilityWidenings.length > 0}>
                  <span class="inline-flex items-center gap-1.5 rounded-full border border-[var(--warning)]/40 bg-[var(--warning-soft)] px-3 py-1 text-xs font-semibold text-[var(--warning)]">
                    <AlertTriangle class="h-3.5 w-3.5" />
                    {risks().visibilityWidenings.length} made public
                  </span>
                </Show>
                <Show when={risks().newEscapeHatches.length > 0}>
                  <span class="inline-flex items-center gap-1.5 rounded-full border border-[var(--destructive)]/40 bg-[var(--destructive-soft)] px-3 py-1 text-xs font-semibold text-[var(--destructive)]">
                    <AlertTriangle class="h-3.5 w-3.5" />
                    {risks().newEscapeHatches.length} escape hatch{risks().newEscapeHatches.length === 1 ? "" : "es"}
                  </span>
                </Show>
              </div>
            </header>

            {/* 2. Clean Architecture Change Map (always <= ~14 boxes, readable at normal size!) */}
            <ArchitectureMap
              payload={props.payload}
              diff={diff()}
              onInspect={props.onInspect}
            />

            {/* 3. Plain-English Change Stories (3–6 grouped cards instead of 100 raw AST rows) */}
            <Show
              when={stories().length > 0}
              fallback={
                <div class="rounded-xl border bg-[var(--card)] p-8 text-center text-sm text-[var(--muted-foreground)]">
                  No domain model or behavior changes detected.
                </div>
              }
            >
              <div class="space-y-4">
                <For each={stories()}>
                  {(story) => {
                    const accent = storyAccent(story.tone);
                    const isOpen = () =>
                      expandedFlows()[story.id] ?? story.affectedFlows.length <= 3;

                    // Group affected flows cleanly by domain crate so a list of 30 flows reads like a table of contents
                    const flowsByDomain = createMemo(() => {
                      const m = new Map<string, UseCaseImpact[]>();
                      for (const f of story.affectedFlows) {
                        const d = humanizeCrate(f.crate_name);
                        const list = m.get(d) ?? [];
                        list.push(f);
                        m.set(d, list);
                      }
                      return [...m.entries()].sort((a, b) => b[1].length - a[1].length);
                    });

                    return (
                      <section class={`rounded-xl border bg-[var(--card)] overflow-hidden ${accent.bar}`}>
                        <div class="px-5 py-4 space-y-3">
                          <div class="flex flex-wrap items-start justify-between gap-2">
                            <div class="space-y-1">
                              <div class="flex flex-wrap items-center gap-2">
                                <span
                                  class={`rounded-full border px-2.5 py-0.5 text-[11px] font-semibold ${accent.badge}`}
                                >
                                  {story.badge}
                                </span>
                                <span class="text-xs text-[var(--muted-foreground)]">
                                  {story.subtitle}
                                </span>
                              </div>
                              <h3 class="text-[15px] font-semibold text-[var(--foreground)]">
                                {story.title}
                              </h3>
                            </div>
                          </div>

                          {/* Structured Pill & Tag Rows */}
                          <Show when={story.bullets.length > 0}>
                            <div class="divide-y rounded-lg border bg-[var(--background)] overflow-hidden">
                              <For each={story.bullets}>
                                {(b) => {
                                  const signPill =
                                    b.sign === "add"
                                      ? "bg-[var(--success-soft)] text-[var(--success)] border-[var(--success)]/30"
                                      : b.sign === "remove"
                                        ? "bg-[var(--destructive-soft)] text-[var(--destructive)] border-[var(--destructive)]/30"
                                        : "bg-[var(--info-soft)] text-[var(--info)] border-[var(--info)]/30";
                                  const signLabel =
                                    b.sign === "add" ? "Added" : b.sign === "remove" ? "Removed" : "Updated";
                                  return (
                                    <div
                                      class={`flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5 text-[13px] transition ${
                                        b.nodeId ? "cursor-pointer hover:bg-[var(--muted)]/45" : ""
                                      }`}
                                      onClick={() => {
                                        if (!b.nodeId) return;
                                        props.onInspect({
                                          nodeId: b.nodeId,
                                          title: b.text,
                                          subtitle: [b.domain, b.tag].filter(Boolean).join(" · "),
                                          badge: story.badge,
                                          diffState:
                                            b.sign === "add"
                                              ? "added"
                                              : b.sign === "remove"
                                                ? "removed"
                                                : "modified",
                                          details: b.pills?.map((p) => p.text),
                                          ...lookupLocs(props.payload, b.nodeId),
                                        });
                                      }}
                                    >
                                      <div class="flex flex-wrap items-center gap-2 min-w-0">
                                        <span
                                          class={`inline-flex shrink-0 items-center rounded-full border px-2 py-0.5 text-[10px] font-semibold ${signPill}`}
                                        >
                                          {signLabel}
                                        </span>
                                        <Show when={b.domain}>
                                          <span class="inline-flex shrink-0 items-center rounded-full bg-[var(--muted)] px-2 py-0.5 text-[11px] font-medium text-[var(--muted-foreground)]">
                                            {b.domain}
                                          </span>
                                        </Show>
                                        <Show when={b.tag}>
                                          <span class="inline-flex shrink-0 items-center rounded-full border bg-[var(--sidebar)] px-2 py-0.5 text-[10px] font-medium text-[var(--muted-foreground)]">
                                            {b.tag}
                                          </span>
                                        </Show>
                                        <span
                                          class={`font-medium ${
                                            b.isCode || b.text.includes("::") || b.text.includes(".")
                                              ? "font-mono text-[12.5px]"
                                              : ""
                                          } ${
                                            b.sign === "remove"
                                              ? "text-[var(--destructive)] line-through decoration-[var(--destructive)]/60"
                                              : "text-[var(--foreground)]"
                                          }`}
                                        >
                                          {b.text}
                                        </span>
                                      </div>

                                      <Show when={b.pills && b.pills.length > 0}>
                                        <div class="flex flex-wrap items-center gap-1.5">
                                          <For each={b.pills}>
                                            {(pill) => (
                                              <span
                                                class={`inline-flex items-center rounded-full border px-2.5 py-0.5 font-mono text-[11px] font-medium ${
                                                  pill.tone === "add"
                                                    ? "bg-[var(--success-soft)] text-[var(--success)] border-[var(--success)]/30"
                                                    : pill.tone === "remove"
                                                      ? "bg-[var(--destructive-soft)] text-[var(--destructive)] border-[var(--destructive)]/30"
                                                      : pill.tone === "change"
                                                        ? "bg-[var(--info-soft)] text-[var(--info)] border-[var(--info)]/30"
                                                        : "bg-[var(--sidebar)] text-[var(--muted-foreground)] border-[var(--border)]"
                                                }`}
                                              >
                                                {pill.text}
                                              </span>
                                            )}
                                          </For>
                                        </div>
                                      </Show>
                                    </div>
                                  );
                                }}
                              </For>
                            </div>
                          </Show>

                          {/* Expandable Affected Flows (grouped by domain, calm chips!) */}
                          <Show when={story.affectedFlows.length > 0}>
                            <div class="pt-1">
                              <button
                                type="button"
                                class="inline-flex items-center gap-1.5 text-xs font-medium text-[var(--primary)] hover:underline"
                                onClick={() => toggleFlows(story.id)}
                              >
                                <Show when={isOpen()} fallback={<ChevronRight class="h-3.5 w-3.5" />}>
                                  <ChevronDown class="h-3.5 w-3.5" />
                                </Show>
                                {isOpen() ? "Hide" : "Show"} {story.affectedFlows.length} affected{" "}
                                {story.affectedFlows.length === 1 ? "flow" : "flows"}
                              </button>

                              <Show when={isOpen()}>
                                <div class="mt-3 space-y-3 rounded-lg border bg-[var(--sidebar)]/60 p-3.5">
                                  <For each={flowsByDomain()}>
                                    {([domain, flows]) => (
                                      <div class="space-y-1.5">
                                        <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--muted-foreground)]">
                                          {domain} ({flows.length})
                                        </div>
                                        <div class="space-y-1">
                                          <For each={flows}>
                                            {(flow) => {
                                              const h = humanizeNodeDisplay(flow.display);
                                              const showPath = () =>
                                                expandedFlowPaths()[flow.entry_id] ??
                                                flows.length <= 2;
                                              return (
                                                <div class="rounded-md border bg-[var(--card)] px-3 py-2">
                                                  <div class="flex flex-wrap items-center justify-between gap-2">
                                                    <div class="flex items-center gap-2">
                                                      <button
                                                        type="button"
                                                        class="text-left text-xs font-semibold text-[var(--foreground)] hover:text-[var(--primary)]"
                                                        onClick={() => inspectFlow(flow)}
                                                      >
                                                        {h.title}
                                                      </button>
                                                      <span class="rounded bg-[var(--muted)] px-1.5 py-0.5 text-[10px] text-[var(--muted-foreground)]">
                                                        {h.kind}
                                                      </span>
                                                    </div>
                                                    <Show when={flow.witness_paths.length > 0}>
                                                      <button
                                                        type="button"
                                                        class="text-[11px] text-[var(--muted-foreground)] hover:text-[var(--foreground)]"
                                                        onClick={() => toggleFlowPath(flow.entry_id)}
                                                      >
                                                        {showPath() ? "Hide path" : "Trace path"}
                                                      </button>
                                                    </Show>
                                                  </div>

                                                  <Show
                                                    when={
                                                      showPath() && flow.witness_paths.length > 0
                                                    }
                                                  >
                                                    <div class="mt-2 flex flex-wrap items-center gap-1.5 font-mono text-[11px]">
                                                      <For each={flow.witness_paths[0]}>
                                                        {(rawStep, idx) => {
                                                          const step = cleanPathStep(rawStep);
                                                          return (
                                                            <>
                                                              <Show when={idx() > 0}>
                                                                <span class="text-[var(--muted-foreground)]">
                                                                  →
                                                                </span>
                                                              </Show>
                                                              <span
                                                                class={`rounded-full px-2.5 py-0.5 ${
                                                                  step.isNew
                                                                    ? "bg-[var(--success-soft)] text-[var(--success)] font-semibold border border-[var(--success)]/30"
                                                                    : step.isConfig
                                                                      ? "bg-[var(--info-soft)] text-[var(--info)] font-semibold border border-[var(--info)]/30"
                                                                      : "bg-[var(--sidebar)] text-[var(--foreground)] border"
                                                                }`}
                                                              >
                                                                {step.isNew ? "+ " : ""}
                                                                {step.text}
                                                              </span>
                                                            </>
                                                          );
                                                        }}
                                                      </For>
                                                    </div>
                                                  </Show>
                                                </div>
                                              );
                                            }}
                                          </For>
                                        </div>
                                      </div>
                                    )}
                                  </For>
                                </div>
                              </Show>
                            </div>
                          </Show>
                        </div>
                      </section>
                    );
                  }}
                </For>
              </div>
            </Show>
          </>
        )}
      </Show>
    </div>
  );
}
