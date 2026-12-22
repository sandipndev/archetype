import { For, Show, createMemo, createSignal } from "solid-js";
import type { InspectorTarget, UiPayload } from "../types";
import { buildDiffIndex, diffBadgeClass, diffPrefix, formatVis, lookupLocs } from "../helpers";

interface Props {
  payload: UiPayload;
  initialCrate?: string | null;
  onInspect: (target: InspectorTarget) => void;
}

export function BoundariesView(props: Props) {
  const diffIndex = createMemo(() => buildDiffIndex(props.payload.diff));
  const [subTab, setSubTab] = createSignal<
    "effects" | "rejections" | "policies" | "routes" | "hatches"
  >("effects");
  const [query, setQuery] = createSignal(props.initialCrate ?? "");

  const effects = createMemo(() => {
    const q = query().trim().toLowerCase();
    const out = [];
    for (const [cname, cm] of Object.entries(props.payload.atlas.crates)) {
      for (const eff of Object.values(cm.effects)) {
        if (
          q &&
          !eff.name.toLowerCase().includes(q) &&
          !eff.struct_name.toLowerCase().includes(q) &&
          !cname.toLowerCase().includes(q)
        ) {
          continue;
        }
        out.push({ crateName: cname, eff, id: `effect:${cname}::${eff.struct_name}` });
      }
    }
    return out;
  });

  const rejections = createMemo(() => {
    const q = query().trim().toLowerCase();
    const out = [];
    for (const [cname, cm] of Object.entries(props.payload.atlas.crates)) {
      for (const r of Object.values(cm.rejections)) {
        const codes = r.codes.map((c) => c.code).join(", ");
        if (
          q &&
          !r.name.toLowerCase().includes(q) &&
          !codes.toLowerCase().includes(q) &&
          !cname.toLowerCase().includes(q)
        ) {
          continue;
        }
        out.push({ crateName: cname, r, codes, id: `rejection:${cname}::${r.name}` });
      }
    }
    return out;
  });

  const policies = createMemo(() => {
    const out = [];
    for (const [cname, cm] of Object.entries(props.payload.atlas.crates)) {
      for (const pol of Object.values(cm.policies)) {
        out.push({ crateName: cname, pol, id: `policy:${cname}::${pol.process_type}` });
      }
    }
    return out;
  });

  const hatches = createMemo(() => {
    const out = [];
    for (const [cname, cm] of Object.entries(props.payload.atlas.crates)) {
      for (const h of cm.escape_hatches) {
        out.push({ crateName: cname, h });
      }
    }
    return out;
  });

  const routes = createMemo(() => {
    const q = query().trim().toLowerCase();
    return props.payload.atlas.routes.filter(
      (r) =>
        !q ||
        r.op_name.toLowerCase().includes(q) ||
        r.server_crate.toLowerCase().includes(q) ||
        r.target_calls.some((t) => t.toLowerCase().includes(q)),
    );
  });

  return (
    <div class="space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-3 rounded-lg border bg-[var(--card)] p-3">
        <div class="flex flex-wrap items-center gap-1 rounded-md border bg-[var(--sidebar)] p-1">
          {(
            [
              ["effects", `Effects & Jobs (${effects().length})`],
              ["rejections", `Rejections (${rejections().length})`],
              ["policies", `Decision Policies (${policies().length})`],
              ["routes", `Ingress Routes (${routes().length})`],
              ["hatches", `Escape Hatches (${hatches().length})`],
            ] as const
          ).map(([k, label]) => (
            <button
              type="button"
              class={`rounded px-2.5 py-1 text-xs font-medium ${
                subTab() === k
                  ? "bg-[var(--primary)] text-[var(--primary-foreground)]"
                  : "hover:bg-[var(--muted)]"
              }`}
              onClick={() => setSubTab(k)}
            >
              {label}
            </button>
          ))}
        </div>
        <input
          type="text"
          value={query()}
          onInput={(e) => setQuery(e.currentTarget.value)}
          placeholder="Filter…"
          class="w-56 rounded-md border bg-[var(--sidebar)] px-2.5 py-1.5 text-xs outline-none focus:border-[var(--primary)]"
        />
      </div>

      <Show when={subTab() === "effects"}>
        <div class="rounded-lg border bg-[var(--card)] overflow-x-auto">
          <table class="w-full text-left text-xs">
            <thead class="border-b bg-[var(--sidebar)] text-[10px] uppercase text-[var(--muted-foreground)]">
              <tr>
                <th class="px-3 py-2">Effect Name</th>
                <th class="px-3 py-2">Crate</th>
                <th class="px-3 py-2">Host(s)</th>
                <th class="px-3 py-2">Capabilities</th>
                <th class="px-3 py-2">Error</th>
              </tr>
            </thead>
            <tbody class="divide-y font-mono text-[11px]">
              <For each={effects()}>
                {({ crateName, eff, id }) => {
                  const st = () => diffIndex().nodeStates.get(id);
                  return (
                    <tr
                      class="cursor-pointer hover:bg-[var(--muted)]/50"
                      onClick={() =>
                        props.onInspect({
                          nodeId: id,
                          title: eff.name,
                          subtitle: `${crateName} · ${eff.struct_name}`,
                          badge: eff.hosts.join("+") || "effect",
                          diffState: st() ?? null,
                          details: [
                            `caps: ${eff.io_cap}, ${eff.pause_cap}, ${eff.authority_cap}`,
                            `phases: ${eff.phases.join(" -> ") || "-"}`,
                            ...(eff.called_services.length
                              ? [`calls: ${eff.called_services.join(", ")}`]
                              : []),
                            ...(eff.spawned_effects.length
                              ? [`spawns: ${eff.spawned_effects.join(", ")}`]
                              : []),
                          ],
                          ...lookupLocs(props.payload, id),
                        })
                      }
                    >
                      <td class="px-3 py-2 font-semibold">
                        <Show when={st()}>
                          <span
                            class={`mr-1.5 rounded border px-1 py-0.5 text-[10px] ${diffBadgeClass(st())}`}
                          >
                            {diffPrefix(st())}
                          </span>
                        </Show>
                        {eff.name}
                      </td>
                      <td class="px-3 py-2 text-[var(--muted-foreground)]">{crateName}</td>
                      <td class="px-3 py-2">
                        {eff.hosts.length > 0 ? eff.hosts.join(" + ") : "—"}
                      </td>
                      <td class="px-3 py-2">
                        <span
                          class={`rounded border px-1.5 py-0.5 text-[10px] ${
                            eff.io_cap === "WithIo"
                              ? "bg-[var(--warning-soft)] text-[var(--warning)]"
                              : "bg-[var(--sidebar)]"
                          }`}
                        >
                          {eff.io_cap}
                        </span>{" "}
                        <span class="rounded border bg-[var(--sidebar)] px-1.5 py-0.5 text-[10px]">
                          {eff.pause_cap}
                        </span>
                      </td>
                      <td class="px-3 py-2 text-[var(--muted-foreground)]">{eff.error_type}</td>
                    </tr>
                  );
                }}
              </For>
            </tbody>
          </table>
        </div>
      </Show>

      <Show when={subTab() === "rejections"}>
        <div class="rounded-lg border bg-[var(--card)] overflow-x-auto">
          <table class="w-full text-left text-xs">
            <thead class="border-b bg-[var(--sidebar)] text-[10px] uppercase text-[var(--muted-foreground)]">
              <tr>
                <th class="px-3 py-2">Type</th>
                <th class="px-3 py-2">Crate</th>
                <th class="px-3 py-2">Codes</th>
                <th class="px-3 py-2">Composes / Delegates / Lifts</th>
              </tr>
            </thead>
            <tbody class="divide-y font-mono text-[11px]">
              <For each={rejections().slice(0, 250)}>
                {({ crateName, r, codes, id }) => (
                  <tr
                    class="cursor-pointer hover:bg-[var(--muted)]/50"
                    onClick={() =>
                      props.onInspect({
                        nodeId: id,
                        title: r.name,
                        subtitle: `${crateName} · ${formatVis(r.vis)}`,
                        badge: "rejection",
                        diffState: diffIndex().nodeStates.get(id) ?? null,
                        details: r.codes.map(
                          (c) => `${c.code}${c.description ? ` — ${c.description}` : ""}`,
                        ),
                        ...lookupLocs(props.payload, id),
                      })
                    }
                  >
                    <td class="px-3 py-2 font-semibold">{r.name}</td>
                    <td class="px-3 py-2 text-[var(--muted-foreground)]">{crateName}</td>
                    <td class="px-3 py-2 text-[var(--destructive)]">{codes || "—"}</td>
                    <td class="px-3 py-2 text-[var(--muted-foreground)]">
                      {[
                        r.composes.length ? `compose(${r.composes.join(",")})` : "",
                        r.delegates.length ? `delegate(${r.delegates.join(",")})` : "",
                        r.lifts.length
                          ? `lift(${r.lifts.map((l) => `${l.source}${l.unhandled_fatal ? "!" : ""}`).join(",")})`
                          : "",
                      ]
                        .filter(Boolean)
                        .join(" · ") || "leaf"}
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </Show>

      <Show when={subTab() === "policies"}>
        <div class="grid grid-cols-1 gap-4 md:grid-cols-2">
          <For each={policies()}>
            {({ crateName, pol, id }) => (
              <div
                class="cursor-pointer rounded-lg border bg-[var(--card)] p-4 space-y-2 hover:border-[var(--primary)]"
                onClick={() =>
                  props.onInspect({
                    nodeId: id,
                    title: pol.process_type,
                    subtitle: crateName,
                    badge: "decision_policy",
                    diffState: diffIndex().nodeStates.get(id) ?? null,
                    ...lookupLocs(props.payload, id),
                  })
                }
              >
                <div class="flex items-center justify-between">
                  <span class="font-mono text-sm font-bold">{pol.process_type}</span>
                  <span class="rounded border bg-[var(--sidebar)] px-1.5 py-0.5 font-mono text-[10px]">
                    {crateName} · cases={String(pol.opens_case)}
                  </span>
                </div>
                <Show when={pol.precedence.length > 0}>
                  <div class="font-mono text-xs text-[var(--primary)]">
                    {pol.precedence.join(" > ")}
                  </div>
                </Show>
                <Show when={pol.variables.length > 0}>
                  <div class="font-mono text-[11px] text-[var(--muted-foreground)]">
                    vars: {pol.variables.join(", ")}
                  </div>
                </Show>
                <Show when={pol.reason_rules.length > 0}>
                  <div class="font-mono text-[11px]">reasons: {pol.reason_rules.join(", ")}</div>
                </Show>
              </div>
            )}
          </For>
        </div>
      </Show>

      <Show when={subTab() === "routes"}>
        <div class="rounded-lg border bg-[var(--card)] overflow-x-auto">
          <table class="w-full text-left text-xs">
            <thead class="border-b bg-[var(--sidebar)] text-[10px] uppercase text-[var(--muted-foreground)]">
              <tr>
                <th class="px-3 py-2">Server</th>
                <th class="px-3 py-2">Kind</th>
                <th class="px-3 py-2">Operation</th>
                <th class="px-3 py-2">Target Calls</th>
              </tr>
            </thead>
            <tbody class="divide-y font-mono text-[11px]">
              <For each={routes().slice(0, 250)}>
                {(r) => {
                  const id = `route:${r.server_crate}::${r.op_kind}::${r.op_name}`;
                  return (
                    <tr
                      class="cursor-pointer hover:bg-[var(--muted)]/50"
                      onClick={() =>
                        props.onInspect({
                          nodeId: id,
                          title: `${r.op_kind} ${r.op_name}`,
                          subtitle: r.server_crate,
                          badge: "route",
                          diffState: diffIndex().nodeStates.get(id) ?? null,
                          details: r.target_calls,
                          ...lookupLocs(props.payload, id),
                        })
                      }
                    >
                      <td class="px-3 py-2 text-[var(--muted-foreground)]">{r.server_crate}</td>
                      <td class="px-3 py-2">{r.op_kind}</td>
                      <td class="px-3 py-2 font-semibold">{r.op_name}</td>
                      <td class="px-3 py-2 text-[var(--muted-foreground)]">
                        {r.target_calls.join(", ") || "—"}
                      </td>
                    </tr>
                  );
                }}
              </For>
            </tbody>
          </table>
        </div>
      </Show>

      <Show when={subTab() === "hatches"}>
        <div class="rounded-lg border bg-[var(--card)] overflow-x-auto">
          <table class="w-full text-left text-xs">
            <thead class="border-b bg-[var(--sidebar)] text-[10px] uppercase text-[var(--muted-foreground)]">
              <tr>
                <th class="px-3 py-2">Kind</th>
                <th class="px-3 py-2">Crate</th>
                <th class="px-3 py-2">File</th>
                <th class="px-3 py-2">Detail</th>
              </tr>
            </thead>
            <tbody class="divide-y font-mono text-[11px]">
              <For each={hatches()}>
                {({ crateName, h }) => (
                  <tr>
                    <td class="px-3 py-2">
                      <span class="rounded border bg-[var(--warning-soft)] px-1.5 py-0.5 text-[10px] text-[var(--warning)]">
                        {h.kind}
                      </span>
                    </td>
                    <td class="px-3 py-2">{crateName}</td>
                    <td class="px-3 py-2 text-[var(--muted-foreground)]">{h.symbol}</td>
                    <td class="px-3 py-2">{h.detail}</td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </Show>
    </div>
  );
}
