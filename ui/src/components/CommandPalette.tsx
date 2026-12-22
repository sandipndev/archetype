import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import { Search, X } from "lucide-solid";
import type { UiPayload } from "../types";

export interface SearchHit {
  kind: string;
  label: string;
  sub: string;
  tab: "overview" | "entities" | "accounting" | "flows" | "boundaries";
  crateName?: string;
  entityName?: string;
  nodeId: string;
}

interface Props {
  open: boolean;
  payload: UiPayload;
  onClose: () => void;
  onPick: (hit: SearchHit) => void;
}

export function CommandPalette(props: Props) {
  const [query, setQuery] = createSignal("");
  let inputEl: HTMLInputElement | undefined;

  createEffect(() => {
    if (props.open) {
      setQuery("");
      setTimeout(() => inputEl?.focus(), 10);
    }
  });

  const index = createMemo<SearchHit[]>(() => {
    const hits: SearchHit[] = [];
    for (const [cname, cm] of Object.entries(props.payload.atlas.crates)) {
      for (const ename of Object.keys(cm.entities)) {
        hits.push({
          kind: "entity",
          label: ename,
          sub: cname,
          tab: "entities",
          crateName: cname,
          entityName: ename,
          nodeId: `entity:${cname}::${ename}`,
        });
      }
      for (const [code, lt] of Object.entries(cm.ledger_templates)) {
        hits.push({
          kind: "ledger",
          label: code,
          sub: `${cname} · ${lt.legs.length} legs`,
          tab: "accounting",
          crateName: cname,
          nodeId: `ledger_template:${cname}::${code}`,
        });
      }
      for (const [sname, eff] of Object.entries(cm.effects)) {
        hits.push({
          kind: "effect",
          label: eff.name,
          sub: `${cname} · ${sname}`,
          tab: "boundaries",
          crateName: cname,
          nodeId: `effect:${cname}::${sname}`,
        });
      }
      for (const [rname, r] of Object.entries(cm.rejections)) {
        const codes = r.codes.map((c) => c.code).join(", ");
        hits.push({
          kind: "rejection",
          label: codes || rname,
          sub: `${cname} · ${rname}`,
          tab: "boundaries",
          crateName: cname,
          nodeId: `rejection:${cname}::${rname}`,
        });
      }
      for (const [tname, tr] of Object.entries(cm.triggers)) {
        hits.push({
          kind: "trigger",
          label: tr.subscriber,
          sub: `${cname} · ${tname}`,
          tab: "flows",
          crateName: cname,
          nodeId: `trigger:${cname}::${tname}`,
        });
      }
    }
    for (const r of props.payload.atlas.routes) {
      hits.push({
        kind: "route",
        label: `${r.op_kind} ${r.op_name}`,
        sub: r.server_crate,
        tab: "boundaries",
        crateName: r.server_crate,
        nodeId: `route:${r.server_crate}::${r.op_kind}::${r.op_name}`,
      });
    }
    return hits;
  });

  const filtered = createMemo(() => {
    const q = query().trim().toLowerCase();
    if (!q) return index().slice(0, 30);
    return index()
      .filter((h) => h.label.toLowerCase().includes(q) || h.sub.toLowerCase().includes(q))
      .slice(0, 40);
  });

  return (
    <Show when={props.open}>
      <div
        class="fixed inset-0 z-50 flex items-start justify-center bg-black/45 pt-20 px-4"
        onClick={props.onClose}
      >
        <div
          class="w-full max-w-xl rounded-xl border bg-[var(--card)] shadow-2xl overflow-hidden"
          onClick={(e) => e.stopPropagation()}
        >
          <div class="flex items-center gap-2 border-b px-3 py-2.5">
            <Search class="h-4 w-4 text-[var(--muted-foreground)]" />
            <input
              ref={inputEl}
              type="text"
              value={query()}
              onInput={(e) => setQuery(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") props.onClose();
                if (e.key === "Enter" && filtered().length > 0) {
                  props.onPick(filtered()[0]);
                  props.onClose();
                }
              }}
              placeholder="Jump to entity, rejection code, ledger template, effect, trigger, route…"
              class="w-full bg-transparent text-sm outline-none placeholder:text-[var(--muted-foreground)]"
            />
            <button type="button" class="rounded p-1 hover:bg-[var(--muted)]" onClick={props.onClose}>
              <X class="h-4 w-4" />
            </button>
          </div>
          <div class="max-h-96 overflow-y-auto divide-y">
            <For each={filtered()}>
              {(hit) => (
                <button
                  type="button"
                  class="flex w-full items-center justify-between gap-3 px-3.5 py-2 text-left hover:bg-[var(--muted)]"
                  onClick={() => {
                    props.onPick(hit);
                    props.onClose();
                  }}
                >
                  <div class="min-w-0">
                    <div class="truncate text-sm font-medium">{hit.label}</div>
                    <div class="truncate text-xs text-[var(--muted-foreground)]">{hit.sub}</div>
                  </div>
                  <span class="shrink-0 rounded border bg-[var(--sidebar)] px-1.5 py-0.5 text-[10px] font-mono uppercase text-[var(--muted-foreground)]">
                    {hit.kind}
                  </span>
                </button>
              )}
            </For>
            <Show when={filtered().length === 0}>
              <div class="p-6 text-center text-xs text-[var(--muted-foreground)]">
                No matches for "{query()}"
              </div>
            </Show>
          </div>
        </div>
      </div>
    </Show>
  );
}
