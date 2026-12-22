import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import { Boxes, ShieldCheck } from "lucide-solid";
import type { EntityMethodModel, InspectorTarget, UiPayload } from "../types";
import { buildDiffIndex, diffBadgeClass, diffPrefix, formatVis, lookupLocs } from "../helpers";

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

  const entityEntries = createMemo(() => {
    const out: { crateName: string; entityName: string; nodeId: string }[] = [];
    for (const [cname, cm] of Object.entries(props.payload.atlas.crates)) {
      for (const ename of Object.keys(cm.entities)) {
        out.push({ crateName: cname, entityName: ename, nodeId: `entity:${cname}::${ename}` });
      }
    }
    return out;
  });

  const filteredEntries = createMemo(() => {
    const q = filter().trim().toLowerCase();
    return entityEntries().filter((e) => {
      if (onlyChanged() && props.payload.mode === "diff") {
        const cm = props.payload.atlas.crates[e.crateName];
        const ent = cm?.entities[e.entityName];
        const selfChanged = diffIndex().nodeStates.has(e.nodeId);
        const childChanged =
          ent &&
          [
            ...Object.keys(ent.commands).map((m) => `cmd:${e.crateName}::${e.entityName}::${m}`),
            ...Object.keys(ent.factories).map(
              (m) => `factory:${e.crateName}::${e.entityName}::${m}`,
            ),
            ...Object.keys(ent.guards).map((m) => `guard:${e.crateName}::${e.entityName}::${m}`),
            ...Object.keys(ent.queries).map((m) => `query:${e.crateName}::${e.entityName}::${m}`),
          ].some((id) => diffIndex().nodeStates.has(id));
        if (!selfChanged && !childChanged) return false;
      }
      if (!q) return true;
      return (
        e.entityName.toLowerCase().includes(q) || e.crateName.toLowerCase().includes(q)
      );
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
    const cm = props.payload.atlas.crates[crateName];
    const entity = cm?.entities[entityName];
    if (!cm || !entity) return null;
    const eventEnum = entity.event_enum ? cm.events[entity.event_enum] : undefined;
    const repo = Object.values(cm.repos).find((r) => r.entity === entityName);
    const publisher = Object.values(cm.publishers).find((p) =>
      p.mappings.some((m) => entity.event_enum && m.source_event.startsWith(`${entity.event_enum}::`)),
    );
    return { crateName, cm, entity, eventEnum, repo, publisher };
  });

  const openMethodInspector = (
    crateName: string,
    entityName: string,
    kind: string,
    m: EntityMethodModel,
  ) => {
    const nodeId = `${kind}:${crateName}::${entityName}::${m.name}`;
    const locs = lookupLocs(props.payload, nodeId);
    const diffItems = diffIndex().itemsByNode.get(nodeId) ?? [];
    props.onInspect({
      nodeId,
      title: `${kind} ${entityName}::${m.name}`,
      subtitle: `${formatVis(m.vis)} -> ${m.return_type}`,
      badge: crateName,
      diffState: diffIndex().nodeStates.get(nodeId) ?? null,
      details: diffItems.flatMap((i) => i.details),
      ...locs,
    });
  };

  const renderMethodSection = (
    crateName: string,
    entityName: string,
    title: string,
    kind: string,
    methods: Record<string, EntityMethodModel>,
  ) => {
    const list = Object.values(methods);
    return (
      <Show when={list.length > 0}>
        <section class="rounded-lg border bg-[var(--card)] overflow-hidden">
          <div class="border-b bg-[var(--sidebar)] px-4 py-2 text-xs font-semibold uppercase tracking-wider text-[var(--muted-foreground)]">
            {title} ({list.length})
          </div>
          <div class="divide-y">
            <For each={list}>
              {(m) => {
                const nodeId = `${kind}:${crateName}::${entityName}::${m.name}`;
                const st = () => diffIndex().nodeStates.get(nodeId);
                return (
                  <div
                    class="cursor-pointer px-4 py-3 hover:bg-[var(--muted)]/40 space-y-2"
                    onClick={() => openMethodInspector(crateName, entityName, kind, m)}
                  >
                    <div class="flex flex-wrap items-center justify-between gap-2">
                      <div class="flex flex-wrap items-center gap-2">
                        <Show when={st()}>
                          <span
                            class={`rounded border px-1.5 py-0.5 font-mono text-[10px] font-semibold ${diffBadgeClass(st())}`}
                          >
                            {diffPrefix(st())} {st()}
                          </span>
                        </Show>
                        <span class="rounded bg-[var(--muted)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--muted-foreground)]">
                          {formatVis(m.vis)}
                        </span>
                        <span class="font-mono text-sm font-semibold">{m.name}</span>
                        <span class="font-mono text-xs text-[var(--muted-foreground)]">
                          ({m.params.map((p) => p.name).join(", ")})
                        </span>
                      </div>
                      <span class="font-mono text-xs text-[var(--primary)]">
                        → {m.return_type}
                      </span>
                    </div>

                    <Show when={m.idempotent_if.length > 0}>
                      <div class="flex flex-wrap items-center gap-1.5 text-xs">
                        <span class="font-semibold text-[var(--muted-foreground)]">
                          idempotent_if:
                        </span>
                        <For each={m.idempotent_if}>
                          {(idem) => (
                            <span class="rounded border bg-[var(--sidebar)] px-2 py-0.5 font-mono text-[11px]">
                              {idem}
                            </span>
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
                                  <td class="px-2.5 py-1.5 text-[var(--foreground)]">
                                    {g.condition}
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
                              {ev.condition ? ` [when ${ev.condition}]` : ""}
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
        </section>
      </Show>
    );
  };

  return (
    <div class="grid grid-cols-1 gap-4 lg:grid-cols-12">
      {/* Left sidebar */}
      <aside class="lg:col-span-3 rounded-lg border bg-[var(--card)] flex flex-col max-h-[calc(100vh-8rem)]">
        <div class="border-b p-3 space-y-2">
          <input
            type="text"
            value={filter()}
            onInput={(e) => setFilter(e.currentTarget.value)}
            placeholder="Filter entities or crates…"
            class="w-full rounded-md border bg-[var(--sidebar)] px-2.5 py-1.5 text-xs outline-none focus:border-[var(--primary)]"
          />
          <Show when={props.payload.mode === "diff"}>
            <label class="flex items-center gap-2 text-xs text-[var(--muted-foreground)] cursor-pointer">
              <input
                type="checkbox"
                checked={onlyChanged()}
                onChange={(e) => setOnlyChanged(e.currentTarget.checked)}
              />
              Changed entities only
            </label>
          </Show>
        </div>
        <div class="flex-1 overflow-y-auto divide-y">
          <For each={filteredEntries()}>
            {(e) => {
              const key = `${e.crateName}::${e.entityName}`;
              const st = () => diffIndex().nodeStates.get(e.nodeId);
              return (
                <button
                  type="button"
                  class={`flex w-full items-center justify-between gap-2 px-3 py-2 text-left text-xs hover:bg-[var(--muted)]/60 ${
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
                  <Show when={st()}>
                    <span
                      class={`rounded border px-1 py-0.5 font-mono text-[10px] ${diffBadgeClass(st())}`}
                    >
                      {diffPrefix(st())}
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
            <div class="flex h-64 items-center justify-center rounded-lg border bg-[var(--card)] text-sm text-[var(--muted-foreground)]">
              Select an entity to inspect its state machine and invariants.
            </div>
          }
        >
          {(s) => {
            const entId = `entity:${s().crateName}::${s().entity.name}`;
            const entState = () => diffIndex().nodeStates.get(entId);
            return (
              <>
                <header
                  class="cursor-pointer rounded-lg border bg-[var(--card)] p-4 hover:border-[var(--primary)]/60"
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
                  <div class="flex flex-wrap items-center justify-between gap-2">
                    <div class="flex items-center gap-2">
                      <Boxes class="h-5 w-5 text-[var(--primary)]" />
                      <h2 class="font-mono text-lg font-bold">{s().entity.name}</h2>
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

                  {/* State fields */}
                  <div class="mt-3 flex flex-wrap gap-1.5">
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

                  {/* Nested & Creation */}
                  <Show when={s().entity.nested.length > 0 || s().entity.created_by}>
                    <div class="mt-3 flex flex-wrap gap-2 text-xs font-mono">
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
                </header>

                {/* Commands, Factories, Guards */}
                {renderMethodSection(
                  s().crateName,
                  s().entity.name,
                  "Commands (&mut self)",
                  "cmd",
                  s().entity.commands,
                )}
                {renderMethodSection(
                  s().crateName,
                  s().entity.name,
                  "Factories (&self -> Result<New*>)",
                  "factory",
                  s().entity.factories,
                )}
                {renderMethodSection(
                  s().crateName,
                  s().entity.name,
                  "Cross-Module Guards (assert_*)",
                  "guard",
                  s().entity.guards,
                )}

                {/* Events & Hydration */}
                <Show when={s().eventEnum}>
                  {(ev) => (
                    <section class="rounded-lg border bg-[var(--card)] overflow-hidden">
                      <div class="border-b bg-[var(--sidebar)] px-4 py-2 text-xs font-semibold uppercase tracking-wider text-[var(--muted-foreground)]">
                        Event Stream &amp; Hydration ({ev().name} · {ev().variants.length} variants)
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
                            <For each={ev().variants}>
                              {(v) => (
                                <tr>
                                  <td class="px-3 py-2 font-semibold whitespace-nowrap">{v.name}</td>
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
                      <section class="rounded-lg border bg-[var(--card)] p-4 space-y-2">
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
                                  {c.name}: <span class="text-[var(--muted-foreground)]">{c.ty ?? "?"}</span>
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
                      <section class="rounded-lg border bg-[var(--card)] p-4 space-y-2">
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

                {/* Queries */}
                <Show when={Object.keys(s().entity.queries).length > 0}>
                  <section class="rounded-lg border bg-[var(--card)] p-4">
                    <h3 class="text-xs font-semibold uppercase tracking-wider text-[var(--muted-foreground)] mb-2">
                      Queries (&amp;self, infallible)
                    </h3>
                    <div class="flex flex-wrap gap-1.5 font-mono text-[11px]">
                      <For each={Object.values(s().entity.queries)}>
                        {(q) => (
                          <span class="rounded border bg-[var(--sidebar)] px-2 py-1">
                            {formatVis(q.vis)} <span class="font-semibold">{q.name}()</span> →{" "}
                            <span class="text-[var(--muted-foreground)]">{q.return_type}</span>
                          </span>
                        )}
                      </For>
                    </div>
                  </section>
                </Show>
              </>
            );
          }}
        </Show>
      </div>
    </div>
  );
}
