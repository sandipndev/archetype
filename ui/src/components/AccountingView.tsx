import { For, Show, createMemo, createSignal } from "solid-js";
import type { InspectorTarget, UiPayload } from "../types";
import { buildDiffIndex, diffBadgeClass, diffPrefix, lookupLocs } from "../helpers";

interface Props {
  payload: UiPayload;
  initialCrate?: string | null;
  onInspect: (target: InspectorTarget) => void;
}

export function AccountingView(props: Props) {
  const diffIndex = createMemo(() => buildDiffIndex(props.payload.diff));
  const [crateFilter, setCrateFilter] = createSignal(props.initialCrate ?? "all");
  const [query, setQuery] = createSignal("");
  const [onlyChanged, setOnlyChanged] = createSignal(props.payload.mode === "diff");

  const ledgerCrates = createMemo(() =>
    Object.values(props.payload.atlas.crates)
      .filter(
        (c) =>
          Object.keys(c.ledger_templates).length > 0 ||
          Object.keys(c.ledger_purposes).length > 0,
      )
      .map((c) => c.name)
      .sort(),
  );

  const purposes = createMemo(() => {
    const out: { crateName: string; name: string; normal: string; side: string; entity: boolean }[] =
      [];
    for (const [cname, cm] of Object.entries(props.payload.atlas.crates)) {
      if (crateFilter() !== "all" && crateFilter() !== cname) continue;
      for (const p of Object.values(cm.ledger_purposes)) {
        const id = `ledger_purpose:${cname}::${p.name}`;
        if (onlyChanged() && props.payload.mode === "diff" && !diffIndex().nodeStates.has(id)) {
          continue;
        }
        out.push({
          crateName: cname,
          name: p.name,
          normal: p.normal_balance,
          side: p.balance_sheet_side,
          entity: p.entity_account,
        });
      }
    }
    return out;
  });

  const templates = createMemo(() => {
    const q = query().trim().toLowerCase();
    const out: {
      crateName: string;
      code: string;
      kind: string;
      entityType?: string | null;
      debits: { account: string; layer: string; amount?: string | null }[];
      credits: { account: string; layer: string; amount?: string | null }[];
      other: { account: string; direction: string; layer: string; amount?: string | null }[];
    }[] = [];

    for (const [cname, cm] of Object.entries(props.payload.atlas.crates)) {
      if (crateFilter() !== "all" && crateFilter() !== cname) continue;
      for (const lt of Object.values(cm.ledger_templates)) {
        const id = `ledger_template:${cname}::${lt.code}`;
        if (onlyChanged() && props.payload.mode === "diff" && !diffIndex().nodeStates.has(id)) {
          continue;
        }
        if (
          q &&
          !lt.code.toLowerCase().includes(q) &&
          !cname.toLowerCase().includes(q) &&
          !lt.legs.some((l) => l.account.toLowerCase().includes(q))
        ) {
          continue;
        }
        const debits = [];
        const credits = [];
        const other = [];
        for (const leg of lt.legs) {
          if (leg.direction.toLowerCase().includes("debit")) debits.push(leg);
          else if (leg.direction.toLowerCase().includes("credit")) credits.push(leg);
          else other.push(leg);
        }
        out.push({
          crateName: cname,
          code: lt.code,
          kind: lt.kind,
          entityType: lt.entity_type,
          debits,
          credits,
          other,
        });
      }
    }
    return out;
  });

  const layerPill = (layer: string) => {
    if (layer.toLowerCase().includes("pending")) {
      return "bg-[var(--warning-soft)] text-[var(--warning)] border-[var(--warning)]/30";
    }
    if (layer.toLowerCase().includes("encumbrance")) {
      return "bg-[var(--info-soft)] text-[var(--info)] border-[var(--info)]/30";
    }
    return "bg-[var(--success-soft)] text-[var(--success)] border-[var(--success)]/30";
  };

  return (
    <div class="space-y-6">
      {/* Filters */}
      <div class="flex flex-wrap items-center gap-3 rounded-lg border bg-[var(--card)] p-3">
        <select
          value={crateFilter()}
          onChange={(e) => setCrateFilter(e.currentTarget.value)}
          class="rounded-md border bg-[var(--sidebar)] px-2.5 py-1.5 text-xs font-mono outline-none"
        >
          <option value="all">All accounting crates ({ledgerCrates().length})</option>
          <For each={ledgerCrates()}>{(c) => <option value={c}>{c}</option>}</For>
        </select>
        <input
          type="text"
          value={query()}
          onInput={(e) => setQuery(e.currentTarget.value)}
          placeholder="Search template code or account…"
          class="w-64 rounded-md border bg-[var(--sidebar)] px-2.5 py-1.5 text-xs outline-none focus:border-[var(--primary)]"
        />
        <Show when={props.payload.mode === "diff"}>
          <label class="flex items-center gap-2 text-xs text-[var(--muted-foreground)] cursor-pointer">
            <input
              type="checkbox"
              checked={onlyChanged()}
              onChange={(e) => setOnlyChanged(e.currentTarget.checked)}
            />
            Changed only
          </label>
        </Show>
      </div>

      {/* Account Purposes */}
      <Show when={purposes().length > 0}>
        <section class="rounded-lg border bg-[var(--card)] overflow-hidden">
          <div class="border-b bg-[var(--sidebar)] px-4 py-2 text-xs font-semibold uppercase tracking-wider text-[var(--muted-foreground)]">
            Account Purposes ({purposes().length})
          </div>
          <div class="overflow-x-auto">
            <table class="w-full text-left text-xs">
              <thead class="border-b bg-[var(--sidebar)] text-[10px] uppercase text-[var(--muted-foreground)]">
                <tr>
                  <th class="px-3 py-2">Purpose</th>
                  <th class="px-3 py-2">Crate</th>
                  <th class="px-3 py-2">Normal Balance</th>
                  <th class="px-3 py-2">Balance Sheet</th>
                  <th class="px-3 py-2">DW Main Entity Balance</th>
                </tr>
              </thead>
              <tbody class="divide-y font-mono text-[11px]">
                <For each={purposes()}>
                  {(p) => {
                    const id = `ledger_purpose:${p.crateName}::${p.name}`;
                    const st = () => diffIndex().nodeStates.get(id);
                    return (
                      <tr
                        class="cursor-pointer hover:bg-[var(--muted)]/50"
                        onClick={() =>
                          props.onInspect({
                            nodeId: id,
                            title: p.name,
                            subtitle: `${p.crateName} · ${p.normal} · ${p.side}`,
                            badge: "ledger_purpose",
                            diffState: st() ?? null,
                            ...lookupLocs(props.payload, id),
                          })
                        }
                      >
                        <td class="px-3 py-2 font-semibold">{p.name}</td>
                        <td class="px-3 py-2 text-[var(--muted-foreground)]">{p.crateName}</td>
                        <td class="px-3 py-2">{p.normal}</td>
                        <td class="px-3 py-2">
                          <span class="rounded border bg-[var(--sidebar)] px-1.5 py-0.5 text-[10px]">
                            {p.side}
                          </span>
                        </td>
                        <td class="px-3 py-2">
                          <Show when={p.entity} fallback={<span class="text-[var(--muted-foreground)]">—</span>}>
                            <span class="rounded border bg-[var(--info-soft)] px-1.5 py-0.5 text-[10px] text-[var(--info)]">
                              entity_account
                            </span>
                          </Show>
                        </td>
                      </tr>
                    );
                  }}
                </For>
              </tbody>
            </table>
          </div>
        </section>
      </Show>

      {/* T-Account Double-Entry Cards */}
      <section class="space-y-3">
        <div class="text-xs font-semibold uppercase tracking-wider text-[var(--muted-foreground)]">
          Double-Entry T-Accounts ({templates().length})
        </div>
        <div class="grid grid-cols-1 gap-4 xl:grid-cols-2">
          <For each={templates()}>
            {(t) => {
              const id = `ledger_template:${t.crateName}::${t.code}`;
              const st = () => diffIndex().nodeStates.get(id);
              return (
                <div
                  class="cursor-pointer rounded-lg border bg-[var(--card)] overflow-hidden transition hover:border-[var(--primary)]"
                  onClick={() =>
                    props.onInspect({
                      nodeId: id,
                      title: t.code,
                      subtitle: `${t.crateName} · ${t.kind}`,
                      badge: "ledger_template",
                      diffState: st() ?? null,
                      ...lookupLocs(props.payload, id),
                    })
                  }
                >
                  <div class="flex flex-wrap items-center justify-between gap-2 border-b bg-[var(--sidebar)] px-4 py-2.5">
                    <div class="flex items-center gap-2">
                      <Show when={st()}>
                        <span
                          class={`rounded border px-1.5 py-0.5 font-mono text-[10px] font-semibold ${diffBadgeClass(st())}`}
                        >
                          {diffPrefix(st())} {st()}
                        </span>
                      </Show>
                      <span class="font-mono text-sm font-bold">{t.code}</span>
                    </div>
                    <div class="flex items-center gap-1.5 font-mono text-[10px] text-[var(--muted-foreground)]">
                      <span>{t.crateName}</span>
                      <span class="rounded border bg-[var(--card)] px-1.5 py-0.5">{t.kind}</span>
                      <Show when={t.entityType}>
                        <span class="rounded border bg-[var(--card)] px-1.5 py-0.5">
                          {t.entityType}
                        </span>
                      </Show>
                    </div>
                  </div>

                  {/* T-account split */}
                  <div class="grid grid-cols-2 divide-x">
                    <div class="p-3 space-y-1.5">
                      <div class="text-[10px] font-bold uppercase tracking-wider text-[var(--muted-foreground)]">
                        DEBIT (DR)
                      </div>
                      <For each={t.debits}>
                        {(l) => (
                          <div class="flex flex-wrap items-center justify-between gap-1 rounded border bg-[var(--sidebar)] px-2 py-1 font-mono text-[11px]">
                            <span class="font-semibold">{l.account}</span>
                            <span class={`rounded border px-1.5 py-0.5 text-[10px] ${layerPill(l.layer)}`}>
                              {l.layer}
                            </span>
                            <Show when={l.amount}>
                              <span class="w-full text-[10px] text-[var(--muted-foreground)]">
                                amt: {l.amount}
                              </span>
                            </Show>
                          </div>
                        )}
                      </For>
                      <Show when={t.debits.length === 0}>
                        <div class="text-[11px] text-[var(--muted-foreground)]">—</div>
                      </Show>
                    </div>
                    <div class="p-3 space-y-1.5">
                      <div class="text-[10px] font-bold uppercase tracking-wider text-[var(--muted-foreground)]">
                        CREDIT (CR)
                      </div>
                      <For each={t.credits}>
                        {(l) => (
                          <div class="flex flex-wrap items-center justify-between gap-1 rounded border bg-[var(--sidebar)] px-2 py-1 font-mono text-[11px]">
                            <span class="font-semibold">{l.account}</span>
                            <span class={`rounded border px-1.5 py-0.5 text-[10px] ${layerPill(l.layer)}`}>
                              {l.layer}
                            </span>
                            <Show when={l.amount}>
                              <span class="w-full text-[10px] text-[var(--muted-foreground)]">
                                amt: {l.amount}
                              </span>
                            </Show>
                          </div>
                        )}
                      </For>
                      <Show when={t.credits.length === 0}>
                        <div class="text-[11px] text-[var(--muted-foreground)]">—</div>
                      </Show>
                    </div>
                  </div>

                  <Show when={t.other.length > 0}>
                    <div class="border-t bg-[var(--sidebar)]/50 px-3 py-2 font-mono text-[11px] space-y-1">
                      <For each={t.other}>
                        {(l) => (
                          <div>
                            {l.direction} · {l.account} [{l.layer}]
                          </div>
                        )}
                      </For>
                    </div>
                  </Show>
                </div>
              );
            }}
          </For>
        </div>
      </section>
    </div>
  );
}
