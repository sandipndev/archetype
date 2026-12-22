import { For, Show, createMemo, createSignal } from "solid-js";
import {
  AlertTriangle,
  ArrowRight,
  Boxes,
  Flame,
  Search,
  ShieldAlert,
  Sparkles,
  X,
} from "lucide-solid";
import type { ChangeKind, DiffItem, InspectorTarget, Layer, UiPayload } from "../types";
import {
  analyzeRisks,
  diffAccentBarClass,
  diffBadgeClass,
  diffPrefix,
  lookupLocs,
  parseDiffItem,
} from "../helpers";
import { DiffDetails } from "./DiffDetails";

interface Props {
  payload: UiPayload;
  onInspect: (target: InspectorTarget) => void;
  onSelectCrate: (
    crateName: string,
    tab?: "entities" | "accounting" | "flows" | "boundaries",
    entityName?: string,
  ) => void;
}

type RiskFilter = null | "removedGuards" | "visibilityWidenings" | "capabilityUpgrades" | "newEscapeHatches";

const LAYER_ORDER: { key: Layer; label: string; desc: string }[] = [
  { key: "ingress", label: "Ingress Layer", desc: "GraphQL servers, MCP, CLI entry points" },
  { key: "app", label: "Application Layer", desc: "Cross-domain composition, EOD/PII plans, relays" },
  { key: "domain", label: "Domain Layer (Core)", desc: "Event-sourced entities, invariants, ledger, policies" },
  { key: "lib", label: "Shared Libraries", desc: "Effects, use-case, text/money policy, guards" },
  { key: "adapter", label: "External Adapters", desc: "Outbound I/O clients behind IoPermit" },
];

const KIND_PRIORITY: Record<string, number> = {
  entity: 0,
  guard: 1,
  cmd: 2,
  factory: 3,
  events: 4,
  rejection: 5,
  policy: 6,
  query: 7,
};

const CHANGE_PRIORITY: Record<ChangeKind, number> = {
  modified: 0,
  removed: 1,
  added: 2,
};

function kindPillStyle(kind: string): string {
  switch (kind) {
    case "cmd":
      return "bg-[var(--primary)]/12 text-[var(--primary)] border-[var(--primary)]/25";
    case "guard":
    case "rejection":
      return "bg-[var(--destructive-soft)] text-[var(--destructive)] border-[var(--destructive)]/25";
    case "events":
    case "effect":
    case "trigger":
      return "bg-[var(--info-soft)] text-[var(--info)] border-[var(--info)]/25";
    case "query":
      return "bg-[var(--muted)] text-[var(--muted-foreground)] border-[var(--border)]";
    default:
      return "bg-[var(--sidebar)] text-[var(--foreground)]/80 border-[var(--border)]";
  }
}

export function OverviewView(props: Props) {
  const risks = createMemo(() => analyzeRisks(props.payload.diff));
  const [kindFilter, setKindFilter] = createSignal<"all" | ChangeKind>("all");
  const [riskFilter, setRiskFilter] = createSignal<RiskFilter>(null);
  const [crateFilter, setCrateFilter] = createSignal<string>("all");
  const [search, setSearch] = createSignal("");

  const knownEntitiesByCrate = createMemo(() => {
    const map = new Map<string, Set<string>>();
    const addFrom = (atlas?: UiPayload["atlas"] | null) => {
      if (!atlas) return;
      for (const [cname, cm] of Object.entries(atlas.crates)) {
        const set = map.get(cname) ?? new Set<string>();
        for (const ename of Object.keys(cm.entities)) set.add(ename);
        map.set(cname, set);
      }
    };
    addFrom(props.payload.atlas);
    addFrom(props.payload.base_atlas);
    return map;
  });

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

  const diffStats = createMemo(() => {
    const d = props.payload.diff;
    if (!d) return { total: 0, added: 0, removed: 0, modified: 0, crates: [] as string[] };
    const all = [
      ...d.invariants,
      ...d.ledger,
      ...d.events_and_effects,
      ...d.boundaries_and_authz,
      ...d.plans,
      ...d.escape_hatches,
    ];
    const crates = new Set<string>();
    let added = 0;
    let removed = 0;
    let modified = 0;
    for (const i of all) {
      crates.add(i.crate_name);
      if (i.kind === "added") added++;
      else if (i.kind === "removed") removed++;
      else modified++;
    }
    return { total: all.length, added, removed, modified, crates: [...crates].sort() };
  });

  const riskNodeSet = createMemo(() => {
    const rf = riskFilter();
    if (!rf) return null;
    const list = risks()[rf];
    return new Set(list.map((i) => `${i.kind}:${i.node_id}:${i.summary}`));
  });

  const matchesFilters = (item: DiffItem): boolean => {
    const rset = riskNodeSet();
    if (rset && !rset.has(`${item.kind}:${item.node_id}:${item.summary}`)) return false;
    if (kindFilter() !== "all" && item.kind !== kindFilter()) return false;
    if (crateFilter() !== "all" && item.crate_name !== crateFilter()) return false;
    const q = search().trim().toLowerCase();
    if (q) {
      const hay = `${item.crate_name} ${item.summary} ${item.details.join(" ")}`.toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  };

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
    const parsed = parseDiffItem(item, knownEntitiesByCrate().get(item.crate_name));
    props.onInspect({
      nodeId: item.node_id,
      title: parsed.entityTarget ? `${parsed.entityTarget}::${parsed.symbol}` : parsed.symbol,
      subtitle: `${item.crate_name} · ${parsed.kindBadge}${parsed.visibility ? ` · ${parsed.visibility}` : ""}`,
      badge: item.crate_name,
      diffState: item.kind,
      details: item.details,
      ...locs,
    });
  };

  const renderStructuredRow = (item: DiffItem, showSubjectPrefix: boolean) => {
    const parsed = parseDiffItem(item, knownEntitiesByCrate().get(item.crate_name));
    return (
      <div
        role="button"
        tabIndex={0}
        class={`group cursor-pointer px-4 py-3 transition hover:bg-[var(--muted)]/45 ${diffAccentBarClass(item.kind)}`}
        onClick={() => inspectDiffItem(item)}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            inspectDiffItem(item);
          }
        }}
      >
        <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
          <div class="flex flex-wrap items-center gap-2 min-w-0">
            <span
              class={`inline-flex h-5 w-5 shrink-0 items-center justify-center rounded border font-mono text-[11px] font-bold ${diffBadgeClass(item.kind)}`}
            >
              {diffPrefix(item.kind)}
            </span>

            <span
              class={`inline-flex shrink-0 items-center rounded border px-1.5 py-0.5 font-mono text-[10px] font-semibold uppercase tracking-wide ${kindPillStyle(parsed.kindBadge)}`}
            >
              {parsed.kindBadge}
            </span>

            <Show when={parsed.visibility}>
              <span
                class={`inline-flex shrink-0 items-center rounded px-1.5 py-0.5 font-mono text-[10px] ${
                  parsed.visibility === "pub"
                    ? "bg-[var(--warning-soft)] text-[var(--warning)] font-semibold"
                    : "bg-[var(--muted)] text-[var(--muted-foreground)]"
                }`}
              >
                {parsed.visibility}
              </span>
            </Show>

            <Show when={showSubjectPrefix && !parsed.symbol.includes("::")}>
              <span class="rounded bg-[var(--muted)] px-1.5 py-0.5 font-mono text-[11px] text-[var(--muted-foreground)]">
                {item.crate_name}
              </span>
            </Show>

            <span
              class={`font-mono text-[13px] font-semibold tracking-tight ${
                item.kind === "removed"
                  ? "text-[var(--destructive)] line-through decoration-[var(--destructive)]/60"
                  : "text-[var(--foreground)] group-hover:text-[var(--primary)]"
              }`}
            >
              {showSubjectPrefix &&
              parsed.entityTarget &&
              parsed.symbol !== parsed.entityTarget &&
              !parsed.symbol.includes("::")
                ? `${parsed.entityTarget}::${parsed.symbol}`
                : parsed.symbol}
            </span>

            <Show when={parsed.transition}>
              {(tr) => (
                <span class="inline-flex items-center gap-1.5 font-mono text-xs">
                  <span class="rounded bg-[var(--destructive-soft)] px-1.5 py-0.5 text-[var(--destructive)] line-through">
                    {tr().from}
                  </span>
                  <span class="text-[var(--muted-foreground)]">→</span>
                  <span class="rounded bg-[var(--success-soft)] px-1.5 py-0.5 font-semibold text-[var(--success)]">
                    {tr().to}
                  </span>
                </span>
              )}
            </Show>

            <Show when={parsed.extraMeta}>
              <span class="rounded border bg-[var(--sidebar)] px-2 py-0.5 font-mono text-[11px] text-[var(--muted-foreground)]">
                {parsed.extraMeta}
              </span>
            </Show>
          </div>

          <Show when={parsed.returnType}>
            <span class="font-mono text-[11px] text-[var(--muted-foreground)] break-all">
              → <span class="text-[var(--primary)]/90">{parsed.returnType}</span>
            </span>
          </Show>
        </div>

        <Show when={item.details.length > 0}>
          <div class="pl-7">
            <DiffDetails details={item.details} />
          </div>
        </Show>
      </div>
    );
  };

  const renderGroupedInvariants = (items: DiffItem[]) => {
    const visible = items.filter(matchesFilters);
    if (visible.length === 0) return null;

    type Group = {
      key: string;
      crateName: string;
      subject: string;
      entityTarget: string | null;
      added: number;
      removed: number;
      modified: number;
      items: DiffItem[];
    };

    const groupsMap = new Map<string, Group>();
    for (const item of visible) {
      const parsed = parseDiffItem(item, knownEntitiesByCrate().get(item.crate_name));
      const key = `${item.crate_name}::${parsed.subject}`;
      let g = groupsMap.get(key);
      if (!g) {
        g = {
          key,
          crateName: item.crate_name,
          subject: parsed.subject,
          entityTarget: parsed.entityTarget ?? null,
          added: 0,
          removed: 0,
          modified: 0,
          items: [],
        };
        groupsMap.set(key, g);
      }
      if (!g.entityTarget && parsed.entityTarget) g.entityTarget = parsed.entityTarget;
      if (item.kind === "added") g.added++;
      else if (item.kind === "removed") g.removed++;
      else g.modified++;
      g.items.push(item);
    }

    const groups = [...groupsMap.values()].sort((a, b) => a.key.localeCompare(b.key));
    for (const g of groups) {
      const known = knownEntitiesByCrate().get(g.crateName);
      g.items.sort((a, b) => {
        const pa = parseDiffItem(a, known);
        const pb = parseDiffItem(b, known);
        const ka = KIND_PRIORITY[pa.kindBadge] ?? 50;
        const kb = KIND_PRIORITY[pb.kindBadge] ?? 50;
        if (ka !== kb) return ka - kb;
        const ca = CHANGE_PRIORITY[a.kind];
        const cb = CHANGE_PRIORITY[b.kind];
        if (ca !== cb) return ca - cb;
        return pa.symbol.localeCompare(pb.symbol);
      });
    }

    return (
      <div class="space-y-3">
        <div class="flex items-center justify-between px-1">
          <h3 class="text-xs font-semibold uppercase tracking-wider text-[var(--muted-foreground)]">
            Invariants, Entities &amp; Rejections
          </h3>
          <span class="font-mono text-xs text-[var(--muted-foreground)]">
            {visible.length} changes across {groups.length}{" "}
            {groups.length === 1 ? "subject" : "subjects"}
          </span>
        </div>

        <For each={groups}>
          {(group) => (
            <section class="rounded-xl border bg-[var(--card)] overflow-hidden shadow-2xs">
              <div class="flex flex-wrap items-center justify-between gap-2 border-b bg-[var(--sidebar)] px-4 py-2.5">
                <div class="flex items-center gap-2.5">
                  <Boxes class="h-4 w-4 text-[var(--primary)]" />
                  <span class="font-mono text-sm font-bold text-[var(--foreground)]">
                    {group.subject}
                  </span>
                  <span class="rounded border bg-[var(--card)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--muted-foreground)]">
                    {group.crateName}
                  </span>
                  <div class="flex items-center gap-1 font-mono text-[10px]">
                    <Show when={group.modified > 0}>
                      <span class={`rounded border px-1.5 py-0.5 font-semibold ${diffBadgeClass("modified")}`}>
                        ~{group.modified}
                      </span>
                    </Show>
                    <Show when={group.removed > 0}>
                      <span class={`rounded border px-1.5 py-0.5 font-semibold ${diffBadgeClass("removed")}`}>
                        −{group.removed}
                      </span>
                    </Show>
                    <Show when={group.added > 0}>
                      <span class={`rounded border px-1.5 py-0.5 font-semibold ${diffBadgeClass("added")}`}>
                        +{group.added}
                      </span>
                    </Show>
                  </div>
                </div>

                <Show when={group.entityTarget}>
                  <button
                    type="button"
                    class="inline-flex items-center gap-1 rounded-md border bg-[var(--card)] px-2.5 py-1 text-[11px] font-medium text-[var(--primary)] hover:border-[var(--primary)] transition"
                    onClick={() =>
                      props.onSelectCrate(group.crateName, "entities", group.entityTarget!)
                    }
                  >
                    Open Entity
                    <ArrowRight class="h-3 w-3" />
                  </button>
                </Show>
              </div>

              <div class="divide-y">
                <For each={group.items}>{(item) => renderStructuredRow(item, false)}</For>
              </div>
            </section>
          )}
        </For>
      </div>
    );
  };

  const renderBucket = (title: string, items: DiffItem[]) => {
    const visible = items.filter(matchesFilters);
    return (
      <Show when={visible.length > 0}>
        <section class="rounded-xl border bg-[var(--card)] overflow-hidden shadow-2xs">
          <div class="flex items-center justify-between border-b bg-[var(--sidebar)] px-4 py-2.5">
            <h3 class="text-xs font-semibold uppercase tracking-wider text-[var(--muted-foreground)]">
              {title}
            </h3>
            <span class="rounded-full bg-[var(--muted)] px-2 py-0.5 text-[11px] font-mono">
              {visible.length}
            </span>
          </div>
          <div class="divide-y">
            <For each={visible}>{(item) => renderStructuredRow(item, true)}</For>
          </div>
        </section>
      </Show>
    );
  };

  const toggleRisk = (key: RiskFilter, count: number) => {
    if (count === 0) return;
    setRiskFilter((cur) => (cur === key ? null : key));
  };

  return (
    <div class="space-y-5">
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
            <div class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5">
              <button
                type="button"
                disabled={risks().removedGuards.length === 0}
                onClick={() => toggleRisk("removedGuards", risks().removedGuards.length)}
                class={`rounded-xl border p-3.5 text-left transition ${
                  risks().removedGuards.length > 0
                    ? `cursor-pointer bg-[var(--destructive-soft)] border-[var(--destructive)]/40 hover:border-[var(--destructive)] ${
                        riskFilter() === "removedGuards" ? "ring-2 ring-[var(--destructive)]" : ""
                      }`
                    : "bg-[var(--card)] opacity-60 cursor-default"
                }`}
              >
                <div class="flex items-center gap-1.5 text-xs font-semibold">
                  <ShieldAlert class="h-4 w-4 shrink-0 text-[var(--destructive)]" />
                  <span class="truncate">Removed Guards</span>
                </div>
                <div class="mt-1 flex items-baseline justify-between">
                  <span class="text-2xl font-bold tabular-nums">
                    {risks().removedGuards.length}
                  </span>
                  <Show when={risks().removedGuards.length > 0}>
                    <span class="text-[10px] font-medium text-[var(--destructive)]">
                      {riskFilter() === "removedGuards" ? "Filtered" : "Click to filter"}
                    </span>
                  </Show>
                </div>
              </button>

              <button
                type="button"
                disabled={risks().visibilityWidenings.length === 0}
                onClick={() => toggleRisk("visibilityWidenings", risks().visibilityWidenings.length)}
                class={`rounded-xl border p-3.5 text-left transition ${
                  risks().visibilityWidenings.length > 0
                    ? `cursor-pointer bg-[var(--warning-soft)] border-[var(--warning)]/40 hover:border-[var(--warning)] ${
                        riskFilter() === "visibilityWidenings" ? "ring-2 ring-[var(--warning)]" : ""
                      }`
                    : "bg-[var(--card)] opacity-60 cursor-default"
                }`}
              >
                <div class="flex items-center gap-1.5 text-xs font-semibold">
                  <AlertTriangle class="h-4 w-4 shrink-0 text-[var(--warning)]" />
                  <span class="truncate">Visibility → pub</span>
                </div>
                <div class="mt-1 flex items-baseline justify-between">
                  <span class="text-2xl font-bold tabular-nums">
                    {risks().visibilityWidenings.length}
                  </span>
                </div>
              </button>

              <button
                type="button"
                disabled={risks().capabilityUpgrades.length === 0}
                onClick={() => toggleRisk("capabilityUpgrades", risks().capabilityUpgrades.length)}
                class={`rounded-xl border p-3.5 text-left transition ${
                  risks().capabilityUpgrades.length > 0
                    ? `cursor-pointer bg-[var(--warning-soft)] border-[var(--warning)]/40 hover:border-[var(--warning)] ${
                        riskFilter() === "capabilityUpgrades" ? "ring-2 ring-[var(--warning)]" : ""
                      }`
                    : "bg-[var(--card)] opacity-60 cursor-default"
                }`}
              >
                <div class="flex items-center gap-1.5 text-xs font-semibold">
                  <Flame class="h-4 w-4 shrink-0 text-[var(--warning)]" />
                  <span class="truncate">DbOnly → WithIo</span>
                </div>
                <div class="mt-1 flex items-baseline justify-between">
                  <span class="text-2xl font-bold tabular-nums">
                    {risks().capabilityUpgrades.length}
                  </span>
                </div>
              </button>

              <button
                type="button"
                disabled={risks().newEscapeHatches.length === 0}
                onClick={() => toggleRisk("newEscapeHatches", risks().newEscapeHatches.length)}
                class={`rounded-xl border p-3.5 text-left transition ${
                  risks().newEscapeHatches.length > 0
                    ? `cursor-pointer bg-[var(--destructive-soft)] border-[var(--destructive)]/40 hover:border-[var(--destructive)] ${
                        riskFilter() === "newEscapeHatches" ? "ring-2 ring-[var(--destructive)]" : ""
                      }`
                    : "bg-[var(--card)] opacity-60 cursor-default"
                }`}
              >
                <div class="flex items-center gap-1.5 text-xs font-semibold">
                  <AlertTriangle class="h-4 w-4 shrink-0 text-[var(--destructive)]" />
                  <span class="truncate">New Escape Hatches</span>
                </div>
                <div class="mt-1 flex items-baseline justify-between">
                  <span class="text-2xl font-bold tabular-nums">
                    {risks().newEscapeHatches.length}
                  </span>
                </div>
              </button>

              <div
                class={`rounded-xl border p-3.5 ${
                  risks().blastRadiusCount > 0
                    ? "bg-[var(--warning-soft)] border-[var(--warning)]/40 border-dashed"
                    : "bg-[var(--card)] opacity-60"
                }`}
              >
                <div class="flex items-center gap-1.5 text-xs font-semibold">
                  <Sparkles class="h-4 w-4 shrink-0 text-[var(--warning)]" />
                  <span class="truncate">Blast Radius</span>
                </div>
                <div class="mt-1 text-2xl font-bold tabular-nums">{risks().blastRadiusCount}</div>
              </div>
            </div>

            {/* Filter & Summary Bar */}
            <div class="flex flex-wrap items-center justify-between gap-3 rounded-xl border bg-[var(--card)] px-3.5 py-2.5">
              <div class="flex flex-wrap items-center gap-1.5">
                {(
                  [
                    ["all", `All (${diffStats().total})`, ""],
                    ["modified", `~ Modified (${diffStats().modified})`, "modified"],
                    ["removed", `− Removed (${diffStats().removed})`, "removed"],
                    ["added", `+ Added (${diffStats().added})`, "added"],
                  ] as const
                ).map(([key, label, tone]) => (
                  <button
                    type="button"
                    class={`rounded-md border px-2.5 py-1 font-mono text-xs font-medium transition ${
                      kindFilter() === key
                        ? tone
                          ? `${diffBadgeClass(tone as ChangeKind)} font-semibold ring-1 ring-current/30`
                          : "bg-[var(--primary)] text-[var(--primary-foreground)] border-[var(--primary)]"
                        : "bg-[var(--sidebar)] text-[var(--muted-foreground)] hover:text-[var(--foreground)]"
                    }`}
                    onClick={() => setKindFilter(key)}
                  >
                    {label}
                  </button>
                ))}

                <Show when={diffStats().crates.length > 1}>
                  <select
                    value={crateFilter()}
                    onChange={(e) => setCrateFilter(e.currentTarget.value)}
                    class="ml-1 rounded-md border bg-[var(--sidebar)] px-2 py-1 font-mono text-xs outline-none"
                  >
                    <option value="all">All crates ({diffStats().crates.length})</option>
                    <For each={diffStats().crates}>{(c) => <option value={c}>{c}</option>}</For>
                  </select>
                </Show>

                <Show when={riskFilter()}>
                  <button
                    type="button"
                    class="inline-flex items-center gap-1 rounded-md border border-[var(--destructive)]/40 bg-[var(--destructive-soft)] px-2 py-1 text-xs font-medium text-[var(--destructive)]"
                    onClick={() => setRiskFilter(null)}
                  >
                    Risk filter active
                    <X class="h-3 w-3" />
                  </button>
                </Show>
              </div>

              <div class="relative w-full sm:w-64">
                <Search class="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-[var(--muted-foreground)]" />
                <input
                  type="text"
                  value={search()}
                  onInput={(e) => setSearch(e.currentTarget.value)}
                  placeholder="Filter changes, guards, symbols…"
                  class="w-full rounded-md border bg-[var(--sidebar)] pl-8 pr-3 py-1.5 text-xs outline-none focus:border-[var(--primary)]"
                />
              </div>
            </div>

            <Show when={diff().blast_radius.length > 0}>
              <section class="rounded-xl border border-dashed border-[var(--warning)]/60 bg-[var(--warning-soft)] p-4">
                <h3 class="text-xs font-semibold uppercase tracking-wider text-[var(--warning)] mb-2">
                  ! Unchanged Downstream Blast Radius ({diff().blast_radius.length})
                </h3>
                <div class="space-y-1.5">
                  <For each={diff().blast_radius}>
                    {(b) => (
                      <div class="flex flex-wrap items-center gap-2 rounded border border-[var(--warning)]/30 bg-[var(--card)]/90 px-3 py-1.5 font-mono text-xs">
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
              when={diffStats().total > 0}
              fallback={
                <div class="rounded-xl border bg-[var(--card)] p-8 text-center text-sm text-[var(--muted-foreground)]">
                  No domain model changes detected between{" "}
                  <code class="font-mono">{diff().base_ref}</code> and{" "}
                  <code class="font-mono">{diff().head_ref}</code>.
                </div>
              }
            >
              <div class="space-y-6">
                {renderGroupedInvariants(diff().invariants)}
                {renderBucket("Accounting & Ledger (Cala)", diff().ledger)}
                {renderBucket("Events, Triggers & Effects", diff().events_and_effects)}
                {renderBucket(
                  "Boundaries, Layering, Visibility & Authz",
                  diff().boundaries_and_authz,
                )}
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
