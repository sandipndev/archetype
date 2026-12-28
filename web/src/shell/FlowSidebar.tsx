import { createMemo, createSignal, For, Show } from "solid-js";
import { useLocation, useNavigate } from "@tanstack/solid-router";
import {
  ChevronDown,
  ChevronRight,
  Folder,
  FolderOpen,
  Loader2,
  Minimize2,
  Search,
  Workflow,
  X,
} from "@/components/icons";
import { DomainSymbol } from "@/components/DomainSymbol";
import type { FlowNode, FlowNodeKind } from "@/lib/api";
import { useWorkbench } from "@/lib/workbench";

interface IngressCrateGroup {
  crateName: string;
  items: FlowNode[];
}

interface IngressServerGroup {
  server: string;
  total: number;
  crates: IngressCrateGroup[];
}

interface GroupedNodes {
  groupKey: string;
  items: FlowNode[];
}

function middleTruncate(text: string, maxLen = 27): string {
  if (text.length <= maxLen) return text;
  const keepTail = Math.max(12, Math.floor(maxLen * 0.58));
  const keepHead = Math.max(5, maxLen - keepTail - 1);
  return `${text.slice(0, keepHead)}…${text.slice(text.length - keepTail)}`;
}

function splitServiceOpLabel(label: string): { service: string; op: string } | null {
  const idx = label.indexOf("::");
  if (idx === -1) return null;
  return { service: label.slice(0, idx), op: label.slice(idx + 2) };
}

function ingressTag(kind: FlowNodeKind): { label: string; color: string } {
  switch (kind) {
    case "gql_mutation":
      return { label: "M", color: "#c586c0" };
    case "gql_query":
      return { label: "Q", color: "#569cd6" };
    case "gql_subscription":
      return { label: "S", color: "#4ec9b0" };
    case "http_route":
      return { label: "HTTP", color: "#dcdcaa" };
    default:
      return { label: "•", color: "#858585" };
  }
}

function jobSubkindTag(subkind?: string): { label: string; color: string } {
  switch (subkind) {
    case "sweep":
      return { label: "sweep", color: "#d7ba7d" };
    case "subscription":
      return { label: "proj", color: "#4ec9b0" };
    case "batch":
      return { label: "batch", color: "#c586c0" };
    case "resident":
      return { label: "cron", color: "#9cdcfe" };
    case "inbox":
      return { label: "inbox", color: "#ce9178" };
    case "keyed_sub":
      return { label: "ksub", color: "#4ec9b0" };
    default:
      return { label: "job", color: "#b180d7" };
  }
}

export function FlowSidebarView() {
  const wb = useWorkbench();
  const navigate = useNavigate();
  const location = useLocation({
    select: (loc) => ({
      pathname: loc.pathname,
      searchStr: loc.searchStr,
    }),
  });

  const [filter, setFilter] = createSignal("");
  const [includeQueries, setIncludeQueries] = createSignal(false);
  const [diffScope, setDiffScope] = createSignal<"changed" | "all">("changed");
  const [expandedSections, setExpandedSections] = createSignal<
    Record<string, boolean>
  >({
    ingress: true,
    plans: true,
    jobs: false,
    events: false,
    changedDomain: true,
  });
  const [expandedGroups, setExpandedGroups] = createSignal<
    Record<string, boolean>
  >({});

  const activeNodeId = createMemo(() => {
    const loc = location();
    if (!loc.pathname.endsWith("/flows")) return null;
    const params = new URLSearchParams(loc.searchStr || "");
    return params.get("node");
  });

  const diffSummary = createMemo(
    () => wb.activeFlowIndex()?.graph.diff_summary ?? null,
  );
  const isDiffMode = () => wb.workspaceMode() === "review" && !!diffSummary();
  const affectedRootSet = createMemo(() => {
    const s = diffSummary();
    return s ? new Set(s.affected_root_ids) : null;
  });
  const changedNodeSet = createMemo(() => {
    const s = diffSummary();
    return s ? new Set(s.changed_node_ids) : null;
  });
  const onlyChanged = () => isDiffMode() && diffScope() === "changed";

  const changedSpecPaths = createMemo(() => {
    if (wb.workspaceMode() !== "review") return null;
    const rev = wb.activeReview();
    if (!rev) return null;
    return new Set(rev.bundle.spec_diffs.map((d) => d.rel_path));
  });

  const isFiltering = () => filter().trim().length > 0 || onlyChanged();

  const flowNodes = createMemo(() => {
    const all = wb.activeFlowIndex()?.graph.nodes ?? [];
    if (!onlyChanged()) return all;
    const aff = affectedRootSet();
    const chg = changedNodeSet();
    if (!aff && !chg) return all;
    return all.filter((n) => aff?.has(n.id) || chg?.has(n.id));
  });

  const diffDecorator = (
    node: FlowNode,
  ): { letter: string; color: string } | null => {
    if (node.diff === "added") return { letter: "A", color: "#73c991" };
    if (node.diff === "removed") return { letter: "D", color: "#f14c4c" };
    if (node.diff === "modified") return { letter: "M", color: "#e2c08d" };
    if (isDiffMode() && affectedRootSet()?.has(node.id)) {
      return { letter: "•", color: "#e2c08d" };
    }
    return null;
  };

  // Directly changed Effects / Services / Entities shown in Review `Changed` scope
  const changedDomainNodes = createMemo(() => {
    if (!onlyChanged()) return [];
    const q = filter().trim().toLowerCase();
    return flowNodes()
      .filter(
        (n) =>
          (n.kind === "effect" ||
            n.kind === "service_op" ||
            n.kind === "entity") &&
          !!n.diff &&
          (!q ||
            n.label.toLowerCase().includes(q) ||
            n.crate_name.toLowerCase().includes(q)),
      )
      .sort((a, b) => a.label.localeCompare(b.label));
  });

  const changedRootCount = createMemo(() => {
    const aff = affectedRootSet();
    return aff ? aff.size : 0;
  });

  const queryCount = createMemo(
    () => flowNodes().filter((n) => n.kind === "gql_query").length,
  );

  // 1. Ingress grouped by server -> crate
  const ingressServers = createMemo<IngressServerGroup[]>(() => {
    const q = filter().trim().toLowerCase();
    const showQ = includeQueries() || q.length > 0;

    const byServer = new Map<string, Map<string, FlowNode[]>>();
    for (const n of flowNodes()) {
      const isIng =
        n.kind === "gql_mutation" ||
        n.kind === "http_route" ||
        n.kind === "gql_subscription" ||
        (showQ && n.kind === "gql_query");
      if (!isIng) continue;
      if (
        q &&
        !n.label.toLowerCase().includes(q) &&
        !n.crate_name.toLowerCase().includes(q) &&
        !(n.subkind ?? "").toLowerCase().includes(q)
      ) {
        continue;
      }
      const srv = n.subkind || "server";
      let crateMap = byServer.get(srv);
      if (!crateMap) {
        crateMap = new Map();
        byServer.set(srv, crateMap);
      }
      let arr = crateMap.get(n.crate_name);
      if (!arr) {
        arr = [];
        crateMap.set(n.crate_name, arr);
      }
      arr.push(n);
    }

    const kindRank = (k: FlowNodeKind) =>
      k === "http_route"
        ? 0
        : k === "gql_mutation"
          ? 1
          : k === "gql_subscription"
            ? 2
            : 3;

    return Array.from(byServer.entries())
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([server, crateMap]) => {
        let total = 0;
        const crates: IngressCrateGroup[] = Array.from(crateMap.entries())
          .sort(([a], [b]) => a.localeCompare(b))
          .map(([crateName, items]) => {
            items.sort(
              (a, b) =>
                kindRank(a.kind) - kindRank(b.kind) ||
                a.label.localeCompare(b.label),
            );
            total += items.length;
            return { crateName, items };
          });
        return { server, total, crates };
      });
  });

  const ingressTotal = createMemo(() =>
    ingressServers().reduce((acc, s) => acc + s.total, 0),
  );

  // 2. Process Plans
  const plans = createMemo(() => {
    const q = filter().trim().toLowerCase();
    const list = flowNodes().filter((n) => n.kind === "plan");
    if (!q) return list;
    return list.filter(
      (n) =>
        n.label.toLowerCase().includes(q) ||
        n.crate_name.toLowerCase().includes(q),
    );
  });

  // 3. Jobs & Workers grouped by crate
  const jobGroups = createMemo<GroupedNodes[]>(() => {
    const q = filter().trim().toLowerCase();
    const byCrate = new Map<string, FlowNode[]>();
    for (const n of flowNodes()) {
      if (n.kind !== "job") continue;
      if (
        q &&
        !n.label.toLowerCase().includes(q) &&
        !n.crate_name.toLowerCase().includes(q) &&
        !(n.subkind ?? "").toLowerCase().includes(q)
      ) {
        continue;
      }
      let arr = byCrate.get(n.crate_name);
      if (!arr) {
        arr = [];
        byCrate.set(n.crate_name, arr);
      }
      arr.push(n);
    }
    return Array.from(byCrate.entries())
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([groupKey, items]) => {
        items.sort((a, b) => a.label.localeCompare(b.label));
        return { groupKey, items };
      });
  });

  const jobsTotal = createMemo(() =>
    jobGroups().reduce((acc, g) => acc + g.items.length, 0),
  );

  // 4. Public Events grouped by family
  const eventGroups = createMemo<GroupedNodes[]>(() => {
    const q = filter().trim().toLowerCase();
    const byFamily = new Map<string, FlowNode[]>();
    for (const n of flowNodes()) {
      if (n.kind !== "public_event") continue;
      const fam = n.subkind || n.crate_name;
      if (
        q &&
        !n.label.toLowerCase().includes(q) &&
        !fam.toLowerCase().includes(q) &&
        !n.crate_name.toLowerCase().includes(q)
      ) {
        continue;
      }
      let arr = byFamily.get(fam);
      if (!arr) {
        arr = [];
        byFamily.set(fam, arr);
      }
      arr.push(n);
    }
    return Array.from(byFamily.entries())
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([groupKey, items]) => {
        items.sort((a, b) => a.label.localeCompare(b.label));
        return { groupKey, items };
      });
  });

  const eventsTotal = createMemo(() =>
    eventGroups().reduce((acc, g) => acc + g.items.length, 0),
  );

  // 5. When searching, also surface matching Effects / Services / Entities directly
  const searchExtraMatches = createMemo(() => {
    const q = filter().trim().toLowerCase();
    if (q.length < 2) return [];
    const out: FlowNode[] = [];
    for (const n of flowNodes()) {
      if (
        n.kind !== "effect" &&
        n.kind !== "service_op" &&
        n.kind !== "entity"
      ) {
        continue;
      }
      if (
        n.label.toLowerCase().includes(q) ||
        n.crate_name.toLowerCase().includes(q)
      ) {
        out.push(n);
        if (out.length >= 30) break;
      }
    }
    return out;
  });

  const openFlow = (nodeId: string) => {
    if (wb.workspaceMode() === "review" && wb.activeReviewId()) {
      void navigate({
        to: "/reviews/$reviewId/flows",
        params: { reviewId: wb.activeReviewId()! },
        search: { node: nodeId },
      });
      return;
    }
    const aid = wb.activeAtlasId() ?? wb.history().atlases[0]?.id;
    if (!aid) return;
    void navigate({
      to: "/atlases/$atlasId/flows",
      params: { atlasId: aid },
      search: { node: nodeId },
    });
  };

  const toggleSection = (k: string) =>
    setExpandedSections((prev) => ({ ...prev, [k]: !prev[k] }));
  const toggleGroup = (k: string) =>
    setExpandedGroups((prev) => ({ ...prev, [k]: !prev[k] }));

  const collapseAll = () => {
    setExpandedSections({});
    setExpandedGroups({});
  };

  const isTouchedInPr = (node: FlowNode) => {
    const set = changedSpecPaths();
    return !!(set && node.spec_path && set.has(node.spec_path));
  };

  return (
    <div class="flex h-full flex-col">
      {/* Header */}
      <div class="flex h-[35px] shrink-0 items-center justify-between border-b border-[var(--vscode-border)] px-3 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--vscode-fg-muted)]">
        <span class="flex items-center gap-1.5">
          <Workflow class="h-3.5 w-3.5 text-[#c586c0]" />
          <span>Flows</span>
        </span>
        <button
          type="button"
          onClick={collapseAll}
          class="rounded p-1 transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
          title="Collapse All"
        >
          <Minimize2 class="h-3.5 w-3.5" />
        </button>
      </div>

      {/* Filter + Query Toggle */}
      <div class="shrink-0 border-b border-[var(--vscode-border)] bg-[#1c1c1c] p-2">
        <Show when={isDiffMode()}>
          <div class="mb-2 grid grid-cols-2 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] p-[1px] font-mono text-[10.5px]">
            <button
              type="button"
              onClick={() => setDiffScope("changed")}
              class={`rounded-[2px] py-[2px] text-center transition ${
                diffScope() === "changed"
                  ? "bg-[var(--vscode-active)] text-white"
                  : "text-[var(--vscode-fg-muted)] hover:text-white"
              }`}
            >
              Changed ({changedRootCount()})
            </button>
            <button
              type="button"
              onClick={() => setDiffScope("all")}
              class={`rounded-[2px] py-[2px] text-center transition ${
                diffScope() === "all"
                  ? "bg-[var(--vscode-active)] text-white"
                  : "text-[var(--vscode-fg-muted)] hover:text-white"
              }`}
            >
              All
            </button>
          </div>
        </Show>

        <div class="relative">
          <Search class="pointer-events-none absolute top-1.5 left-2 h-3.5 w-3.5 text-[var(--vscode-fg-muted)]" />
          <input
            type="text"
            value={filter()}
            onInput={(e) => setFilter(e.currentTarget.value)}
            placeholder="Filter flows, events, jobs..."
            class="w-full rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-input)] py-1 pr-6 pl-7 font-mono text-[11.5px] text-[var(--vscode-fg-bright)] placeholder-[var(--vscode-fg-muted)] outline-none focus:border-[var(--vscode-accent)]"
          />
          <Show when={filter().length > 0}>
            <button
              type="button"
              onClick={() => setFilter("")}
              class="absolute top-1.5 right-1.5 text-[var(--vscode-fg-muted)] hover:text-white"
            >
              <X class="h-3.5 w-3.5" />
            </button>
          </Show>
        </div>

        <Show when={queryCount() > 0}>
          <div class="mt-1.5 flex items-center justify-between">
            <span class="font-mono text-[10px] text-[var(--vscode-fg-muted)]">
              Mutations · HTTP · Subs
            </span>
            <button
              type="button"
              onClick={() => setIncludeQueries((v) => !v)}
              class={`rounded border px-1.5 py-[1px] font-mono text-[10px] transition ${
                includeQueries()
                  ? "border-[#569cd6]/50 bg-[#569cd6]/15 text-[#9cdcfe]"
                  : "border-[var(--vscode-border-strong)] text-[var(--vscode-fg-muted)] hover:text-[var(--vscode-fg-bright)]"
              }`}
              title="Toggle GraphQL Queries in Ingress"
            >
              {includeQueries() ? "✓ " : "+ "}Queries ({queryCount()})
            </button>
          </div>
        </Show>
      </div>

      {/* Flow Tree */}
      <div class="min-h-0 flex-1 overflow-y-auto select-none">
        <Show
          when={wb.activeFlowIndex()}
          fallback={
            <Show
              when={wb.flowError()}
              fallback={
                <div class="flex items-center gap-2 px-3 py-4 text-[12px] text-[var(--vscode-fg-muted)]">
                  <Loader2 class="h-3.5 w-3.5 animate-spin" />
                  <span>Loading flows...</span>
                </div>
              }
            >
              {(err) => (
                <div class="p-3 font-mono text-[11.5px] text-[#f48771]">
                  {err()}
                </div>
              )}
            </Show>
          }
        >
          {/* 1. PROCESS PLANS */}
          <Show when={plans().length > 0}>
            <div>
              <button
                type="button"
                onClick={() => toggleSection("plans")}
                class="flex w-full items-center gap-1.5 px-2 py-[4px] text-left text-[11.5px] font-medium transition hover:bg-[var(--vscode-hover)]"
              >
                <Show
                  when={isFiltering() || expandedSections()["plans"]}
                  fallback={
                    <ChevronRight class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                  }
                >
                  <ChevronDown class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                </Show>
                <DomainSymbol kind="plan" color="#dcdcaa" size={13} />
                <span class="min-w-0 flex-1 truncate text-[var(--vscode-fg)]">
                  Process Plans
                </span>
                <span class="font-mono text-[10.5px] text-[var(--vscode-fg-muted)] tabular-nums">
                  {plans().length}
                </span>
              </button>
              <Show when={isFiltering() || expandedSections()["plans"]}>
                <For each={plans()}>
                  {(plan) => {
                    const active = () => activeNodeId() === plan.id;
                    return (
                      <button
                        type="button"
                        onClick={() => openFlow(plan.id)}
                        class={`flex w-full items-center justify-between gap-2 py-[3px] pr-2.5 pl-6 text-left font-mono text-[11.5px] transition ${
                          active()
                            ? "bg-[var(--vscode-selection)] text-white"
                            : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                        }`}
                      >
                        <span class="flex min-w-0 items-center gap-1.5 truncate">
                          <DomainSymbol kind="plan" color="#dcdcaa" size={12} />
                          <span class="truncate">{plan.label}</span>
                        </span>
                        <span class="shrink-0 text-[10px] text-[#dcdcaa]/80">
                          {plan.detail}
                        </span>
                      </button>
                    );
                  }}
                </For>
              </Show>
            </div>
          </Show>

          {/* 2. INGRESS (Server -> Crate -> Mutation/HTTP/Sub/Query) */}
          <Show when={ingressTotal() > 0}>
            <div>
              <button
                type="button"
                onClick={() => toggleSection("ingress")}
                class="flex w-full items-center gap-1.5 px-2 py-[4px] text-left text-[11.5px] font-medium transition hover:bg-[var(--vscode-hover)]"
              >
                <Show
                  when={isFiltering() || expandedSections()["ingress"]}
                  fallback={
                    <ChevronRight class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                  }
                >
                  <ChevronDown class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                </Show>
                <DomainSymbol kind="gql_mutation" color="#c586c0" size={13} />
                <span class="min-w-0 flex-1 truncate text-[var(--vscode-fg)]">
                  Ingress
                </span>
                <span class="font-mono text-[10.5px] text-[var(--vscode-fg-muted)] tabular-nums">
                  {ingressTotal()}
                </span>
              </button>

              <Show when={isFiltering() || expandedSections()["ingress"]}>
                <For each={ingressServers()}>
                  {(srv) => {
                    const srvKey = `srv:${srv.server}`;
                    const srvOpen = () =>
                      isFiltering() || !!expandedGroups()[srvKey];
                    return (
                      <div>
                        <button
                          type="button"
                          onClick={() => toggleGroup(srvKey)}
                          class="flex w-full items-center gap-1.5 py-[3px] pr-2.5 pl-3 text-left font-mono text-[11.5px] text-[var(--vscode-fg)] transition hover:bg-[var(--vscode-hover)]"
                        >
                          <Show
                            when={srvOpen()}
                            fallback={
                              <ChevronRight class="h-3 w-3 shrink-0 text-[var(--vscode-fg-muted)]" />
                            }
                          >
                            <ChevronDown class="h-3 w-3 shrink-0 text-[var(--vscode-fg-muted)]" />
                          </Show>
                          <Show
                            when={srvOpen()}
                            fallback={
                              <Folder class="h-3.5 w-3.5 shrink-0 text-[#c586c0]/80" />
                            }
                          >
                            <FolderOpen class="h-3.5 w-3.5 shrink-0 text-[#c586c0]" />
                          </Show>
                          <span class="min-w-0 flex-1 truncate">
                            {srv.server}
                          </span>
                          <span class="text-[10px] text-[var(--vscode-fg-muted)] tabular-nums">
                            {srv.total}
                          </span>
                        </button>

                        <Show when={srvOpen()}>
                          <For each={srv.crates}>
                            {(cr) => {
                              const crKey = `srv:${srv.server}/${cr.crateName}`;
                              const crOpen = () =>
                                isFiltering() || !!expandedGroups()[crKey];
                              return (
                                <div>
                                  <button
                                    type="button"
                                    onClick={() => toggleGroup(crKey)}
                                    class="flex w-full items-center gap-1.5 py-[2.5px] pr-2.5 pl-5 text-left font-mono text-[11px] text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg)]"
                                  >
                                    <Show
                                      when={crOpen()}
                                      fallback={
                                        <ChevronRight class="h-3 w-3 shrink-0" />
                                      }
                                    >
                                      <ChevronDown class="h-3 w-3 shrink-0" />
                                    </Show>
                                    <span class="min-w-0 flex-1 truncate">
                                      {cr.crateName}
                                    </span>
                                    <span class="text-[10px] opacity-65 tabular-nums">
                                      {cr.items.length}
                                    </span>
                                  </button>

                                  <Show when={crOpen()}>
                                    <For each={cr.items}>
                                      {(item) => {
                                        const tag = ingressTag(item.kind);
                                        const active = () =>
                                          activeNodeId() === item.id;
                                        const touched = () =>
                                          isTouchedInPr(item);
                                        const dec = () => diffDecorator(item);
                                        return (
                                          <button
                                            type="button"
                                            onClick={() => openFlow(item.id)}
                                            class={`flex w-full items-center gap-1.5 py-[2.5px] pr-2 pl-7 text-left font-mono text-[11.5px] transition ${
                                              active()
                                                ? "bg-[var(--vscode-selection)] text-white"
                                                : touched() || dec()
                                                  ? "text-[#e2c08d] hover:bg-[var(--vscode-hover)]"
                                                  : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                                            }`}
                                            title={`${item.subkind}::${item.label}`}
                                          >
                                            <DomainSymbol
                                              kind={item.kind}
                                              color={tag.color}
                                              size={12}
                                            />
                                            <span class="min-w-0 flex-1 truncate">
                                              {middleTruncate(item.label, 27)}
                                            </span>
                                            <Show when={dec()}>
                                              {(d) => (
                                                <span
                                                  class="shrink-0 text-[10px] font-semibold"
                                                  style={{ color: d().color }}
                                                >
                                                  {d().letter}
                                                </span>
                                              )}
                                            </Show>
                                          </button>
                                        );
                                      }}
                                    </For>
                                  </Show>
                                </div>
                              );
                            }}
                          </For>
                        </Show>
                      </div>
                    );
                  }}
                </For>
              </Show>
            </div>
          </Show>

          {/* 3. JOBS & WORKERS (grouped by crate) */}
          <Show when={jobsTotal() > 0}>
            <div>
              <button
                type="button"
                onClick={() => toggleSection("jobs")}
                class="flex w-full items-center gap-1.5 px-2 py-[4px] text-left text-[11.5px] font-medium transition hover:bg-[var(--vscode-hover)]"
              >
                <Show
                  when={isFiltering() || expandedSections()["jobs"]}
                  fallback={
                    <ChevronRight class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                  }
                >
                  <ChevronDown class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                </Show>
                <DomainSymbol kind="job" color="#b180d7" size={13} />
                <span class="min-w-0 flex-1 truncate text-[var(--vscode-fg)]">
                  Jobs & Workers
                </span>
                <span class="font-mono text-[10.5px] text-[var(--vscode-fg-muted)] tabular-nums">
                  {jobsTotal()}
                </span>
              </button>

              <Show when={isFiltering() || expandedSections()["jobs"]}>
                <For each={jobGroups()}>
                  {(grp) => {
                    const key = `job:${grp.groupKey}`;
                    const open = () => isFiltering() || !!expandedGroups()[key];
                    return (
                      <div>
                        <button
                          type="button"
                          onClick={() => toggleGroup(key)}
                          class="flex w-full items-center gap-1.5 py-[2.5px] pr-2.5 pl-4 text-left font-mono text-[11.5px] text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg)]"
                        >
                          <Show
                            when={open()}
                            fallback={<ChevronRight class="h-3 w-3 shrink-0" />}
                          >
                            <ChevronDown class="h-3 w-3 shrink-0" />
                          </Show>
                          <Folder class="h-3.5 w-3.5 shrink-0 text-[#b180d7]/75" />
                          <span class="min-w-0 flex-1 truncate">
                            {grp.groupKey}
                          </span>
                          <span class="text-[10px] opacity-65 tabular-nums">
                            {grp.items.length}
                          </span>
                        </button>
                        <Show when={open()}>
                          <For each={grp.items}>
                            {(item) => {
                              const tag = jobSubkindTag(item.subkind);
                              const active = () => activeNodeId() === item.id;
                              const touched = () => isTouchedInPr(item);
                              return (
                                <button
                                  type="button"
                                  onClick={() => openFlow(item.id)}
                                  class={`flex w-full items-center justify-between gap-1.5 py-[2.5px] pr-2.5 pl-9 text-left font-mono text-[11.5px] transition ${
                                    active()
                                      ? "bg-[var(--vscode-selection)] text-white"
                                      : touched()
                                        ? "text-[#e2c08d] hover:bg-[var(--vscode-hover)]"
                                        : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                                  }`}
                                  title={`${item.crate_name}::${item.label} (${item.subkind ?? "job"})`}
                                >
                                  <span class="flex min-w-0 flex-1 items-center gap-1.5 truncate">
                                    <DomainSymbol
                                      kind="job"
                                      color={tag.color}
                                      size={11.5}
                                    />
                                    <span class="truncate">{item.label}</span>
                                  </span>
                                  <span
                                    class="shrink-0 text-[9.5px] opacity-85"
                                    style={{ color: tag.color }}
                                  >
                                    {tag.label}
                                  </span>
                                </button>
                              );
                            }}
                          </For>
                        </Show>
                      </div>
                    );
                  }}
                </For>
              </Show>
            </div>
          </Show>

          {/* 4. PUBLIC EVENTS (grouped by family) */}
          <Show when={eventsTotal() > 0}>
            <div>
              <button
                type="button"
                onClick={() => toggleSection("events")}
                class="flex w-full items-center gap-1.5 px-2 py-[4px] text-left text-[11.5px] font-medium transition hover:bg-[var(--vscode-hover)]"
              >
                <Show
                  when={isFiltering() || expandedSections()["events"]}
                  fallback={
                    <ChevronRight class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                  }
                >
                  <ChevronDown class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                </Show>
                <DomainSymbol kind="public_event" color="#ce9178" size={13} />
                <span class="min-w-0 flex-1 truncate text-[var(--vscode-fg)]">
                  Public Events
                </span>
                <span class="font-mono text-[10.5px] text-[var(--vscode-fg-muted)] tabular-nums">
                  {eventsTotal()}
                </span>
              </button>

              <Show when={isFiltering() || expandedSections()["events"]}>
                <For each={eventGroups()}>
                  {(grp) => {
                    const key = `evt:${grp.groupKey}`;
                    const open = () => isFiltering() || !!expandedGroups()[key];
                    return (
                      <div>
                        <button
                          type="button"
                          onClick={() => toggleGroup(key)}
                          class="flex w-full items-center gap-1.5 py-[2.5px] pr-2.5 pl-4 text-left font-mono text-[11.5px] text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg)]"
                        >
                          <Show
                            when={open()}
                            fallback={<ChevronRight class="h-3 w-3 shrink-0" />}
                          >
                            <ChevronDown class="h-3 w-3 shrink-0" />
                          </Show>
                          <span class="min-w-0 flex-1 truncate">
                            {grp.groupKey}
                          </span>
                          <span class="text-[10px] opacity-65 tabular-nums">
                            {grp.items.length}
                          </span>
                        </button>
                        <Show when={open()}>
                          <For each={grp.items}>
                            {(item) => {
                              const active = () => activeNodeId() === item.id;
                              const dec = () => diffDecorator(item);
                              return (
                                <button
                                  type="button"
                                  onClick={() => openFlow(item.id)}
                                  class={`flex w-full items-center gap-1.5 py-[2.5px] pr-2.5 pl-9 text-left font-mono text-[11.5px] transition ${
                                    active()
                                      ? "bg-[var(--vscode-selection)] text-white"
                                      : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                                  }`}
                                  title={`${grp.groupKey}::${item.label}`}
                                >
                                  <DomainSymbol
                                    kind="public_event"
                                    color="#ce9178"
                                    size={12}
                                  />
                                  <span class="min-w-0 flex-1 truncate">
                                    {item.label}
                                  </span>
                                  <Show when={dec()}>
                                    {(d) => (
                                      <span
                                        class="shrink-0 text-[10px] font-semibold"
                                        style={{ color: d().color }}
                                      >
                                        {d().letter}
                                      </span>
                                    )}
                                  </Show>
                                </button>
                              );
                            }}
                          </For>
                        </Show>
                      </div>
                    );
                  }}
                </For>
              </Show>
            </div>
          </Show>

          {/* 4b. Directly Changed Effects / Services / Entities in Review Changed Scope */}
          <Show when={changedDomainNodes().length > 0}>
            <div class="mt-1 border-t border-[var(--vscode-border)] pt-1">
              <button
                type="button"
                onClick={() => toggleSection("changedDomain")}
                class="flex w-full items-center gap-1.5 px-2 py-[4px] text-left text-[11.5px] font-medium transition hover:bg-[var(--vscode-hover)]"
              >
                <Show
                  when={expandedSections()["changedDomain"] !== false}
                  fallback={
                    <ChevronRight class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                  }
                >
                  <ChevronDown class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                </Show>
                <span class="inline-block h-2 w-2 shrink-0 rounded-full bg-[#e2c08d]" />
                <span class="min-w-0 flex-1 truncate text-[var(--vscode-fg)]">
                  Changed Nodes
                </span>
                <span class="font-mono text-[10.5px] text-[var(--vscode-fg-muted)] tabular-nums">
                  {changedDomainNodes().length}
                </span>
              </button>
              <Show when={expandedSections()["changedDomain"] !== false}>
                <For each={changedDomainNodes()}>
                  {(item) => {
                    const active = () => activeNodeId() === item.id;
                    const dec = () => diffDecorator(item);
                    const kindColor =
                      item.kind === "effect"
                        ? "#dcdcaa"
                        : item.kind === "service_op"
                          ? "#569cd6"
                          : "#4ec9b0";
                    const kindTag =
                      item.kind === "effect"
                        ? "eff"
                        : item.kind === "service_op"
                          ? "svc"
                          : "ent";
                    const svcSplit =
                      item.kind === "service_op"
                        ? splitServiceOpLabel(item.label)
                        : null;
                    return (
                      <button
                        type="button"
                        onClick={() => openFlow(item.id)}
                        class={`flex w-full items-center gap-1.5 py-[2.5px] pr-2 pl-4 text-left font-mono text-[11.5px] transition ${
                          active()
                            ? "bg-[var(--vscode-selection)] text-white"
                            : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                        }`}
                        title={`${item.crate_name}::${item.label}`}
                      >
                        <DomainSymbol
                          kind={item.kind}
                          color={kindColor}
                          size={12}
                        />
                        <Show
                          when={svcSplit}
                          fallback={
                            <span class="min-w-0 flex-1 truncate">
                              {middleTruncate(item.label, 27)}
                            </span>
                          }
                        >
                          {(sp) => (
                            <span class="flex min-w-0 flex-1 items-baseline gap-1.5 overflow-hidden">
                              <span class="shrink-0 font-medium text-[var(--vscode-fg-bright)]">
                                {sp().op}
                              </span>
                              <span class="min-w-0 truncate text-[10px] text-[var(--vscode-fg-muted)]">
                                {sp().service}
                              </span>
                            </span>
                          )}
                        </Show>
                        <Show when={dec()}>
                          {(d) => (
                            <span
                              class="shrink-0 text-[10px] font-semibold"
                              style={{ color: d().color }}
                            >
                              {d().letter}
                            </span>
                          )}
                        </Show>
                      </button>
                    );
                  }}
                </For>
              </Show>
            </div>
          </Show>

          {/* 5. Direct search hits for Effects / Services / Entities */}
          <Show when={searchExtraMatches().length > 0}>
            <div class="mt-1 border-t border-[var(--vscode-border)] pt-1">
              <div class="px-3 py-1 font-mono text-[10px] uppercase tracking-wider text-[var(--vscode-fg-muted)]">
                Effects · Services · Entities
              </div>
              <For each={searchExtraMatches()}>
                {(item) => {
                  const active = () => activeNodeId() === item.id;
                  const kindColor =
                    item.kind === "effect"
                      ? "#dcdcaa"
                      : item.kind === "service_op"
                        ? "#569cd6"
                        : "#4ec9b0";
                  const kindTag =
                    item.kind === "effect"
                      ? "eff"
                      : item.kind === "service_op"
                        ? "svc"
                        : "ent";
                  return (
                    <button
                      type="button"
                      onClick={() => openFlow(item.id)}
                      class={`flex w-full items-center gap-1.5 py-[2.5px] pr-2.5 pl-4 text-left font-mono text-[11.5px] transition ${
                        active()
                          ? "bg-[var(--vscode-selection)] text-white"
                          : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                      }`}
                      title={`${item.crate_name}::${item.label}`}
                    >
                      <DomainSymbol
                        kind={item.kind}
                        color={kindColor}
                        size={12}
                      />
                      <span class="min-w-0 flex-1 truncate">{item.label}</span>
                    </button>
                  );
                }}
              </For>
            </div>
          </Show>
        </Show>
      </div>
    </div>
  );
}
