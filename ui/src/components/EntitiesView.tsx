import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import { Boxes, ChevronDown, ChevronRight, ShieldCheck } from "lucide-solid";
import type { EntityMethodModel, EventVariantModel, InspectorTarget, UiPayload } from "../types";
import {
  buildDiffIndex,
  diffAccentBarClass,
  diffBadgeClass,
  diffPrefix,
  formatVis,
  lookupLocs,
  tidyRustExpr,
  type DiffState,
} from "../helpers";
import { DiffDetails } from "./DiffDetails";

interface Props {
  payload: UiPayload;
  initialCrate?: string | null;
  initialEntity?: string | null;
  onInspect: (target: InspectorTarget) => void;
}

export function EntitiesView(props: Props) {
  const diffIndex = createMemo(() => buildDiffIndex(props.payload.diff));
  const [filter, setFilter] = createSignal("");
  const [onlyChanged, setOnlyChanged] = createSignal(props.payload.mode === "diff");
  const [showUnchangedMethods, setShowUnchangedMethods] = createSignal(
    props.payload.mode !== "diff",
  );
  const [showFields, setShowFields] = createSignal(props.payload.mode !== "diff");

  const entityEntries = createMemo(() => {
    const out: { crateName: string; entityName: string; nodeId: string; changeCount: number }[] = [];
    const seen = new Set<string>();
    const addAtlas = (atlas?: UiPayload["atlas"] | null) => {
      if (!atlas) return;
      for (const [cname, cm] of Object.entries(atlas.crates)) {
        for (const [ename, ent] of Object.entries(cm.entities)) {
          const key = `${cname}::${ename}`;
          if (seen.has(key)) continue;
          seen.add(key);
          const nodeId = `entity:${cname}::${ename}`;
          const baseEnt = props.payload.base_atlas?.crates[cname]?.entities[ename];
          const methodNames = (
            a: Record<string, EntityMethodModel> | undefined,
            b: Record<string, EntityMethodModel> | undefined,
          ) => new Set([...Object.keys(a ?? {}), ...Object.keys(b ?? {})]);

          const childIds = [
            ...[...methodNames(ent.commands, baseEnt?.commands)].map(
              (m) => `cmd:${cname}::${ename}::${m}`,
            ),
            ...[...methodNames(ent.factories, baseEnt?.factories)].map(
              (m) => `factory:${cname}::${ename}::${m}`,
            ),
            ...[...methodNames(ent.guards, baseEnt?.guards)].map(
              (m) => `guard:${cname}::${ename}::${m}`,
            ),
            ...[...methodNames(ent.queries, baseEnt?.queries)].map(
              (m) => `query:${cname}::${ename}::${m}`,
            ),
            ...(ent.event_enum ? [`event_enum:${cname}::${ent.event_enum}`] : []),
          ];
          const changeCount =
            (diffIndex().nodeStates.has(nodeId) ? 1 : 0) +
            childIds.filter((id) => diffIndex().nodeStates.has(id)).length;
          out.push({ crateName: cname, entityName: ename, nodeId, changeCount });
        }
      }
    };
    addAtlas(props.payload.atlas);
    addAtlas(props.payload.base_atlas);
    return out.sort((a, b) => b.changeCount - a.changeCount || a.entityName.localeCompare(b.entityName));
  });

  const filteredEntries = createMemo(() => {
    const q = filter().trim().toLowerCase();
    return entityEntries().filter((e) => {
      if (onlyChanged() && props.payload.mode === "diff" && e.changeCount === 0) return false;
      if (!q) return true;
      return e.entityName.toLowerCase().includes(q) || e.crateName.toLowerCase().includes(q);
    });
  });

  const [selectedKey, setSelectedKey] = createSignal<string | null>(null);

  createEffect(() => {
    if (props.initialCrate && props.initialEntity) {
      setSelectedKey(`${props.initialCrate}::${props.initialEntity}`);
      return;
    }
    if (props.initialCrate) {
      const first = entityEntries().find((e) => e.crateName === props.initialCrate);
      if (first) {
        setSelectedKey(`${first.crateName}::${first.entityName}`);
        return;
      }
    }
    if (!selectedKey() && filteredEntries().length > 0) {
      const f = filteredEntries()[0];
      setSelectedKey(`${f.crateName}::${f.entityName}`);
    }
  });

  const selected = createMemo(() => {
    const k = selectedKey();
    if (!k) return null;
    const [crateName, entityName] = k.split("::");
    const cm = props.payload.atlas.crates[crateName] ?? props.payload.base_atlas?.crates[crateName];
    const baseCm = props.payload.base_atlas?.crates[crateName];
    const entity = cm?.entities[entityName] ?? baseCm?.entities[entityName];
    const baseEntity = baseCm?.entities[entityName] ?? null;
    if (!cm || !entity) return null;
    const eventEnum = entity.event_enum ? cm.events[entity.event_enum] : undefined;
    const baseEventEnum = entity.event_enum ? baseCm?.events[entity.event_enum] : undefined;
    const repo = Object.values(cm.repos).find((r) => r.entity === entityName);
    const publisher = Object.values(cm.publishers).find((p) =>
      p.mappings.some((m) => entity.event_enum && m.source_event.startsWith(`${entity.event_enum}::`)),
    );
    return { crateName, cm, entity, baseEntity, eventEnum, baseEventEnum, repo, publisher };
  });

  const openMethodInspector = (
    crateName: string,
    entityName: string,
    kind: string,
    m: EntityMethodModel,
    stateOverride?: DiffState | null,
  ) => {
    const nodeId = `${kind}:${crateName}::${entityName}::${m.name}`;
    const locs = lookupLocs(props.payload, nodeId);
    const diffItems = diffIndex().itemsByNode.get(nodeId) ?? [];
    props.onInspect({
      nodeId,
      title: `${kind} ${entityName}::${m.name}`,
      subtitle: `${formatVis(m.vis)} -> ${m.return_type}`,
      badge: crateName,
      diffState: stateOverride ?? diffIndex().nodeStates.get(nodeId) ?? null,
      details: diffItems.flatMap((i) => i.details),
      ...locs,
    });
  };

  const renderMethodSection = (
    crateName: string,
    entityName: string,
    title: string,
    kind: string,
    headMethods: Record<string, EntityMethodModel>,
    baseMethods?: Record<string, EntityMethodModel>,
  ) => {
    const names = new Set([...Object.keys(headMethods), ...Object.keys(baseMethods ?? {})]);
    const rows = [...names].map((name) => {
      const hm = headMethods[name];
      const bm = baseMethods?.[name];
      const nodeId = `${kind}:${crateName}::${entityName}::${name}`;
      let st: DiffState | null = diffIndex().nodeStates.get(nodeId) ?? null;
      if (!st && props.payload.mode === "diff") {
        if (hm && !bm) st = "added";
        else if (!hm && bm) st = "removed";
      }
      const diffItems = diffIndex().itemsByNode.get(nodeId) ?? [];
      return {
        name,
        method: hm ?? bm!,
        state: st,
        diffDetails: diffItems.flatMap((i) => i.details),
        nodeId,
      };
    });

    const rank = (s: DiffState | null) =>
      s === "modified" ? 0 : s === "removed" ? 1 : s === "added" ? 2 : 3;
    rows.sort((a, b) => rank(a.state) - rank(b.state) || a.name.localeCompare(b.name));

    const changedRows = rows.filter((r) => r.state !== null);
    const unchangedRows = rows.filter((r) => r.state === null);
    const visibleRows = () =>
      props.payload.mode === "diff" && !showUnchangedMethods() ? changedRows : rows;

    return (
      <Show when={rows.length > 0 && (visibleRows().length > 0 || props.payload.mode !== "diff")}>
        <section class="rounded-xl border bg-[var(--card)] overflow-hidden shadow-2xs">
          <div class="flex items-center justify-between border-b bg-[var(--sidebar)] px-4 py-2 text-xs font-semibold uppercase tracking-wider text-[var(--muted-foreground)]">
            <span>
              {title} ({rows.length}
              <Show when={props.payload.mode === "diff" && changedRows.length > 0}>
                {" · "}
                <span class="text-[var(--primary)]">{changedRows.length} changed</span>
              </Show>
              )
            </span>
          </div>
          <div class="divide-y">
            <For each={visibleRows()}>
              {(row) => {
                const m = row.method;
                const st = row.state;
                return (
                  <div
                    class={`cursor-pointer px-4 py-3 hover:bg-[var(--muted)]/40 space-y-2 ${diffAccentBarClass(st)} ${
                      st === "removed" ? "bg-[var(--destructive-soft)]/35" : ""
                    }`}
                    onClick={() => openMethodInspector(crateName, entityName, kind, m, st)}
                  >
                    <div class="flex flex-wrap items-center justify-between gap-2">
                      <div class="flex flex-wrap items-center gap-2">
                        <Show when={st}>
                          <span
                            class={`rounded border px-1.5 py-0.5 font-mono text-[10px] font-semibold uppercase ${diffBadgeClass(st)}`}
                          >
                            {diffPrefix(st)} {st}
                          </span>
                        </Show>
                        <span class="rounded bg-[var(--muted)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--muted-foreground)]">
                          {formatVis(m.vis)}
                        </span>
                        <span
                          class={`font-mono text-sm font-semibold ${
                            st === "removed"
                              ? "text-[var(--destructive)] line-through decoration-[var(--destructive)]/60"
                              : ""
                          }`}
                        >
                          {m.name}
                        </span>
                        <span class="font-mono text-xs text-[var(--muted-foreground)]">
                          ({m.params.map((p) => p.name).join(", ")})
                        </span>
                      </div>
                      <span class="font-mono text-xs text-[var(--primary)] break-all">
                        → {m.return_type}
                      </span>
                    </div>

                    <Show when={st === "modified" && row.diffDetails.length > 0}>
                      <DiffDetails details={row.diffDetails} compact />
                    </Show>

                    <Show when={st !== "modified" && m.idempotent_if.length > 0}>
                      <div class="space-y-1 text-xs">
                        <For each={m.idempotent_if}>
                          {(idem) => (
                            <div class="flex items-start gap-2 rounded border bg-[var(--sidebar)] px-2.5 py-1 font-mono text-[11px]">
                              <span class="shrink-0 font-semibold text-[var(--info)]">
                                idempotent_if
                              </span>
                              <span class="break-words">{tidyRustExpr(idem)}</span>
                            </div>
                          )}
                        </For>
                      </div>
                    </Show>

                    <Show when={m.guards.length > 0}>
                      <div class="overflow-x-auto rounded border">
                        <table class="w-full text-left text-xs">
                          <thead class="bg-[var(--sidebar)] text-[10px] uppercase text-[var(--muted-foreground)]">
                            <tr>
                              <th class="px-2.5 py-1.5">Reject With</th>
                              <th class="px-2.5 py-1.5">When Condition</th>
                            </tr>
                          </thead>
                          <tbody class="divide-y font-mono text-[11px]">
                            <For each={m.guards}>
                              {(g) => (
                                <tr>
                                  <td class="px-2.5 py-1.5 font-semibold text-[var(--destructive)] whitespace-nowrap">
                                    {g.rejection}
                                  </td>
                                  <td class="px-2.5 py-1.5 text-[var(--foreground)] break-words">
                                    {tidyRustExpr(g.condition)}
                                  </td>
                                </tr>
                              )}
                            </For>
                          </tbody>
                        </table>
                      </div>
                    </Show>

                    <Show when={m.emitted_events.length > 0 || m.mutated_fields.length > 0}>
                      <div class="flex flex-wrap items-center gap-2 text-[11px] font-mono">
                        <For each={m.emitted_events}>
                          {(ev) => (
                            <span class="rounded border border-[var(--primary)]/30 bg-[var(--info-soft)] px-2 py-0.5 text-[var(--info)]">
                              emit {ev.variant}
                              {ev.condition ? ` [when ${tidyRustExpr(ev.condition)}]` : ""}
                            </span>
                          )}
                        </For>
                        <Show when={m.mutated_fields.length > 0}>
                          <span class="text-[var(--muted-foreground)]">
                            mut: {m.mutated_fields.join(", ")}
                          </span>
                        </Show>
                      </div>
                    </Show>

                    <Show when={m.contracts.length > 0}>
                      <div class="space-y-1">
                        <For each={m.contracts}>
                          {(c) => (
                            <div class="flex items-center gap-1.5 font-mono text-[11px] text-[var(--success)]">
                              <ShieldCheck class="h-3.5 w-3.5" />
                              creusot {c.kind}: {c.expr}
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
          <Show when={props.payload.mode === "diff" && !showUnchangedMethods() && unchangedRows.length > 0}>
            <button
              type="button"
              class="w-full border-t bg-[var(--sidebar)]/70 px-4 py-2 text-center text-xs font-medium text-[var(--muted-foreground)] hover:bg-[var(--muted)] hover:text-[var(--foreground)]"
              onClick={() => setShowUnchangedMethods(true)}
            >
              + Show {unchangedRows.length} unchanged {title.toLowerCase()}
            </button>
          </Show>
        </section>
      </Show>
    );
  };

  return (
    <div class="grid grid-cols-1 gap-4 lg:grid-cols-12">
      {/* Left sidebar */}
      <aside class="lg:col-span-3 rounded-xl border bg-[var(--card)] flex flex-col max-h-[calc(100vh-8rem)]">
        <div class="border-b p-3 space-y-2">
          <input
            type="text"
            value={filter()}
            onInput={(e) => setFilter(e.currentTarget.value)}
            placeholder="Filter entities or crates…"
            class="w-full rounded-md border bg-[var(--sidebar)] px-2.5 py-1.5 text-xs outline-none focus:border-[var(--primary)]"
          />
          <Show when={props.payload.mode === "diff"}>
            <div class="space-y-1.5">
              <label class="flex items-center gap-2 text-xs text-[var(--muted-foreground)] cursor-pointer">
                <input
                  type="checkbox"
                  checked={onlyChanged()}
                  onChange={(e) => setOnlyChanged(e.currentTarget.checked)}
                />
                Changed entities only
              </label>
              <label class="flex items-center gap-2 text-xs text-[var(--muted-foreground)] cursor-pointer">
                <input
                  type="checkbox"
                  checked={!showUnchangedMethods()}
                  onChange={(e) => setShowUnchangedMethods(!e.currentTarget.checked)}
                />
                Changed methods only
              </label>
            </div>
          </Show>
        </div>
        <div class="flex-1 overflow-y-auto divide-y">
          <For each={filteredEntries()}>
            {(e) => {
              const key = `${e.crateName}::${e.entityName}`;
              return (
                <button
                  type="button"
                  class={`flex w-full items-center justify-between gap-2 px-3 py-2.5 text-left text-xs hover:bg-[var(--muted)]/60 ${
                    selectedKey() === key
                      ? "bg-[var(--primary)]/10 text-[var(--primary)] font-semibold"
                      : ""
                  }`}
                  onClick={() => setSelectedKey(key)}
                >
                  <div class="min-w-0">
                    <div class="truncate font-mono">{e.entityName}</div>
                    <div class="truncate text-[10px] text-[var(--muted-foreground)]">
                      {e.crateName}
                    </div>
                  </div>
                  <Show when={e.changeCount > 0}>
                    <span class="rounded-full border border-[var(--primary)]/30 bg-[var(--primary)]/10 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-[var(--primary)]">
                      {e.changeCount}
                    </span>
                  </Show>
                </button>
              );
            }}
          </For>
        </div>
      </aside>

      {/* Main entity detail */}
      <div class="lg:col-span-9 space-y-4">
        <Show
          when={selected()}
          fallback={
            <div class="flex h-64 items-center justify-center rounded-xl border bg-[var(--card)] text-sm text-[var(--muted-foreground)]">
              Select an entity to inspect its state machine and invariants.
            </div>
          }
        >
          {(s) => {
            const entId = `entity:${s().crateName}::${s().entity.name}`;
            const entState = () => diffIndex().nodeStates.get(entId);

            // Merge head + removed base event variants
            const mergedVariants = createMemo(() => {
              const hv = s().eventEnum?.variants ?? [];
              const bv = s().baseEventEnum?.variants ?? [];
              const headNames = new Set(hv.map((v) => v.name));
              const baseNames = new Set(bv.map((v) => v.name));
              const out: { v: EventVariantModel; state: DiffState | null }[] = [];
              for (const v of hv) {
                const st: DiffState | null =
                  props.payload.mode === "diff" && s().baseEventEnum && !baseNames.has(v.name)
                    ? "added"
                    : null;
                out.push({ v, state: st });
              }
              if (props.payload.mode === "diff") {
                for (const v of bv) {
                  if (!headNames.has(v.name)) {
                    out.push({ v, state: "removed" });
                  }
                }
              }
              return out;
            });

            // Merge head + removed base queries
            const mergedQueries = createMemo(() => {
              const hq = s().entity.queries;
              const bq = s().baseEntity?.queries ?? {};
              const names = new Set([...Object.keys(hq), ...Object.keys(bq)]);
              const list = [...names].map((name) => {
                const q = hq[name] ?? bq[name];
                const nodeId = `query:${s().crateName}::${s().entity.name}::${name}`;
                let st: DiffState | null = diffIndex().nodeStates.get(nodeId) ?? null;
                if (!st && props.payload.mode === "diff") {
                  if (hq[name] && !bq[name]) st = "added";
                  else if (!hq[name] && bq[name]) st = "removed";
                }
                return { q, state: st };
              });
              const rank = (st: DiffState | null) =>
                st === "modified" ? 0 : st === "removed" ? 1 : st === "added" ? 2 : 3;
              return list.sort((a, b) => rank(a.state) - rank(b.state) || a.q.name.localeCompare(b.q.name));
            });

            return (
              <>
                <header class="rounded-xl border bg-[var(--card)] p-4 space-y-3">
                  <div
                    class="flex flex-wrap items-center justify-between gap-2 cursor-pointer"
                    onClick={() =>
                      props.onInspect({
                        nodeId: entId,
                        title: s().entity.name,
                        subtitle: `${s().crateName} · ${formatVis(s().entity.vis)}`,
                        badge: "entity",
                        diffState: entState() ?? null,
                        ...lookupLocs(props.payload, entId),
                      })
                    }
                  >
                    <div class="flex items-center gap-2">
                      <Boxes class="h-5 w-5 text-[var(--primary)]" />
                      <h2 class="font-mono text-lg font-bold hover:text-[var(--primary)]">
                        {s().entity.name}
                      </h2>
                      <span class="rounded bg-[var(--muted)] px-1.5 py-0.5 font-mono text-xs">
                        {formatVis(s().entity.vis)}
                      </span>
                      <Show when={entState()}>
                        <span
                          class={`rounded border px-1.5 py-0.5 font-mono text-xs font-semibold ${diffBadgeClass(entState())}`}
                        >
                          {diffPrefix(entState())} {entState()}
                        </span>
                      </Show>
                    </div>
                    <div class="flex flex-wrap gap-2 font-mono text-xs text-[var(--muted-foreground)]">
                      <span>{s().crateName}</span>
                      <Show when={s().entity.id_type}>
                        <span>· id: {s().entity.id_type}</span>
                      </Show>
                      <Show when={s().entity.snapshot_type}>
                        <span>· snapshot: {s().entity.snapshot_type}</span>
                      </Show>
                    </div>
                  </div>

                  {/* Collapsible state fields so diff methods are immediately visible */}
                  <div>
                    <button
                      type="button"
                      class="inline-flex items-center gap-1 text-xs font-medium text-[var(--muted-foreground)] hover:text-[var(--foreground)]"
                      onClick={() => setShowFields((v) => !v)}
                    >
                      <Show when={showFields()} fallback={<ChevronRight class="h-3.5 w-3.5" />}>
                        <ChevronDown class="h-3.5 w-3.5" />
                      </Show>
                      State fields ({s().entity.fields.length})
                      <Show when={s().entity.nested.length > 0}>
                        {" · "}
                        {s().entity.nested.length} nested
                      </Show>
                    </button>

                    <Show when={showFields()}>
                      <div class="mt-2 flex flex-wrap gap-1.5">
                        <For each={s().entity.fields}>
                          {(f) => (
                            <span class="rounded border bg-[var(--sidebar)] px-2 py-0.5 font-mono text-[11px]">
                              <span class="text-[var(--muted-foreground)]">{formatVis(f.vis)} </span>
                              <span class="font-semibold">{f.name}</span>
                              <span class="text-[var(--muted-foreground)]">: {f.ty}</span>
                            </span>
                          )}
                        </For>
                      </div>
                      <Show when={s().entity.nested.length > 0 || s().entity.created_by}>
                        <div class="mt-2 flex flex-wrap gap-2 text-xs font-mono">
                          <For each={s().entity.nested}>
                            {(n) => (
                              <span class="rounded border border-[var(--primary)]/30 bg-[var(--info-soft)] px-2 py-0.5 text-[var(--info)]">
                                nested {n.field}: {n.child_type}
                                {n.soft_delete ? " [soft_delete]" : ""}
                              </span>
                            )}
                          </For>
                          <Show when={s().entity.created_by}>
                            {(cr) => (
                              <span class="rounded border bg-[var(--sidebar)] px-2 py-0.5">
                                created_by {cr().builder_struct} → [{cr().initial_events.join(", ")}]
                              </span>
                            )}
                          </Show>
                        </div>
                      </Show>
                    </Show>
                  </div>
                </header>

                {/* Commands, Factories, Guards */}
                {renderMethodSection(
                  s().crateName,
                  s().entity.name,
                  "Commands (&mut self)",
                  "cmd",
                  s().entity.commands,
                  s().baseEntity?.commands,
                )}
                {renderMethodSection(
                  s().crateName,
                  s().entity.name,
                  "Factories (&self -> Result<New*>)",
                  "factory",
                  s().entity.factories,
                  s().baseEntity?.factories,
                )}
                {renderMethodSection(
                  s().crateName,
                  s().entity.name,
                  "Cross-Module Guards (assert_*)",
                  "guard",
                  s().entity.guards,
                  s().baseEntity?.guards,
                )}

                {/* Queries */}
                <Show
                  when={
                    mergedQueries().length > 0 &&
                    (showUnchangedMethods() || mergedQueries().some((x) => x.state !== null))
                  }
                >
                  <section class="rounded-xl border bg-[var(--card)] overflow-hidden">
                    <div class="border-b bg-[var(--sidebar)] px-4 py-2 text-xs font-semibold uppercase tracking-wider text-[var(--muted-foreground)]">
                      Queries (&amp;self, infallible) ({mergedQueries().length})
                    </div>
                    <div class="p-3 flex flex-wrap gap-1.5 font-mono text-[11px]">
                      <For
                        each={
                          props.payload.mode === "diff" && !showUnchangedMethods()
                            ? mergedQueries().filter((x) => x.state !== null)
                            : mergedQueries()
                        }
                      >
                        {(item) => (
                          <button
                            type="button"
                            onClick={() =>
                              openMethodInspector(
                                s().crateName,
                                s().entity.name,
                                "query",
                                item.q,
                                item.state,
                              )
                            }
                            class={`rounded border px-2 py-1 text-left transition hover:border-[var(--primary)] ${
                              item.state
                                ? diffBadgeClass(item.state)
                                : "bg-[var(--sidebar)] text-[var(--foreground)]"
                            }`}
                          >
                            <Show when={item.state}>
                              <span class="mr-1 font-bold">{diffPrefix(item.state)}</span>
                            </Show>
                            <span class="opacity-70">{formatVis(item.q.vis)} </span>
                            <span
                              class={`font-semibold ${item.state === "removed" ? "line-through" : ""}`}
                            >
                              {item.q.name}()
                            </span>{" "}
                            → <span class="opacity-80">{item.q.return_type}</span>
                          </button>
                        )}
                      </For>
                    </div>
                  </section>
                </Show>

                {/* Events & Hydration */}
                <Show when={s().eventEnum}>
                  {(ev) => (
                    <section class="rounded-xl border bg-[var(--card)] overflow-hidden">
                      <div class="border-b bg-[var(--sidebar)] px-4 py-2 text-xs font-semibold uppercase tracking-wider text-[var(--muted-foreground)]">
                        Event Stream &amp; Hydration ({ev().name} · {mergedVariants().length} variants)
                      </div>
                      <div class="overflow-x-auto">
                        <table class="w-full text-left text-xs">
                          <thead class="border-b bg-[var(--sidebar)] text-[10px] uppercase text-[var(--muted-foreground)]">
                            <tr>
                              <th class="px-3 py-2">Event Variant</th>
                              <th class="px-3 py-2">Payload</th>
                              <th class="px-3 py-2">Hydrates Fields</th>
                            </tr>
                          </thead>
                          <tbody class="divide-y font-mono text-[11px]">
                            <For each={mergedVariants()}>
                              {({ v, state }) => (
                                <tr
                                  class={
                                    state === "added"
                                      ? "bg-[var(--success-soft)]/60"
                                      : state === "removed"
                                        ? "bg-[var(--destructive-soft)]/60"
                                        : ""
                                  }
                                >
                                  <td class="px-3 py-2 font-semibold whitespace-nowrap">
                                    <Show when={state}>
                                      <span
                                        class={`mr-1.5 inline-block rounded border px-1 py-0.25 text-[10px] ${diffBadgeClass(state)}`}
                                      >
                                        {diffPrefix(state)}
                                      </span>
                                    </Show>
                                    <span class={state === "removed" ? "line-through text-[var(--destructive)]" : ""}>
                                      {v.name}
                                    </span>
                                  </td>
                                  <td class="px-3 py-2 text-[var(--muted-foreground)]">
                                    {v.fields.map((f) => `${f.name}: ${f.ty}`).join(", ") || "—"}
                                  </td>
                                  <td class="px-3 py-2 text-[var(--primary)]">
                                    {(s().entity.hydration[v.name] ?? []).join(", ") || "—"}
                                  </td>
                                </tr>
                              )}
                            </For>
                          </tbody>
                        </table>
                      </div>
                    </section>
                  )}
                </Show>

                {/* Repo & Publisher */}
                <div class="grid grid-cols-1 gap-4 md:grid-cols-2">
                  <Show when={s().repo}>
                    {(repo) => (
                      <section class="rounded-xl border bg-[var(--card)] p-4 space-y-2">
                        <div class="flex items-center justify-between">
                          <h3 class="font-mono text-xs font-semibold">{repo().name}</h3>
                          <div class="flex gap-1 font-mono text-[10px]">
                            <Show when={repo().in_op_only}>
                              <span class="rounded border px-1.5 py-0.5 bg-[var(--sidebar)]">
                                in_op_only
                              </span>
                            </Show>
                            <Show when={repo().forgettable}>
                              <span class="rounded border px-1.5 py-0.5 bg-[var(--warning-soft)] text-[var(--warning)]">
                                forgettable
                              </span>
                            </Show>
                            <Show when={repo().post_persist_hook}>
                              <span class="rounded border px-1.5 py-0.5 bg-[var(--info-soft)] text-[var(--info)]">
                                hook: {repo().post_persist_hook}
                              </span>
                            </Show>
                          </div>
                        </div>
                        <div class="space-y-1 font-mono text-[11px]">
                          <For each={repo().columns}>
                            {(c) => (
                              <div class="flex items-center justify-between rounded bg-[var(--sidebar)] px-2 py-1">
                                <span>
                                  {c.name}:{" "}
                                  <span class="text-[var(--muted-foreground)]">{c.ty ?? "?"}</span>
                                </span>
                                <span class="text-[10px] text-[var(--primary)]">
                                  {[
                                    c.scope ? `scope:${c.scope}` : "",
                                    c.find_by ? "find_by" : "",
                                    c.immutable ? "immutable" : "",
                                  ]
                                    .filter(Boolean)
                                    .join(" · ")}
                                </span>
                              </div>
                            )}
                          </For>
                        </div>
                      </section>
                    )}
                  </Show>

                  <Show when={s().publisher}>
                    {(pub) => (
                      <section class="rounded-xl border bg-[var(--card)] p-4 space-y-2">
                        <div class="flex items-center justify-between">
                          <h3 class="font-mono text-xs font-semibold">{pub().name}</h3>
                          <span class="rounded border bg-[var(--sidebar)] px-1.5 py-0.5 font-mono text-[10px]">
                            {pub().channel}
                          </span>
                        </div>
                        <div class="space-y-1 font-mono text-[11px]">
                          <For each={pub().mappings}>
                            {(m) => (
                              <div class="rounded bg-[var(--sidebar)] px-2 py-1">
                                <span>{m.source_event.split("::").pop()}</span>
                                <Show when={m.guard}>
                                  <span class="text-[var(--warning)]"> [{m.guard}]</span>
                                </Show>
                                <span class="text-[var(--muted-foreground)]"> ⇒ </span>
                                <span class="font-semibold text-[var(--primary)]">
                                  {m.target_event}
                                </span>
                              </div>
                            )}
                          </For>
                        </div>
                      </section>
                    )}
                  </Show>
                </div>
              </>
            );
          }}
        </Show>
      </div>
    </div>
  );
}
