import {
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  onMount,
} from "solid-js";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  Menu,
  Moon,
  Search,
  Sun,
  X,
} from "lucide-solid";
import {
  ArchetypeRawLine,
  FnSignature,
  GithubFileLink,
  GithubSourceLink,
  HighlightedSpans,
  SourceCodeViewer,
  summarizeCommandTransitions,
  summarizeMethodRules,
} from "./CodeWidgets";
import {
  type AtlasIndex,
  type IndexedEffect,
  type IndexedEntity,
  type IndexedService,
  type IndexedValue,
  type Route,
  buildAtlasIndex,
  formatEmittedFields,
  formatFieldChanges,
} from "./atlasIndex";
import { CallGraphTree } from "./CallGraphTree";
import {
  buildEntrypointForwardTree,
  buildForwardExecutionTree,
  buildReverseCalledByTree,
  effectHostLabel,
  entrypointKindLabel,
  formatEffectAuthz,
} from "./callGraph";
import {
  formatRustCode,
  formatSql,
  normalizeRustSpacing,
  tokenizeRust,
  tokenizeSql,
} from "./formatCode";
import { SourceMapIndex } from "./sourceLinks";
import {
  type DomainAtlas,
  type EntityCaller,
  type EntityMethodModel,
  type GuardRule,
  type ParamModel,
  type RepoCustomFnModel,
  type ServiceCallStep,
  type ServiceMethodModel,
  type SourceLoc,
  type UiPayload,
  type ValueMethodModel,
  visStr,
} from "./types";

type InspectorState =
  | null
  | { type: "cmd"; entity: IndexedEntity; fn: EntityMethodModel; nodeKind: "cmd" | "guard" | "factory" }
  | { type: "event"; entity: IndexedEntity; eventName: string }
  | { type: "crateEdge"; crate: string };

function RustCodeBlock(props: { code: string; inline?: boolean }) {
  const spans = createMemo(() => {
    const formatted = props.inline
      ? normalizeRustSpacing(props.code)
      : formatRustCode(props.code);
    return tokenizeRust(formatted);
  });
  return (
    <Show
      when={!props.inline}
      fallback={
        <span class="mono">
          <HighlightedSpans spans={spans()} />
        </span>
      }
    >
      <pre class="code-pre">
        <HighlightedSpans spans={spans()} />
      </pre>
    </Show>
  );
}

function SqlCodeBlock(props: { sql: string; args?: string[] }) {
  const spans = createMemo(() => tokenizeSql(formatSql(props.sql)));
  return (
    <div class="flex flex-col gap-1.5">
      <pre class="code-pre">
        <HighlightedSpans spans={spans()} />
      </pre>
      <Show when={props.args && props.args.length > 0}>
        <div class="flex flex-wrap gap-1.5">
          <For each={props.args}>
            {(arg, idx) => (
              <span class="d-badge">
                ${idx() + 1} = {normalizeRustSpacing(arg)}
              </span>
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}

const SourceLinks = GithubSourceLink;

function routeToHash(r: Route): string {
  if (r.view === "crate") return `#/crate/${encodeURIComponent(r.crate)}`;
  if (r.view === "entity")
    return `#/entity/${encodeURIComponent(r.crate)}/${encodeURIComponent(r.name)}`;
  if (r.view === "service")
    return `#/service/${encodeURIComponent(r.crate)}/${encodeURIComponent(r.name)}`;
  if (r.view === "effect")
    return `#/effect/${encodeURIComponent(r.crate)}/${encodeURIComponent(r.name)}`;
  if (r.view === "entrypoint")
    return `#/entrypoint/${encodeURIComponent(r.crate)}/${encodeURIComponent(r.name)}`;
  if (r.view === "ledger_tpl")
    return `#/ledger_tpl/${encodeURIComponent(r.crate)}/${encodeURIComponent(r.code)}`;
  if (r.view === "plan") return `#/plan/${encodeURIComponent(r.name)}`;
  if (r.view === "value")
    return `#/value/${encodeURIComponent(r.crate)}/${encodeURIComponent(r.name)}`;
  if (r.view === "table") return `#/table/${encodeURIComponent(r.name)}`;
  if (r.view === "caller") return `#/caller/${encodeURIComponent(r.crate)}`;
  return `#/${encodeURIComponent(r.view)}`;
}

function parseHash(): Route | null {
  const h = (window.location.hash || "").replace(/^#\/?/, "");
  if (!h) return null;
  const parts = h.split("/").map((p) => {
    try {
      return decodeURIComponent(p);
    } catch {
      return p;
    }
  });
  if (parts[0] === "crate" && parts[1]) return { view: "crate", crate: parts[1] };
  if (parts[0] === "entity" && parts[1] && parts[2])
    return { view: "entity", crate: parts[1], name: parts[2] };
  if (parts[0] === "service" && parts[1] && parts[2])
    return { view: "service", crate: parts[1], name: parts[2] };
  if (parts[0] === "effect" && parts[1] && parts[2])
    return { view: "effect", crate: parts[1], name: parts[2] };
  if (parts[0] === "entrypoint" && parts[1] && parts[2])
    return { view: "entrypoint", crate: parts[1], name: parts[2] };
  if (parts[0] === "ledger_tpl" && parts[1] && parts[2])
    return { view: "ledger_tpl", crate: parts[1], code: parts[2] };
  if (parts[0] === "plan" && parts[1]) return { view: "plan", name: parts[1] };
  if (parts[0] === "value" && parts[1] && parts[2])
    return { view: "value", crate: parts[1], name: parts[2] };
  if (parts[0] === "table" && parts[1]) return { view: "table", name: parts[1] };
  if (parts[0] === "caller" && parts[1]) return { view: "caller", crate: parts[1] };
  if (
    [
      "landscape",
      "entities",
      "services",
      "effects",
      "entrypoints",
      "ledger",
      "plans",
      "values",
      "events",
      "commands",
      "schema",
      "warnings",
      "raw",
    ].includes(parts[0])
  ) {
    return { view: parts[0] as "landscape" };
  }
  return null;
}

function formatRepoFlags(e: IndexedEntity): string[] {
  const p = e.model.persistence;
  if (!p) return [];
  const out: string[] = [];
  if (p.tbl_prefix) out.push(`tbl_prefix=${p.tbl_prefix}`);
  if (p.tbl) out.push(`tbl=${p.tbl}`);
  if (p.events_tbl) out.push(`events_tbl=${p.events_tbl}`);
  if (p.in_op_only) out.push("in_op_only");
  if (p.forgettable) out.push("forgettable");
  if (p.soft_delete) out.push("soft_delete");
  if (p.snapshot) out.push("snapshot");
  if (p.post_persist_hook) out.push(`post_persist=${p.post_persist_hook}`);
  return out;
}

function formatColFlags(c: NonNullable<IndexedEntity["model"]["persistence"]>["columns"][number]): string[] {
  const out: string[] = [];
  if (c.scope) out.push(`scope:${c.scope}`);
  if (c.find_by) out.push("find_by");
  if (c.list_by) out.push("list_by");
  if (c.list_for) out.push("list_for");
  if (c.immutable) out.push("immutable");
  if (c.nullable) out.push("nullable");
  if (c.parent) out.push("parent");
  if (c.virtual_expr) out.push(`virtual=${c.virtual_expr}`);
  return out;
}

export function AtlasIde(props: {
  payload: UiPayload;
  atlas: DomainAtlas;
  dark: () => boolean;
  onToggleDark: () => void;
}) {
  const idx = createMemo<AtlasIndex>(() => buildAtlasIndex(props.atlas));
  const sm = createMemo(() => new SourceMapIndex(props.payload.sourcemap));

  const defaultRoute = (): Route => {
    const fromHash = parseHash();
    if (fromHash) return fromHash;
    const firstEnt = idx().entities[0];
    if (firstEnt) return { view: "entity", crate: firstEnt.crateName, name: firstEnt.model.name };
    return { view: "landscape" };
  };

  const [route, setRoute] = createSignal<Route>(defaultRoute());
  const [expandedCrates, setExpandedCrates] = createSignal<Set<string>>(
    new Set(
      (() => {
        const r = route();
        return "crate" in r && r.crate ? [r.crate] : [];
      })(),
    ),
  );
  const [sidebarFilter, setSidebarFilter] = createSignal("");
  const [mobileMenuOpen, setMobileMenuOpen] = createSignal(false);
  const [landscapeMode, setLandscapeMode] = createSignal<"grid" | "graph">("grid");
  const [lifecycleMode, setLifecycleMode] = createSignal<"graph" | "matrix" | "list">("graph");
  const [focusedEvent, setFocusedEvent] = createSignal<string | null>(null);
  const [selectedGraphCrate, setSelectedGraphCrate] = createSignal<string | null>(null);
  const [inspector, setInspector] = createSignal<InspectorState>(null);

  // Catalogue & Crate filter state
  const [catQ, setCatQ] = createSignal("");
  const [catCrate, setCatCrate] = createSignal("all");
  const [catExtra, setCatExtra] = createSignal("all");
  const [catSort, setCatSort] = createSignal("name");
  const [catDir, setCatDir] = createSignal<1 | -1>(1);
  const [crateValQ, setCrateValQ] = createSignal("");
  const [crateValKind, setCrateValKind] = createSignal("all");

  // Search modal
  const [searchOpen, setSearchOpen] = createSignal(false);
  const [searchQ, setSearchQ] = createSignal("");
  const [searchKind, setSearchKind] = createSignal("all");
  const [searchIdx, setSearchIdx] = createSignal(0);
  const [copiedRaw, setCopiedRaw] = createSignal(false);

  let mainRef: HTMLElement | undefined;
  let searchInputRef: HTMLInputElement | undefined;

  const navigate = (next: Route, opts?: { fromHash?: boolean }) => {
    setRoute(next);
    setMobileMenuOpen(false);
    setFocusedEvent(next.view === "entity" ? (next.focusEvent ?? null) : null);
    setCatQ("");
    setCatCrate("all");
    setCatExtra("all");
    setCatSort("name");
    setCatDir(1);

    if ("crate" in next && next.crate && idx().crateByName.has(next.crate)) {
      setExpandedCrates((prev) => {
        if (prev.has(next.crate)) return prev;
        const s = new Set(prev);
        s.add(next.crate);
        return s;
      });
    }

    if (next.view === "entity" && next.focusEvent) {
      const ent = idx().entityByKey.get(`${next.crate}::${next.name}`);
      setInspector(ent ? { type: "event", entity: ent, eventName: next.focusEvent } : null);
    } else if (next.view === "entity" && next.focusFn) {
      const ent = idx().entityByKey.get(`${next.crate}::${next.name}`);
      const fn = ent
        ? (ent.cmds.find((f) => f.name === next.focusFn) ??
          ent.asserts.find((f) => f.name === next.focusFn) ??
          ent.factories.find((f) => f.name === next.focusFn) ??
          ent.otherFns.find((f) => f.name === next.focusFn))
        : undefined;
      if (ent && fn) {
        const nk = ent.cmds.includes(fn)
          ? "cmd"
          : ent.factories.includes(fn)
            ? "factory"
            : "guard";
        setInspector({ type: "cmd", entity: ent, fn, nodeKind: nk });
      } else {
        setInspector(null);
      }
    } else {
      setInspector(null);
    }

    if (!opts?.fromHash) {
      const nextHash = routeToHash(next);
      if (window.location.hash !== nextHash) {
        try {
          window.history.pushState(null, "", nextHash);
        } catch {
          // file:// origin restrictions
        }
      }
    }

    requestAnimationFrame(() => {
      if (next.view === "entity" && next.focusFn) {
        document
          .getElementById(`fn-${next.focusFn}`)
          ?.scrollIntoView({ behavior: "smooth", block: "center" });
      } else if (next.view === "service" && next.focusFn) {
        document
          .getElementById(`svc-fn-${next.focusFn}`)
          ?.scrollIntoView({ behavior: "smooth", block: "center" });
      } else if (next.view === "entity" && next.focusEvent) {
        document
          .getElementById("sec-lifecycle")
          ?.scrollIntoView({ behavior: "smooth", block: "start" });
      } else if (mainRef) {
        mainRef.scrollTop = 0;
      }
    });
  };

  const openSearch = () => {
    setSearchOpen(true);
    setSearchIdx(0);
    requestAnimationFrame(() => {
      searchInputRef?.focus();
      searchInputRef?.select();
    });
  };

  const searchResults = createMemo(() => {
    const q = searchQ().trim().toLowerCase();
    const k = searchKind();
    const list = idx().searchCorpus.filter((item) => {
      if (k !== "all" && item.kind !== k) return false;
      if (!q) return item.kind === "entity" || item.kind === "crate";
      return item.search.includes(q);
    });
    if (q) {
      list.sort((a, b) => {
        const an = a.name.toLowerCase();
        const bn = b.name.toLowerCase();
        const ae = an === q ? 0 : an.startsWith(q) ? 1 : 2;
        const be = bn === q ? 0 : bn.startsWith(q) ? 1 : 2;
        return ae - be || an.localeCompare(bn);
      });
    }
    return list.slice(0, 60);
  });

  createEffect(() => {
    const len = searchResults().length;
    if (searchIdx() >= len) setSearchIdx(0);
  });

  onMount(() => {
    const onHash = () => {
      const r = parseHash();
      if (r) navigate(r, { fromHash: true });
    };
    const onKey = (ev: KeyboardEvent) => {
      const tag = (document.activeElement as HTMLElement | null)?.tagName;
      if (
        (ev.key === "/" && tag !== "INPUT" && tag !== "TEXTAREA") ||
        ((ev.metaKey || ev.ctrlKey) && ev.key.toLowerCase() === "k")
      ) {
        ev.preventDefault();
        openSearch();
        return;
      }
      if (ev.key === "Escape") {
        if (searchOpen()) {
          setSearchOpen(false);
          return;
        }
        if (mobileMenuOpen()) {
          setMobileMenuOpen(false);
          return;
        }
        if (inspector()) {
          setInspector(null);
          return;
        }
      }
      if (!searchOpen()) return;
      if (ev.key === "ArrowDown") {
        ev.preventDefault();
        setSearchIdx((i) => Math.min(Math.max(0, searchResults().length - 1), i + 1));
      } else if (ev.key === "ArrowUp") {
        ev.preventDefault();
        setSearchIdx((i) => Math.max(0, i - 1));
      } else if (ev.key === "Enter") {
        const hit = searchResults()[searchIdx()];
        if (hit) {
          setSearchOpen(false);
          navigate(hit.route);
        }
      }
    };
    window.addEventListener("hashchange", onHash);
    document.addEventListener("keydown", onKey);
    onCleanup(() => {
      window.removeEventListener("hashchange", onHash);
      document.removeEventListener("keydown", onKey);
    });
  });

  // ── Type Linkifier (clickable entities, services, effects & values inside Rust types) ─
  const resolveTypeTarget = (ident: string, currentCrate?: string) => {
    const i = idx();
    if (currentCrate) {
      const e = i.entityByKey.get(`${currentCrate}::${ident}`);
      if (e) return { kind: "entity" as const, crate: e.crateName, name: e.model.name };
      const s = i.serviceByKey.get(`${currentCrate}::${ident}`);
      if (s) return { kind: "service" as const, crate: s.crateName, name: s.model.name };
      const ef = i.effectByKey.get(`${currentCrate}::${ident}`);
      if (ef) return { kind: "effect" as const, crate: ef.crateName, name: ef.model.name };
      const v = i.valueByKey.get(`${currentCrate}::${ident}`);
      if (v) return { kind: "value" as const, crate: v.crateName, name: v.model.name };
    }
    const es = i.entitiesByShort.get(ident);
    if (es && es.length > 0)
      return { kind: "entity" as const, crate: es[0].crateName, name: es[0].model.name };
    const ss = i.servicesByShort.get(ident);
    if (ss && ss.length > 0)
      return { kind: "service" as const, crate: ss[0].crateName, name: ss[0].model.name };
    const efs = i.effectsByShort.get(ident);
    if (efs && efs.length > 0)
      return { kind: "effect" as const, crate: efs[0].crateName, name: efs[0].model.name };
    const vs = i.valuesByShort.get(ident);
    if (vs && vs.length > 0)
      return { kind: "value" as const, crate: vs[0].crateName, name: vs[0].model.name };
    return null;
  };

  function TypeRef(p: { ty: string; crateName?: string }) {
    const parts = createMemo(() => {
      const raw = normalizeRustSpacing(p.ty);
      const out: Array<
        | { text: string; target: null }
        | {
            text: string;
            target: { kind: "entity" | "service" | "effect" | "value"; crate: string; name: string };
          }
      > = [];
      const re = /\b([A-Z][A-Za-z0-9_]*)\b/g;
      let last = 0;
      let m: RegExpExecArray | null;
      while ((m = re.exec(raw)) !== null) {
        if (m.index > last) out.push({ text: raw.slice(last, m.index), target: null });
        const target = resolveTypeTarget(m[1], p.crateName);
        out.push({ text: m[1], target });
        last = m.index + m[1].length;
      }
      if (last < raw.length) out.push({ text: raw.slice(last), target: null });
      return out;
    });

    return (
      <For each={parts()}>
        {(part) =>
          part.target ? (
            <span
              class="ty-link"
              style={{
                color:
                  part.target.kind === "entity"
                    ? "var(--c-entity)"
                    : part.target.kind === "service"
                      ? "var(--c-service)"
                      : part.target.kind === "effect"
                        ? "var(--c-effect)"
                        : "var(--c-value)",
                "font-weight": 500,
              }}
              title={`${part.target.crate}::${part.target.name}`}
              onClick={(ev) => {
                ev.stopPropagation();
                navigate(
                  part.target!.kind === "entity"
                    ? { view: "entity", crate: part.target!.crate, name: part.target!.name }
                    : part.target!.kind === "service"
                      ? { view: "service", crate: part.target!.crate, name: part.target!.name }
                      : part.target!.kind === "effect"
                        ? { view: "effect", crate: part.target!.crate, name: part.target!.name }
                        : { view: "value", crate: part.target!.crate, name: part.target!.name },
                );
              }}
            >
              {part.text}
            </span>
          ) : (
            <>{part.text}</>
          )
        }
      </For>
    );
  }

  function ParamsList(p: { params: ParamModel[]; crateName?: string }) {
    return (
      <For each={p.params}>
        {(param, i) => (
          <>
            <Show when={i() > 0}>, </Show>
            <span class="font-medium">{param.name}</span>
            <Show when={param.ty}>
              : <TypeRef ty={param.ty} crateName={p.crateName} />
            </Show>
          </>
        )}
      </For>
    );
  }

  const scrollToSection = (id: string) => {
    setMobileMenuOpen(false);
    document.getElementById(id)?.scrollIntoView({ behavior: "smooth", block: "start" });
  };

  const toggleCrate = (name: string) => {
    setExpandedCrates((prev) => {
      const next = new Set(prev);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });
  };

  const toggleSort = (col: string) => {
    if (catSort() === col) setCatDir((d) => (d === 1 ? -1 : 1));
    else {
      setCatSort(col);
      setCatDir(1);
    }
  };

  const copyRaw = async () => {
    try {
      await navigator.clipboard.writeText(props.payload.raw_text);
    } catch {
      const ta = document.createElement("textarea");
      ta.value = props.payload.raw_text;
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      document.body.removeChild(ta);
    }
    setCopiedRaw(true);
    setTimeout(() => setCopiedRaw(false), 1800);
  };

  const navTabs = createMemo(() => [
    { id: "landscape" as const, label: "Landscape", cnt: idx().summary.crates },
    ...(idx().summary.entrypoints > 0
      ? [{ id: "entrypoints" as const, label: "API", cnt: idx().summary.entrypoints }]
      : []),
    { id: "entities" as const, label: "Entities", cnt: idx().summary.entities },
    ...(idx().summary.services > 0
      ? [{ id: "services" as const, label: "Services", cnt: idx().summary.services }]
      : []),
    ...(idx().summary.effects > 0
      ? [{ id: "effects" as const, label: "Effects", cnt: idx().summary.effects }]
      : []),
    ...(idx().summary.plans > 0
      ? [{ id: "plans" as const, label: "Plans", cnt: idx().summary.plans }]
      : []),
    ...(idx().summary.ledgerTemplates + idx().summary.velocityLimits > 0
      ? [
          {
            id: "ledger" as const,
            label: "Ledger",
            cnt: idx().summary.ledgerTemplates + idx().summary.velocityLimits,
          },
        ]
      : []),
    { id: "values" as const, label: "Values", cnt: idx().summary.values },
    { id: "events" as const, label: "Events", cnt: idx().summary.events },
    { id: "commands" as const, label: "Commands", cnt: idx().summary.commands },
    { id: "schema" as const, label: "Schema", cnt: idx().summary.tables },
    ...(idx().summary.warnings > 0
      ? [{ id: "warnings" as const, label: "Warnings", cnt: idx().summary.warnings, warn: true }]
      : []),
    { id: "raw" as const, label: ".archetype", cnt: null },
  ]);

  // ── Shared Entity Method Block ──────────────────────────────────────────
  function GuardLine(p: { guard: GuardRule; loc: SourceLoc | null }) {
    const kind = () => (p.guard.is_fault ? "fault" : "reject");
    return (
      <div class="rule-row">
        <span class={`rule-tag ${kind()}`}>{kind()}</span>
        <div class="min-w-0 break-words flex flex-wrap items-baseline gap-x-1.5 gap-y-1">
          <span class="font-semibold text-[var(--foreground)]">{p.guard.rejection}</span>
          <span class="text-[var(--subtle)]">when</span>
          <RustCodeBlock code={p.guard.condition} inline />
          <Show when={p.guard.via_helper}>
            <span class="d-badge">via {p.guard.via_helper}</span>
          </Show>
          <SourceLinks payload={props.payload} loc={p.loc} compact />
        </div>
      </div>
    );
  }

  function resolveCallerTarget(
    u: EntityCaller,
  ): {
    kind: "service" | "effect" | "entrypoint";
    crate: string;
    name: string;
    focusFn?: string;
  } | null {
    if (
      (u.caller_kind === "gql_mutation" ||
        u.caller_kind === "gql_query" ||
        u.caller_kind === "gql_subscription" ||
        u.caller_kind === "http_route") &&
      idx().entrypointByKey.has(`${u.caller_crate}::${u.caller_name}`)
    ) {
      return { kind: "entrypoint", crate: u.caller_crate, name: u.caller_name };
    }
    const sep = u.caller_name.indexOf("::");
    const owner = sep >= 0 ? u.caller_name.slice(0, sep) : u.caller_name;
    const fnName = sep >= 0 ? u.caller_name.slice(sep + 2) : undefined;
    if (
      (u.caller_kind === "effect" || u.caller_kind === "sweep" || sep === -1) &&
      idx().effectByKey.has(`${u.caller_crate}::${owner}`)
    ) {
      return { kind: "effect", crate: u.caller_crate, name: owner };
    }
    if (idx().serviceByKey.has(`${u.caller_crate}::${owner}`)) {
      return { kind: "service", crate: u.caller_crate, name: owner, focusFn: fnName };
    }
    return null;
  }

  function InlineCallersStrip(p: {
    entity: IndexedEntity;
    callers: Array<{ u: IndexedEntity["model"]["used_by"][number]; idx: number }>;
  }) {
    const [graphOpen, setGraphOpen] = createSignal(false);
    const revTree = createMemo(() =>
      graphOpen()
        ? buildReverseCalledByTree(
            idx(),
            p.callers.map((c) => c.u),
          )
        : [],
    );

    return (
      <Show when={p.callers.length > 0}>
        <div class="border-t bg-[var(--surface)]/40">
          <div class="px-2.5 sm:px-3 py-1.5 flex flex-wrap items-center gap-1.5 mono text-[11px]">
            <button
              type="button"
              class={`disclosure-btn ${graphOpen() ? "open" : ""}`}
              onClick={() => setGraphOpen((v) => !v)}
              title="Toggle reverse call graph"
            >
              <span>{graphOpen() ? "▾" : "▸"}</span>
              <span>called by ({p.callers.length})</span>
            </button>
            <For each={p.callers}>
              {({ u, idx: uIdx }) => {
                const target = () => resolveCallerTarget(u);
                return (
                  <span class="caller-chip">
                    <button
                      type="button"
                      class="text-[var(--subtle)] hover:text-[var(--accent)] cursor-pointer text-left"
                      onClick={() =>
                        idx().crateByName.has(u.caller_crate)
                          ? navigate({ view: "crate", crate: u.caller_crate })
                          : navigate({ view: "caller", crate: u.caller_crate })
                      }
                    >
                      {u.caller_crate}
                    </button>
                    <span class="text-[var(--subtle)]">::</span>
                    <Show
                      when={target()}
                      fallback={<span class="font-medium text-[var(--foreground)]">{u.caller_name}</span>}
                    >
                      {(tgt) => (
                        <button
                          type="button"
                          class="font-medium hover:underline cursor-pointer text-left"
                          style={{
                            color:
                              tgt().kind === "effect" ? "var(--c-effect)" : "var(--c-service)",
                          }}
                          onClick={() =>
                            tgt().kind === "effect"
                              ? navigate({ view: "effect", crate: tgt().crate, name: tgt().name })
                              : navigate({
                                  view: "service",
                                  crate: tgt().crate,
                                  name: tgt().name,
                                  focusFn: tgt().focusFn,
                                })
                          }
                        >
                          {u.caller_name}
                        </button>
                      )}
                    </Show>
                    <SourceLinks
                      payload={props.payload}
                      loc={sm().usedBy(p.entity.crateName, p.entity.model.name, uIdx)}
                      compact
                    />
                  </span>
                );
              }}
            </For>
          </div>
          <Show when={graphOpen()}>
            <div class="px-2.5 sm:px-3 py-2 border-t bg-[var(--background)]">
              <CallGraphTree nodes={revTree()} direction="up" onNavigate={navigate} />
            </div>
          </Show>
        </div>
      </Show>
    );
  }

  function EntityMethodCard(p: {
    entity: IndexedEntity;
    m: EntityMethodModel;
    nodeKind: "cmd" | "guard" | "factory";
    accentColor: string;
  }) {
    const [rulesOpen, setRulesOpen] = createSignal(false);
    const [srcOpen, setSrcOpen] = createSignal(false);

    const callers = createMemo(() =>
      p.entity.model.used_by
        .map((u, idx) => ({ u, idx }))
        .filter((x) => x.u.method === p.m.name),
    );
    const smKey = () => `${p.nodeKind}:${p.entity.crateName}::${p.entity.model.name}::${p.m.name}`;
    const fnLoc = () => sm().get(smKey());
    const fnSource = () => props.payload.sources?.[smKey()] ?? null;
    const transitions = createMemo(() =>
      summarizeCommandTransitions(p.entity.model.event_order, p.m),
    );
    const ruleSummary = createMemo(() => summarizeMethodRules(p.m));
    const hasRules = () =>
      p.m.contracts.length > 0 ||
      p.m.idempotent_if.length > 0 ||
      p.m.guards.length > 0 ||
      p.m.emitted_events.length > 0 ||
      p.m.mutated_fields.length > 0;

    return (
      <div
        id={`fn-${p.m.name}`}
        class="rounded-md border bg-[var(--background)] overflow-hidden scroll-mt-4"
      >
        {/* Signature Row */}
        <div class="fn-card-head">
          <FnSignature
            vis={visStr(p.m.vis)}
            name={p.m.name}
            nameColor={p.accentColor}
            params={p.m.params}
            returnType={p.m.return_type}
            renderType={(ty) => <TypeRef ty={ty} crateName={p.entity.crateName} />}
          />
          <div class="fn-card-actions">
            <SourceLinks payload={props.payload} loc={fnLoc()} />
            <button
              type="button"
              class="disclosure-btn"
              onClick={() =>
                setInspector({
                  type: "cmd",
                  entity: p.entity,
                  fn: p.m,
                  nodeKind: p.nodeKind,
                })
              }
            >
              Flow →
            </button>
          </div>
        </div>

        {/* Main Focus: State Transitions + Quiet Collapsible Controls */}
        <div class="px-3 py-2 flex flex-wrap items-center justify-between gap-2">
          <div class="flex flex-wrap items-center gap-1.5 min-w-0">
            <For
              each={transitions()}
              fallback={
                <span class="mono text-[11px] text-[var(--subtle)]">no event transition</span>
              }
            >
              {(tr) => <span class="transition-pill">{tr}</span>}
            </For>
          </div>

          <div class="flex flex-wrap items-center gap-1.5 shrink-0">
            <Show when={hasRules()}>
              <button
                type="button"
                class={`disclosure-btn ${rulesOpen() ? "open" : ""}`}
                onClick={() => setRulesOpen((v) => !v)}
              >
                <span>{rulesOpen() ? "▾" : "▸"}</span>
                <span>{ruleSummary().length > 0 ? ruleSummary().join(" · ") : "Details"}</span>
              </button>
            </Show>
            <Show when={fnSource()}>
              <button
                type="button"
                class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                onClick={() => setSrcOpen((v) => !v)}
              >
                <span>{srcOpen() ? "▾" : "▸"}</span>
                <span>Source</span>
              </button>
            </Show>
          </div>
        </div>

        {/* Inline Callers Strip */}
        <InlineCallersStrip entity={p.entity} callers={callers()} />

        {/* Collapsible Rules (Calm Monochrome) */}
        <Show when={rulesOpen() && hasRules()}>
          <div class="px-3 py-2.5 border-t bg-[var(--surface)]/50 flex flex-col gap-1.5">
            <For each={p.m.contracts}>
              {(ct) => (
                <div class="rule-row">
                  <span class="rule-tag">{ct.kind}</span>
                  <div class="min-w-0 break-words">
                    <RustCodeBlock code={ct.expr} inline />
                  </div>
                </div>
              )}
            </For>
            <For each={p.m.idempotent_if}>
              {(im, i) => (
                <div class="rule-row">
                  <span class="rule-tag">idempotent</span>
                  <div class="min-w-0 break-words flex flex-wrap items-baseline gap-x-1.5 gap-y-1">
                    <RustCodeBlock code={im.already_applied} inline />
                    <Show when={im.resets_on}>
                      <span class="text-[var(--subtle)]">resets_on:</span>
                      <RustCodeBlock code={im.resets_on!} inline />
                    </Show>
                    <Show when={im.snapshot}>
                      <span class="text-[var(--subtle)]">snapshot:</span>
                      <RustCodeBlock code={im.snapshot!} inline />
                    </Show>
                    <SourceLinks
                      payload={props.payload}
                      loc={sm().idem(
                        p.nodeKind,
                        p.entity.crateName,
                        p.entity.model.name,
                        p.m.name,
                        i(),
                      )}
                      compact
                    />
                  </div>
                </div>
              )}
            </For>
            <For each={p.m.guards}>
              {(g, i) => (
                <GuardLine
                  guard={g}
                  loc={sm().reject(
                    p.nodeKind,
                    p.entity.crateName,
                    p.entity.model.name,
                    p.m.name,
                    i(),
                    g.rejection,
                  )}
                />
              )}
            </For>
            <For each={p.m.emitted_events}>
              {(em, i) => (
                <div class="rule-row">
                  <span class="rule-tag">emit</span>
                  <div class="min-w-0 break-words flex flex-wrap items-baseline gap-x-1.5 gap-y-1">
                    <span
                      class="ty-link font-semibold text-[var(--foreground)]"
                      onClick={() => {
                        setFocusedEvent(em.variant);
                        setInspector({
                          type: "event",
                          entity: p.entity,
                          eventName: em.variant,
                        });
                      }}
                    >
                      {em.variant}
                    </span>
                    <Show when={em.fields.length > 0}>
                      <RustCodeBlock code={formatEmittedFields(em)} inline />
                    </Show>
                    <Show when={em.condition}>
                      <span class="text-[var(--subtle)]">when</span>
                      <RustCodeBlock code={em.condition!} inline />
                    </Show>
                    <SourceLinks
                      payload={props.payload}
                      loc={sm().emit(
                        p.nodeKind,
                        p.entity.crateName,
                        p.entity.model.name,
                        p.m.name,
                        i(),
                        em.variant,
                      )}
                      compact
                    />
                  </div>
                </div>
              )}
            </For>
            <Show when={p.m.mutated_fields.length > 0}>
              <div class="rule-row">
                <span class="rule-tag">mut</span>
                <div class="min-w-0 break-words">
                  <RustCodeBlock code={formatFieldChanges(p.m.mutated_fields)} inline />
                </div>
              </div>
            </Show>
          </div>
        </Show>

        {/* Collapsible Original Rust Source */}
        <Show when={srcOpen() && fnSource()}>
          <div class="p-2.5 border-t bg-[var(--background)]">
            <SourceCodeViewer code={fnSource()!} startLine={fnLoc()?.start_line} />
          </div>
        </Show>
      </div>
    );
  }

  function EntityMethodSection(p: {
    id: string;
    title: string;
    entity: IndexedEntity;
    methods: EntityMethodModel[];
    nodeKind: "cmd" | "guard" | "factory";
    accentColor: string;
  }) {
    return (
      <Show when={p.methods.length > 0}>
        <section class="mb-6 scroll-mt-4" id={p.id}>
          <div class="flex items-center justify-between gap-2 pb-1.5 mb-2.5 border-b">
            <div class="flex items-center gap-2 font-bold text-[13.5px]">
              <span>{p.title}</span>
              <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                {p.methods.length}
              </span>
            </div>
          </div>
          <div class="flex flex-col gap-2">
            <For each={p.methods}>
              {(m) => (
                <EntityMethodCard
                  entity={p.entity}
                  m={m}
                  nodeKind={p.nodeKind}
                  accentColor={p.accentColor}
                />
              )}
            </For>
          </div>
        </section>
      </Show>
    );
  }

  // ── Lifecycle Graph / Matrix / List ─────────────────────────────────────
  function LifecycleView(p: { entity: IndexedEntity }) {
    const e = () => p.entity.model;
    const evNames = createMemo(() => e().events.map((x) => x.name));

    const graphData = createMemo(() => {
      const names = evNames();
      const adj = new Map<string, string[]>();
      for (const n of names) adj.set(n, []);
      const pairEdges = new Map<string, { from: string; to: string; via: Set<string> }>();
      for (const tr of e().event_order) {
        const targets = tr.to.startsWith("[")
          ? tr.to
              .slice(1, -1)
              .split(",")
              .map((s) => s.trim())
          : [tr.to];
        const vias = tr.via.split(",").map((s) => s.trim());
        for (const to of targets) {
          if (!adj.has(tr.from)) adj.set(tr.from, []);
          if (!adj.has(to)) adj.set(to, []);
          adj.get(tr.from)!.push(to);
          const k = `${tr.from}->${to}`;
          let ed = pairEdges.get(k);
          if (!ed) {
            ed = { from: tr.from, to, via: new Set() };
            pairEdges.set(k, ed);
          }
          vias.forEach((v) => ed!.via.add(v));
        }
      }

      const level = new Map<string, number>();
      const roots = names.includes("Initialized") ? ["Initialized"] : names.slice(0, 1);
      const q = [...roots];
      for (const r of roots) level.set(r, 0);
      while (q.length) {
        const cur = q.shift()!;
        const d = level.get(cur)!;
        for (const nxt of adj.get(cur) ?? []) {
          if (!level.has(nxt)) {
            level.set(nxt, d + 1);
            q.push(nxt);
          }
        }
      }
      for (const n of names) {
        if (!level.has(n)) level.set(n, 1);
      }
      const byLevel = new Map<number, string[]>();
      for (const [n, lv] of level) {
        const arr = byLevel.get(lv) ?? [];
        arr.push(n);
        byLevel.set(lv, arr);
      }

      const colW = 210;
      const rowH = 54;
      const boxW = 164;
      const boxH = 30;
      const pos = new Map<string, { x: number; y: number }>();
      let maxCols = 1;
      let maxRows = 1;
      for (const [lv, arr] of byLevel) {
        maxCols = Math.max(maxCols, lv + 1);
        maxRows = Math.max(maxRows, arr.length);
        arr.forEach((n, i) => pos.set(n, { x: 20 + lv * colW, y: 20 + i * rowH }));
      }
      return {
        names,
        pairEdges,
        pos,
        boxW,
        boxH,
        width: Math.max(420, 40 + maxCols * colW),
        height: Math.max(110, 40 + maxRows * rowH),
      };
    });

    return (
      <Show when={e().event_order.length > 0}>
        <Show when={lifecycleMode() === "graph"}>
          {(() => {
            const g = graphData();
            const edges = Array.from(g.pairEdges.values());
            const dense = edges.length > 20;
            return (
              <div class="rounded-md border bg-[var(--surface)] p-2.5 overflow-x-auto">
                <div class="flex flex-wrap items-center justify-between gap-2 mb-2 mono text-[11px] text-[var(--muted-foreground)]">
                  <span>
                    <Show
                      when={focusedEvent()}
                      fallback={`${g.names.length} states · ${edges.length} edges${dense ? " · tap node to isolate" : ""}`}
                    >
                      Event: <strong class="text-[var(--foreground)]">{focusedEvent()}</strong>
                    </Show>
                  </span>
                  <Show when={focusedEvent()}>
                    <button
                      type="button"
                      class="d-badge clickable"
                      onClick={() => setFocusedEvent(null)}
                    >
                      Clear
                    </button>
                  </Show>
                </div>
                <svg width={g.width} height={g.height} viewBox={`0 0 ${g.width} ${g.height}`}>
                  <defs>
                    <marker
                      id="lc-arr"
                      viewBox="0 0 10 10"
                      refX="8"
                      refY="5"
                      markerWidth="5"
                      markerHeight="5"
                      orient="auto-start-reverse"
                    >
                      <path d="M 0 1 L 10 5 L 0 9 z" fill="var(--subtle)" />
                    </marker>
                  </defs>
                  <For each={edges}>
                    {(ed) => {
                      const p1 = g.pos.get(ed.from);
                      const p2 = g.pos.get(ed.to);
                      if (!p1 || !p2) return null;
                      const focus = focusedEvent();
                      const isHit = focus && (ed.from === focus || ed.to === focus);
                      const opacity = focus ? (isHit ? 0.95 : 0.08) : dense ? 0.25 : 0.65;
                      const stroke = isHit
                        ? ed.from === focus
                          ? "var(--c-cmd)"
                          : "var(--c-value)"
                        : "var(--border-strong)";
                      const sw = isHit ? 2 : 1.2;
                      const label = Array.from(ed.via).join(", ");

                      if (ed.from === ed.to) {
                        const x = p1.x + g.boxW;
                        const y = p1.y + g.boxH / 2;
                        return (
                          <path
                            d={`M${x},${y - 6} C${x + 26},${y - 20} ${x + 26},${y + 20} ${x},${y + 6}`}
                            fill="none"
                            stroke={stroke}
                            stroke-width={sw}
                            opacity={opacity}
                          >
                            <title>{`${ed.from} -> ${ed.to} (${label})`}</title>
                          </path>
                        );
                      }
                      const x1 = p1.x + g.boxW;
                      const y1 = p1.y + g.boxH / 2;
                      const x2 = p2.x;
                      const y2 = p2.y + g.boxH / 2;
                      const dx = Math.max(40, Math.abs(x2 - x1) * 0.45);
                      const d =
                        x2 >= x1
                          ? `M${x1},${y1} C${x1 + dx},${y1} ${x2 - dx},${y2} ${x2},${y2}`
                          : `M${p1.x + g.boxW / 2},${p1.y} C${p1.x + g.boxW / 2},${Math.min(p1.y, p2.y) - 34} ${p2.x + g.boxW / 2},${Math.min(p1.y, p2.y) - 34} ${p2.x + g.boxW / 2},${p2.y}`;
                      return (
                        <path
                          d={d}
                          fill="none"
                          stroke={stroke}
                          stroke-width={sw}
                          opacity={opacity}
                          marker-end="url(#lc-arr)"
                        >
                          <title>{`${ed.from} -> ${ed.to} (via ${label})`}</title>
                        </path>
                      );
                    }}
                  </For>
                  <For each={g.names}>
                    {(n) => {
                      const pos = g.pos.get(n);
                      if (!pos) return null;
                      const focus = focusedEvent();
                      const isFocus = n === focus;
                      const connected =
                        !focus ||
                        isFocus ||
                        g.pairEdges.has(`${focus}->${n}`) ||
                        g.pairEdges.has(`${n}->${focus}`);
                      const stroke = isFocus
                        ? "var(--accent)"
                        : n === "Initialized"
                          ? "var(--c-pub)"
                          : "var(--c-event-bd)";
                      const fill = isFocus
                        ? "var(--accent-bg)"
                        : n === "Initialized"
                          ? "var(--c-pub-bg)"
                          : "var(--c-event-bg)";
                      return (
                        <g
                          style={{ cursor: "pointer", opacity: connected ? 1 : 0.25 }}
                          onClick={() => {
                            setFocusedEvent((prev) => (prev === n ? null : n));
                            setInspector({ type: "event", entity: p.entity, eventName: n });
                          }}
                        >
                          <rect
                            x={pos.x}
                            y={pos.y}
                            width={g.boxW}
                            height={g.boxH}
                            rx="5"
                            fill={fill}
                            stroke={stroke}
                            stroke-width={isFocus ? 2 : 1.2}
                          />
                          <text
                            x={pos.x + 8}
                            y={pos.y + 19}
                            font-family="ui-monospace, monospace"
                            font-size="11"
                            font-weight="600"
                            fill="var(--foreground)"
                          >
                            {n.length > 21 ? `${n.slice(0, 20)}…` : n}
                          </text>
                        </g>
                      );
                    }}
                  </For>
                </svg>
              </div>
            );
          })()}
        </Show>

        <Show when={lifecycleMode() === "matrix"}>
          <div class="d-table-wrap">
            <table class="matrix-table">
              <thead>
                <tr>
                  <th class="row-hdr">from \ to</th>
                  <For each={evNames()}>
                    {(n) => <th title={n}>{n.length > 13 ? `${n.slice(0, 12)}…` : n}</th>}
                  </For>
                </tr>
              </thead>
              <tbody>
                <For each={evNames()}>
                  {(from) => (
                    <tr>
                      <th class="row-hdr">{from}</th>
                      <For each={evNames()}>
                        {(to) => {
                          const ed = graphData().pairEdges.get(`${from}->${to}`);
                          if (!ed)
                            return <td class="text-[var(--subtle)]">·</td>;
                          const list = Array.from(ed.via);
                          return (
                            <td
                              class="cursor-pointer font-semibold"
                              style={{
                                background: "var(--c-event-bg)",
                                color: "var(--c-event)",
                              }}
                              title={`${from} -> ${to} via ${list.join(", ")}`}
                              onClick={() =>
                                setInspector({ type: "event", entity: p.entity, eventName: to })
                              }
                            >
                              {list.length === 1
                                ? list[0].length > 12
                                  ? `${list[0].slice(0, 11)}…`
                                  : list[0]
                                : `${list.length} cmds`}
                            </td>
                          );
                        }}
                      </For>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </div>
        </Show>

        <Show when={lifecycleMode() === "list"}>
          <div class="d-table-wrap">
            <table class="d-table">
              <thead>
                <tr>
                  <th>From</th>
                  <th>To</th>
                  <th>Via</th>
                  <th>Condition</th>
                </tr>
              </thead>
              <tbody>
                <For each={e().event_order}>
                  {(tr) => (
                    <tr>
                      <td class="mono">
                        <span
                          class="ty-link"
                          style={{ color: "var(--c-event)" }}
                          onClick={() =>
                            setInspector({ type: "event", entity: p.entity, eventName: tr.from })
                          }
                        >
                          {tr.from}
                        </span>
                      </td>
                      <td class="mono">{tr.to}</td>
                      <td>
                        <div class="flex flex-wrap gap-1">
                          <For each={tr.via.split(",").map((s) => s.trim())}>
                            {(v) => (
                              <button
                                type="button"
                                class="d-badge cmd clickable"
                                onClick={() =>
                                  scrollToSection(v === "create" ? "sec-create" : `fn-${v}`)
                                }
                              >
                                {v}
                              </button>
                            )}
                          </For>
                        </div>
                      </td>
                      <td class="mono">
                        <Show
                          when={tr.condition}
                          fallback={<span class="text-[var(--subtle)]">—</span>}
                        >
                          <RustCodeBlock code={tr.condition!} inline />
                        </Show>
                      </td>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </div>
        </Show>
      </Show>
    );
  }

  // ── Crate Dependency Graph ──────────────────────────────────────────────
  function DependencyGraph() {
    const layout = createMemo(() => {
      const i = idx();
      const extNodes = Array.from(i.externalCallers.keys()).sort();
      const deg = new Map<string, number>();
      for (const c of i.crates) deg.set(c.name, 0);
      for (const ed of i.crateEdges) {
        if (deg.has(ed.from)) deg.set(ed.from, deg.get(ed.from)! + 1);
        if (deg.has(ed.to)) deg.set(ed.to, deg.get(ed.to)! + 1);
      }
      const sorted = [...i.crates].sort(
        (a, b) => (deg.get(b.name) ?? 0) - (deg.get(a.name) ?? 0) || a.name.localeCompare(b.name),
      );
      const cols = 6;
      const nodeW = 166;
      const nodeH = 36;
      const gapX = 16;
      const gapY = 44;
      const pos = new Map<
        string,
        { x: number; y: number; ext: boolean; sub: string }
      >();

      extNodes.forEach((name, k) => {
        pos.set(name, {
          x: 16 + k * (nodeW + gapX),
          y: 16,
          ext: true,
          sub: `${i.externalCallers.get(name)?.length ?? 0} calls`,
        });
      });
      const yOffset = extNodes.length > 0 ? 96 : 16;
      sorted.forEach((c, k) => {
        const r = Math.floor(k / cols);
        const col = k % cols;
        pos.set(c.name, {
          x: 16 + col * (nodeW + gapX),
          y: yOffset + r * (nodeH + gapY),
          ext: false,
          sub: `${Object.keys(c.entities).length}E · ${Object.keys(c.values ?? {}).length}V`,
        });
      });
      const rows = Math.max(1, Math.ceil(sorted.length / cols));
      return {
        pos,
        nodeW,
        nodeH,
        width: Math.max(600, 32 + Math.min(cols, Math.max(sorted.length, extNodes.length)) * (nodeW + gapX)),
        height: yOffset + rows * (nodeH + gapY) + 16,
      };
    });

    const g = layout();
    const sel = () => selectedGraphCrate();

    return (
      <div class="rounded-md border bg-[var(--surface)] p-2.5 overflow-x-auto">
        <div class="flex flex-wrap items-center justify-between gap-2 mb-2 mono text-[11px] text-[var(--muted-foreground)]">
          <span>
            <Show
              when={sel()}
              fallback="Tap crate to inspect edges · Double-tap to open"
            >
              Selected: <strong class="text-[var(--foreground)]">{sel()}</strong>
            </Show>
          </span>
          <Show when={sel()}>
            <button
              type="button"
              class="d-badge clickable"
              onClick={() => {
                setSelectedGraphCrate(null);
                setInspector(null);
              }}
            >
              Clear
            </button>
          </Show>
        </div>
        <svg width={g.width} height={g.height} viewBox={`0 0 ${g.width} ${g.height}`}>
          <For each={idx().crateEdges}>
            {(ed) => {
              const p1 = g.pos.get(ed.from);
              const p2 = g.pos.get(ed.to);
              if (!p1 || !p2) return null;
              const x1 = p1.x + g.nodeW / 2;
              const y1 = p1.y + g.nodeH;
              const x2 = p2.x + g.nodeW / 2;
              const y2 = p2.y;
              const active = sel() && (ed.from === sel() || ed.to === sel());
              const dim = sel() && !active;
              const stroke = active
                ? ed.from === sel()
                  ? "var(--c-cmd)"
                  : "var(--c-value)"
                : "var(--border-strong)";
              const cy = (y1 + y2) / 2;
              return (
                <path
                  d={`M${x1},${y1} C${x1},${cy} ${x2},${cy} ${x2},${y2}`}
                  fill="none"
                  stroke={stroke}
                  stroke-width={active ? 2 : 1}
                  opacity={dim ? 0.08 : active ? 0.95 : 0.32}
                />
              );
            }}
          </For>
          <For each={Array.from(g.pos.entries())}>
            {([name, p]) => {
              const isSel = () => name === sel();
              const connected = () =>
                !sel() ||
                isSel() ||
                idx().crateEdgeMap.has(`${sel()}->${name}`) ||
                idx().crateEdgeMap.has(`${name}->${sel()}`);
              return (
                <g
                  style={{ cursor: "pointer", opacity: connected() ? 1 : 0.25 }}
                  onClick={() => {
                    setSelectedGraphCrate(name);
                    setInspector({ type: "crateEdge", crate: name });
                  }}
                  onDblClick={() =>
                    idx().crateByName.has(name)
                      ? navigate({ view: "crate", crate: name })
                      : navigate({ view: "caller", crate: name })
                  }
                >
                  <rect
                    x={p.x}
                    y={p.y}
                    width={g.nodeW}
                    height={g.nodeH}
                    rx="5"
                    fill={
                      isSel()
                        ? "var(--accent-bg)"
                        : p.ext
                          ? "var(--c-warn-bg)"
                          : "var(--background)"
                    }
                    stroke={
                      isSel()
                        ? "var(--accent)"
                        : p.ext
                          ? "var(--c-warn-bd)"
                          : "var(--border-strong)"
                    }
                    stroke-width={isSel() ? 2 : 1}
                  />
                  <text
                    x={p.x + 8}
                    y={p.y + 15}
                    font-family="ui-monospace, monospace"
                    font-size="11"
                    font-weight="600"
                    fill="var(--foreground)"
                  >
                    {name.length > 21 ? `${name.slice(0, 20)}…` : name}
                  </text>
                  <text
                    x={p.x + 8}
                    y={p.y + 29}
                    font-family="ui-monospace, monospace"
                    font-size="9.5"
                    fill="var(--muted-foreground)"
                  >
                    {p.sub}
                  </text>
                </g>
              );
            }}
          </For>
        </svg>
      </div>
    );
  }

  // ── Page Views ──────────────────────────────────────────────────────────
  function LandscapeView() {
    const extList = createMemo(() =>
      Array.from(idx().externalCallers.entries()).sort((a, b) => b[1].length - a[1].length),
    );
    const layers = createMemo(() => {
      const seen = new Set<string>();
      for (const c of idx().crates) seen.add(c.layer);
      const order = ["domain", "app", "ingress", "lib", "adapter", "unknown"];
      return order.filter((l) => seen.has(l));
    });

    return (
      <div>
        <div class="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-7 gap-2 mb-5">
          {[
            { v: idx().summary.crates, l: "Crates", nav: "landscape" as const, c: "" },
            { v: idx().summary.entities, l: "Entities", nav: "entities" as const, c: "var(--c-entity)" },
            { v: idx().summary.values, l: "Values", nav: "values" as const, c: "var(--c-value)" },
            { v: idx().summary.events, l: "Events", nav: "events" as const, c: "var(--c-event)" },
            { v: idx().summary.commands, l: "Commands", nav: "commands" as const, c: "var(--c-cmd)" },
            { v: idx().summary.tables, l: "SQL Tables", nav: "schema" as const, c: "var(--c-sql)" },
            { v: idx().summary.warnings, l: "Warnings", nav: "warnings" as const, c: "var(--c-warn)" },
          ].map((m) => (
            <button
              type="button"
              onClick={() => navigate({ view: m.nav })}
              class="p-2.5 rounded-md border bg-[var(--surface)] hover:border-[var(--accent)] hover:bg-[var(--accent-bg)] text-left transition-colors cursor-pointer"
            >
              <div class="mono text-xl font-bold leading-tight" style={{ color: m.c || undefined }}>
                {m.v}
              </div>
              <div class="text-[11px] text-[var(--muted-foreground)] mt-0.5 font-medium">
                {m.l}
              </div>
            </button>
          ))}
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2 pb-1.5 mb-3.5 border-b">
          <div class="flex items-center gap-2 font-bold text-[13.5px]">
            <span>Crates</span>
            <span class="mono text-[11px] font-medium text-[var(--subtle)]">
              {idx().crates.length} · {idx().crateEdges.length} edges
            </span>
          </div>
          <div class="inline-flex p-0.5 rounded border bg-[var(--sidebar)] mono text-[11px]">
            <button
              type="button"
              class={`px-2 py-0.5 rounded cursor-pointer ${landscapeMode() === "grid" ? "bg-[var(--background)] font-semibold" : "text-[var(--muted-foreground)]"}`}
              onClick={() => setLandscapeMode("grid")}
            >
              Grid
            </button>
            <button
              type="button"
              class={`px-2 py-0.5 rounded cursor-pointer ${landscapeMode() === "graph" ? "bg-[var(--background)] font-semibold" : "text-[var(--muted-foreground)]"}`}
              onClick={() => setLandscapeMode("graph")}
            >
              Dependency Graph
            </button>
          </div>
        </div>

        <Show when={landscapeMode() === "grid"} fallback={<DependencyGraph />}>
          <For each={layers()}>
            {(layer) => {
              const crates = () => idx().crates.filter((c) => c.layer === layer);
              return (
                <section class="mb-6">
                  <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13px]">
                    <span>{layer}</span>
                    <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                      {crates().length}
                    </span>
                  </div>
                  <div class="crate-grid">
                    <For each={crates()}>
                      {(c) => {
                        const ents = () => Object.values(c.entities);
                        const vals = () => Object.values(c.values ?? {});
                        const evCnt = () => ents().reduce((s, e) => s + e.events.length, 0);
                        const cmdCnt = () =>
                          ents().reduce((s, e) => s + Object.keys(e.commands).length, 0);
                        return (
                          <div class="rounded-md border bg-[var(--background)] p-3 flex flex-col gap-2 hover:border-[var(--border-strong)]">
                            <div class="flex items-baseline justify-between gap-2">
                              <button
                                type="button"
                                class="mono font-bold text-[13px] hover:text-[var(--accent)] hover:underline text-left cursor-pointer"
                                onClick={() => navigate({ view: "crate", crate: c.name })}
                              >
                                {c.name}
                              </button>
                              <span class="mono text-[10.5px] text-[var(--subtle)] truncate">
                                {c.path}
                              </span>
                            </div>
                            <div class="flex flex-wrap gap-2 mono text-[11px] text-[var(--muted-foreground)]">
                              <span>{ents().length} entities</span>
                              <span>{vals().length} values</span>
                              <Show when={evCnt() > 0}>
                                <span>{evCnt()} events</span>
                              </Show>
                              <Show when={cmdCnt() > 0}>
                                <span>{cmdCnt()} cmds</span>
                              </Show>
                            </div>
                            <div class="flex flex-wrap gap-1">
                              <Show
                                when={ents().length > 0}
                                fallback={
                                  <>
                                    <For each={vals().slice(0, 5)}>
                                      {(v) => (
                                        <button
                                          type="button"
                                          class="d-badge value clickable"
                                          onClick={() =>
                                            navigate({ view: "value", crate: c.name, name: v.name })
                                          }
                                        >
                                          {v.name}
                                        </button>
                                      )}
                                    </For>
                                    <Show when={vals().length > 5}>
                                      <button
                                        type="button"
                                        class="d-badge clickable"
                                        onClick={() => navigate({ view: "crate", crate: c.name })}
                                      >
                                        +{vals().length - 5}
                                      </button>
                                    </Show>
                                  </>
                                }
                              >
                                <For each={ents()}>
                                  {(e) => (
                                    <button
                                      type="button"
                                      class="d-badge entity clickable"
                                      onClick={() =>
                                        navigate({ view: "entity", crate: c.name, name: e.name })
                                      }
                                    >
                                      {e.name}
                                    </button>
                                  )}
                                </For>
                              </Show>
                            </div>
                          </div>
                        );
                      }}
                    </For>
                  </div>
                </section>
              );
            }}
          </For>
        </Show>

        <Show when={extList().length > 0}>
          <section class="mt-6">
            <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13px]">
              <span>External Callers</span>
              <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                {extList().length}
              </span>
            </div>
            <div class="flex flex-wrap gap-1.5">
              <For each={extList()}>
                {([name, calls]) => (
                  <button
                    type="button"
                    class="d-badge clickable"
                    onClick={() => navigate({ view: "caller", crate: name })}
                  >
                    {name} · {calls.length} calls
                  </button>
                )}
              </For>
            </div>
          </section>
        </Show>
      </div>
    );
  }

  function CrateView(p: { crateName: string }) {
    const crate = () => idx().crateByName.get(p.crateName);
    const ents = createMemo(() =>
      idx().entities.filter((e) => e.crateName === p.crateName),
    );
    const svcs = createMemo(() =>
      idx().services.filter((s) => s.crateName === p.crateName),
    );
    const effs = createMemo(() =>
      idx().effects.filter((ef) => ef.crateName === p.crateName),
    );
    const vals = createMemo(() =>
      idx().values.filter((v) => v.crateName === p.crateName),
    );
    const filteredVals = createMemo(() => {
      const q = crateValQ().trim().toLowerCase();
      const k = crateValKind();
      return vals().filter((v) => {
        if (k === "struct" && v.model.kind !== "struct") return false;
        if (k === "enum" && v.model.kind !== "enum") return false;
        if (k === "rules" && !v.hasRules) return false;
        if (k === "shared" && (v.model.used_by?.length ?? 0) < 2) return false;
        if (q && !v.model.name.toLowerCase().includes(q)) return false;
        return true;
      });
    });
    const inEdges = createMemo(() =>
      idx().crateEdges.filter((ed) => ed.to === p.crateName),
    );
    const outEdges = createMemo(() =>
      idx().crateEdges.filter((ed) => ed.from === p.crateName),
    );
    const crateTables = createMemo(() => {
      const s = new Set<string>();
      for (const e of ents()) e.matchedTables.forEach((t) => s.add(t));
      return Array.from(s).sort();
    });

    return (
      <Show when={crate()} fallback={<div class="mono">Crate not found</div>}>
        {(c) => (
          <div>
            <div class="pb-3.5 mb-5 border-b">
              <div class="flex items-baseline flex-wrap gap-2 mono">
                <span class="text-[15px] font-semibold" style={{ color: "var(--c-kw)" }}>
                  crate
                </span>
                <span class="text-[21px] font-bold tracking-tight">{c().name}</span>
              </div>
              <div class="flex flex-wrap items-center gap-1.5 mt-2">
                <span class="d-badge">{c().layer}</span>
                <span class="d-badge">{c().path}</span>
                <span class="d-badge entity">{ents().length} entities</span>
                <Show when={svcs().length > 0}>
                  <span class="d-badge service">{svcs().length} services</span>
                </Show>
                <Show when={effs().length > 0}>
                  <span class="d-badge effect">{effs().length} effects</span>
                </Show>
                <span class="d-badge value">{vals().length} values</span>
                <Show when={crateTables().length > 0}>
                  <span class="d-badge sql">{crateTables().length} tables</span>
                </Show>
              </div>
            </div>

            <Show when={ents().length > 0}>
              <section class="mb-6">
                <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                  <span>Entities</span>
                  <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                    {ents().length}
                  </span>
                </div>
                <div class="d-table-wrap">
                  <table class="d-table">
                    <thead>
                      <tr>
                        <th>Entity</th>
                        <th>ID</th>
                        <th>Events</th>
                        <th>Commands</th>
                        <th>Publishes</th>
                        <th>Repo</th>
                        <th>Callers</th>
                        <th>Source</th>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={ents()}>
                        {(e) => (
                          <tr
                            class="cursor-pointer"
                            onClick={() =>
                              navigate({ view: "entity", crate: e.crateName, name: e.model.name })
                            }
                          >
                            <td class="mono whitespace-nowrap">
                              <span style={{ color: "var(--c-kw)" }}>{visStr(e.model.vis)}</span>{" "}
                              <span class="font-bold" style={{ color: "var(--c-entity)" }}>
                                {e.model.name}
                              </span>
                            </td>
                            <td class="mono">{e.model.id_type ?? "—"}</td>
                            <td>
                              <span class="d-badge event">{e.model.events.length}</span>
                            </td>
                            <td>
                              <span class="d-badge cmd">{e.cmds.length}</span>
                            </td>
                            <td>
                              <Show
                                when={e.model.public_events.length > 0}
                                fallback={<span class="text-[var(--subtle)]">—</span>}
                              >
                                <span class="d-badge pub">{e.model.public_events.length}</span>
                              </Show>
                            </td>
                            <td class="mono">{e.model.persistence?.repo_name ?? "—"}</td>
                            <td class="mono text-right">{e.model.used_by.length}</td>
                            <td>
                              <SourceLinks
                                payload={props.payload}
                                loc={sm().entity(e.crateName, e.model.name)}
                              />
                            </td>
                          </tr>
                        )}
                      </For>
                    </tbody>
                  </table>
                </div>
              </section>
            </Show>

            <Show when={svcs().length > 0}>
              <section class="mb-6">
                <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                  <span>Services</span>
                  <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                    {svcs().length}
                  </span>
                </div>
                <div class="d-table-wrap">
                  <table class="d-table">
                    <thead>
                      <tr>
                        <th>Service</th>
                        <th>Kind</th>
                        <th>Deps</th>
                        <th>Ops</th>
                        <th>Queries</th>
                        <th>Source</th>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={svcs()}>
                        {(s) => (
                          <tr
                            class="cursor-pointer"
                            onClick={() =>
                              navigate({ view: "service", crate: s.crateName, name: s.model.name })
                            }
                          >
                            <td class="mono whitespace-nowrap">
                              <span style={{ color: "var(--c-kw)" }}>{visStr(s.model.vis)}</span>{" "}
                              <span class="font-bold" style={{ color: "var(--c-service)" }}>
                                {s.model.name}
                              </span>
                            </td>
                            <td>
                              <span class="d-badge">{s.model.kind}</span>
                            </td>
                            <td class="mono text-right">{s.model.dependencies?.length ?? 0}</td>
                            <td class="mono text-right">{s.operations.length}</td>
                            <td class="mono text-right">{s.queries.length}</td>
                            <td>
                              <SourceLinks
                                payload={props.payload}
                                loc={sm().service(s.crateName, s.model.name)}
                              />
                            </td>
                          </tr>
                        )}
                      </For>
                    </tbody>
                  </table>
                </div>
              </section>
            </Show>

            <Show when={effs().length > 0}>
              <section class="mb-6">
                <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                  <span>Effects</span>
                  <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                    {effs().length}
                  </span>
                </div>
                <div class="d-table-wrap">
                  <table class="d-table">
                    <thead>
                      <tr>
                        <th>Effect</th>
                        <th>Host</th>
                        <th>Caps</th>
                        <th>Authz</th>
                        <th>Steps</th>
                        <th>Source</th>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={effs()}>
                        {(ef) => (
                          <tr
                            class="cursor-pointer"
                            onClick={() =>
                              navigate({ view: "effect", crate: ef.crateName, name: ef.model.name })
                            }
                          >
                            <td class="mono whitespace-nowrap">
                              <span style={{ color: "var(--c-kw)" }}>{visStr(ef.model.vis)}</span>{" "}
                              <span class="font-bold" style={{ color: "var(--c-effect)" }}>
                                {ef.model.name}
                              </span>
                            </td>
                            <td>
                              <span class="d-badge effect">{effectHostLabel(ef.model.host)}</span>
                            </td>
                            <td class="mono text-[11px]">
                              {ef.model.io}
                              {ef.model.pause === "may_pause" ? " · pause" : ""}
                            </td>
                            <td class="mono text-right">{ef.authzCount}</td>
                            <td class="mono text-right">{ef.stepCount}</td>
                            <td>
                              <SourceLinks
                                payload={props.payload}
                                loc={sm().effect(ef.crateName, ef.model.name)}
                              />
                            </td>
                          </tr>
                        )}
                      </For>
                    </tbody>
                  </table>
                </div>
              </section>
            </Show>

            <Show when={vals().length > 0}>
              <section class="mb-6">
                <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                  <span>Value Objects</span>
                  <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                    {filteredVals().length} / {vals().length}
                  </span>
                </div>
                <div class="flex flex-wrap items-center gap-1.5 mb-3">
                  <input
                    type="text"
                    value={crateValQ()}
                    onInput={(e) => setCrateValQ(e.currentTarget.value)}
                    placeholder="Filter values..."
                    class="h-7 px-2.5 rounded border bg-[var(--background)] mono text-[11.5px] focus:outline-none focus:border-[var(--accent)] w-full sm:w-56"
                  />
                  {[
                    ["all", `All (${vals().length})`],
                    ["struct", `struct (${vals().filter((v) => v.model.kind === "struct").length})`],
                    ["enum", `enum (${vals().filter((v) => v.model.kind === "enum").length})`],
                    ["rules", `with rules (${vals().filter((v) => v.hasRules).length})`],
                    [
                      "shared",
                      `shared ≥2 (${vals().filter((v) => (v.model.used_by?.length ?? 0) >= 2).length})`,
                    ],
                  ].map(([k, lbl]) => (
                    <button
                      type="button"
                      class={`px-2.5 py-0.5 rounded-full border mono text-[11px] cursor-pointer ${
                        crateValKind() === k
                          ? "bg-[var(--accent-bg)] border-[var(--accent-border)] text-[var(--accent)] font-semibold"
                          : "bg-[var(--surface)] text-[var(--muted-foreground)]"
                      }`}
                      onClick={() => setCrateValKind(k)}
                    >
                      {lbl}
                    </button>
                  ))}
                </div>
                <div class="d-table-wrap">
                  <table class="d-table">
                    <thead>
                      <tr>
                        <th>Value</th>
                        <th>Kind</th>
                        <th>Shape</th>
                        <th>Methods</th>
                        <th>Guards</th>
                        <th>Used by</th>
                        <th>Source</th>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={filteredVals()}>
                        {(v) => (
                          <tr
                            class="cursor-pointer"
                            onClick={() =>
                              navigate({ view: "value", crate: v.crateName, name: v.model.name })
                            }
                          >
                            <td class="mono whitespace-nowrap">
                              <span style={{ color: "var(--c-kw)" }}>{visStr(v.model.vis)}</span>{" "}
                              <span class="font-bold" style={{ color: "var(--c-value)" }}>
                                {v.model.name}
                              </span>
                            </td>
                            <td>
                              <span class="d-badge">{v.model.kind}</span>
                            </td>
                            <td class="mono">
                              {v.model.kind === "enum"
                                ? `${v.model.variants?.length ?? 0} variants`
                                : `${v.model.fields?.length ?? 0} fields`}
                            </td>
                            <td class="mono text-right">{v.methodCount || "—"}</td>
                            <td>
                              <Show
                                when={v.guardCount > 0}
                                fallback={<span class="text-[var(--subtle)]">—</span>}
                              >
                                <span class="d-badge reject">{v.guardCount}</span>
                              </Show>
                            </td>
                            <td class="mono">
                              <Show
                                when={(v.model.used_by?.length ?? 0) > 0}
                                fallback={<span class="text-[var(--subtle)]">—</span>}
                              >
                                <span class="d-badge">× {v.model.used_by!.length}</span>
                              </Show>
                            </td>
                            <td>
                              <SourceLinks
                                payload={props.payload}
                                loc={sm().value(v.crateName, v.model.name)}
                              />
                            </td>
                          </tr>
                        )}
                      </For>
                    </tbody>
                  </table>
                </div>
              </section>
            </Show>

            <Show when={inEdges().length > 0 || outEdges().length > 0}>
              <section class="mb-6">
                <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                  <span>Cross-Crate References</span>
                  <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                    ← {inEdges().length} · → {outEdges().length}
                  </span>
                </div>
                <div class="cross-crate-grid">
                  <div class="sig-block">
                    <div class="text-[10px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1.5">
                      Used by ({inEdges().length})
                    </div>
                    <div class="flex flex-wrap gap-1.5">
                      <For each={inEdges()} fallback={<span class="text-[var(--subtle)]">—</span>}>
                        {(ed) => (
                          <button
                            type="button"
                            class={`d-badge clickable ${idx().crateByName.has(ed.from) ? "" : "warn"}`}
                            onClick={() =>
                              idx().crateByName.has(ed.from)
                                ? navigate({ view: "crate", crate: ed.from })
                                : navigate({ view: "caller", crate: ed.from })
                            }
                          >
                            {ed.from} ({ed.reasons.length})
                          </button>
                        )}
                      </For>
                    </div>
                  </div>
                  <div class="sig-block">
                    <div class="text-[10px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1.5">
                      Depends on ({outEdges().length})
                    </div>
                    <div class="flex flex-wrap gap-1.5">
                      <For each={outEdges()} fallback={<span class="text-[var(--subtle)]">—</span>}>
                        {(ed) => (
                          <button
                            type="button"
                            class="d-badge clickable"
                            onClick={() => navigate({ view: "crate", crate: ed.to })}
                          >
                            {ed.to} ({ed.reasons.length})
                          </button>
                        )}
                      </For>
                    </div>
                  </div>
                </div>
              </section>
            </Show>

            <Show when={crateTables().length > 0}>
              <section>
                <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                  <span>SQL Tables</span>
                  <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                    {crateTables().length}
                  </span>
                </div>
                <div class="flex flex-wrap gap-1.5">
                  <For each={crateTables()}>
                    {(tn) => (
                      <button
                        type="button"
                        class="d-badge sql clickable"
                        onClick={() => navigate({ view: "table", name: tn })}
                      >
                        {tn}
                      </button>
                    )}
                  </For>
                </div>
              </section>
            </Show>
          </div>
        )}
      </Show>
    );
  }

  function EntityView(p: { crateName: string; entityName: string }) {
    const ie = () => idx().entityByKey.get(`${p.crateName}::${p.entityName}`);

    return (
      <Show when={ie()} fallback={<div class="mono">Entity not found</div>}>
        {(entity) => {
          const e = () => entity().model;
          const queries = createMemo(() => Object.values(e().queries));
          const customFns = createMemo(() =>
            Object.values(e().persistence?.custom_fns ?? {}),
          );
          const knownMethods = createMemo(() => {
            const s = new Set<string>(["create"]);
            for (const k of Object.keys(e().commands)) s.add(k);
            for (const k of Object.keys(e().guards)) s.add(k);
            for (const k of Object.keys(e().factories)) s.add(k);
            for (const k of Object.keys(e().queries)) s.add(k);
            return s;
          });
          const orphanCallers = createMemo(() =>
            e().used_by
              .map((u, idx) => ({ u, idx }))
              .filter((x) => !knownMethods().has(x.u.method)),
          );

          return (
            <div>
              {/* Header */}
              <div class="flex flex-wrap items-start justify-between gap-3 pb-3.5 mb-5 border-b">
                <div class="min-w-0">
                  <div class="flex items-baseline flex-wrap gap-2 mono">
                    <span class="text-[15px] font-semibold" style={{ color: "var(--c-kw)" }}>
                      {visStr(e().vis)} entity
                    </span>
                    <span
                      class="text-[21px] font-bold tracking-tight break-all"
                      style={{ color: "var(--c-entity)" }}
                    >
                      {e().name}
                    </span>
                  </div>
                  <div class="flex flex-wrap items-center gap-1.5 mt-2">
                    <button
                      type="button"
                      class="d-badge clickable"
                      onClick={() => navigate({ view: "crate", crate: entity().crateName })}
                    >
                      {entity().crateName}
                    </button>
                    <Show when={e().id_type}>
                      <span class="d-badge">
                        id: <TypeRef ty={e().id_type!} crateName={entity().crateName} />
                      </span>
                    </Show>
                    <Show when={e().event_enum}>
                      <span class="d-badge event">events: {e().event_enum}</span>
                    </Show>
                    <Show when={e().snapshot_type}>
                      <span class="d-badge">snapshot: {e().snapshot_type}</span>
                    </Show>
                    <Show when={e().persistence}>
                      <button
                        type="button"
                        class="d-badge sql clickable"
                        onClick={() => scrollToSection("sec-persistence")}
                      >
                        {e().persistence!.repo_name}
                      </button>
                    </Show>
                    <Show when={e().event_order_incomplete}>
                      <span class="d-badge warn">order: incomplete</span>
                    </Show>
                  </div>
                </div>
                <SourceLinks
                  payload={props.payload}
                  loc={sm().entity(entity().crateName, e().name)}
                />
              </div>

              {/* 1. State (Fields + Nested) */}
              <section class="mb-6 scroll-mt-4" id="sec-fields">
                <div class="flex items-center justify-between gap-2 pb-1.5 mb-2.5 border-b">
                  <div class="flex items-center gap-2 font-bold text-[13.5px]">
                    <span>State</span>
                    <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                      {e().fields.length} fields
                      {e().nested.length > 0 ? ` · ${e().nested.length} nested` : ""}
                    </span>
                  </div>
                </div>
                <div class="sig-block">
                  <div>
                    <span style={{ color: "var(--c-kw)", "font-weight": 500 }}>
                      {visStr(e().vis)} struct
                    </span>{" "}
                    <span style={{ color: "var(--c-entity)", "font-weight": 600 }}>
                      {e().name}
                    </span>{" "}
                    {"{"}
                  </div>
                  <For each={e().fields}>
                    {(f) => (
                      <div class="flex items-baseline justify-between gap-2 pl-4">
                        <div class="min-w-0 break-words">
                          <span style={{ color: "var(--c-kw)" }}>{visStr(f.vis)}</span>{" "}
                          <span class="font-medium">{f.name}</span>:{" "}
                          <TypeRef ty={f.ty} crateName={entity().crateName} />,
                          <Show when={f.is_optional}>
                            {" "}
                            <span class="d-badge">optional</span>
                          </Show>
                          <Show when={f.is_default}>
                            {" "}
                            <span class="d-badge">default</span>
                          </Show>
                        </div>
                        <SourceLinks
                          payload={props.payload}
                          loc={sm().field(entity().crateName, e().name, f.name)}
                          compact
                        />
                      </div>
                    )}
                  </For>
                  <For each={e().nested}>
                    {(n) => (
                      <div class="flex items-baseline justify-between gap-2 pl-4">
                        <div>
                          <span style={{ color: "var(--c-kw)" }}>nested</span>{" "}
                          <span class="font-medium">{n.field}</span>:{" "}
                          <TypeRef ty={n.child_type} crateName={entity().crateName} />,
                          <Show when={n.soft_delete}>
                            {" "}
                            <span class="d-badge warn">soft_delete</span>
                          </Show>
                        </div>
                        <SourceLinks
                          payload={props.payload}
                          loc={sm().nested(entity().crateName, e().name, n.field)}
                          compact
                        />
                      </div>
                    )}
                  </For>
                  <div>{"}"}</div>
                </div>
              </section>

              {/* 2. Events & Lifecycle */}
              <section class="mb-6 scroll-mt-4" id="sec-lifecycle">
                <div class="flex flex-wrap items-center justify-between gap-2 pb-1.5 mb-2.5 border-b">
                  <div class="flex items-center gap-2 font-bold text-[13.5px]">
                    <span>Events &amp; Lifecycle</span>
                    <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                      {e().events.length} events
                      {e().event_order.length > 0 ? ` · ${e().event_order.length} transitions` : ""}
                    </span>
                    <Show when={e().event_order_incomplete}>
                      <span class="d-badge warn">incomplete</span>
                    </Show>
                  </div>
                  <Show when={e().event_order.length > 0}>
                    <div class="inline-flex p-0.5 rounded border bg-[var(--sidebar)] mono text-[11px]">
                      {(["graph", "matrix", "list"] as const).map((m) => (
                        <button
                          type="button"
                          class={`px-2 py-0.5 rounded cursor-pointer capitalize ${
                            lifecycleMode() === m
                              ? "bg-[var(--background)] font-semibold"
                              : "text-[var(--muted-foreground)]"
                          }`}
                          onClick={() => setLifecycleMode(m)}
                        >
                          {m}
                        </button>
                      ))}
                    </div>
                  </Show>
                </div>

                <LifecycleView entity={entity()} />

                <div class="d-table-wrap" style={{ "margin-top": e().event_order.length ? "10px" : "0" }}>
                  <table class="d-table">
                    <thead>
                      <tr>
                        <th>Event</th>
                        <th>Payload</th>
                        <th>Emitted by</th>
                        <th>Apply</th>
                        <th>Publishes</th>
                        <th>Source</th>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={e().events}>
                        {(ev) => {
                          const meta = () => entity().eventMeta.get(ev.name)!;
                          const allTuple = () =>
                            ev.fields.length > 0 && ev.fields.every((f) => f.name.startsWith("_"));
                          return (
                            <tr
                              class="cursor-pointer"
                              style={{
                                background:
                                  focusedEvent() === ev.name ? "var(--accent-bg)" : undefined,
                              }}
                              onClick={() => {
                                setFocusedEvent(ev.name);
                                setInspector({ type: "event", entity: entity(), eventName: ev.name });
                              }}
                            >
                              <td class="mono whitespace-nowrap">
                                <span class="font-bold" style={{ color: "var(--c-event)" }}>
                                  {ev.name}
                                </span>
                              </td>
                              <td class="mono">
                                <Show
                                  when={ev.fields.length > 0}
                                  fallback={<span class="text-[var(--subtle)]">—</span>}
                                >
                                  <Show
                                    when={!allTuple()}
                                    fallback={
                                      <>
                                        (
                                        <For each={ev.fields}>
                                          {(f, i) => (
                                            <>
                                              <Show when={i() > 0}>, </Show>
                                              <TypeRef ty={f.ty} crateName={entity().crateName} />
                                            </>
                                          )}
                                        </For>
                                        )
                                      </>
                                    }
                                  >
                                    <For each={ev.fields}>
                                      {(f, i) => (
                                        <>
                                          <Show when={i() > 0}>, </Show>
                                          <span class="font-medium">{f.name}</span>:{" "}
                                          <TypeRef ty={f.ty} crateName={entity().crateName} />
                                        </>
                                      )}
                                    </For>
                                  </Show>
                                </Show>
                              </td>
                              <td>
                                <div class="flex flex-wrap gap-1">
                                  <For
                                    each={meta().emittedBy}
                                    fallback={<span class="text-[var(--subtle)]">—</span>}
                                  >
                                    {(x) =>
                                      x.kind === "create" ? (
                                        <button
                                          type="button"
                                          class="d-badge pub clickable"
                                          onClick={(evClick) => {
                                            evClick.stopPropagation();
                                            scrollToSection("sec-create");
                                          }}
                                        >
                                          {x.name}
                                        </button>
                                      ) : (
                                        <button
                                          type="button"
                                          class="d-badge cmd clickable"
                                          onClick={(evClick) => {
                                            evClick.stopPropagation();
                                            setInspector({
                                              type: "cmd",
                                              entity: entity(),
                                              fn: x.fn,
                                              nodeKind: entity().cmds.includes(x.fn)
                                                ? "cmd"
                                                : entity().factories.includes(x.fn)
                                                  ? "factory"
                                                  : "guard",
                                            });
                                          }}
                                        >
                                          {x.name}()
                                        </button>
                                      )
                                    }
                                  </For>
                                </div>
                              </td>
                              <td class="mono">
                                <Show
                                  when={meta().apply.length > 0}
                                  fallback={<span class="text-[var(--subtle)]">—</span>}
                                >
                                  <div class="flex flex-wrap items-baseline gap-1.5">
                                    <RustCodeBlock
                                      code={formatFieldChanges(meta().apply)}
                                      inline
                                    />
                                    <SourceLinks
                                      payload={props.payload}
                                      loc={sm().apply(entity().crateName, e().name, ev.name)}
                                      compact
                                    />
                                  </div>
                                </Show>
                              </td>
                              <td>
                                <Show
                                  when={meta().publishes.length > 0}
                                  fallback={<span class="text-[var(--subtle)]">—</span>}
                                >
                                  <div class="flex flex-wrap gap-1">
                                    <For each={meta().publishes}>
                                      {(pub) => (
                                        <span class="d-badge pub">
                                          {pub.target_event} [{pub.channel}]
                                        </span>
                                      )}
                                    </For>
                                  </div>
                                </Show>
                              </td>
                              <td>
                                <SourceLinks
                                  payload={props.payload}
                                  loc={sm().event(entity().crateName, e().name, ev.name)}
                                  compact
                                />
                              </td>
                            </tr>
                          );
                        }}
                      </For>
                    </tbody>
                  </table>
                </div>
              </section>

              {/* 3. Create */}
              <Show when={e().created_by}>
                {(cr) => {
                  const createCallers = createMemo(() =>
                    e().used_by
                      .map((u, idx) => ({ u, idx }))
                      .filter((x) => x.u.method === "create"),
                  );
                  return (
                    <section class="mb-6 scroll-mt-4" id="sec-create">
                      <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                        <span>Create</span>
                        <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                          {cr().builder_struct}
                        </span>
                      </div>
                      <div class="rounded-md border bg-[var(--background)] overflow-hidden">
                        <div class="flex flex-wrap items-center justify-between gap-2 px-3 py-2 bg-[var(--code-bg)] border-b mono text-[12px]">
                          <div>
                            <span style={{ color: "var(--c-kw)", "font-weight": 500 }}>create</span>{" "}
                            <span class="font-bold" style={{ color: "var(--c-pub)" }}>
                              {cr().builder_struct}
                            </span>
                          </div>
                          <div class="flex items-center gap-1.5">
                            <SourceLinks
                              payload={props.payload}
                              loc={sm().create(
                                entity().crateName,
                                e().name,
                                cr().builder_struct,
                              )}
                            />
                          </div>
                        </div>
                        <div class="px-3 py-2 flex flex-col gap-1.5">
                          <Show when={cr().fields.length > 0}>
                            <div class="rule-row">
                              <span class="rule-tag needs">needs</span>
                              <div class="min-w-0 break-words">
                                <For each={cr().fields}>
                                  {(f, i) => (
                                    <>
                                      <Show when={i() > 0}>, </Show>
                                      <span class="font-medium">{f.name}</span>:{" "}
                                      <TypeRef ty={f.ty} crateName={entity().crateName} />
                                      <Show when={f.is_start_fn}>
                                        {" "}
                                        <span class="d-badge">start_fn</span>
                                      </Show>
                                      <Show when={f.is_optional}>
                                        {" "}
                                        <span class="d-badge">optional</span>
                                      </Show>
                                      <Show when={f.has_default}>
                                        {" "}
                                        <span class="d-badge">default</span>
                                      </Show>
                                    </>
                                  )}
                                </For>
                              </div>
                            </div>
                          </Show>
                          <For each={cr().guards}>
                            {(g, i) => (
                              <GuardLine
                                guard={g}
                                loc={sm().createReject(
                                  entity().crateName,
                                  e().name,
                                  i(),
                                  g.rejection,
                                )}
                              />
                            )}
                          </For>
                          <For each={cr().initial_events}>
                            {(em, i) => (
                              <div class="rule-row">
                                <span class="rule-tag emit">emit</span>
                                <div class="min-w-0 break-words flex flex-wrap items-baseline gap-x-1.5 gap-y-1">
                                  <span
                                    class="ty-link font-semibold"
                                    style={{ color: "var(--c-event)" }}
                                    onClick={() =>
                                      setInspector({
                                        type: "event",
                                        entity: entity(),
                                        eventName: em.variant,
                                      })
                                    }
                                  >
                                    {em.variant}
                                  </span>
                                  <Show when={em.fields.length > 0}>
                                    <RustCodeBlock code={formatEmittedFields(em)} inline />
                                  </Show>
                                  <Show when={em.condition}>
                                    <span style={{ color: "var(--c-kw)", "font-weight": 500 }}>
                                      when
                                    </span>
                                    <RustCodeBlock code={em.condition!} inline />
                                  </Show>
                                  <SourceLinks
                                    payload={props.payload}
                                    loc={sm().createEmit(
                                      entity().crateName,
                                      e().name,
                                      i(),
                                      em.variant,
                                    )}
                                    compact
                                  />
                                </div>
                              </div>
                            )}
                          </For>
                        </div>
                        <InlineCallersStrip entity={entity()} callers={createCallers()} />
                      </div>
                    </section>
                  );
                }}
              </Show>

              {/* 4. Commands / Assertions / Factories / Other Methods */}
              <EntityMethodSection
                id="sec-cmds"
                title="Commands"
                entity={entity()}
                methods={entity().cmds}
                nodeKind="cmd"
                accentColor="var(--c-cmd)"
              />
              <EntityMethodSection
                id="sec-asserts"
                title="Assertions"
                entity={entity()}
                methods={entity().asserts}
                nodeKind="guard"
                accentColor="var(--c-reject)"
              />
              <EntityMethodSection
                id="sec-factories"
                title="Factories"
                entity={entity()}
                methods={entity().factories}
                nodeKind="factory"
                accentColor="var(--c-pub)"
              />
              <EntityMethodSection
                id="sec-other-fns"
                title="Methods"
                entity={entity()}
                methods={entity().otherFns}
                nodeKind="guard"
                accentColor="var(--foreground)"
              />

              {/* 5. Queries & Ord (Formatted Rust code blocks + inline callers!) */}
              <Show when={queries().length > 0 || e().ordering}>
                <section class="mb-6 scroll-mt-4" id="sec-queries">
                  <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                    <span>Queries{e().ordering ? " & Ord" : ""}</span>
                    <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                      {queries().length}
                    </span>
                  </div>
                  <div class="flex flex-col gap-2">
                    <For each={queries()}>
                      {(q) => {
                        const callers = createMemo(() =>
                          e().used_by
                            .map((u, idx) => ({ u, idx }))
                            .filter((x) => x.u.method === q.name),
                        );
                        return (
                          <div
                            id={`fn-${q.name}`}
                            class="rounded-md border bg-[var(--background)] overflow-hidden scroll-mt-4"
                          >
                            <div class="fn-card-head">
                              <FnSignature
                                vis={visStr(q.vis)}
                                name={q.name}
                                params={q.params}
                                returnType={q.return_type}
                                renderType={(ty) => <TypeRef ty={ty} crateName={entity().crateName} />}
                              />
                              <div class="fn-card-actions">
                                <SourceLinks
                                  payload={props.payload}
                                  loc={sm().method(
                                    "query",
                                    entity().crateName,
                                    e().name,
                                    q.name,
                                  )}
                                />
                              </div>
                            </div>
                            <div class="px-3 py-2">
                              <RustCodeBlock code={q.rule} />
                            </div>
                            <InlineCallersStrip entity={entity()} callers={callers()} />
                          </div>
                        );
                      }}
                    </For>
                    <Show when={e().ordering}>
                      <div class="rounded-md border bg-[var(--background)] overflow-hidden">
                        <div class="flex flex-wrap items-center justify-between gap-2 px-3 py-2 bg-[var(--code-bg)] border-b mono text-[12px]">
                          <div>
                            <span style={{ color: "var(--c-kw)", "font-weight": 500 }}>
                              impl Ord for
                            </span>{" "}
                            <span style={{ color: "var(--c-entity)", "font-weight": 600 }}>
                              {e().name}
                            </span>
                          </div>
                          <SourceLinks
                            payload={props.payload}
                            loc={sm().ord(entity().crateName, e().name)}
                          />
                        </div>
                        <div class="px-3 py-2">
                          <RustCodeBlock code={e().ordering!} />
                        </div>
                      </div>
                    </Show>
                  </div>
                </section>
              </Show>

              {/* Orphan callers only if referencing methods not shown above (e.g. plain getters) */}
              <Show when={orphanCallers().length > 0}>
                <section class="mb-6 scroll-mt-4" id="sec-other-callers">
                  <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                    <span>Other Callers</span>
                    <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                      {orphanCallers().length}
                    </span>
                  </div>
                  <div class="flex flex-wrap gap-1.5 mono text-[11px]">
                    <For each={orphanCallers()}>
                      {({ u, idx: uIdx }) => (
                        <span class="inline-flex items-center gap-1 px-2 py-1 rounded border bg-[var(--surface)]">
                          <span class="text-[var(--subtle)]">{u.caller_crate}::</span>
                          <span class="font-medium">{u.caller_name}</span>
                          <span class="text-[var(--subtle)]">→ {u.method}()</span>
                          <SourceLinks
                            payload={props.payload}
                            loc={sm().usedBy(entity().crateName, e().name, uIdx)}
                            compact
                          />
                        </span>
                      )}
                    </For>
                  </div>
                </section>
              </Show>

              {/* 7. Publishes */}
              <Show when={e().public_events.length > 0}>
                <section class="mb-6 scroll-mt-4" id="sec-publishes">
                  <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                    <span>Publishes</span>
                    <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                      {e().public_events.length}
                    </span>
                  </div>
                  <div class="d-table-wrap">
                    <table class="d-table">
                      <thead>
                        <tr>
                          <th>Source Event</th>
                          <th>Guard</th>
                          <th>Published Event</th>
                          <th>Channel</th>
                          <th>Source</th>
                        </tr>
                      </thead>
                      <tbody>
                        <For each={e().public_events}>
                          {(pub, i) => (
                            <tr>
                              <td class="mono">
                                <span
                                  class="ty-link"
                                  style={{ color: "var(--c-event)" }}
                                  onClick={() =>
                                    setInspector({
                                      type: "event",
                                      entity: entity(),
                                      eventName: pub.source_event,
                                    })
                                  }
                                >
                                  {pub.source_event}
                                </span>
                              </td>
                              <td class="mono">
                                <Show
                                  when={pub.guard}
                                  fallback={<span class="text-[var(--subtle)]">—</span>}
                                >
                                  <RustCodeBlock code={pub.guard!} inline />
                                </Show>
                              </td>
                              <td class="mono font-semibold" style={{ color: "var(--c-pub)" }}>
                                {pub.target_event}
                              </td>
                              <td>
                                <span class="d-badge pub">{pub.channel}</span>
                              </td>
                              <td>
                                <SourceLinks
                                  payload={props.payload}
                                  loc={sm().publishes(
                                    entity().crateName,
                                    e().name,
                                    i(),
                                    pub.target_event,
                                    pub.source_event,
                                  )}
                                  compact
                                />
                              </td>
                            </tr>
                          )}
                        </For>
                      </tbody>
                    </table>
                  </div>
                </section>
              </Show>

              {/* 8. Persistence + Custom Repo Fns + Matched SQL Tables */}
              <Show when={e().persistence}>
                {(pers) => (
                  <section class="mb-6 scroll-mt-4" id="sec-persistence">
                    <div class="flex flex-wrap items-center justify-between gap-2 pb-1.5 mb-2.5 border-b">
                      <div class="flex flex-wrap items-center gap-1.5 font-bold text-[13.5px]">
                        <span>Persistence</span>
                        <span class="d-badge sql">{pers().repo_name}</span>
                        <For each={formatRepoFlags(entity())}>
                          {(fl) => <span class="d-badge">{fl}</span>}
                        </For>
                      </div>
                      <SourceLinks
                        payload={props.payload}
                        loc={sm().repo(entity().crateName, e().name, pers().repo_name)}
                      />
                    </div>

                    <Show when={pers().columns.length > 0}>
                      <div class="d-table-wrap mb-3">
                        <table class="d-table">
                          <thead>
                            <tr>
                              <th>Column</th>
                              <th>Type</th>
                              <th>Attributes</th>
                              <th>Source</th>
                            </tr>
                          </thead>
                          <tbody>
                            <For each={pers().columns}>
                              {(col) => (
                                <tr>
                                  <td class="mono font-semibold">{col.name}</td>
                                  <td class="mono">
                                    <Show
                                      when={col.ty}
                                      fallback={<span class="text-[var(--subtle)]">?</span>}
                                    >
                                      <TypeRef ty={col.ty!} crateName={entity().crateName} />
                                    </Show>
                                  </td>
                                  <td>
                                    <div class="flex flex-wrap gap-1">
                                      <For
                                        each={formatColFlags(col)}
                                        fallback={<span class="text-[var(--subtle)]">—</span>}
                                      >
                                        {(fl) => (
                                          <span
                                            class={`d-badge ${
                                              fl.startsWith("virtual=")
                                                ? "mut"
                                                : fl === "immutable"
                                                  ? ""
                                                  : "sql"
                                            }`}
                                          >
                                            {fl}
                                          </span>
                                        )}
                                      </For>
                                    </div>
                                  </td>
                                  <td>
                                    <SourceLinks
                                      payload={props.payload}
                                      loc={sm().col(entity().crateName, e().name, col.name)}
                                      compact
                                    />
                                  </td>
                                </tr>
                              )}
                            </For>
                          </tbody>
                        </table>
                      </div>
                    </Show>

                    <Show when={customFns().length > 0}>
                      <div class="flex flex-col gap-2 mb-3">
                        <For each={customFns()}>
                          {(f: RepoCustomFnModel) => (
                            <div class="rounded-md border bg-[var(--background)] overflow-hidden">
                              <div class="fn-card-head">
                                <FnSignature
                                  vis={visStr(f.vis)}
                                  name={f.name}
                                  nameColor="var(--c-sql)"
                                  params={f.params}
                                  returnType={f.return_type}
                                  renderType={(ty) => (
                                    <TypeRef ty={ty} crateName={entity().crateName} />
                                  )}
                                />
                                <div class="fn-card-actions">
                                  <SourceLinks
                                    payload={props.payload}
                                    loc={sm().repoFn(entity().crateName, e().name, f.name)}
                                  />
                                </div>
                              </div>
                              <div class="px-3 py-2 flex flex-col gap-2">
                                <Show when={f.sql_queries && f.sql_queries.length > 0}>
                                  <For each={f.sql_queries}>
                                    {(sq) => <SqlCodeBlock sql={sq.sql} args={sq.args} />}
                                  </For>
                                </Show>
                                <Show when={(!f.sql_queries || f.sql_queries.length === 0) && f.body}>
                                  <RustCodeBlock code={f.body!} />
                                </Show>
                              </div>
                            </div>
                          )}
                        </For>
                      </div>
                    </Show>

                    <Show when={entity().matchedTables.length > 0}>
                      <div class="sig-block">
                        <div class="text-[10px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1.5">
                          SQL Tables
                        </div>
                        <div class="flex flex-wrap gap-1.5">
                          <For each={entity().matchedTables}>
                            {(tn) => {
                              const t = idx().tableByName.get(tn);
                              return (
                                <button
                                  type="button"
                                  class="d-badge sql clickable"
                                  onClick={() => navigate({ view: "table", name: tn })}
                                >
                                  {tn} ({t?.columns?.length ?? 0} cols · {t?.indexes?.length ?? 0}{" "}
                                  idx)
                                </button>
                              );
                            }}
                          </For>
                        </div>
                      </div>
                    </Show>
                  </section>
                )}
              </Show>
            </div>
          );
        }}
      </Show>
    );
  }

  function ValueView(p: { crateName: string; valueName: string }) {
    const iv = () => idx().valueByKey.get(`${p.crateName}::${p.valueName}`);

    return (
      <Show when={iv()} fallback={<div class="mono">Value object not found</div>}>
        {(val) => {
          const v = () => val().model;
          const allMethods = createMemo<
            Array<{
              nodeKind: "vcreate" | "vcmd" | "vassert" | "vfn";
              role: string;
              color: string;
              m: ValueMethodModel;
            }>
          >(() => [
            ...Object.values(v().constructors ?? {}).map((m) => ({
              nodeKind: "vcreate" as const,
              role: "create",
              color: "var(--c-pub)",
              m,
            })),
            ...Object.values(v().commands ?? {}).map((m) => ({
              nodeKind: "vcmd" as const,
              role: "cmd",
              color: "var(--c-cmd)",
              m,
            })),
            ...Object.values(v().assertions ?? {}).map((m) => ({
              nodeKind: "vassert" as const,
              role: "assert",
              color: "var(--c-reject)",
              m,
            })),
            ...Object.values(v().functions ?? {}).map((m) => ({
              nodeKind: "vfn" as const,
              role:
                m.return_type.startsWith("Result<") || m.return_type.includes("::Result<")
                  ? "fn"
                  : "query",
              color: "var(--foreground)",
              m,
            })),
          ]);

          return (
            <div>
              <div class="flex flex-wrap items-start justify-between gap-3 pb-3.5 mb-5 border-b">
                <div>
                  <div class="flex items-baseline flex-wrap gap-2 mono">
                    <span class="text-[15px] font-semibold" style={{ color: "var(--c-kw)" }}>
                      {visStr(v().vis)} {v().kind}
                    </span>
                    <span
                      class="text-[21px] font-bold tracking-tight break-all"
                      style={{ color: "var(--c-value)" }}
                    >
                      {v().name}
                    </span>
                  </div>
                  <div class="flex flex-wrap items-center gap-1.5 mt-2">
                    <button
                      type="button"
                      class="d-badge clickable"
                      onClick={() => navigate({ view: "crate", crate: val().crateName })}
                    >
                      {val().crateName}
                    </button>
                    <span class="d-badge">
                      {v().kind === "enum"
                        ? `${v().variants?.length ?? 0} variants`
                        : `${v().fields?.length ?? 0} fields`}
                    </span>
                    <Show when={allMethods().length > 0}>
                      <span class="d-badge">{allMethods().length} methods</span>
                    </Show>
                    <span class="d-badge">used by {v().used_by?.length ?? 0}</span>
                  </div>
                </div>
                <SourceLinks
                  payload={props.payload}
                  loc={sm().value(val().crateName, v().name)}
                />
              </div>

              {/* Definition */}
              <section class="mb-6 scroll-mt-4" id="sec-vdef">
                <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                  <span>{v().kind === "enum" ? "Variants" : "Fields"}</span>
                  <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                    {v().kind === "enum" ? (v().variants?.length ?? 0) : (v().fields?.length ?? 0)}
                  </span>
                </div>
                <div class="sig-block">
                  <div>
                    <span style={{ color: "var(--c-kw)", "font-weight": 500 }}>
                      {visStr(v().vis)} {v().kind}
                    </span>{" "}
                    <span style={{ color: "var(--c-value)", "font-weight": 600 }}>{v().name}</span>{" "}
                    {"{"}
                  </div>
                  <Show
                    when={v().kind === "enum"}
                    fallback={
                      <For each={v().fields ?? []}>
                        {(f) => (
                          <div class="pl-4">
                            <span style={{ color: "var(--c-kw)" }}>{visStr(f.vis)}</span>{" "}
                            <span class="font-medium">{f.name}</span>:{" "}
                            <TypeRef ty={f.ty} crateName={val().crateName} />,
                            <Show when={f.is_optional}>
                              {" "}
                              <span class="d-badge">optional</span>
                            </Show>
                          </div>
                        )}
                      </For>
                    }
                  >
                    <For each={v().variants ?? []}>
                      {(vr) => {
                        const allTuple =
                          vr.fields.length > 0 && vr.fields.every((f) => f.name.startsWith("_"));
                        return (
                          <div class="pl-4">
                            <span class="font-medium">{vr.name}</span>
                            <Show when={vr.fields.length > 0}>
                              <Show
                                when={!allTuple}
                                fallback={
                                  <>
                                    (
                                    <For each={vr.fields}>
                                      {(f, i) => (
                                        <>
                                          <Show when={i() > 0}>, </Show>
                                          <TypeRef ty={f.ty} crateName={val().crateName} />
                                        </>
                                      )}
                                    </For>
                                    )
                                  </>
                                }
                              >
                                {" { "}
                                <For each={vr.fields}>
                                  {(f, i) => (
                                    <>
                                      <Show when={i() > 0}>, </Show>
                                      <span class="font-medium">{f.name}</span>:{" "}
                                      <TypeRef ty={f.ty} crateName={val().crateName} />
                                    </>
                                  )}
                                </For>
                                {" }"}
                              </Show>
                            </Show>
                            ,
                          </div>
                        );
                      }}
                    </For>
                  </Show>
                  <div>{"}"}</div>
                </div>
              </section>

              {/* Methods with Formatted Rust Code */}
              <Show when={allMethods().length > 0}>
                <section class="mb-6 scroll-mt-4" id="sec-vfns">
                  <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                    <span>Methods</span>
                    <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                      {allMethods().length}
                    </span>
                  </div>
                  <div class="flex flex-col gap-2">
                    <For each={allMethods()}>
                      {({ nodeKind, role, color, m }) => (
                        <div class="rounded-md border bg-[var(--background)] overflow-hidden">
                          <div class="fn-card-head">
                            <FnSignature
                              vis={visStr(m.vis)}
                              name={m.name}
                              nameColor={color}
                              params={m.params}
                              returnType={m.return_type}
                              renderType={(ty) => <TypeRef ty={ty} crateName={val().crateName} />}
                            />
                            <div class="fn-card-actions">
                              <span class="d-badge">{role}</span>
                              <SourceLinks
                                payload={props.payload}
                                loc={sm().valueMethod(nodeKind, val().crateName, v().name, m.name)}
                              />
                            </div>
                          </div>
                          <Show
                            when={
                              (m.idempotent_if?.length ?? 0) > 0 ||
                              (m.guards?.length ?? 0) > 0 ||
                              (m.mutated_fields?.length ?? 0) > 0 ||
                              Boolean(m.body)
                            }
                          >
                            <div class="px-3 py-2 flex flex-col gap-1.5">
                              <For each={m.idempotent_if ?? []}>
                                {(im) => (
                                  <div class="rule-row">
                                    <span class="rule-tag idem">idempotent</span>
                                    <div class="min-w-0 break-words">
                                      <RustCodeBlock code={im.already_applied} inline />
                                    </div>
                                  </div>
                                )}
                              </For>
                              <For each={m.guards ?? []}>
                                {(g, i) => (
                                  <GuardLine
                                    guard={g}
                                    loc={sm().valueReject(
                                      nodeKind,
                                      val().crateName,
                                      v().name,
                                      m.name,
                                      i(),
                                      g.rejection,
                                    )}
                                  />
                                )}
                              </For>
                              <Show when={(m.mutated_fields?.length ?? 0) > 0}>
                                <div class="rule-row">
                                  <span class="rule-tag mut">mut</span>
                                  <RustCodeBlock
                                    code={formatFieldChanges(m.mutated_fields!)}
                                    inline
                                  />
                                </div>
                              </Show>
                              <Show when={m.body}>
                                <RustCodeBlock code={m.body!} />
                              </Show>
                            </div>
                          </Show>
                        </div>
                      )}
                    </For>
                  </div>
                </section>
              </Show>

              <Show when={v().ordering}>
                <section class="mb-6 scroll-mt-4" id="sec-vord">
                  <div class="flex items-center justify-between gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                    <span>Ord</span>
                    <SourceLinks
                      payload={props.payload}
                      loc={sm().valueOrd(val().crateName, v().name)}
                    />
                  </div>
                  <RustCodeBlock code={v().ordering!} />
                </section>
              </Show>

              <section class="mb-6 scroll-mt-4" id="sec-vusedby">
                <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                  <span>Used by</span>
                  <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                    {v().used_by?.length ?? 0}
                  </span>
                </div>
                <div class="flex flex-wrap gap-1.5">
                  <For
                    each={v().used_by ?? []}
                    fallback={<span class="text-[var(--subtle)] mono">—</span>}
                  >
                    {(ref) => {
                      const e = idx().entityByKey.get(ref);
                      const vv = idx().valueByKey.get(ref);
                      if (e) {
                        return (
                          <button
                            type="button"
                            class="d-badge entity clickable"
                            onClick={() =>
                              navigate({ view: "entity", crate: e.crateName, name: e.model.name })
                            }
                          >
                            {ref}
                          </button>
                        );
                      }
                      if (vv) {
                        return (
                          <button
                            type="button"
                            class="d-badge value clickable"
                            onClick={() =>
                              navigate({ view: "value", crate: vv.crateName, name: vv.model.name })
                            }
                          >
                            {ref}
                          </button>
                        );
                      }
                      return <span class="d-badge">{ref}</span>;
                    }}
                  </For>
                </div>
              </section>
            </div>
          );
        }}
      </Show>
    );
  }

  function ServiceStepRow(p: { step: ServiceCallStep; currentCrate: string; index: number }) {
    const targetCrate = () => p.step.target_crate ?? p.currentCrate;
    const stepTarget = createMemo(() => {
      const c = targetCrate();
      if (
        p.step.kind === "entity_create" ||
        p.step.kind === "entity_command" ||
        p.step.kind === "entity_guard" ||
        p.step.kind === "entity_query"
      ) {
        if (idx().entityByKey.has(`${c}::${p.step.target}`)) {
          return {
            kind: "entity" as const,
            crate: c,
            name: p.step.target,
            focusFn: p.step.kind === "entity_create" ? undefined : p.step.method,
          };
        }
      }
      if (p.step.kind === "service_call" && idx().serviceByKey.has(`${c}::${p.step.target}`)) {
        return {
          kind: "service" as const,
          crate: c,
          name: p.step.target,
          focusFn: p.step.method,
        };
      }
      if (
        (p.step.kind === "job_spawn" || p.step.kind === "sub_effect_call") &&
        idx().effectByKey.has(`${c}::${p.step.target}`)
      ) {
        return {
          kind: "effect" as const,
          crate: c,
          name: p.step.target,
          focusFn: undefined,
        };
      }
      return null;
    });

    const kindLabel = () => {
      switch (p.step.kind) {
        case "entity_create":
          return "create";
        case "entity_command":
          return "cmd";
        case "entity_guard":
          return "guard";
        case "entity_query":
          return "query";
        case "repo_op":
          return "repo";
        case "service_call":
          return "service";
        case "ledger_call":
          return "ledger";
        case "job_spawn":
          return "spawn";
        case "sub_effect_call":
          return "effect";
        case "wake":
          return "wake";
      }
    };

    return (
      <div class="flex items-baseline gap-1.5 sm:gap-2 mono text-[11px] sm:text-[11.5px] leading-snug py-0.5 min-w-0">
        <span class="text-[var(--subtle)] text-[10px] w-4 text-right shrink-0 select-none">
          {p.index + 1}.
        </span>
        <span class="rule-tag shrink-0">{kindLabel()}</span>
        <div class="sig-wrap flex-1">
          <Show when={p.step.target_crate}>
            <span class="text-[var(--subtle)]">{p.step.target_crate}::</span>
          </Show>
          <Show
            when={stepTarget()}
            fallback={
              <span>
                <span class="font-medium text-[var(--foreground)]">{p.step.target}</span>
                <span class="text-[var(--subtle)]">::</span>
                <span>{p.step.method}</span>
              </span>
            }
          >
            {(tgt) => (
              <button
                type="button"
                class="text-left hover:underline cursor-pointer"
                onClick={() =>
                  tgt().kind === "entity"
                    ? navigate({
                        view: "entity",
                        crate: tgt().crate,
                        name: tgt().name,
                        focusFn: tgt().focusFn,
                      })
                    : tgt().kind === "effect"
                      ? navigate({ view: "effect", crate: tgt().crate, name: tgt().name })
                      : navigate({
                          view: "service",
                          crate: tgt().crate,
                          name: tgt().name,
                          focusFn: tgt().focusFn,
                        })
                }
              >
                <span
                  class="font-semibold"
                  style={{
                    color:
                      tgt().kind === "entity"
                        ? "var(--c-entity)"
                        : tgt().kind === "effect"
                          ? "var(--c-effect)"
                          : "var(--c-service)",
                  }}
                >
                  {p.step.target}
                </span>
                <span class="text-[var(--subtle)]">::</span>
                <span class="font-medium text-[var(--foreground)]">{p.step.method}</span>
              </button>
            )}
          </Show>
        </div>
      </div>
    );
  }

  function ServiceMethodCard(p: {
    svc: IndexedService;
    m: ServiceMethodModel;
    nodeKind: "svc_op" | "svc_query";
  }) {
    const [metaOpen, setMetaOpen] = createSignal(false);
    const [srcOpen, setSrcOpen] = createSignal(false);
    const [graphOpen, setGraphOpen] = createSignal(false);
    const smKey = () => `${p.nodeKind}:${p.svc.crateName}::${p.svc.model.name}::${p.m.name}`;
    const fnLoc = () => sm().get(smKey());
    const fnSource = () => props.payload.sources?.[smKey()] ?? null;
    const steps = () => p.m.steps ?? [];
    const scopes = () => p.m.scope_bounds ?? [];
    const grants = () => p.m.grants ?? [];
    const callers = () => p.m.called_by ?? [];
    const revTree = createMemo(() =>
      graphOpen() ? buildReverseCalledByTree(idx(), callers()) : [],
    );
    const hasMeta = () => Boolean(p.m.rejection) || scopes().length > 0 || grants().length > 0;
    const metaSummary = createMemo(() => {
      const parts: string[] = [];
      if (scopes().length > 0) parts.push(`${scopes().length} scope`);
      if (grants().length > 0) parts.push(`${grants().length} grant`);
      if (p.m.rejection) parts.push(`reject ${p.m.rejection}`);
      return parts.join(" · ");
    });

    return (
      <div
        id={`svc-fn-${p.m.name}`}
        class="rounded-md border bg-[var(--background)] overflow-hidden scroll-mt-4"
      >
        <div class="fn-card-head">
          <FnSignature
            vis={visStr(p.m.vis)}
            name={p.m.name}
            nameColor="var(--c-service)"
            params={p.m.params ?? []}
            returnType={p.m.return_type}
            renderType={(ty) => <TypeRef ty={ty} crateName={p.svc.crateName} />}
          />
          <div class="fn-card-actions">
            <span class="d-badge">{p.m.ctx_kind}</span>
            <SourceLinks payload={props.payload} loc={fnLoc()} />
          </div>
        </div>

        <div class="px-2.5 sm:px-3 py-2 flex flex-col gap-1.5">
          <div class="flex flex-col sm:flex-row sm:items-start justify-between gap-2">
            <div class="flex flex-col gap-0.5 min-w-0 flex-1">
              <For
                each={steps()}
                fallback={
                  <span class="mono text-[11px] text-[var(--subtle)]">no resolved domain steps</span>
                }
              >
                {(st, i) => (
                  <ServiceStepRow step={st} currentCrate={p.svc.crateName} index={i()} />
                )}
              </For>
            </div>
            <div class="flex flex-wrap items-center gap-1.5 shrink-0">
              <Show when={hasMeta()}>
                <button
                  type="button"
                  class={`disclosure-btn ${metaOpen() ? "open" : ""}`}
                  onClick={() => setMetaOpen((v) => !v)}
                >
                  <span>{metaOpen() ? "▾" : "▸"}</span>
                  <span>{metaSummary()}</span>
                </button>
              </Show>
              <Show when={fnSource()}>
                <button
                  type="button"
                  class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                  onClick={() => setSrcOpen((v) => !v)}
                >
                  <span>{srcOpen() ? "▾" : "▸"}</span>
                  <span>Source</span>
                </button>
              </Show>
            </div>
          </div>
        </div>

        <Show when={callers().length > 0}>
          <div class="border-t bg-[var(--surface)]/40">
            <div class="px-2.5 sm:px-3 py-1.5 flex flex-wrap items-center gap-1.5 mono text-[11px]">
              <button
                type="button"
                class={`disclosure-btn ${graphOpen() ? "open" : ""}`}
                onClick={() => setGraphOpen((v) => !v)}
                title="Toggle reverse call graph"
              >
                <span>{graphOpen() ? "▾" : "▸"}</span>
                <span>called by ({callers().length})</span>
              </button>
              <For each={callers()}>
                {(u) => {
                  const target = () => resolveCallerTarget(u);
                  return (
                    <span class="caller-chip">
                      <span class="text-[var(--subtle)] text-[10px]">{u.caller_kind}</span>
                      <button
                        type="button"
                        class="text-[var(--subtle)] hover:text-[var(--accent)] cursor-pointer text-left"
                        onClick={() =>
                          idx().crateByName.has(u.caller_crate)
                            ? navigate({ view: "crate", crate: u.caller_crate })
                            : navigate({ view: "caller", crate: u.caller_crate })
                        }
                      >
                        {u.caller_crate}
                      </button>
                      <span class="text-[var(--subtle)]">::</span>
                      <Show
                        when={target()}
                        fallback={<span class="font-medium text-[var(--foreground)]">{u.caller_name}</span>}
                      >
                        {(tgt) => (
                          <button
                            type="button"
                            class="font-medium hover:underline cursor-pointer text-left"
                            style={{
                              color:
                                tgt().kind === "effect" ? "var(--c-effect)" : "var(--c-service)",
                            }}
                            onClick={() =>
                              tgt().kind === "effect"
                                ? navigate({ view: "effect", crate: tgt().crate, name: tgt().name })
                                : navigate({
                                    view: "service",
                                    crate: tgt().crate,
                                    name: tgt().name,
                                    focusFn: tgt().focusFn,
                                  })
                            }
                          >
                            {u.caller_name}
                          </button>
                        )}
                      </Show>
                    </span>
                  );
                }}
              </For>
            </div>
            <Show when={graphOpen()}>
              <div class="px-2.5 sm:px-3 py-2 border-t bg-[var(--background)]">
                <CallGraphTree nodes={revTree()} direction="up" onNavigate={navigate} />
              </div>
            </Show>
          </div>
        </Show>

        <Show when={metaOpen() && hasMeta()}>
          <div class="px-3 py-2 border-t bg-[var(--surface)]/50 flex flex-col gap-1.5">
            <Show when={p.m.rejection}>
              <div class="rule-row">
                <span class="rule-tag">reject</span>
                <div class="min-w-0 break-words">
                  <TypeRef ty={p.m.rejection!} crateName={p.svc.crateName} />
                </div>
              </div>
            </Show>
            <Show when={scopes().length > 0}>
              <div class="rule-row">
                <span class="rule-tag">scope</span>
                <div class="min-w-0 break-words flex flex-wrap gap-1.5">
                  <For each={scopes()}>
                    {(sc) => <span class="d-badge">{sc}</span>}
                  </For>
                </div>
              </div>
            </Show>
            <Show when={grants().length > 0}>
              <div class="rule-row">
                <span class="rule-tag">grant</span>
                <div class="min-w-0 break-words flex flex-wrap gap-1.5">
                  <For each={grants()}>
                    {(gr) => <span class="d-badge">{gr}</span>}
                  </For>
                </div>
              </div>
            </Show>
          </div>
        </Show>

        <Show when={srcOpen() && fnSource()}>
          <div class="px-3 py-2.5 border-t bg-[var(--background)]">
            <SourceCodeViewer code={fnSource()!} startLine={fnLoc()?.start_line ?? 1} />
          </div>
        </Show>
      </div>
    );
  }

  function ServiceView(p: { crateName: string; serviceName: string }) {
    const svc = createMemo(() => idx().serviceByKey.get(`${p.crateName}::${p.serviceName}`));

    return (
      <Show when={svc()} fallback={<div class="mono">Service not found</div>}>
        {(isvc) => {
          const s = () => isvc().model;
          const deps = () => s().dependencies ?? [];
          return (
            <div>
              <div class="pb-3.5 mb-5 border-b">
                <div class="flex items-start justify-between gap-2 flex-wrap">
                  <div class="flex items-baseline flex-wrap gap-2 mono">
                    <span class="text-[15px] font-semibold" style={{ color: "var(--c-kw)" }}>
                      {visStr(s().vis)} service
                    </span>
                    <span
                      class="text-[21px] font-bold tracking-tight"
                      style={{ color: "var(--c-service)" }}
                    >
                      {s().name}
                    </span>
                  </div>
                  <SourceLinks
                    payload={props.payload}
                    loc={sm().service(isvc().crateName, s().name)}
                  />
                </div>
                <div class="flex flex-wrap items-center gap-1.5 mt-2">
                  <button
                    type="button"
                    class="d-badge cursor-pointer hover:border-[var(--accent)]"
                    onClick={() => navigate({ view: "crate", crate: isvc().crateName })}
                  >
                    {isvc().crateName}
                  </button>
                  <span class="d-badge service">{s().kind}</span>
                  <span class="d-badge">{isvc().operations.length} ops</span>
                  <span class="d-badge">{isvc().queries.length} queries</span>
                  <span class="d-badge">{deps().length} deps</span>
                </div>
              </div>

              <Show when={deps().length > 0}>
                <section id="sec-sdeps" class="mb-6 scroll-mt-4">
                  <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                    <span>Dependencies</span>
                    <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                      {deps().length}
                    </span>
                  </div>
                  <div class="d-table-wrap">
                    <table class="d-table">
                      <thead>
                        <tr>
                          <th>Field</th>
                          <th>Kind</th>
                          <th>Type</th>
                          <th>Target</th>
                        </tr>
                      </thead>
                      <tbody>
                        <For each={deps()}>
                          {(d) => (
                            <tr>
                              <td class="mono font-medium">{d.field}</td>
                              <td>
                                <span class="d-badge">{d.kind}</span>
                              </td>
                              <td class="mono">
                                <TypeRef ty={d.ty} crateName={d.target_crate ?? isvc().crateName} />
                              </td>
                              <td class="mono text-[11.5px]">
                                <Show
                                  when={d.target_entity}
                                  fallback={
                                    <Show when={d.target_crate} fallback={<span class="text-[var(--subtle)]">—</span>}>
                                      <button
                                        type="button"
                                        class="text-[var(--muted-foreground)] hover:text-[var(--accent)] cursor-pointer"
                                        onClick={() => navigate({ view: "crate", crate: d.target_crate! })}
                                      >
                                        {d.target_crate}
                                      </button>
                                    </Show>
                                  }
                                >
                                  <button
                                    type="button"
                                    class="font-semibold hover:underline cursor-pointer"
                                    style={{ color: "var(--c-entity)" }}
                                    onClick={() =>
                                      navigate({
                                        view: "entity",
                                        crate: d.target_crate ?? isvc().crateName,
                                        name: d.target_entity!,
                                      })
                                    }
                                  >
                                    {d.target_entity}
                                  </button>
                                </Show>
                              </td>
                            </tr>
                          )}
                        </For>
                      </tbody>
                    </table>
                  </div>
                </section>
              </Show>

              <Show when={isvc().operations.length > 0}>
                <section id="sec-sops" class="mb-6 scroll-mt-4">
                  <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                    <span>Operations</span>
                    <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                      {isvc().operations.length}
                    </span>
                  </div>
                  <div class="flex flex-col gap-3">
                    <For each={isvc().operations}>
                      {(m) => <ServiceMethodCard svc={isvc()} m={m} nodeKind="svc_op" />}
                    </For>
                  </div>
                </section>
              </Show>

              <Show when={isvc().queries.length > 0}>
                <section id="sec-squeries" class="mb-6 scroll-mt-4">
                  <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                    <span>Queries</span>
                    <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                      {isvc().queries.length}
                    </span>
                  </div>
                  <div class="flex flex-col gap-3">
                    <For each={isvc().queries}>
                      {(m) => <ServiceMethodCard svc={isvc()} m={m} nodeKind="svc_query" />}
                    </For>
                  </div>
                </section>
              </Show>
            </div>
          );
        }}
      </Show>
    );
  }

  function ServicesCatalogue() {
    const rows = createMemo(() => {
      const q = catQ().trim().toLowerCase();
      const cr = catCrate();
      const ex = catExtra();
      const sort = catSort();
      const dir = catDir();
      const list = idx().services.filter((s) => {
        if (cr !== "all" && s.crateName !== cr) return false;
        if (ex !== "all" && s.model.kind !== ex) return false;
        if (q && !`${s.model.name} ${s.crateName}`.toLowerCase().includes(q)) return false;
        return true;
      });
      return [...list].sort((a, b) => {
        let c = 0;
        if (sort === "name") c = a.model.name.localeCompare(b.model.name);
        else if (sort === "crate") c = a.crateName.localeCompare(b.crateName);
        else if (sort === "ops") c = a.operations.length - b.operations.length;
        else if (sort === "queries") c = a.queries.length - b.queries.length;
        else if (sort === "deps")
          c = (a.model.dependencies?.length ?? 0) - (b.model.dependencies?.length ?? 0);
        return c * dir;
      });
    });

    return (
      <div>
        <div class="pb-3 mb-4 border-b">
          <h1 class="mono text-[18px] font-bold">Services</h1>
        </div>
        <div class="flex flex-wrap items-center gap-2 mb-3">
          <input
            type="text"
            value={catQ()}
            onInput={(e) => setCatQ(e.currentTarget.value)}
            placeholder="Filter services..."
            class="px-2.5 py-1.5 rounded border bg-[var(--background)] mono text-[12px] min-w-[200px] flex-1 max-w-[300px]"
          />
          <CrateFilterSelect />
          <select
            value={catExtra()}
            onChange={(e) => setCatExtra(e.currentTarget.value)}
            class="px-2 py-1.5 rounded border bg-[var(--background)] mono text-[12px]"
          >
            <option value="all">all kinds</option>
            <option value="orchestrator">orchestrator</option>
            <option value="aggregate">aggregate</option>
          </select>
          <span class="mono text-[11px] text-[var(--subtle)] ml-auto">{rows().length}</span>
        </div>
        <div class="d-table-wrap">
          <table class="d-table">
            <thead>
              <tr>
                <th class="cursor-pointer" onClick={() => toggleSort("name")}>Service</th>
                <th class="cursor-pointer" onClick={() => toggleSort("crate")}>Crate</th>
                <th>Kind</th>
                <th class="cursor-pointer" onClick={() => toggleSort("deps")}>Deps</th>
                <th class="cursor-pointer" onClick={() => toggleSort("ops")}>Ops</th>
                <th class="cursor-pointer" onClick={() => toggleSort("queries")}>Queries</th>
                <th>Source</th>
              </tr>
            </thead>
            <tbody>
              <For each={rows()}>
                {(s) => (
                  <tr
                    class="cursor-pointer"
                    onClick={() =>
                      navigate({ view: "service", crate: s.crateName, name: s.model.name })
                    }
                  >
                    <td class="mono font-bold" style={{ color: "var(--c-service)" }}>
                      {s.model.name}
                    </td>
                    <td class="mono">{s.crateName}</td>
                    <td>
                      <span class="d-badge">{s.model.kind}</span>
                    </td>
                    <td class="mono text-right">{s.model.dependencies?.length ?? 0}</td>
                    <td class="mono text-right">{s.operations.length}</td>
                    <td class="mono text-right">{s.queries.length}</td>
                    <td>
                      <SourceLinks
                        payload={props.payload}
                        loc={sm().service(s.crateName, s.model.name)}
                      />
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    );
  }

  function EffectView(p: { crateName: string; effectName: string }) {
    const eff = createMemo(() => idx().effectByKey.get(`${p.crateName}::${p.effectName}`));
    const [treeMode, setTreeMode] = createSignal<"tree" | "direct">("tree");
    const [collapseAgg, setCollapseAgg] = createSignal(true);
    const [srcOpen, setSrcOpen] = createSignal(false);
    const [revOpen, setRevOpen] = createSignal(false);

    return (
      <Show when={eff()} fallback={<div class="mono">Effect not found</div>}>
        {(ief) => {
          const ef = () => ief().model;
          const smKey = () => `effect:${ief().crateName}::${ef().name}`;
          const effLoc = () => sm().get(smKey());
          const hostLoc = () => sm().effectHost(ief().crateName, ef().name);
          const effSource = () => props.payload.sources?.[smKey()] ?? null;
          const fwdStages = createMemo(() =>
            buildForwardExecutionTree(idx(), ief(), { collapseAggregates: collapseAgg() }),
          );
          const revTree = createMemo(() =>
            revOpen()
              ? buildReverseCalledByTree(idx(), ef().called_by ?? [], 5, ef().triggered_by)
              : [],
          );
          const orchestratedPlan = () => idx().planByOrchestrator.get(ief().key) ?? null;
          const metaPairs = createMemo(() => {
            const m = ef().host_meta;
            if (!m) return [];
            const out: Array<[string, string]> = [];
            if (m.queue) out.push(["queue", m.queue]);
            if (m.key) out.push(["key", m.key]);
            if (m.dedup_key) out.push(["dedup_key", m.dedup_key]);
            if (m.max_concurrent) out.push(["max_concurrent", m.max_concurrent]);
            if (m.sweep_struct) out.push(["sweep", m.sweep_struct]);
            if (m.sweep_item) out.push(["item", m.sweep_item]);
            if (m.sweep_shard) out.push(["shard", m.sweep_shard]);
            return out;
          });

          return (
            <div>
              <div class="pb-3.5 mb-5 border-b">
                <div class="flex items-start justify-between gap-2 flex-wrap">
                  <div class="flex items-baseline flex-wrap gap-2 mono">
                    <span class="text-[15px] font-semibold" style={{ color: "var(--c-kw)" }}>
                      {visStr(ef().vis)} effect
                    </span>
                    <span
                      class="text-[20px] sm:text-[21px] font-bold tracking-tight break-words"
                      style={{ color: "var(--c-effect)" }}
                    >
                      {ef().name}
                    </span>
                  </div>
                  <div class="flex flex-wrap items-center gap-1.5 shrink-0">
                    <SourceLinks payload={props.payload} loc={effLoc()} />
                    <Show when={hostLoc()}>
                      <span class="inline-flex items-center gap-1 mono text-[10.5px] text-[var(--subtle)]">
                        <span>host:</span>
                        <SourceLinks payload={props.payload} loc={hostLoc()} />
                      </span>
                    </Show>
                  </div>
                </div>
                <Show when={ef().effect_name}>
                  <div class="mono text-[11.5px] text-[var(--muted-foreground)] mt-1 break-all">
                    "{ef().effect_name}"
                  </div>
                </Show>
                <div class="flex flex-wrap items-center gap-1.5 mt-2">
                  <button
                    type="button"
                    class="d-badge cursor-pointer hover:border-[var(--accent)]"
                    onClick={() => navigate({ view: "crate", crate: ief().crateName })}
                  >
                    {ief().crateName}
                  </button>
                  <span class="d-badge effect">{effectHostLabel(ef().host)}</span>
                  <span class="d-badge">{ef().io}</span>
                  <Show when={ef().pause === "may_pause"}>
                    <span class="d-badge">may_pause</span>
                  </Show>
                  <Show when={ef().inherits}>
                    <span class="d-badge">inherits {ef().inherits}</span>
                  </Show>
                  <Show when={orchestratedPlan()}>
                    {(pl) => (
                      <button
                        type="button"
                        class="d-badge cursor-pointer hover:border-[var(--accent)]"
                        onClick={() => navigate({ view: "plan", name: pl().name })}
                      >
                        plan: {pl().name} ({(pl().phases ?? []).length} phases) →
                      </button>
                    )}
                  </Show>
                </div>
              </div>

              {/* Contract & Host Metadata */}
              <section id="sec-econtract" class="mb-5 scroll-mt-4">
                <div class="rounded-md border bg-[var(--background)] p-3 flex flex-col gap-2 mono text-[11.5px]">
                  <Show when={ef().args || ef().done}>
                    <div class="rule-row">
                      <span class="rule-tag">signature</span>
                      <div class="sig-wrap">
                        <TypeRef ty={ef().args ?? "()"} crateName={ief().crateName} /> -&gt;{" "}
                        <TypeRef ty={ef().done ?? "()"} crateName={ief().crateName} />
                      </div>
                    </div>
                  </Show>
                  <Show when={ef().rejection}>
                    <div class="rule-row">
                      <span class="rule-tag">reject</span>
                      <div class="sig-wrap">
                        <TypeRef ty={ef().rejection!} crateName={ief().crateName} />
                      </div>
                    </div>
                  </Show>
                  <Show when={(ef().scope_bounds?.length ?? 0) > 0}>
                    <div class="rule-row">
                      <span class="rule-tag">scope</span>
                      <div class="flex flex-wrap gap-1.5 min-w-0">
                        <For each={ef().scope_bounds}>
                          {(sc) => <span class="d-badge">{sc}</span>}
                        </For>
                      </div>
                    </div>
                  </Show>
                  <Show when={metaPairs().length > 0}>
                    <div class="rule-row">
                      <span class="rule-tag">host</span>
                      <div class="flex flex-wrap gap-1.5 min-w-0">
                        <For each={metaPairs()}>
                          {([k, v]) => (
                            <span class="d-badge">
                              {k}={v}
                            </span>
                          )}
                        </For>
                      </div>
                    </div>
                  </Show>
                  <Show when={(ef().triggered_by?.length ?? 0) > 0}>
                    <div class="rule-row">
                      <span class="rule-tag">on event</span>
                      <div class="flex flex-col gap-1.5 min-w-0 flex-1">
                        <For each={ef().triggered_by}>
                          {(tr) => (
                            <div class="flex flex-wrap items-center gap-1.5">
                              <For
                                each={tr.events && tr.events.length > 0 ? tr.events : ["*"]}
                              >
                                {(evName) => {
                                  const tail = evName.split("::").pop() ?? evName;
                                  const pub =
                                    idx().publishersByPublicEvent.get(evName)?.[0] ??
                                    idx().publishersByPublicEvent.get(tail)?.[0];
                                  return (
                                    <Show
                                      when={pub}
                                      fallback={<span class="d-badge event">{evName}</span>}
                                    >
                                      {(pHit) => (
                                        <button
                                          type="button"
                                          class="d-badge event cursor-pointer hover:border-[var(--accent)]"
                                          onClick={() =>
                                            navigate({
                                              view: "entity",
                                              crate: pHit().entity.crateName,
                                              name: pHit().entity.model.name,
                                              focusEvent: pHit().sourceEvent,
                                            })
                                          }
                                        >
                                          {evName}
                                        </button>
                                      )}
                                    </Show>
                                  );
                                }}
                              </For>
                              <span class="text-[10.5px] text-[var(--subtle)]">
                                via {tr.trigger_struct}
                                <Show when={tr.subscriber}> "{tr.subscriber}"</Show>
                              </span>
                              <SourceLinks
                                payload={props.payload}
                                loc={sm().trigger(ief().crateName, ef().name, tr.trigger_struct)}
                                compact
                              />
                            </div>
                          )}
                        </For>
                      </div>
                    </div>
                  </Show>
                </div>
              </section>

              {/* Execution Graph / Stages */}
              <section id="sec-estages" class="mb-6 scroll-mt-4">
                <div class="flex flex-wrap items-center justify-between gap-2 pb-1.5 mb-2.5 border-b">
                  <div class="flex items-center gap-2 font-bold text-[13.5px]">
                    <span>Execution Flow</span>
                    <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                      {(ef().stages ?? []).length} stage{(ef().stages ?? []).length === 1 ? "" : "s"}
                    </span>
                  </div>
                  <div class="flex flex-wrap items-center gap-1.5 mono text-[11px]">
                    <div class="inline-flex p-0.5 rounded border bg-[var(--surface)]">
                      <button
                        type="button"
                        class={`px-2 py-0.5 rounded cursor-pointer ${treeMode() === "tree" ? "bg-[var(--background)] font-semibold text-[var(--foreground)]" : "text-[var(--muted-foreground)]"}`}
                        onClick={() => setTreeMode("tree")}
                      >
                        Call Graph
                      </button>
                      <button
                        type="button"
                        class={`px-2 py-0.5 rounded cursor-pointer ${treeMode() === "direct" ? "bg-[var(--background)] font-semibold text-[var(--foreground)]" : "text-[var(--muted-foreground)]"}`}
                        onClick={() => setTreeMode("direct")}
                      >
                        Direct Steps
                      </button>
                    </div>
                    <Show when={treeMode() === "tree"}>
                      <button
                        type="button"
                        class={`disclosure-btn ${collapseAgg() ? "open" : ""}`}
                        onClick={() => setCollapseAgg((v) => !v)}
                        title="Skip thin single-repo aggregate service hops"
                      >
                        {collapseAgg() ? "Compact" : "All hops"}
                      </button>
                    </Show>
                    <Show when={effSource()}>
                      <button
                        type="button"
                        class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                        onClick={() => setSrcOpen((v) => !v)}
                      >
                        <span>{srcOpen() ? "▾" : "▸"}</span>
                        <span>Source</span>
                      </button>
                    </Show>
                  </div>
                </div>

                <div class="flex flex-col gap-3">
                  <Show
                    when={treeMode() === "tree"}
                    fallback={
                      <For each={ef().stages ?? []}>
                        {(stage, si) => (
                          <div class="rounded-md border bg-[var(--background)] overflow-hidden">
                            <div class="px-3 py-1.5 bg-[var(--surface)] border-b flex flex-wrap items-center gap-2 mono text-[11px]">
                              <span class="font-bold uppercase">
                                Stage {si() + 1} · {stage.kind}
                              </span>
                              <For each={stage.authz ?? []}>
                                {(a) => <span class="cg-authz-pill">{formatEffectAuthz(a)}</span>}
                              </For>
                            </div>
                            <div class="px-2.5 sm:px-3 py-2 flex flex-col gap-0.5">
                              <For
                                each={stage.steps ?? []}
                                fallback={
                                  <span class="mono text-[11px] text-[var(--subtle)]">
                                    no resolved domain steps
                                  </span>
                                }
                              >
                                {(st, i) => (
                                  <ServiceStepRow
                                    step={st}
                                    currentCrate={ief().crateName}
                                    index={i()}
                                  />
                                )}
                              </For>
                            </div>
                          </div>
                        )}
                      </For>
                    }
                  >
                    <For each={fwdStages()}>
                      {(stage, si) => (
                        <div class="rounded-md border bg-[var(--background)] overflow-hidden">
                          <div class="px-3 py-1.5 bg-[var(--surface)] border-b flex flex-wrap items-center gap-2 mono text-[11px]">
                            <span class="font-bold uppercase">
                              Stage {si() + 1} · {stage.stageKind}
                            </span>
                            <For each={stage.authz}>
                              {(a) => <span class="cg-authz-pill">{a}</span>}
                            </For>
                          </div>
                          <div class="p-2.5 sm:p-3">
                            <CallGraphTree
                              nodes={stage.nodes}
                              direction="down"
                              onNavigate={navigate}
                              emptyText="no resolved domain steps"
                            />
                          </div>
                        </div>
                      )}
                    </For>
                  </Show>
                </div>
              </section>

              {/* Called By / Triggered By */}
              <Show when={(ef().called_by?.length ?? 0) > 0 || (ef().triggered_by?.length ?? 0) > 0}>
                <section id="sec-ecallers" class="mb-6 scroll-mt-4">
                  <div class="flex items-center justify-between gap-2 pb-1.5 mb-2.5 border-b">
                    <div class="flex items-center gap-2 font-bold text-[13.5px]">
                      <span>
                        {(ef().called_by?.length ?? 0) > 0 ? "Called by" : "Triggered by"}
                      </span>
                      <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                        {(ef().called_by?.length ?? 0) + (ef().triggered_by?.length ?? 0)}
                      </span>
                    </div>
                    <button
                      type="button"
                      class={`disclosure-btn ${revOpen() ? "open" : ""}`}
                      onClick={() => setRevOpen((v) => !v)}
                    >
                      <span>{revOpen() ? "▾" : "▸"}</span>
                      <span>Call Graph</span>
                    </button>
                  </div>
                  <Show when={(ef().called_by?.length ?? 0) > 0}>
                    <div class="flex flex-wrap gap-1.5 mono text-[11px] mb-2">
                      <For each={ef().called_by}>
                        {(u) => {
                          const target = () => resolveCallerTarget(u);
                          return (
                            <span class="caller-chip">
                              <span class="text-[var(--subtle)] text-[10px]">{u.caller_kind}</span>
                              <span class="text-[var(--subtle)]">{u.caller_crate}::</span>
                              <Show
                                when={target()}
                                fallback={<span class="font-medium">{u.caller_name}</span>}
                              >
                                {(tgt) => (
                                  <button
                                    type="button"
                                    class="font-medium hover:underline cursor-pointer text-left"
                                    style={{
                                      color:
                                        tgt().kind === "entrypoint"
                                          ? "var(--accent)"
                                          : tgt().kind === "effect"
                                            ? "var(--c-effect)"
                                            : "var(--c-service)",
                                    }}
                                    onClick={() =>
                                      tgt().kind === "entrypoint"
                                        ? navigate({
                                            view: "entrypoint",
                                            crate: tgt().crate,
                                            name: tgt().name,
                                          })
                                        : tgt().kind === "effect"
                                          ? navigate({
                                              view: "effect",
                                              crate: tgt().crate,
                                              name: tgt().name,
                                            })
                                          : navigate({
                                              view: "service",
                                              crate: tgt().crate,
                                              name: tgt().name,
                                              focusFn: tgt().focusFn,
                                            })
                                    }
                                  >
                                    {u.caller_name}
                                  </button>
                                )}
                              </Show>
                            </span>
                          );
                        }}
                      </For>
                    </div>
                  </Show>
                  <Show when={revOpen()}>
                    <div class="rounded-md border p-2.5 bg-[var(--background)]">
                      <CallGraphTree nodes={revTree()} direction="up" onNavigate={navigate} />
                    </div>
                  </Show>
                </section>
              </Show>

              {/* Collapsible Rust Source */}
              <Show when={srcOpen() && effSource()}>
                <section id="sec-esource" class="mb-6">
                  <SourceCodeViewer code={effSource()!} startLine={effLoc()?.start_line ?? 1} />
                </section>
              </Show>
            </div>
          );
        }}
      </Show>
    );
  }

  function PlanView(p: { planName: string }) {
    const plan = createMemo(() => idx().planByName.get(p.planName));
    const [srcOpen, setSrcOpen] = createSignal(false);

    return (
      <Show when={plan()} fallback={<div class="mono">Plan not found</div>}>
        {(pl) => {
          const smKey = () => `plan::${pl().name}`;
          const loc = () => sm().plan(pl().name);
          const planSrc = () => props.payload.sources?.[smKey()] ?? null;
          const phases = () => pl().phases ?? [];
          const orch = () =>
            pl().orchestrator_crate && pl().orchestrator_effect
              ? idx().effectByKey.get(`${pl().orchestrator_crate}::${pl().orchestrator_effect}`)
              : undefined;

          return (
            <div>
              <div class="pb-3.5 mb-5 border-b">
                <div class="flex items-start justify-between gap-2 flex-wrap">
                  <div class="flex items-baseline flex-wrap gap-2 mono">
                    <span class="text-[15px] font-semibold" style={{ color: "var(--c-kw)" }}>
                      plan
                    </span>
                    <span
                      class="text-[20px] sm:text-[21px] font-bold tracking-tight break-words"
                      style={{ color: "var(--c-effect)" }}
                    >
                      {pl().name}
                    </span>
                  </div>
                  <div class="flex items-center gap-1.5 shrink-0">
                    <Show when={planSrc()}>
                      <button
                        type="button"
                        class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                        onClick={() => setSrcOpen((v) => !v)}
                      >
                        <span>{srcOpen() ? "▾" : "▸"}</span>
                        <span>Source</span>
                      </button>
                    </Show>
                    <SourceLinks payload={props.payload} loc={loc()} />
                  </div>
                </div>
                <div class="flex flex-wrap items-center gap-1.5 mt-2 mono text-[11px]">
                  <span class="d-badge">{pl().crate_name}</span>
                  <span class="d-badge">{phases().length} phases</span>
                  <Show when={orch()}>
                    {(o) => (
                      <button
                        type="button"
                        class="d-badge effect cursor-pointer hover:border-[var(--accent)]"
                        onClick={() =>
                          navigate({ view: "effect", crate: o().crateName, name: o().model.name })
                        }
                      >
                        orchestrator: {o().crateName}::{o().model.name}
                      </button>
                    )}
                  </Show>
                </div>
              </div>

              <section class="mb-6">
                <div class="flex flex-col gap-2">
                  <For each={phases()}>
                    {(ph, i) => {
                      const targetEff = () =>
                        ph.effect_crate && ph.effect
                          ? idx().effectByKey.get(`${ph.effect_crate}::${ph.effect}`)
                          : undefined;
                      return (
                        <div class="rounded-md border bg-[var(--background)] px-3 py-2.5 flex flex-col gap-1.5 mono text-[11.5px]">
                          <div class="flex flex-wrap items-center justify-between gap-2">
                            <div class="flex flex-wrap items-center gap-2 min-w-0">
                              <span class="text-[10.5px] text-[var(--subtle)] w-5 shrink-0">
                                {i() + 1}.
                              </span>
                              <span class="font-semibold break-words">{ph.name}</span>
                              <span class="d-badge">
                                {ph.blocking ? "blocking" : "non-blocking"}
                              </span>
                            </div>
                            <Show
                              when={targetEff()}
                              fallback={
                                <Show when={ph.effect}>
                                  <span class="text-[var(--muted-foreground)]">
                                    → {ph.effect_crate ? `${ph.effect_crate}::` : ""}
                                    {ph.effect}
                                  </span>
                                </Show>
                              }
                            >
                              {(ef) => (
                                <button
                                  type="button"
                                  class="inline-flex items-center gap-1 hover:underline cursor-pointer text-left"
                                  style={{ color: "var(--c-effect)" }}
                                  onClick={() =>
                                    navigate({
                                      view: "effect",
                                      crate: ef().crateName,
                                      name: ef().model.name,
                                    })
                                  }
                                >
                                  <span>→</span>
                                  <span class="text-[var(--subtle)]">{ef().crateName}::</span>
                                  <span class="font-semibold">{ef().model.name}</span>
                                  <span class="d-badge text-[10px]">
                                    {effectHostLabel(ef().model.host)}
                                  </span>
                                </button>
                              )}
                            </Show>
                          </div>
                          <Show when={(ph.after?.length ?? 0) > 0}>
                            <div class="flex flex-wrap items-center gap-1 pl-7 text-[10.5px] text-[var(--subtle)]">
                              <span>after:</span>
                              <For each={ph.after}>
                                {(dep) => <span class="d-badge text-[10px]">{dep}</span>}
                              </For>
                            </div>
                          </Show>
                        </div>
                      );
                    }}
                  </For>
                </div>
              </section>

              <Show when={srcOpen() && planSrc()}>
                <section class="mb-6">
                  <SourceCodeViewer code={planSrc()!} startLine={loc()?.start_line ?? 1} />
                </section>
              </Show>
            </div>
          );
        }}
      </Show>
    );
  }

  function PlansCatalogue() {
    return (
      <div>
        <div class="pb-3 mb-4 border-b flex items-baseline justify-between gap-2">
          <h1 class="text-[19px] font-bold tracking-tight">Process Plans</h1>
          <span class="mono text-[11.5px] text-[var(--subtle)]">
            {idx().plans.length} plan{idx().plans.length === 1 ? "" : "s"}
          </span>
        </div>
        <div class="flex flex-col gap-3">
          <For each={idx().plans}>
            {(pl) => {
              const phases = () => pl.phases ?? [];
              const blockingCount = () => phases().filter((ph) => ph.blocking).length;
              const edgeCount = () =>
                phases().reduce((acc, ph) => acc + (ph.after?.length ?? 0), 0);
              return (
                <button
                  type="button"
                  onClick={() => navigate({ view: "plan", name: pl.name })}
                  class="rounded-md border bg-[var(--background)] hover:border-[var(--accent)] p-3.5 text-left cursor-pointer flex flex-col gap-2"
                >
                  <div class="flex flex-wrap items-center justify-between gap-2 mono">
                    <span class="text-[15px] font-bold" style={{ color: "var(--c-effect)" }}>
                      {pl.name}
                    </span>
                    <div class="flex flex-wrap items-center gap-1.5 text-[11px]">
                      <span class="d-badge">{pl.crate_name}</span>
                      <span class="d-badge">{phases().length} phases</span>
                      <span class="d-badge">{blockingCount()} blocking</span>
                      <span class="d-badge">{edgeCount()} deps</span>
                    </div>
                  </div>
                  <Show when={pl.orchestrator_effect}>
                    <div class="mono text-[11.5px] text-[var(--muted-foreground)]">
                      orchestrator:{" "}
                      {pl.orchestrator_crate ? `${pl.orchestrator_crate}::` : ""}
                      {pl.orchestrator_effect}
                    </div>
                  </Show>
                </button>
              );
            }}
          </For>
        </div>
      </div>
    );
  }

  function EntrypointView(p: { crateName: string; name: string }) {
    const ep = createMemo(() => idx().entrypointByKey.get(`${p.crateName}::${p.name}`));
    const [treeMode, setTreeMode] = createSignal<"tree" | "direct">("tree");
    const [collapseAgg, setCollapseAgg] = createSignal(true);
    const [srcOpen, setSrcOpen] = createSignal(false);

    return (
      <Show when={ep()} fallback={<div class="mono">Entrypoint not found</div>}>
        {(iep) => {
          const m = () => iep().model;
          const smKey = () => `entrypoint:${iep().crateName}::${m().name}`;
          const loc = () => sm().entrypoint(iep().crateName, m().name);
          const src = () => props.payload.sources?.[smKey()] ?? null;
          const fwdTree = createMemo(() =>
            buildEntrypointForwardTree(idx(), iep(), { collapseAggregates: collapseAgg() }),
          );

          return (
            <div>
              <div class="pb-3.5 mb-5 border-b">
                <div class="flex items-start justify-between gap-2 flex-wrap">
                  <div class="flex items-baseline flex-wrap gap-2 mono">
                    <span class="text-[14px] font-semibold" style={{ color: "var(--c-kw)" }}>
                      {entrypointKindLabel(m().kind)}
                    </span>
                    <span
                      class="text-[19px] sm:text-[20px] font-bold tracking-tight break-words"
                      style={{ color: "var(--accent)" }}
                    >
                      {m().name}
                    </span>
                  </div>
                  <div class="flex items-center gap-1.5 shrink-0">
                    <SourceLinks payload={props.payload} loc={loc()} />
                  </div>
                </div>
                <div class="flex flex-wrap items-center gap-1.5 mt-2 mono text-[11px]">
                  <button
                    type="button"
                    class="d-badge cursor-pointer hover:border-[var(--accent)]"
                    onClick={() => navigate({ view: "crate", crate: iep().crateName })}
                  >
                    {iep().crateName}
                  </button>
                  <span class="d-badge">{entrypointKindLabel(m().kind)}</span>
                </div>
              </div>

              <section class="mb-5">
                <div class="rounded-md border bg-[var(--background)] p-3 flex flex-col gap-2 mono text-[11.5px]">
                  <FnSignature
                    vis=""
                    name={m().name}
                    nameColor="var(--accent)"
                    params={m().params ?? []}
                    returnType={m().return_type}
                  />
                  <Show when={(m().events?.length ?? 0) > 0}>
                    <div class="rule-row pt-1.5 border-t">
                      <span class="rule-tag">subscribes</span>
                      <div class="flex flex-wrap gap-1.5 min-w-0">
                        <For each={m().events}>
                          {(evName) => {
                            const tail = evName.split("::").pop() ?? evName;
                            const pub =
                              idx().publishersByPublicEvent.get(evName)?.[0] ??
                              idx().publishersByPublicEvent.get(tail)?.[0];
                            return (
                              <Show
                                when={pub}
                                fallback={<span class="d-badge event">{evName}</span>}
                              >
                                {(pHit) => (
                                  <button
                                    type="button"
                                    class="d-badge event cursor-pointer hover:border-[var(--accent)]"
                                    onClick={() =>
                                      navigate({
                                        view: "entity",
                                        crate: pHit().entity.crateName,
                                        name: pHit().entity.model.name,
                                        focusEvent: pHit().sourceEvent,
                                      })
                                    }
                                  >
                                    {evName}
                                  </button>
                                )}
                              </Show>
                            );
                          }}
                        </For>
                      </div>
                    </div>
                  </Show>
                </div>
              </section>

              <section class="mb-6">
                <div class="flex flex-wrap items-center justify-between gap-2 pb-1.5 mb-2.5 border-b">
                  <div class="flex items-center gap-2 font-bold text-[13.5px]">
                    <span>End-to-End Call Graph</span>
                    <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                      {iep().stepCount} direct target{iep().stepCount === 1 ? "" : "s"}
                    </span>
                  </div>
                  <div class="flex flex-wrap items-center gap-1.5 mono text-[11px]">
                    <div class="inline-flex p-0.5 rounded border bg-[var(--surface)]">
                      <button
                        type="button"
                        class={`px-2 py-0.5 rounded cursor-pointer ${treeMode() === "tree" ? "bg-[var(--background)] font-semibold text-[var(--foreground)]" : "text-[var(--muted-foreground)]"}`}
                        onClick={() => setTreeMode("tree")}
                      >
                        Call Graph
                      </button>
                      <button
                        type="button"
                        class={`px-2 py-0.5 rounded cursor-pointer ${treeMode() === "direct" ? "bg-[var(--background)] font-semibold text-[var(--foreground)]" : "text-[var(--muted-foreground)]"}`}
                        onClick={() => setTreeMode("direct")}
                      >
                        Direct Targets
                      </button>
                    </div>
                    <Show when={treeMode() === "tree"}>
                      <button
                        type="button"
                        class={`disclosure-btn ${collapseAgg() ? "open" : ""}`}
                        onClick={() => setCollapseAgg((v) => !v)}
                      >
                        {collapseAgg() ? "Compact" : "All hops"}
                      </button>
                    </Show>
                    <Show when={src()}>
                      <button
                        type="button"
                        class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                        onClick={() => setSrcOpen((v) => !v)}
                      >
                        <span>{srcOpen() ? "▾" : "▸"}</span>
                        <span>Source</span>
                      </button>
                    </Show>
                  </div>
                </div>

                <Show
                  when={treeMode() === "tree"}
                  fallback={
                    <div class="rounded-md border bg-[var(--background)] px-2.5 sm:px-3 py-2 flex flex-col gap-0.5">
                      <For
                        each={m().steps ?? []}
                        fallback={
                          <span class="mono text-[11px] text-[var(--subtle)]">
                            no resolved domain targets
                          </span>
                        }
                      >
                        {(st, i) => (
                          <ServiceStepRow
                            step={st}
                            currentCrate={iep().crateName}
                            index={i()}
                          />
                        )}
                      </For>
                    </div>
                  }
                >
                  <div class="rounded-md border bg-[var(--background)] p-2.5 sm:p-3">
                    <CallGraphTree
                      nodes={fwdTree()}
                      direction="down"
                      onNavigate={navigate}
                      emptyText="no resolved domain targets"
                    />
                  </div>
                </Show>
              </section>

              <Show when={srcOpen() && src()}>
                <section class="mb-6">
                  <SourceCodeViewer code={src()!} startLine={loc()?.start_line ?? 1} />
                </section>
              </Show>
            </div>
          );
        }}
      </Show>
    );
  }

  function EntrypointsCatalogue() {
    const serverCrates = createMemo(() =>
      Array.from(new Set(idx().entrypoints.map((e) => e.crateName))).sort(),
    );
    const rows = createMemo(() => {
      const q = catQ().trim().toLowerCase();
      const cr = catCrate();
      const ex = catExtra();
      return idx().entrypoints.filter((ep) => {
        if (cr !== "all" && ep.crateName !== cr) return false;
        if (ex !== "all" && ep.model.kind !== ex) return false;
        if (
          q &&
          !`${ep.model.name} ${ep.crateName} ${ep.model.kind} ${ep.model.return_type} ${(ep.model.steps ?? []).map((s) => `${s.target} ${s.method}`).join(" ")}`
            .toLowerCase()
            .includes(q)
        ) {
          return false;
        }
        return true;
      });
    });

    return (
      <div>
        <div class="pb-3 mb-4 border-b flex items-baseline justify-between gap-2">
          <h1 class="text-[19px] font-bold tracking-tight">API Entrypoints</h1>
          <span class="mono text-[11.5px] text-[var(--subtle)]">
            {rows().length} / {idx().entrypoints.length}
          </span>
        </div>
        <div class="flex flex-wrap items-center gap-2 mb-4 mono text-[11.5px]">
          <input
            type="text"
            placeholder="Filter mutations, queries, webhooks, targets..."
            value={catQ()}
            onInput={(e) => setCatQ(e.currentTarget.value)}
            class="h-8 px-2.5 rounded border bg-[var(--background)] flex-1 min-w-[200px]"
          />
          <select
            value={catCrate()}
            onChange={(e) => setCatCrate(e.currentTarget.value)}
            class="h-8 px-2 rounded border bg-[var(--background)]"
          >
            <option value="all">All servers</option>
            <For each={serverCrates()}>{(c) => <option value={c}>{c}</option>}</For>
          </select>
          <select
            value={catExtra()}
            onChange={(e) => setCatExtra(e.currentTarget.value)}
            class="h-8 px-2 rounded border bg-[var(--background)]"
          >
            <option value="all">All kinds</option>
            <option value="gql_mutation">GraphQL Mutation</option>
            <option value="gql_query">GraphQL Query</option>
            <option value="gql_subscription">GraphQL Subscription</option>
            <option value="http_route">HTTP Route</option>
          </select>
        </div>
        <div class="rounded-md border overflow-x-auto bg-[var(--background)]">
          <table class="w-full text-left mono text-[11.5px] border-collapse">
            <thead>
              <tr class="border-b bg-[var(--surface)] text-[10.5px] text-[var(--subtle)] uppercase">
                <th class="py-2 px-2.5">Kind</th>
                <th class="py-2 px-2.5">Entrypoint</th>
                <th class="py-2 px-2.5">Server</th>
                <th class="py-2 px-2.5">Targets</th>
              </tr>
            </thead>
            <tbody>
              <For each={rows()}>
                {(ep) => (
                  <tr
                    class="border-b last:border-b-0 hover:bg-[var(--hover-bg)] cursor-pointer"
                    onClick={() =>
                      navigate({ view: "entrypoint", crate: ep.crateName, name: ep.model.name })
                    }
                  >
                    <td class="py-1.5 px-2.5 whitespace-nowrap">
                      <span class="d-badge">{entrypointKindLabel(ep.model.kind)}</span>
                    </td>
                    <td class="py-1.5 px-2.5 font-semibold" style={{ color: "var(--accent)" }}>
                      {ep.model.name}
                    </td>
                    <td class="py-1.5 px-2.5 text-[var(--subtle)] whitespace-nowrap">
                      {ep.crateName}
                    </td>
                    <td class="py-1.5 px-2.5 text-[var(--muted-foreground)]">
                      {(ep.model.steps ?? [])
                        .slice(0, 2)
                        .map((s) => `${s.target}::${s.method}`)
                        .join(", ") || "—"}
                      {(ep.model.steps?.length ?? 0) > 2
                        ? ` +${ep.model.steps!.length - 2}`
                        : ""}
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    );
  }

  // ── Ledger Template Detail & Catalogue Views ────────────────────────────
  function LedgerTemplateView(p: { crateName: string; code: string }) {
    const tpl = createMemo(() => idx().ledgerTemplateByKey.get(`${p.crateName}::${p.code}`));
    return (
      <Show
        when={tpl()}
        fallback={<div class="mono text-[12px] text-[var(--subtle)]">Template not found.</div>}
      >
        {(t) => {
          const loc = () => sm().ledgerTemplate(t().crateName, t().model.code);
          return (
            <div>
              <div class="flex flex-wrap items-center gap-2 mono text-[11px] text-[var(--subtle)] mb-2">
                <button
                  type="button"
                  class="hover:underline cursor-pointer"
                  onClick={() => navigate({ view: "ledger" })}
                >
                  Ledger
                </button>
                <span>/</span>
                <button
                  type="button"
                  class="hover:underline cursor-pointer"
                  onClick={() => navigate({ view: "crate", crate: t().crateName })}
                >
                  {t().crateName}
                </button>
              </div>
              <div class="flex flex-wrap items-center gap-2 mb-3">
                <h1 class="mono text-[18px] sm:text-[20px] font-bold break-all">
                  {t().model.code}
                </h1>
                <Show when={t().model.side}>
                  <span class="d-badge">{t().model.side}-bs</span>
                </Show>
                <Show when={t().model.entity_type}>
                  <span class="d-badge">entity: {t().model.entity_type}</span>
                </Show>
                <SourceLinks payload={props.payload} loc={loc()} />
              </div>

              <Show when={t().model.journal || t().model.effective}>
                <div class="mb-4 flex flex-wrap gap-3 mono text-[11.5px] text-[var(--muted-foreground)]">
                  <Show when={t().model.journal}>
                    <span>journal: {t().model.journal}</span>
                  </Show>
                  <Show when={t().model.effective}>
                    <span>effective: {t().model.effective}</span>
                  </Show>
                </div>
              </Show>

              <section class="mb-6">
                <h2 class="text-[13px] font-bold pb-1.5 mb-2.5 border-b">
                  T-Account Postings ({(t().model.entries ?? []).length})
                </h2>
                <div class="overflow-x-auto rounded-md border bg-[var(--surface)]">
                  <table class="w-full text-left border-collapse mono text-[11.5px]">
                    <thead>
                      <tr class="border-b text-[10.5px] uppercase text-[var(--subtle)]">
                        <th class="py-1.5 px-2.5">Dir</th>
                        <th class="py-1.5 px-2.5">Layer</th>
                        <th class="py-1.5 px-2.5">Account</th>
                        <th class="py-1.5 px-2.5">Units</th>
                        <th class="py-1.5 px-2.5">Currency</th>
                        <th class="py-1.5 px-2.5">Entry Type</th>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={t().model.entries ?? []}>
                        {(entry) => (
                          <tr class="border-b last:border-b-0">
                            <td class="py-1.5 px-2.5 font-semibold whitespace-nowrap">
                              <span class="d-badge">
                                {entry.direction === "DEBIT"
                                  ? "DR"
                                  : entry.direction === "CREDIT"
                                    ? "CR"
                                    : entry.direction}
                              </span>
                            </td>
                            <td class="py-1.5 px-2.5 whitespace-nowrap text-[var(--muted-foreground)]">
                              {entry.layer}
                            </td>
                            <td class="py-1.5 px-2.5 font-medium">{entry.account}</td>
                            <td class="py-1.5 px-2.5 text-[var(--muted-foreground)]">
                              {entry.units ?? "—"}
                            </td>
                            <td class="py-1.5 px-2.5 text-[var(--muted-foreground)]">
                              {entry.currency ?? "—"}
                            </td>
                            <td class="py-1.5 px-2.5 text-[var(--subtle)]">
                              {entry.entry_type ?? "—"}
                            </td>
                          </tr>
                        )}
                      </For>
                    </tbody>
                  </table>
                </div>
              </section>

              <section class="mb-6">
                <h2 class="text-[13px] font-bold pb-1.5 mb-2.5 border-b">
                  Posted By ({(t().model.posted_by ?? []).length})
                </h2>
                <Show
                  when={(t().model.posted_by ?? []).length > 0}
                  fallback={
                    <div class="mono text-[11.5px] text-[var(--subtle)]">
                      No direct ledger/service/effect callers resolved.
                    </div>
                  }
                >
                  <div class="flex flex-col gap-1.5">
                    <For each={t().model.posted_by ?? []}>
                      {(u) => {
                        const targetRoute = (): Route | null => {
                          if (u.caller_kind === "service") {
                            const sname = u.caller_name.split("::")[0];
                            return { view: "service", crate: u.caller_crate, name: sname };
                          }
                          if (u.caller_kind === "effect") {
                            return { view: "effect", crate: u.caller_crate, name: u.caller_name };
                          }
                          return { view: "crate", crate: u.caller_crate };
                        };
                        return (
                          <div class="flex flex-wrap items-center gap-2 mono text-[11.5px] px-2.5 py-1.5 rounded border bg-[var(--surface)]">
                            <span class="rule-tag">{u.caller_kind}</span>
                            <span class="text-[var(--subtle)]">{u.caller_crate}::</span>
                            <button
                              type="button"
                              class="font-semibold hover:underline cursor-pointer text-left"
                              style={{ color: "var(--accent)" }}
                              onClick={() => {
                                const r = targetRoute();
                                if (r) navigate(r);
                              }}
                            >
                              {u.caller_name}
                            </button>
                          </div>
                        );
                      }}
                    </For>
                  </div>
                </Show>
              </section>
            </div>
          );
        }}
      </Show>
    );
  }

  function LedgerCatalogue() {
    const [tab, setTab] = createSignal<"templates" | "velocity">("templates");
    const tplRows = createMemo(() => {
      const q = catQ().trim().toLowerCase();
      const cr = catCrate();
      return idx().ledgerTemplates.filter((t) => {
        if (cr !== "all" && t.crateName !== cr) return false;
        if (q) {
          const hay = `${t.model.code} ${t.crateName} ${t.model.entity_type ?? ""} ${(t.model.entries ?? []).map((e) => `${e.direction} ${e.layer} ${e.account}`).join(" ")}`.toLowerCase();
          if (!hay.includes(q)) return false;
        }
        return true;
      });
    });

    const velRows = createMemo(() => {
      const q = catQ().trim().toLowerCase();
      const cr = catCrate();
      return idx().velocityLimits.filter((v) => {
        if (cr !== "all" && v.crateName !== cr) return false;
        if (q) {
          const hay = `${v.model.name} ${v.crateName} ${v.model.layer} ${v.model.direction} ${v.model.amount}`.toLowerCase();
          if (!hay.includes(q)) return false;
        }
        return true;
      });
    });

    return (
      <div>
        <div class="flex flex-wrap items-center justify-between gap-2 pb-2 mb-3 border-b">
          <div class="flex items-center gap-2">
            <h1 class="text-[18px] font-bold">Ledger</h1>
            <button
              type="button"
              class={`d-badge clickable ${tab() === "templates" ? "font-bold" : ""}`}
              onClick={() => setTab("templates")}
            >
              Tx Templates ({idx().ledgerTemplates.length})
            </button>
            <button
              type="button"
              class={`d-badge clickable ${tab() === "velocity" ? "font-bold" : ""}`}
              onClick={() => setTab("velocity")}
            >
              Velocity Limits ({idx().velocityLimits.length})
            </button>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <input
              type="text"
              class="px-2 py-1 rounded border bg-[var(--surface)] mono text-[11.5px] w-48"
              placeholder="Filter templates or accounts..."
              value={catQ()}
              onInput={(e) => setCatQ(e.currentTarget.value)}
            />
            <select
              class="px-2 py-1 rounded border bg-[var(--surface)] mono text-[11.5px]"
              value={catCrate()}
              onChange={(e) => setCatCrate(e.currentTarget.value)}
            >
              <option value="all">All crates</option>
              <For each={idx().crates}>
                {(c) => <option value={c.name}>{c.name}</option>}
              </For>
            </select>
          </div>
        </div>

        <Show when={tab() === "templates"}>
          <div class="overflow-x-auto rounded-md border bg-[var(--surface)]">
            <table class="w-full text-left border-collapse mono text-[11.5px]">
              <thead>
                <tr class="border-b text-[10.5px] uppercase text-[var(--subtle)]">
                  <th class="py-1.5 px-2.5">Code</th>
                  <th class="py-1.5 px-2.5">Crate</th>
                  <th class="py-1.5 px-2.5">Side</th>
                  <th class="py-1.5 px-2.5">Postings</th>
                  <th class="py-1.5 px-2.5">Callers</th>
                </tr>
              </thead>
              <tbody>
                <For each={tplRows()}>
                  {(t) => (
                    <tr
                      class="border-b last:border-b-0 hover:bg-[var(--hover-bg)] cursor-pointer"
                      onClick={() =>
                        navigate({ view: "ledger_tpl", crate: t.crateName, code: t.model.code })
                      }
                    >
                      <td class="py-1.5 px-2.5 font-semibold" style={{ color: "var(--accent)" }}>
                        {t.model.code}
                      </td>
                      <td class="py-1.5 px-2.5 text-[var(--subtle)] whitespace-nowrap">
                        {t.crateName}
                      </td>
                      <td class="py-1.5 px-2.5 whitespace-nowrap">
                        <Show when={t.model.side} fallback="—">
                          <span class="d-badge">{t.model.side}</span>
                        </Show>
                      </td>
                      <td class="py-1.5 px-2.5 text-[var(--muted-foreground)]">
                        {(t.model.entries ?? [])
                          .map((e) => {
                            const d =
                              e.direction === "DEBIT"
                                ? "DR"
                                : e.direction === "CREDIT"
                                  ? "CR"
                                  : e.direction;
                            return `${d}[${e.layer}] ${e.account}`;
                          })
                          .join(" · ")}
                      </td>
                      <td class="py-1.5 px-2.5 text-[var(--subtle)] whitespace-nowrap">
                        {(t.model.posted_by ?? []).length}
                      </td>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </div>
        </Show>

        <Show when={tab() === "velocity"}>
          <div class="overflow-x-auto rounded-md border bg-[var(--surface)]">
            <table class="w-full text-left border-collapse mono text-[11.5px]">
              <thead>
                <tr class="border-b text-[10.5px] uppercase text-[var(--subtle)]">
                  <th class="py-1.5 px-2.5">Limit</th>
                  <th class="py-1.5 px-2.5">Crate</th>
                  <th class="py-1.5 px-2.5">Layer</th>
                  <th class="py-1.5 px-2.5">Direction</th>
                  <th class="py-1.5 px-2.5">Amount</th>
                  <th class="py-1.5 px-2.5">Condition</th>
                </tr>
              </thead>
              <tbody>
                <For each={velRows()}>
                  {(v) => (
                    <tr class="border-b last:border-b-0">
                      <td class="py-1.5 px-2.5 font-semibold flex items-center gap-1.5">
                        <span>{v.model.name}</span>
                        <SourceLinks
                          payload={props.payload}
                          loc={sm().velocityLimit(v.crateName, v.model.name)}
                          compact
                        />
                      </td>
                      <td class="py-1.5 px-2.5 text-[var(--subtle)] whitespace-nowrap">
                        {v.crateName}
                      </td>
                      <td class="py-1.5 px-2.5 whitespace-nowrap">
                        <span class="d-badge">{v.model.layer}</span>
                      </td>
                      <td class="py-1.5 px-2.5 whitespace-nowrap">{v.model.direction}</td>
                      <td class="py-1.5 px-2.5">{v.model.amount}</td>
                      <td class="py-1.5 px-2.5 text-[var(--subtle)]">
                        {v.model.condition ?? "—"}
                      </td>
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

  function EffectsCatalogue() {
    const rows = createMemo(() => {
      const q = catQ().trim().toLowerCase();
      const cr = catCrate();
      const ex = catExtra();
      const sort = catSort();
      const dir = catDir();
      const list = idx().effects.filter((ef) => {
        if (cr !== "all" && ef.crateName !== cr) return false;
        if (ex !== "all" && ex !== "with_io" && ex !== "may_pause" && ef.model.host !== ex)
          return false;
        if (ex === "with_io" && ef.model.io !== "with_io") return false;
        if (ex === "may_pause" && ef.model.pause !== "may_pause") return false;
        if (
          q &&
          !`${ef.model.name} ${ef.model.effect_name ?? ""} ${ef.crateName} ${ef.model.host}`
            .toLowerCase()
            .includes(q)
        )
          return false;
        return true;
      });
      return [...list].sort((a, b) => {
        let c = 0;
        if (sort === "name") c = a.model.name.localeCompare(b.model.name);
        else if (sort === "crate") c = a.crateName.localeCompare(b.crateName);
        else if (sort === "host") c = a.model.host.localeCompare(b.model.host);
        else if (sort === "steps") c = a.stepCount - b.stepCount;
        return c * dir;
      });
    });

    return (
      <div>
        <div class="pb-3 mb-4 border-b">
          <h1 class="mono text-[18px] font-bold">Effects</h1>
        </div>
        <div class="flex flex-wrap items-center gap-2 mb-3">
          <input
            type="text"
            value={catQ()}
            onInput={(e) => setCatQ(e.currentTarget.value)}
            placeholder="Filter effects..."
            class="px-2.5 py-1.5 rounded border bg-[var(--background)] mono text-[12px] min-w-[180px] flex-1 max-w-[300px]"
          />
          <CrateFilterSelect />
          <select
            value={catExtra()}
            onChange={(e) => setCatExtra(e.currentTarget.value)}
            class="px-2 py-1.5 rounded border bg-[var(--background)] mono text-[12px]"
          >
            <option value="all">all hosts</option>
            <option value="synchronous">sync</option>
            <option value="job">job</option>
            <option value="sweep">sweep</option>
            <option value="sub_effect">sub_effect</option>
            <option value="subscription">subscription</option>
            <option value="inbox">inbox</option>
            <option value="resident">resident</option>
            <option value="batch">batch</option>
            <option value="with_io">with_io</option>
            <option value="may_pause">may_pause</option>
          </select>
          <span class="mono text-[11px] text-[var(--subtle)] ml-auto">{rows().length}</span>
        </div>
        <div class="d-table-wrap">
          <table class="d-table">
            <thead>
              <tr>
                <th class="cursor-pointer" onClick={() => toggleSort("name")}>Effect</th>
                <th class="cursor-pointer" onClick={() => toggleSort("crate")}>Crate</th>
                <th class="cursor-pointer" onClick={() => toggleSort("host")}>Host</th>
                <th>Caps</th>
                <th class="cursor-pointer" onClick={() => toggleSort("steps")}>Steps</th>
                <th>Source</th>
              </tr>
            </thead>
            <tbody>
              <For each={rows()}>
                {(ef) => (
                  <tr
                    class="cursor-pointer"
                    onClick={() =>
                      navigate({ view: "effect", crate: ef.crateName, name: ef.model.name })
                    }
                  >
                    <td class="mono font-bold" style={{ color: "var(--c-effect)" }}>
                      {ef.model.name}
                    </td>
                    <td class="mono">{ef.crateName}</td>
                    <td>
                      <span class="d-badge effect">{effectHostLabel(ef.model.host)}</span>
                    </td>
                    <td class="mono text-[11px]">
                      {ef.model.io}
                      {ef.model.pause === "may_pause" ? " · pause" : ""}
                    </td>
                    <td class="mono text-right">{ef.stepCount}</td>
                    <td>
                      <SourceLinks
                        payload={props.payload}
                        loc={sm().effect(ef.crateName, ef.model.name)}
                      />
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    );
  }

  function TableView(p: { tableName: string }) {
    const table = () => idx().tableByName.get(p.tableName);
    const linked = () => idx().tableEntities.get(p.tableName) ?? [];

    return (
      <Show when={table()} fallback={<div class="mono">Table not found</div>}>
        {(t) => (
          <div>
            <div class="flex flex-wrap items-start justify-between gap-3 pb-3.5 mb-5 border-b">
              <div>
                <div class="flex items-baseline flex-wrap gap-2 mono">
                  <span class="text-[15px] font-semibold" style={{ color: "var(--c-kw)" }}>
                    table
                  </span>
                  <span
                    class="text-[21px] font-bold tracking-tight break-all"
                    style={{ color: "var(--c-sql)" }}
                  >
                    {t().name}
                  </span>
                </div>
                <div class="flex flex-wrap items-center gap-1.5 mt-2">
                  <span class="d-badge">{t().file}</span>
                  <span class="d-badge sql">{t().columns?.length ?? 0} cols</span>
                  <span class="d-badge">{t().indexes?.length ?? 0} indexes</span>
                  <For each={linked()}>
                    {(e) => (
                      <button
                        type="button"
                        class="d-badge entity clickable"
                        onClick={() =>
                          navigate({ view: "entity", crate: e.crateName, name: e.model.name })
                        }
                      >
                        entity {e.key}
                      </button>
                    )}
                  </For>
                </div>
              </div>
              <SourceLinks payload={props.payload} loc={sm().table(t().name)} />
            </div>

            <Show when={t().partition_by}>
              <section class="mb-5">
                <div class="pb-1.5 mb-2 border-b font-bold text-[13.5px]">Partition</div>
                <div class="sig-block">{t().partition_by}</div>
              </section>
            </Show>

            <section class="mb-6">
              <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                <span>Columns</span>
                <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                  {t().columns?.length ?? 0}
                </span>
              </div>
              <div class="d-table-wrap">
                <table class="d-table">
                  <thead>
                    <tr>
                      <th>Column</th>
                      <th>Definition</th>
                    </tr>
                  </thead>
                  <tbody>
                    <For each={t().columns ?? []}>
                      {(c) => (
                        <tr>
                          <td class="mono font-semibold whitespace-nowrap">{c.name}</td>
                          <td class="mono">{c.definition}</td>
                        </tr>
                      )}
                    </For>
                  </tbody>
                </table>
              </div>
            </section>

            <Show when={(t().constraints?.length ?? 0) > 0}>
              <section class="mb-6">
                <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                  <span>Constraints</span>
                  <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                    {t().constraints!.length}
                  </span>
                </div>
                <div class="sig-block flex flex-col gap-1">
                  <For each={t().constraints}>{(c) => <div>{c}</div>}</For>
                </div>
              </section>
            </Show>

            <Show when={(t().indexes?.length ?? 0) > 0}>
              <section>
                <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
                  <span>Indexes</span>
                  <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                    {t().indexes!.length}
                  </span>
                </div>
                <div class="d-table-wrap">
                  <table class="d-table">
                    <thead>
                      <tr>
                        <th>Kind</th>
                        <th>Index</th>
                        <th>Source</th>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={t().indexes}>
                        {(ix) => (
                          <tr>
                            <td>
                              <span class={`d-badge ${ix.unique ? "pub" : ""}`}>
                                {ix.unique ? "unique" : "index"}
                              </span>
                            </td>
                            <td class="mono">
                              <span class="font-semibold">{ix.name}</span> ({ix.columns})
                              <Show when={ix.include}> INCLUDE ({ix.include})</Show>
                              <Show when={ix.where_clause}> WHERE {ix.where_clause}</Show>
                            </td>
                            <td>
                              <SourceLinks
                                payload={props.payload}
                                loc={sm().index(t().name, ix.name)}
                                compact
                              />
                            </td>
                          </tr>
                        )}
                      </For>
                    </tbody>
                  </table>
                </div>
              </section>
            </Show>
          </div>
        )}
      </Show>
    );
  }

  function CallerView(p: { crateName: string }) {
    const calls = () => idx().externalCallers.get(p.crateName) ?? [];
    return (
      <div>
        <div class="pb-3.5 mb-5 border-b">
          <div class="flex items-baseline gap-2 mono">
            <span class="text-[15px] font-semibold" style={{ color: "var(--c-kw)" }}>
              caller
            </span>
            <span class="text-[21px] font-bold">{p.crateName}</span>
          </div>
          <div class="mt-2">
            <span class="d-badge">{calls().length} calls</span>
          </div>
        </div>
        <div class="d-table-wrap">
          <table class="d-table">
            <thead>
              <tr>
                <th>Kind</th>
                <th>Caller</th>
                <th>Crate</th>
                <th>Entity</th>
                <th>Method</th>
              </tr>
            </thead>
            <tbody>
              <For each={calls()}>
                {(item) => (
                  <tr
                    class="cursor-pointer"
                    onClick={() =>
                      navigate({
                        view: "entity",
                        crate: item.entity.crateName,
                        name: item.entity.model.name,
                        focusFn: item.caller.method === "create" ? undefined : item.caller.method,
                      })
                    }
                  >
                    <td>
                      <span class="d-badge">{item.caller.caller_kind}</span>
                    </td>
                    <td class="mono font-semibold">{item.caller.caller_name}</td>
                    <td class="mono">{item.entity.crateName}</td>
                    <td class="mono font-bold" style={{ color: "var(--c-entity)" }}>
                      {item.entity.model.name}
                    </td>
                    <td>
                      <span class="d-badge cmd">{item.caller.method}()</span>
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    );
  }

  // ── Global Catalogues ───────────────────────────────────────────────────
  function CrateFilterSelect() {
    return (
      <select
        value={catCrate()}
        onChange={(e) => setCatCrate(e.currentTarget.value)}
        class="h-7 px-2 rounded border bg-[var(--background)] mono text-[11.5px] focus:outline-none focus:border-[var(--accent)]"
      >
        <option value="all">All crates ({idx().crates.length})</option>
        <For each={idx().crates}>
          {(c) => <option value={c.name}>{c.name}</option>}
        </For>
      </select>
    );
  }

  function EntitiesCatalogue() {
    const rows = createMemo(() => {
      const q = catQ().trim().toLowerCase();
      const cr = catCrate();
      const ex = catExtra();
      const list = idx().entities.filter((e) => {
        if (cr !== "all" && e.crateName !== cr) return false;
        if (ex === "publishes" && e.model.public_events.length === 0) return false;
        if (ex === "nested" && e.model.nested.length === 0) return false;
        if (
          q &&
          !`${e.crateName} ${e.model.name} ${e.model.id_type ?? ""} ${e.model.persistence?.repo_name ?? ""}`
            .toLowerCase()
            .includes(q)
        ) {
          return false;
        }
        return true;
      });
      const s = catSort();
      const d = catDir();
      list.sort((a, b) => {
        if (s === "events") return (b.model.events.length - a.model.events.length) * d;
        if (s === "cmds") return (b.cmds.length - a.cmds.length) * d;
        if (s === "callers") return (b.model.used_by.length - a.model.used_by.length) * d;
        return a.model.name.localeCompare(b.model.name) * d;
      });
      return list;
    });

    return (
      <div>
        <div class="flex items-baseline gap-2 pb-3 mb-4 border-b">
          <span class="mono text-[20px] font-bold">Entities</span>
          <span class="mono text-[11.5px] text-[var(--subtle)]">
            {rows().length} / {idx().summary.entities}
          </span>
        </div>
        <div class="flex flex-wrap items-center gap-1.5 mb-3">
          <input
            type="text"
            value={catQ()}
            onInput={(e) => setCatQ(e.currentTarget.value)}
            placeholder="Filter entities..."
            class="h-7 px-2.5 rounded border bg-[var(--background)] mono text-[11.5px] focus:outline-none focus:border-[var(--accent)] w-full sm:w-60"
          />
          <CrateFilterSelect />
          {[
            ["all", "All"],
            ["publishes", "Publishes"],
            ["nested", "Has nested"],
          ].map(([k, lbl]) => (
            <button
              type="button"
              class={`px-2.5 py-0.5 rounded-full border mono text-[11px] cursor-pointer ${catExtra() === k ? "bg-[var(--accent-bg)] border-[var(--accent-border)] text-[var(--accent)] font-semibold" : "bg-[var(--surface)] text-[var(--muted-foreground)]"}`}
              onClick={() => setCatExtra(k)}
            >
              {lbl}
            </button>
          ))}
        </div>
        <div class="d-table-wrap">
          <table class="d-table">
            <thead>
              <tr>
                <th>Crate</th>
                <th class="cursor-pointer" onClick={() => toggleSort("name")}>
                  Entity
                </th>
                <th>ID</th>
                <th class="cursor-pointer" onClick={() => toggleSort("events")}>
                  Events
                </th>
                <th class="cursor-pointer" onClick={() => toggleSort("cmds")}>
                  Cmds
                </th>
                <th>Publishes</th>
                <th>Repo</th>
                <th class="cursor-pointer" onClick={() => toggleSort("callers")}>
                  Callers
                </th>
                <th>Source</th>
              </tr>
            </thead>
            <tbody>
              <For each={rows()}>
                {(e) => (
                  <tr
                    class="cursor-pointer"
                    onClick={() =>
                      navigate({ view: "entity", crate: e.crateName, name: e.model.name })
                    }
                  >
                    <td class="mono">{e.crateName}</td>
                    <td class="mono font-bold" style={{ color: "var(--c-entity)" }}>
                      {e.model.name}
                    </td>
                    <td class="mono">{e.model.id_type ?? "—"}</td>
                    <td class="mono text-right">{e.model.events.length}</td>
                    <td class="mono text-right">{e.cmds.length}</td>
                    <td class="mono text-right">{e.model.public_events.length || "—"}</td>
                    <td class="mono">{e.model.persistence?.repo_name ?? "—"}</td>
                    <td class="mono text-right">{e.model.used_by.length}</td>
                    <td>
                      <SourceLinks
                        payload={props.payload}
                        loc={sm().entity(e.crateName, e.model.name)}
                        compact
                      />
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    );
  }

  function ValuesCatalogue() {
    const rows = createMemo(() => {
      const q = catQ().trim().toLowerCase();
      const cr = catCrate();
      const ex = catExtra();
      const list = idx().values.filter((v) => {
        if (cr !== "all" && v.crateName !== cr) return false;
        if (ex === "struct" && v.model.kind !== "struct") return false;
        if (ex === "enum" && v.model.kind !== "enum") return false;
        if (ex === "rules" && !v.hasRules) return false;
        if (ex === "shared" && (v.model.used_by?.length ?? 0) < 2) return false;
        if (q && !`${v.crateName} ${v.model.name}`.toLowerCase().includes(q)) return false;
        return true;
      });
      const s = catSort();
      const d = catDir();
      list.sort((a, b) => {
        if (s === "used")
          return ((b.model.used_by?.length ?? 0) - (a.model.used_by?.length ?? 0)) * d;
        if (s === "fns") return (b.methodCount - a.methodCount) * d;
        return a.model.name.localeCompare(b.model.name) * d;
      });
      return list;
    });

    return (
      <div>
        <div class="flex items-baseline gap-2 pb-3 mb-4 border-b">
          <span class="mono text-[20px] font-bold">Values</span>
          <span class="mono text-[11.5px] text-[var(--subtle)]">
            {rows().length} / {idx().summary.values}
          </span>
        </div>
        <div class="flex flex-wrap items-center gap-1.5 mb-3">
          <input
            type="text"
            value={catQ()}
            onInput={(e) => setCatQ(e.currentTarget.value)}
            placeholder="Filter values..."
            class="h-7 px-2.5 rounded border bg-[var(--background)] mono text-[11.5px] focus:outline-none focus:border-[var(--accent)] w-full sm:w-60"
          />
          <CrateFilterSelect />
          {[
            ["all", "All"],
            ["struct", "struct"],
            ["enum", "enum"],
            ["rules", "With validation"],
            ["shared", "Shared ≥2"],
          ].map(([k, lbl]) => (
            <button
              type="button"
              class={`px-2.5 py-0.5 rounded-full border mono text-[11px] cursor-pointer ${catExtra() === k ? "bg-[var(--accent-bg)] border-[var(--accent-border)] text-[var(--accent)] font-semibold" : "bg-[var(--surface)] text-[var(--muted-foreground)]"}`}
              onClick={() => setCatExtra(k)}
            >
              {lbl}
            </button>
          ))}
        </div>
        <div class="d-table-wrap">
          <table class="d-table">
            <thead>
              <tr>
                <th>Crate</th>
                <th class="cursor-pointer" onClick={() => toggleSort("name")}>
                  Value
                </th>
                <th>Kind</th>
                <th>Shape</th>
                <th class="cursor-pointer" onClick={() => toggleSort("fns")}>
                  Methods
                </th>
                <th>Guards</th>
                <th class="cursor-pointer" onClick={() => toggleSort("used")}>
                  Used by
                </th>
                <th>Source</th>
              </tr>
            </thead>
            <tbody>
              <For each={rows()}>
                {(v) => (
                  <tr
                    class="cursor-pointer"
                    onClick={() =>
                      navigate({ view: "value", crate: v.crateName, name: v.model.name })
                    }
                  >
                    <td class="mono">{v.crateName}</td>
                    <td class="mono whitespace-nowrap">
                      <span style={{ color: "var(--c-kw)" }}>{visStr(v.model.vis)}</span>{" "}
                      <span class="font-bold" style={{ color: "var(--c-value)" }}>
                        {v.model.name}
                      </span>
                    </td>
                    <td>
                      <span class="d-badge">{v.model.kind}</span>
                    </td>
                    <td class="mono">
                      {v.model.kind === "enum"
                        ? `${v.model.variants?.length ?? 0} variants`
                        : `${v.model.fields?.length ?? 0} fields`}
                    </td>
                    <td class="mono text-right">{v.methodCount || "—"}</td>
                    <td>
                      <Show
                        when={v.guardCount > 0}
                        fallback={<span class="text-[var(--subtle)]">—</span>}
                      >
                        <span class="d-badge reject">{v.guardCount}</span>
                      </Show>
                    </td>
                    <td>
                      <Show
                        when={(v.model.used_by?.length ?? 0) > 0}
                        fallback={<span class="text-[var(--subtle)]">—</span>}
                      >
                        <span class="d-badge">× {v.model.used_by!.length}</span>
                      </Show>
                    </td>
                    <td>
                      <SourceLinks
                        payload={props.payload}
                        loc={sm().value(v.crateName, v.model.name)}
                        compact
                      />
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    );
  }

  function EventsCatalogue() {
    const publishedCount = createMemo(
      () => idx().allEvents.filter((x) => x.meta.publishes.length > 0).length,
    );
    const rows = createMemo(() => {
      const q = catQ().trim().toLowerCase();
      const cr = catCrate();
      const ex = catExtra();
      return idx().allEvents.filter((x) => {
        if (cr !== "all" && x.entity.crateName !== cr) return false;
        if (ex === "published" && x.meta.publishes.length === 0) return false;
        if (
          q &&
          !`${x.entity.crateName} ${x.entity.model.name} ${x.meta.ev.name} ${x.meta.publishes.map((p) => p.target_event).join(" ")}`
            .toLowerCase()
            .includes(q)
        ) {
          return false;
        }
        return true;
      });
    });

    return (
      <div>
        <div class="flex items-baseline gap-2 pb-3 mb-4 border-b">
          <span class="mono text-[20px] font-bold">Events</span>
          <span class="mono text-[11.5px] text-[var(--subtle)]">
            {rows().length} / {idx().allEvents.length}
          </span>
        </div>
        <div class="flex flex-wrap items-center gap-1.5 mb-3">
          <input
            type="text"
            value={catQ()}
            onInput={(e) => setCatQ(e.currentTarget.value)}
            placeholder="Filter events or published targets..."
            class="h-7 px-2.5 rounded border bg-[var(--background)] mono text-[11.5px] focus:outline-none focus:border-[var(--accent)] w-full sm:w-64"
          />
          <CrateFilterSelect />
          {[
            ["all", "All"],
            ["published", `Published (${publishedCount()})`],
          ].map(([k, lbl]) => (
            <button
              type="button"
              class={`px-2.5 py-0.5 rounded-full border mono text-[11px] cursor-pointer ${catExtra() === k ? "bg-[var(--accent-bg)] border-[var(--accent-border)] text-[var(--accent)] font-semibold" : "bg-[var(--surface)] text-[var(--muted-foreground)]"}`}
              onClick={() => setCatExtra(k)}
            >
              {lbl}
            </button>
          ))}
        </div>
        <div class="d-table-wrap">
          <table class="d-table">
            <thead>
              <tr>
                <th>Crate</th>
                <th>Entity</th>
                <th>Event</th>
                <th>Emitted by</th>
                <th>Publishes</th>
                <th>Source</th>
              </tr>
            </thead>
            <tbody>
              <For each={rows()}>
                {(x) => (
                  <tr
                    class="cursor-pointer"
                    onClick={() =>
                      navigate({
                        view: "entity",
                        crate: x.entity.crateName,
                        name: x.entity.model.name,
                        focusEvent: x.meta.ev.name,
                      })
                    }
                  >
                    <td class="mono">{x.entity.crateName}</td>
                    <td class="mono" style={{ color: "var(--c-entity)" }}>
                      {x.entity.model.name}
                    </td>
                    <td class="mono font-bold" style={{ color: "var(--c-event)" }}>
                      {x.meta.ev.name}
                    </td>
                    <td>
                      <div class="flex flex-wrap gap-1">
                        <For
                          each={x.meta.emittedBy}
                          fallback={<span class="text-[var(--subtle)]">—</span>}
                        >
                          {(em) => (
                            <span class={`d-badge ${em.kind === "create" ? "pub" : "cmd"}`}>
                              {em.name}
                            </span>
                          )}
                        </For>
                      </div>
                    </td>
                    <td>
                      <div class="flex flex-wrap gap-1">
                        <For
                          each={x.meta.publishes}
                          fallback={<span class="text-[var(--subtle)]">—</span>}
                        >
                          {(pub) => (
                            <span class="d-badge pub">
                              {pub.target_event} [{pub.channel}]
                            </span>
                          )}
                        </For>
                      </div>
                    </td>
                    <td>
                      <SourceLinks
                        payload={props.payload}
                        loc={sm().event(x.entity.crateName, x.entity.model.name, x.meta.ev.name)}
                        compact
                      />
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    );
  }

  function CommandsCatalogue() {
    const rows = createMemo(() => {
      const q = catQ().trim().toLowerCase();
      const cr = catCrate();
      const ex = catExtra();
      return idx().allCommands.filter((x) => {
        if (cr !== "all" && x.entity.crateName !== cr) return false;
        if (ex === "reject" && x.cmd.guards.length === 0) return false;
        if (ex === "idem" && x.cmd.idempotent_if.length === 0) return false;
        if (
          q &&
          !`${x.entity.crateName} ${x.entity.model.name} ${x.cmd.name} ${x.cmd.guards.map((g) => g.rejection).join(" ")} ${x.cmd.emitted_events.map((e) => e.variant).join(" ")}`
            .toLowerCase()
            .includes(q)
        ) {
          return false;
        }
        return true;
      });
    });

    return (
      <div>
        <div class="flex items-baseline gap-2 pb-3 mb-4 border-b">
          <span class="mono text-[20px] font-bold">Commands</span>
          <span class="mono text-[11.5px] text-[var(--subtle)]">
            {rows().length} / {idx().allCommands.length}
          </span>
        </div>
        <div class="flex flex-wrap items-center gap-1.5 mb-3">
          <input
            type="text"
            value={catQ()}
            onInput={(e) => setCatQ(e.currentTarget.value)}
            placeholder="Filter commands, rejections, events..."
            class="h-7 px-2.5 rounded border bg-[var(--background)] mono text-[11.5px] focus:outline-none focus:border-[var(--accent)] w-full sm:w-64"
          />
          <CrateFilterSelect />
          {[
            ["all", "All"],
            ["reject", "With rejections"],
            ["idem", "Idempotent"],
          ].map(([k, lbl]) => (
            <button
              type="button"
              class={`px-2.5 py-0.5 rounded-full border mono text-[11px] cursor-pointer ${catExtra() === k ? "bg-[var(--accent-bg)] border-[var(--accent-border)] text-[var(--accent)] font-semibold" : "bg-[var(--surface)] text-[var(--muted-foreground)]"}`}
              onClick={() => setCatExtra(k)}
            >
              {lbl}
            </button>
          ))}
        </div>
        <div class="d-table-wrap">
          <table class="d-table">
            <thead>
              <tr>
                <th>Crate</th>
                <th>Entity</th>
                <th>Command</th>
                <th>Idem</th>
                <th>Rejects</th>
                <th>Emits</th>
                <th>Callers</th>
                <th>Source</th>
              </tr>
            </thead>
            <tbody>
              <For each={rows()}>
                {(x) => (
                  <tr
                    class="cursor-pointer"
                    onClick={() =>
                      navigate({
                        view: "entity",
                        crate: x.entity.crateName,
                        name: x.entity.model.name,
                        focusFn: x.cmd.name,
                      })
                    }
                  >
                    <td class="mono">{x.entity.crateName}</td>
                    <td class="mono" style={{ color: "var(--c-entity)" }}>
                      {x.entity.model.name}
                    </td>
                    <td class="mono font-bold" style={{ color: "var(--c-cmd)" }}>
                      {x.cmd.name}()
                    </td>
                    <td>
                      <Show
                        when={x.cmd.idempotent_if.length > 0}
                        fallback={<span class="text-[var(--subtle)]">—</span>}
                      >
                        <span class="d-badge idem">yes</span>
                      </Show>
                    </td>
                    <td>
                      <Show
                        when={x.cmd.guards.length > 0}
                        fallback={<span class="text-[var(--subtle)]">—</span>}
                      >
                        <span class="d-badge reject">{x.cmd.guards.length}</span>
                      </Show>
                    </td>
                    <td>
                      <div class="flex flex-wrap gap-1">
                        <For
                          each={x.cmd.emitted_events}
                          fallback={<span class="text-[var(--subtle)]">—</span>}
                        >
                          {(em) => <span class="d-badge event">{em.variant}</span>}
                        </For>
                      </div>
                    </td>
                    <td class="mono text-right">{x.callers.length}</td>
                    <td>
                      <SourceLinks
                        payload={props.payload}
                        loc={sm().method("cmd", x.entity.crateName, x.entity.model.name, x.cmd.name)}
                        compact
                      />
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    );
  }

  function SchemaCatalogue() {
    const enums = createMemo(() => Object.values(props.atlas.migrations?.enums ?? {}));
    const objs = createMemo(() => Object.values(props.atlas.migrations?.objects ?? {}));
    const rows = createMemo(() => {
      const q = catQ().trim().toLowerCase();
      const ex = catExtra();
      return idx().tables.filter((t) => {
        if (ex === "linked" && !(idx().tableEntities.get(t.name)?.length)) return false;
        if (q && !`${t.name} ${t.file}`.toLowerCase().includes(q)) return false;
        return true;
      });
    });

    return (
      <div>
        <div class="flex flex-wrap items-baseline gap-2 pb-3 mb-4 border-b">
          <span class="mono text-[20px] font-bold">Schema</span>
          <span class="mono text-[11.5px] text-[var(--subtle)]">
            {rows().length} tables · {enums().length} enums · {objs().length} objects
          </span>
        </div>
        <div class="flex flex-wrap items-center gap-1.5 mb-3">
          <input
            type="text"
            value={catQ()}
            onInput={(e) => setCatQ(e.currentTarget.value)}
            placeholder="Filter SQL tables or migration files..."
            class="h-7 px-2.5 rounded border bg-[var(--background)] mono text-[11.5px] focus:outline-none focus:border-[var(--accent)] w-full sm:w-64"
          />
          {[
            ["all", "All tables"],
            ["linked", `Linked to Entity (${idx().tableEntities.size})`],
          ].map(([k, lbl]) => (
            <button
              type="button"
              class={`px-2.5 py-0.5 rounded-full border mono text-[11px] cursor-pointer ${catExtra() === k ? "bg-[var(--accent-bg)] border-[var(--accent-border)] text-[var(--accent)] font-semibold" : "bg-[var(--surface)] text-[var(--muted-foreground)]"}`}
              onClick={() => setCatExtra(k)}
            >
              {lbl}
            </button>
          ))}
        </div>

        <div class="d-table-wrap mb-6">
          <table class="d-table">
            <thead>
              <tr>
                <th>Table</th>
                <th>Entity</th>
                <th>Cols</th>
                <th>Indexes</th>
                <th>Migration</th>
                <th>Source</th>
              </tr>
            </thead>
            <tbody>
              <For each={rows()}>
                {(t) => {
                  const ents = idx().tableEntities.get(t.name) ?? [];
                  return (
                    <tr
                      class="cursor-pointer"
                      onClick={() => navigate({ view: "table", name: t.name })}
                    >
                      <td class="mono font-bold" style={{ color: "var(--c-sql)" }}>
                        {t.name}
                      </td>
                      <td>
                        <div class="flex flex-wrap gap-1">
                          <For each={ents} fallback={<span class="text-[var(--subtle)]">—</span>}>
                            {(e) => <span class="d-badge entity">{e.key}</span>}
                          </For>
                        </div>
                      </td>
                      <td class="mono text-right">{t.columns?.length ?? 0}</td>
                      <td class="mono text-right">{t.indexes?.length ?? 0}</td>
                      <td class="mono text-[var(--muted-foreground)]">
                        <GithubFileLink payload={props.payload} file={t.file} />
                      </td>
                      <td>
                        <SourceLinks
                          payload={props.payload}
                          loc={sm().table(t.name)}
                          compact
                        />
                      </td>
                    </tr>
                  );
                }}
              </For>
            </tbody>
          </table>
        </div>

        <Show when={enums().length > 0}>
          <section class="mb-6">
            <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
              <span>SQL Enums</span>
              <span class="mono text-[11px] text-[var(--subtle)]">{enums().length}</span>
            </div>
            <div class="d-table-wrap">
              <table class="d-table">
                <thead>
                  <tr>
                    <th>Enum</th>
                    <th>Variants</th>
                    <th>Source</th>
                  </tr>
                </thead>
                <tbody>
                  <For each={enums()}>
                    {(en) => (
                      <tr>
                        <td class="mono font-bold">{en.name}</td>
                        <td class="mono">{en.variants.join(", ")}</td>
                        <td>
                          <SourceLinks
                            payload={props.payload}
                            loc={sm().sqlEnum(en.name)}
                          />
                        </td>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
            </div>
          </section>
        </Show>

        <Show when={objs().length > 0}>
          <section>
            <div class="flex items-center gap-2 pb-1.5 mb-2.5 border-b font-bold text-[13.5px]">
              <span>Functions / Sequences / Triggers</span>
              <span class="mono text-[11px] text-[var(--subtle)]">{objs().length}</span>
            </div>
            <div class="flex flex-col gap-2">
              <For each={objs()}>
                {(o) => (
                  <div class="rounded-md border bg-[var(--background)] overflow-hidden">
                    <div class="flex items-center justify-between gap-2 px-3 py-1.5 bg-[var(--code-bg)] border-b mono text-[12px]">
                      <div class="flex items-center gap-2">
                        <span class="d-badge">{o.kind}</span>
                        <span class="font-bold">{o.name}</span>
                      </div>
                      <SourceLinks
                        payload={props.payload}
                        loc={sm().sqlObj(o.kind, o.name)}
                      />
                    </div>
                    <div class="p-2.5">
                      <SqlCodeBlock sql={o.definition} />
                    </div>
                  </div>
                )}
              </For>
            </div>
          </section>
        </Show>
      </div>
    );
  }

  function WarningsView() {
    return (
      <div>
        <div class="flex items-baseline gap-2 pb-3 mb-4 border-b">
          <span class="mono text-[20px] font-bold">Parser Warnings</span>
          <span class="mono text-[11.5px] text-[var(--subtle)]">
            {props.atlas.warnings.length}
          </span>
        </div>
        <div class="d-table-wrap">
          <table class="d-table">
            <thead>
              <tr>
                <th>Hook</th>
                <th>Crate</th>
                <th>Message</th>
                <th>File</th>
              </tr>
            </thead>
            <tbody>
              <For each={props.atlas.warnings}>
                {(w) => {
                  const m = w.message.match(/for\s+([A-Z][A-Za-z0-9_]+)/);
                  const target = m ? idx().entityByKey.get(`${w.crate_name}::${m[1]}`) : undefined;
                  return (
                    <tr
                      class={target ? "cursor-pointer" : ""}
                      onClick={() =>
                        target &&
                        navigate({ view: "entity", crate: target.crateName, name: target.model.name })
                      }
                    >
                      <td>
                        <span class="d-badge warn">{w.hook}</span>
                      </td>
                      <td class="mono">{w.crate_name}</td>
                      <td class="mono">{w.message}</td>
                      <td class="mono text-[var(--muted-foreground)]">
                        <GithubFileLink payload={props.payload} file={w.file} />
                      </td>
                    </tr>
                  );
                }}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    );
  }

  function RawView() {
    const [filter, setFilter] = createSignal("");
    const lines = createMemo(() => props.payload.raw_text.split(/\r?\n/));
    const filtered = createMemo(() => {
      const q = filter().trim().toLowerCase();
      if (!q) return lines().map((text, i) => ({ n: i + 1, text }));
      const out: Array<{ n: number; text: string }> = [];
      lines().forEach((text, i) => {
        if (text.toLowerCase().includes(q)) out.push({ n: i + 1, text });
      });
      return out;
    });

    return (
      <div class="rounded-md border bg-[var(--background)] overflow-hidden">
        <div class="flex flex-wrap items-center justify-between gap-2 px-3 py-2 bg-[var(--code-bg)] border-b mono text-[12px]">
          <div class="flex items-center gap-3 text-[var(--muted-foreground)]">
            <span class="font-bold text-[var(--foreground)]">.archetype</span>
            <span>{lines().length.toLocaleString()} lines</span>
          </div>
          <div class="flex items-center gap-2">
            <input
              type="text"
              value={filter()}
              onInput={(e) => setFilter(e.currentTarget.value)}
              placeholder="Filter lines..."
              class="h-7 px-2 rounded border bg-[var(--background)] mono text-[11.5px] focus:outline-none focus:border-[var(--accent)] w-44"
            />
            <button
              type="button"
              onClick={copyRaw}
              class="inline-flex items-center gap-1.5 h-7 px-2.5 rounded border bg-[var(--background)] hover:bg-[var(--hover-bg)] mono text-[11.5px] cursor-pointer"
            >
              <Show when={copiedRaw()} fallback={<Copy size={12} />}>
                <Check size={12} style={{ color: "var(--add-fg)" }} />
              </Show>
              <span>{copiedRaw() ? "Copied" : "Copy"}</span>
            </button>
          </div>
        </div>
        <div class="overflow-x-auto max-h-[75vh]">
          <pre class="p-3 mono text-[11.5px] leading-relaxed m-0">
            <For each={filtered().slice(0, 3000)}>
              {(row) => (
                <div>
                  <span class="select-none inline-block w-12 text-right pr-3 text-[var(--subtle)]">
                    {row.n}
                  </span>
                  <span>
                    <ArchetypeRawLine payload={props.payload} line={row.text} />
                  </span>
                </div>
              )}
            </For>
          </pre>
        </div>
      </div>
    );
  }

  // ── Sidebar TOC & Tree ──────────────────────────────────────────────────
  const activeEntityForToc = createMemo(() => {
    const r = route();
    return r.view === "entity" ? idx().entityByKey.get(`${r.crate}::${r.name}`) : undefined;
  });

  const activeValueForToc = createMemo(() => {
    const r = route();
    return r.view === "value" ? idx().valueByKey.get(`${r.crate}::${r.name}`) : undefined;
  });

  const activeServiceForToc = createMemo(() => {
    const r = route();
    return r.view === "service" ? idx().serviceByKey.get(`${r.crate}::${r.name}`) : undefined;
  });

  const activeEffectForToc = createMemo(() => {
    const r = route();
    return r.view === "effect" ? idx().effectByKey.get(`${r.crate}::${r.name}`) : undefined;
  });

  // ── Render Shell ────────────────────────────────────────────────────────
  return (
    <div class="ide-shell">
      {/* Top Bar */}
      <header class="ide-topbar">
        <button
          type="button"
          class="ide-menu-btn hidden items-center justify-center w-8 h-8 rounded border bg-[var(--background)] text-[var(--foreground)] cursor-pointer shrink-0"
          aria-label="Open menu"
          onClick={() => setMobileMenuOpen((v) => !v)}
        >
          <Menu size={16} />
        </button>

        <button
          type="button"
          class="inline-flex items-center gap-1.5 mono font-bold text-[13px] shrink-0 cursor-pointer"
          onClick={() => navigate({ view: "landscape" })}
        >
          <span class="w-2 h-2 rounded-xs bg-[var(--accent)] inline-block" />
          <span class="truncate max-w-[140px] sm:max-w-none">{props.payload.repo_name}</span>
          <span class="hidden sm:inline px-1.5 py-0.5 rounded border bg-[var(--hover-bg)] text-[10.5px] font-medium text-[var(--muted-foreground)]">
            {props.payload.head_ref}
          </span>
        </button>

        {/* Breadcrumbs (desktop/tablet) */}
        <div class="ide-breadcrumbs flex items-center gap-1 mono text-[12px] min-w-0 overflow-hidden">
          {(() => {
            const r = route();
            if (r.view === "crate") {
              return (
                <>
                  <span class="text-[var(--subtle)]">/</span>
                  <span class="font-semibold truncate">{r.crate}</span>
                </>
              );
            }
            if (
              r.view === "entity" ||
              r.view === "value" ||
              r.view === "service" ||
              r.view === "effect"
            ) {
              return (
                <>
                  <span class="text-[var(--subtle)]">/</span>
                  <button
                    type="button"
                    class="text-[var(--muted-foreground)] hover:text-[var(--foreground)] truncate cursor-pointer"
                    onClick={() => navigate({ view: "crate", crate: r.crate })}
                  >
                    {r.crate}
                  </button>
                  <span class="text-[var(--subtle)]">/</span>
                  <span class="font-semibold truncate">
                    {r.view} {r.name}
                  </span>
                </>
              );
            }
            if (r.view === "table") {
              return (
                <>
                  <span class="text-[var(--subtle)]">/</span>
                  <button
                    type="button"
                    class="text-[var(--muted-foreground)] hover:text-[var(--foreground)] cursor-pointer"
                    onClick={() => navigate({ view: "schema" })}
                  >
                    schema
                  </button>
                  <span class="text-[var(--subtle)]">/</span>
                  <span class="font-semibold truncate">{r.name}</span>
                </>
              );
            }
            return null;
          })()}
        </div>

        <div class="flex-1 min-w-1" />

        {/* Search Trigger */}
        <button
          type="button"
          onClick={openSearch}
          class="inline-flex items-center gap-2 h-7 px-2.5 rounded border bg-[var(--background)] hover:border-[var(--border-strong)] mono text-[11.5px] text-[var(--muted-foreground)] cursor-pointer shrink-0"
        >
          <Search size={13} />
          <span class="ide-search-label">Search...</span>
          <span class="hidden md:inline px-1 rounded border bg-[var(--sidebar)] text-[10px]">
            /
          </span>
        </button>

        {/* Desktop Nav Tabs */}
        <nav class="ide-desktop-tabs flex items-center gap-0.5 pl-2 border-l">
          <For each={navTabs()}>
            {(t) => (
              <button
                type="button"
                onClick={() => navigate({ view: t.id })}
                class={`inline-flex items-center gap-1 px-2 py-1 rounded text-[12px] font-medium whitespace-nowrap cursor-pointer ${
                  route().view === t.id
                    ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                    : "text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] hover:text-[var(--foreground)]"
                }`}
                style={{ color: t.warn && route().view !== t.id ? "var(--c-warn)" : undefined }}
              >
                <span>{t.label}</span>
                <Show when={t.cnt !== null}>
                  <span class="mono text-[10.5px] opacity-75">{t.cnt}</span>
                </Show>
              </button>
            )}
          </For>
        </nav>

        {/* Theme Toggle */}
        <button
          type="button"
          onClick={props.onToggleDark}
          title="Toggle theme"
          class="inline-flex items-center justify-center w-8 h-7 rounded border bg-[var(--background)] hover:bg-[var(--hover-bg)] text-[var(--muted-foreground)] cursor-pointer shrink-0"
        >
          <Show when={props.dark()} fallback={<Moon size={14} />}>
            <Sun size={14} />
          </Show>
        </button>
      </header>

      {/* Mobile Scrollable Tab Bar */}
      <nav class="ide-mobile-tabs">
        <For each={navTabs()}>
          {(t) => (
            <button
              type="button"
              onClick={() => navigate({ view: t.id })}
              class={`inline-flex items-center gap-1 px-2.5 py-1 rounded-full border text-[11.5px] font-medium whitespace-nowrap cursor-pointer shrink-0 ${
                route().view === t.id
                  ? "bg-[var(--accent-bg)] border-[var(--accent-border)] text-[var(--accent)] font-semibold"
                  : "bg-[var(--background)] text-[var(--muted-foreground)]"
              }`}
              style={{ color: t.warn && route().view !== t.id ? "var(--c-warn)" : undefined }}
            >
              <span>{t.label}</span>
              <Show when={t.cnt !== null}>
                <span class="mono text-[10.5px] opacity-75">{t.cnt}</span>
              </Show>
            </button>
          )}
        </For>
      </nav>

      {/* 3-Pane Workspace */}
      <div class={`ide-workspace ${inspector() ? "has-inspector" : ""}`}>
        {/* Mobile Backdrop */}
        <div
          class={`ide-drawer-backdrop ${mobileMenuOpen() || inspector() ? "open lg:hidden" : ""}`}
          onClick={() => {
            setMobileMenuOpen(false);
            if (window.innerWidth <= 1180) setInspector(null);
          }}
        />

        {/* Left Sidebar */}
        <aside class={`ide-sidebar ${mobileMenuOpen() ? "mobile-open" : ""}`}>
          <div class="flex items-center gap-1.5 p-2 border-b">
            <input
              type="text"
              value={sidebarFilter()}
              onInput={(e) => setSidebarFilter(e.currentTarget.value)}
              placeholder="Filter crates & items..."
              class="w-full h-7 px-2 rounded border bg-[var(--background)] mono text-[11.5px] focus:outline-none focus:border-[var(--accent)]"
            />
            <button
              type="button"
              class="ide-menu-btn hidden items-center justify-center w-7 h-7 rounded border bg-[var(--background)] shrink-0 cursor-pointer"
              onClick={() => setMobileMenuOpen(false)}
              aria-label="Close sidebar"
            >
              <X size={14} />
            </button>
          </div>

          <div class="flex-1 overflow-y-auto p-1.5 pb-8">
            {/* Entity TOC */}
            <Show when={activeEntityForToc()}>
              {(ent) => {
                const e = () => ent().model;
                const qLen = () => Object.keys(e().queries).length;
                const items = () =>
                  [
                    ["sec-fields", "State", e().fields.length + e().nested.length],
                    ["sec-lifecycle", "Events & Lifecycle", e().events.length],
                    e().created_by
                      ? ["sec-create", `Create`, e().created_by!.fields.length]
                      : null,
                    ent().cmds.length ? ["sec-cmds", "Commands", ent().cmds.length] : null,
                    ent().asserts.length ? ["sec-asserts", "Assertions", ent().asserts.length] : null,
                    ent().factories.length
                      ? ["sec-factories", "Factories", ent().factories.length]
                      : null,
                    ent().otherFns.length
                      ? ["sec-other-fns", "Methods", ent().otherFns.length]
                      : null,
                    qLen() || e().ordering ? ["sec-queries", "Queries", qLen()] : null,
                    e().public_events.length
                      ? ["sec-publishes", "Publishes", e().public_events.length]
                      : null,
                    e().persistence
                      ? ["sec-persistence", "Persistence", e().persistence!.columns.length]
                      : null,
                  ].filter((x): x is [string, string, number] => x !== null);

                return (
                  <div class="pb-2 mb-2 border-b">
                    <div class="px-2 py-1 text-[10.5px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                      {e().name}
                    </div>
                    <For each={items()}>
                      {([id, lbl, cnt]) => (
                        <button
                          type="button"
                          onClick={() => scrollToSection(id)}
                          class="flex items-center justify-between w-full px-2 py-1 rounded text-[12px] text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] hover:text-[var(--foreground)] cursor-pointer"
                        >
                          <span>{lbl}</span>
                          <span class="mono text-[10.5px] text-[var(--subtle)]">{cnt}</span>
                        </button>
                      )}
                    </For>
                  </div>
                );
              }}
            </Show>

            {/* Value TOC */}
            <Show when={activeValueForToc()}>
              {(val) => (
                <div class="pb-2 mb-2 border-b">
                  <div class="px-2 py-1 text-[10.5px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                    {val().model.name}
                  </div>
                  <button
                    type="button"
                    onClick={() => scrollToSection("sec-vdef")}
                    class="flex items-center justify-between w-full px-2 py-1 rounded text-[12px] text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] cursor-pointer"
                  >
                    <span>{val().model.kind === "enum" ? "Variants" : "Fields"}</span>
                    <span class="mono text-[10.5px] text-[var(--subtle)]">
                      {val().model.kind === "enum"
                        ? (val().model.variants?.length ?? 0)
                        : (val().model.fields?.length ?? 0)}
                    </span>
                  </button>
                  <Show when={val().methodCount > 0}>
                    <button
                      type="button"
                      onClick={() => scrollToSection("sec-vfns")}
                      class="flex items-center justify-between w-full px-2 py-1 rounded text-[12px] text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] cursor-pointer"
                    >
                      <span>Methods</span>
                      <span class="mono text-[10.5px] text-[var(--subtle)]">
                        {val().methodCount}
                      </span>
                    </button>
                  </Show>
                  <button
                    type="button"
                    onClick={() => scrollToSection("sec-vusedby")}
                    class="flex items-center justify-between w-full px-2 py-1 rounded text-[12px] text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] cursor-pointer"
                  >
                    <span>Used by</span>
                    <span class="mono text-[10.5px] text-[var(--subtle)]">
                      {val().model.used_by?.length ?? 0}
                    </span>
                  </button>
                </div>
              )}
            </Show>

            {/* Service TOC */}
            <Show when={activeServiceForToc()}>
              {(svc) => (
                <div class="pb-2 mb-2 border-b">
                  <div class="px-2 py-1 text-[10.5px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                    {svc().model.name}
                  </div>
                  <Show when={(svc().model.dependencies?.length ?? 0) > 0}>
                    <button
                      type="button"
                      onClick={() => scrollToSection("sec-sdeps")}
                      class="flex items-center justify-between w-full px-2 py-1 rounded text-[12px] text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] cursor-pointer"
                    >
                      <span>Dependencies</span>
                      <span class="mono text-[10.5px] text-[var(--subtle)]">
                        {svc().model.dependencies?.length ?? 0}
                      </span>
                    </button>
                  </Show>
                  <Show when={svc().operations.length > 0}>
                    <button
                      type="button"
                      onClick={() => scrollToSection("sec-sops")}
                      class="flex items-center justify-between w-full px-2 py-1 rounded text-[12px] text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] cursor-pointer"
                    >
                      <span>Operations</span>
                      <span class="mono text-[10.5px] text-[var(--subtle)]">
                        {svc().operations.length}
                      </span>
                    </button>
                  </Show>
                  <Show when={svc().queries.length > 0}>
                    <button
                      type="button"
                      onClick={() => scrollToSection("sec-squeries")}
                      class="flex items-center justify-between w-full px-2 py-1 rounded text-[12px] text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] cursor-pointer"
                    >
                      <span>Queries</span>
                      <span class="mono text-[10.5px] text-[var(--subtle)]">
                        {svc().queries.length}
                      </span>
                    </button>
                  </Show>
                </div>
              )}
            </Show>

            {/* Effect TOC */}
            <Show when={activeEffectForToc()}>
              {(eff) => (
                <div class="pb-2 mb-2 border-b">
                  <div class="px-2 py-1 text-[10.5px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                    {eff().model.name}
                  </div>
                  <button
                    type="button"
                    onClick={() => scrollToSection("sec-econtract")}
                    class="flex items-center justify-between w-full px-2 py-1 rounded text-[12px] text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] cursor-pointer"
                  >
                    <span>Contract</span>
                    <span class="mono text-[10.5px] text-[var(--subtle)]">
                      {effectHostLabel(eff().model.host)}
                    </span>
                  </button>
                  <button
                    type="button"
                    onClick={() => scrollToSection("sec-estages")}
                    class="flex items-center justify-between w-full px-2 py-1 rounded text-[12px] text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] cursor-pointer"
                  >
                    <span>Execution Flow</span>
                    <span class="mono text-[10.5px] text-[var(--subtle)]">
                      {eff().stepCount}
                    </span>
                  </button>
                  <Show when={(eff().model.called_by?.length ?? 0) > 0}>
                    <button
                      type="button"
                      onClick={() => scrollToSection("sec-ecallers")}
                      class="flex items-center justify-between w-full px-2 py-1 rounded text-[12px] text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] cursor-pointer"
                    >
                      <span>Called by</span>
                      <span class="mono text-[10.5px] text-[var(--subtle)]">
                        {eff().model.called_by!.length}
                      </span>
                    </button>
                  </Show>
                </div>
              )}
            </Show>

            {/* Crate Tree */}
            <div class="px-2 py-1 text-[10.5px] font-bold uppercase tracking-wider text-[var(--subtle)]">
              Crates ({idx().crates.length})
            </div>
            <For each={idx().crates}>
              {(c) => {
                const q = () => sidebarFilter().trim().toLowerCase();
                const ents = () => Object.values(c.entities);
                const svcs = () =>
                  Object.values(c.services ?? {}).sort((a, b) => {
                    if (a.kind !== b.kind) return a.kind === "orchestrator" ? -1 : 1;
                    return a.name.localeCompare(b.name);
                  });
                const effs = () =>
                  Object.values(c.effects ?? {}).sort((a, b) => a.name.localeCompare(b.name));
                const vals = () => Object.values(c.values ?? {});
                const crateMatch = () => !q() || c.name.toLowerCase().includes(q());
                const matchingEnts = () =>
                  q() ? ents().filter((e) => e.name.toLowerCase().includes(q())) : ents();
                const matchingSvcs = () =>
                  q() ? svcs().filter((s) => s.name.toLowerCase().includes(q())) : svcs();
                const matchingEffs = () =>
                  q() ? effs().filter((ef) => ef.name.toLowerCase().includes(q())) : effs();
                const matchingVals = () =>
                  q() ? vals().filter((v) => v.name.toLowerCase().includes(q())) : [];
                const visible = () =>
                  !q() ||
                  crateMatch() ||
                  matchingEnts().length > 0 ||
                  matchingSvcs().length > 0 ||
                  matchingEffs().length > 0 ||
                  matchingVals().length > 0;
                const expanded = () =>
                  expandedCrates().has(c.name) ||
                  Boolean(
                    q() &&
                      (matchingEnts().length > 0 ||
                        matchingSvcs().length > 0 ||
                        matchingEffs().length > 0 ||
                        matchingVals().length > 0),
                  );
                const activeCrate = () => route().view === "crate" && (route() as { crate: string }).crate === c.name;

                return (
                  <Show when={visible()}>
                    <div class="mb-0.5">
                      <div
                        class={`flex items-center gap-1 px-1.5 py-1 rounded cursor-pointer mono text-[11.5px] ${
                          activeCrate()
                            ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                            : "hover:bg-[var(--hover-bg)]"
                        }`}
                        onClick={() => navigate({ view: "crate", crate: c.name })}
                      >
                        <span
                          class="inline-flex items-center justify-center w-4 h-4 rounded hover:bg-[var(--border)] text-[var(--subtle)] shrink-0"
                          onClick={(ev) => {
                            ev.stopPropagation();
                            toggleCrate(c.name);
                          }}
                        >
                          <Show when={expanded()} fallback={<ChevronRight size={12} />}>
                            <ChevronDown size={12} />
                          </Show>
                        </span>
                        <span class="flex-1 truncate">{c.name}</span>
                        <span class="text-[10px] text-[var(--subtle)] shrink-0">
                          {ents().length}E{svcs().length > 0 ? `·${svcs().length}S` : ""}
                          {effs().length > 0 ? `·${effs().length}Fx` : ""}
                        </span>
                      </div>
                      <Show when={expanded()}>
                        <div class="ml-3 pl-3 border-l my-0.5 flex flex-col gap-0.5">
                          <For each={q() && !crateMatch() ? matchingEnts() : ents()}>
                            {(e) => {
                              const isAct = () => {
                                const r = route();
                                return (
                                  r.view === "entity" &&
                                  r.crate === c.name &&
                                  r.name === e.name
                                );
                              };
                              return (
                                <button
                                  type="button"
                                  onClick={() =>
                                    navigate({ view: "entity", crate: c.name, name: e.name })
                                  }
                                  class={`flex items-center gap-1.5 px-1.5 py-0.5 rounded text-left mono text-[11.5px] cursor-pointer ${
                                    isAct()
                                      ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                                      : "text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] hover:text-[var(--foreground)]"
                                  }`}
                                >
                                  <span
                                    class="w-1.5 h-1.5 rounded-full shrink-0"
                                    style={{ background: "var(--c-entity)" }}
                                  />
                                  <span class="truncate">{e.name}</span>
                                </button>
                              );
                            }}
                          </For>
                          <For each={q() && !crateMatch() ? matchingSvcs() : svcs()}>
                            {(s) => {
                              const isAct = () => {
                                const r = route();
                                return (
                                  r.view === "service" &&
                                  r.crate === c.name &&
                                  r.name === s.name
                                );
                              };
                              return (
                                <button
                                  type="button"
                                  onClick={() =>
                                    navigate({ view: "service", crate: c.name, name: s.name })
                                  }
                                  class={`flex items-center gap-1.5 px-1.5 py-0.5 rounded text-left mono text-[11.5px] cursor-pointer ${
                                    isAct()
                                      ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                                      : "text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] hover:text-[var(--foreground)]"
                                  }`}
                                >
                                  <span
                                    class="w-1.5 h-1.5 rounded-xs shrink-0"
                                    style={{ background: "var(--c-service)" }}
                                  />
                                  <span class="truncate flex-1">{s.name}</span>
                                  <Show when={s.kind === "aggregate"}>
                                    <span class="text-[9.5px] text-[var(--subtle)] shrink-0">agg</span>
                                  </Show>
                                </button>
                              );
                            }}
                          </For>
                          <For each={q() && !crateMatch() ? matchingEffs() : effs()}>
                            {(ef) => {
                              const isAct = () => {
                                const r = route();
                                return (
                                  r.view === "effect" &&
                                  r.crate === c.name &&
                                  r.name === ef.name
                                );
                              };
                              return (
                                <button
                                  type="button"
                                  onClick={() =>
                                    navigate({ view: "effect", crate: c.name, name: ef.name })
                                  }
                                  class={`flex items-center gap-1.5 px-1.5 py-0.5 rounded text-left mono text-[11.5px] cursor-pointer ${
                                    isAct()
                                      ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                                      : "text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] hover:text-[var(--foreground)]"
                                  }`}
                                >
                                  <span
                                    class="w-1.5 h-1.5 rotate-45 shrink-0"
                                    style={{ background: "var(--c-effect)" }}
                                  />
                                  <span class="truncate flex-1">{ef.name}</span>
                                  <span class="text-[9.5px] text-[var(--subtle)] shrink-0">
                                    {effectHostLabel(ef.host)}
                                  </span>
                                </button>
                              );
                            }}
                          </For>
                          <For each={q() && !crateMatch() ? matchingVals() : []}>
                            {(v) => (
                              <button
                                type="button"
                                onClick={() =>
                                  navigate({ view: "value", crate: c.name, name: v.name })
                                }
                                class="flex items-center gap-1.5 px-1.5 py-0.5 rounded text-left mono text-[11.5px] text-[var(--muted-foreground)] hover:bg-[var(--hover-bg)] cursor-pointer"
                              >
                                <span
                                  class="w-1.5 h-1.5 rounded-full shrink-0"
                                  style={{ background: "var(--c-value)" }}
                                />
                                <span class="truncate">{v.name}</span>
                              </button>
                            )}
                          </For>
                          <Show when={vals().length > 0 && !q()}>
                            <button
                              type="button"
                              onClick={() => navigate({ view: "crate", crate: c.name })}
                              class="px-1.5 py-0.5 text-left mono text-[10.5px] text-[var(--subtle)] hover:text-[var(--accent)] cursor-pointer"
                            >
                              {vals().length} values →
                            </button>
                          </Show>
                        </div>
                      </Show>
                    </div>
                  </Show>
                );
              }}
            </For>
          </div>
        </aside>

        {/* Main Workspace */}
        <main class="ide-main" ref={mainRef}>
          <div class="ide-main-inner">
            {(() => {
              const r = route();
              switch (r.view) {
                case "landscape":
                  return <LandscapeView />;
                case "crate":
                  return <CrateView crateName={r.crate} />;
                case "entity":
                  return <EntityView crateName={r.crate} entityName={r.name} />;
                case "service":
                  return <ServiceView crateName={r.crate} serviceName={r.name} />;
                case "effect":
                  return <EffectView crateName={r.crate} effectName={r.name} />;
                case "entrypoint":
                  return <EntrypointView crateName={r.crate} name={r.name} />;
                case "ledger_tpl":
                  return <LedgerTemplateView crateName={r.crate} code={r.code} />;
                case "plan":
                  return <PlanView planName={r.name} />;
                case "value":
                  return <ValueView crateName={r.crate} valueName={r.name} />;
                case "table":
                  return <TableView tableName={r.name} />;
                case "caller":
                  return <CallerView crateName={r.crate} />;
                case "entities":
                  return <EntitiesCatalogue />;
                case "services":
                  return <ServicesCatalogue />;
                case "effects":
                  return <EffectsCatalogue />;
                case "entrypoints":
                  return <EntrypointsCatalogue />;
                case "ledger":
                  return <LedgerCatalogue />;
                case "plans":
                  return <PlansCatalogue />;
                case "values":
                  return <ValuesCatalogue />;
                case "events":
                  return <EventsCatalogue />;
                case "commands":
                  return <CommandsCatalogue />;
                case "schema":
                  return <SchemaCatalogue />;
                case "warnings":
                  return <WarningsView />;
                case "raw":
                  return <RawView />;
              }
            })()}
          </div>
        </main>

        {/* Right Contextual Inspector (Bottom Sheet on Mobile/Tablet) */}
        <aside class="ide-inspector">
          <Show when={inspector()}>
            {(ins) => {
              const cur = ins();
              if (cur.type === "cmd") {
                const { entity, fn, nodeKind } = cur;
                const callers = entity.model.used_by.filter((u) => u.method === fn.name);
                return (
                  <>
                    <div class="flex items-center justify-between gap-2 px-3 py-2.5 border-b bg-[var(--surface)]">
                      <span class="mono font-bold text-[12.5px] truncate" style={{ color: "var(--c-cmd)" }}>
                        {entity.model.name}::{fn.name}()
                      </span>
                      <div class="flex items-center gap-1.5 shrink-0">
                        <SourceLinks
                          payload={props.payload}
                          loc={sm().method(nodeKind, entity.crateName, entity.model.name, fn.name)}
                          compact
                        />
                        <button
                          type="button"
                          onClick={() => setInspector(null)}
                          class="inline-flex items-center justify-center w-6 h-6 rounded border bg-[var(--background)] cursor-pointer"
                        >
                          <X size={13} />
                        </button>
                      </div>
                    </div>
                    <div class="flex-1 overflow-y-auto p-3 flex flex-col gap-1.5">
                      <div class="flow-node head">
                        <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                          Signature
                        </div>
                        <div class="break-words">
                          <span style={{ color: "var(--c-kw)" }}>{visStr(fn.vis)} fn</span>{" "}
                          <strong>{fn.name}</strong>(
                          <ParamsList params={fn.params} crateName={entity.crateName} />) -&gt;{" "}
                          <TypeRef ty={fn.return_type} crateName={entity.crateName} />
                        </div>
                      </div>
                      <Show when={fn.idempotent_if.length > 0}>
                        <div class="text-center mono text-[11px] text-[var(--subtle)]">↓</div>
                        <div class="flow-node idem">
                          <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                            Idempotent If
                          </div>
                          <For each={fn.idempotent_if}>
                            {(im) => (
                              <div class="mb-1">
                                <RustCodeBlock code={im.already_applied} inline />
                              </div>
                            )}
                          </For>
                        </div>
                      </Show>
                      <Show when={fn.guards.length > 0}>
                        <div class="text-center mono text-[11px] text-[var(--subtle)]">↓</div>
                        <div class="flow-node reject">
                          <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                            Guards ({fn.guards.length})
                          </div>
                          <For each={fn.guards}>
                            {(g) => (
                              <div class="mb-1.5">
                                <strong style={{ color: "var(--c-reject)" }}>{g.rejection}</strong>
                                <div>
                                  <span style={{ color: "var(--c-kw)" }}>when</span>{" "}
                                  <RustCodeBlock code={g.condition} inline />
                                </div>
                              </div>
                            )}
                          </For>
                        </div>
                      </Show>
                      <Show when={fn.emitted_events.length > 0}>
                        <div class="text-center mono text-[11px] text-[var(--subtle)]">↓</div>
                        <div class="flow-node emit">
                          <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                            Emits ({fn.emitted_events.length})
                          </div>
                          <For each={fn.emitted_events}>
                            {(em) => (
                              <div class="mb-1">
                                <span
                                  class="ty-link font-semibold"
                                  style={{ color: "var(--c-event)" }}
                                  onClick={() =>
                                    setInspector({
                                      type: "event",
                                      entity,
                                      eventName: em.variant,
                                    })
                                  }
                                >
                                  {em.variant}
                                </span>
                                <Show when={em.fields.length > 0}>
                                  <RustCodeBlock code={formatEmittedFields(em)} inline />
                                </Show>
                                <Show when={em.condition}>
                                  <div class="text-[var(--muted-foreground)]">
                                    when <RustCodeBlock code={em.condition!} inline />
                                  </div>
                                </Show>
                              </div>
                            )}
                          </For>
                        </div>
                      </Show>
                      <Show when={fn.mutated_fields.length > 0}>
                        <div class="text-center mono text-[11px] text-[var(--subtle)]">↓</div>
                        <div class="flow-node mut">
                          <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                            Mutates
                          </div>
                          <RustCodeBlock code={formatFieldChanges(fn.mutated_fields)} inline />
                        </div>
                      </Show>
                      <Show when={callers.length > 0}>
                        <div class="text-center mono text-[11px] text-[var(--subtle)]">↑</div>
                        <div class="flow-node">
                          <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                            Invoked By ({callers.length})
                          </div>
                          <For each={callers}>
                            {(u) => (
                              <div>
                                [{u.caller_crate}] {u.caller_name}
                              </div>
                            )}
                          </For>
                        </div>
                      </Show>
                    </div>
                  </>
                );
              }

              if (cur.type === "event") {
                const { entity, eventName } = cur;
                const meta = entity.eventMeta.get(eventName);
                const incoming = entity.model.event_order.filter(
                  (tr) => tr.to === eventName || tr.to.includes(eventName),
                );
                const outgoing = entity.model.event_order.filter((tr) => tr.from === eventName);
                return (
                  <>
                    <div class="flex items-center justify-between gap-2 px-3 py-2.5 border-b bg-[var(--surface)]">
                      <span
                        class="mono font-bold text-[12.5px] truncate"
                        style={{ color: "var(--c-event)" }}
                      >
                        {entity.model.name}::{eventName}
                      </span>
                      <div class="flex items-center gap-1.5 shrink-0">
                        <SourceLinks
                          payload={props.payload}
                          loc={sm().event(entity.crateName, entity.model.name, eventName)}
                          compact
                        />
                        <button
                          type="button"
                          onClick={() => setInspector(null)}
                          class="inline-flex items-center justify-center w-6 h-6 rounded border bg-[var(--background)] cursor-pointer"
                        >
                          <X size={13} />
                        </button>
                      </div>
                    </div>
                    <Show when={meta}>
                      {(m) => (
                        <div class="flex-1 overflow-y-auto p-3 flex flex-col gap-1.5">
                          <div class="flow-node emit">
                            <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                              Payload
                            </div>
                            <For
                              each={m().ev.fields}
                              fallback={<span class="text-[var(--subtle)]">unit variant</span>}
                            >
                              {(f) => (
                                <div>
                                  <span class="font-medium">{f.name}</span>:{" "}
                                  <TypeRef ty={f.ty} crateName={entity.crateName} />
                                </div>
                              )}
                            </For>
                          </div>
                          <div class="text-center mono text-[11px] text-[var(--subtle)]">
                            ↑ emitted by
                          </div>
                          <div class="flow-node head">
                            <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                              Producers ({m().emittedBy.length})
                            </div>
                            <For
                              each={m().emittedBy}
                              fallback={<span class="text-[var(--subtle)]">—</span>}
                            >
                              {(x) => (
                                <div class="mb-1">
                                  {x.kind === "create" ? (
                                    <span class="d-badge pub">{x.name}</span>
                                  ) : (
                                    <button
                                      type="button"
                                      class="d-badge cmd clickable"
                                      onClick={() =>
                                        setInspector({
                                          type: "cmd",
                                          entity,
                                          fn: x.fn,
                                          nodeKind: entity.cmds.includes(x.fn)
                                            ? "cmd"
                                            : entity.factories.includes(x.fn)
                                              ? "factory"
                                              : "guard",
                                        })
                                      }
                                    >
                                      {x.name}()
                                    </button>
                                  )}
                                  <Show when={x.emit.condition}>
                                    <div class="text-[var(--muted-foreground)] mt-0.5">
                                      when <RustCodeBlock code={x.emit.condition!} inline />
                                    </div>
                                  </Show>
                                </div>
                              )}
                            </For>
                          </div>
                          <Show when={m().apply.length > 0}>
                            <div class="text-center mono text-[11px] text-[var(--subtle)]">
                              ↓ applies
                            </div>
                            <div class="flow-node mut">
                              <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                                Apply
                              </div>
                              <RustCodeBlock code={formatFieldChanges(m().apply)} inline />
                            </div>
                          </Show>
                          <Show when={m().publishes.length > 0}>
                            <div class="text-center mono text-[11px] text-[var(--subtle)]">
                              ↓ publishes
                            </div>
                            <div class="flow-node pub">
                              <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                                Published Events
                              </div>
                              <For each={m().publishes}>
                                {(pub) => (
                                  <div>
                                    <strong style={{ color: "var(--c-pub)" }}>
                                      {pub.target_event}
                                    </strong>{" "}
                                    <span class="d-badge pub">{pub.channel}</span>
                                  </div>
                                )}
                              </For>
                            </div>
                          </Show>
                          <Show when={incoming.length > 0 || outgoing.length > 0}>
                            <div class="text-center mono text-[11px] text-[var(--subtle)]">
                              ↕ order
                            </div>
                            <div class="flow-node">
                              <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                                Transitions (← {incoming.length} · → {outgoing.length})
                              </div>
                              <For each={incoming.slice(0, 12)}>
                                {(tr) => (
                                  <div>
                                    ←{" "}
                                    <span
                                      class="ty-link"
                                      style={{ color: "var(--c-event)" }}
                                      onClick={() =>
                                        setInspector({
                                          type: "event",
                                          entity,
                                          eventName: tr.from,
                                        })
                                      }
                                    >
                                      {tr.from}
                                    </span>{" "}
                                    <span class="text-[var(--muted-foreground)]">({tr.via})</span>
                                  </div>
                                )}
                              </For>
                              <For each={outgoing.slice(0, 12)}>
                                {(tr) => (
                                  <div>
                                    → {tr.to}{" "}
                                    <span class="text-[var(--muted-foreground)]">({tr.via})</span>
                                  </div>
                                )}
                              </For>
                            </div>
                          </Show>
                        </div>
                      )}
                    </Show>
                  </>
                );
              }

              // Crate edge inspector
              const name = cur.crate;
              const outE = idx().crateEdges.filter((ed) => ed.from === name);
              const inE = idx().crateEdges.filter((ed) => ed.to === name);
              return (
                <>
                  <div class="flex items-center justify-between gap-2 px-3 py-2.5 border-b bg-[var(--surface)]">
                    <span class="mono font-bold text-[12.5px] truncate">{name}</span>
                    <button
                      type="button"
                      onClick={() => setInspector(null)}
                      class="inline-flex items-center justify-center w-6 h-6 rounded border bg-[var(--background)] cursor-pointer"
                    >
                      <X size={13} />
                    </button>
                  </div>
                  <div class="flex-1 overflow-y-auto p-3 flex flex-col gap-2">
                    <button
                      type="button"
                      class={`d-badge clickable w-fit ${idx().crateByName.has(name) ? "entity" : "warn"}`}
                      onClick={() =>
                        idx().crateByName.has(name)
                          ? navigate({ view: "crate", crate: name })
                          : navigate({ view: "caller", crate: name })
                      }
                    >
                      Open {name} →
                    </button>
                    <div class="flow-node head">
                      <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                        Outbound ({outE.length})
                      </div>
                      <For each={outE} fallback={<span class="text-[var(--subtle)]">—</span>}>
                        {(ed) => (
                          <div class="mb-1.5">
                            <strong>→ {ed.to}</strong>
                            <For each={ed.reasons.slice(0, 5)}>
                              {(r) => <div class="text-[var(--muted-foreground)]">{r}</div>}
                            </For>
                          </div>
                        )}
                      </For>
                    </div>
                    <div class="flow-node pub">
                      <div class="text-[9.5px] font-bold uppercase tracking-wider text-[var(--subtle)] mb-1">
                        Inbound ({inE.length})
                      </div>
                      <For each={inE} fallback={<span class="text-[var(--subtle)]">—</span>}>
                        {(ed) => (
                          <div class="mb-1.5">
                            <strong>← {ed.from}</strong>
                            <For each={ed.reasons.slice(0, 5)}>
                              {(r) => <div class="text-[var(--muted-foreground)]">{r}</div>}
                            </For>
                          </div>
                        )}
                      </For>
                    </div>
                  </div>
                </>
              );
            }}
          </Show>
        </aside>
      </div>

      {/* Global Search Spotlight Modal */}
      <Show when={searchOpen()}>
        <div
          class="fixed inset-0 z-[100] bg-black/50 flex items-start justify-center pt-[8vh] px-3"
          onClick={(e) => {
            if (e.target === e.currentTarget) setSearchOpen(false);
          }}
        >
          <div class="w-full max-w-[660px] max-h-[76dvh] bg-[var(--background)] border border-[var(--border-strong)] rounded-lg shadow-2xl flex flex-col overflow-hidden">
            <div class="flex items-center gap-2 px-3 border-b">
              <Search size={15} class="text-[var(--muted-foreground)] shrink-0" />
              <input
                ref={searchInputRef}
                type="text"
                value={searchQ()}
                onInput={(e) => {
                  setSearchQ(e.currentTarget.value);
                  setSearchIdx(0);
                }}
                placeholder="Jump to crate, entity, value, event, command, query, table..."
                class="w-full py-3 bg-transparent mono text-[13px] focus:outline-none"
              />
              <button
                type="button"
                class="p-1 text-[var(--muted-foreground)] cursor-pointer"
                onClick={() => setSearchOpen(false)}
              >
                <X size={15} />
              </button>
            </div>
            <div class="flex items-center gap-1 px-2.5 py-1.5 border-b bg-[var(--sidebar)] overflow-x-auto">
              {["all", "crate", "entity", "service", "svc_op", "effect", "value", "event", "cmd", "query", "table", "caller"].map(
                (k) => (
                  <button
                    type="button"
                    class={`px-2 py-0.5 rounded-full border mono text-[11px] cursor-pointer shrink-0 ${
                      searchKind() === k
                        ? "bg-[var(--accent-bg)] border-[var(--accent-border)] text-[var(--accent)] font-semibold"
                        : "bg-[var(--background)] text-[var(--muted-foreground)]"
                    }`}
                    onClick={() => {
                      setSearchKind(k);
                      setSearchIdx(0);
                    }}
                  >
                    {k}
                  </button>
                ),
              )}
            </div>
            <div class="overflow-y-auto p-1.5">
              <For
                each={searchResults()}
                fallback={
                  <div class="mono text-[12px] text-[var(--subtle)] p-4">No matches</div>
                }
              >
                {(item, i) => (
                  <button
                    type="button"
                    onClick={() => {
                      setSearchOpen(false);
                      navigate(item.route);
                    }}
                    class={`flex items-center gap-2 w-full px-2.5 py-1.5 rounded text-left mono text-[12px] cursor-pointer ${
                      i() === searchIdx()
                        ? "bg-[var(--accent-bg)]"
                        : "hover:bg-[var(--hover-bg)]"
                    }`}
                  >
                    <span
                      class={`d-badge justify-center min-w-[54px] ${
                        item.kind === "entity"
                          ? "entity"
                          : item.kind === "service" || item.kind === "svc_op"
                            ? "service"
                            : item.kind === "effect"
                              ? "effect"
                              : item.kind === "value"
                            ? "value"
                            : item.kind === "event"
                              ? "event"
                              : item.kind === "cmd"
                                ? "cmd"
                                : item.kind === "table"
                                  ? "sql"
                                  : item.kind === "caller"
                                    ? "warn"
                                    : ""
                      }`}
                    >
                      {item.kind}
                    </span>
                    <span class="flex-1 truncate">{item.name}</span>
                    <span class="text-[11px] text-[var(--subtle)] shrink-0">{item.sub}</span>
                  </button>
                )}
              </For>
            </div>
          </div>
        </div>
      </Show>
    </div>
  );
}
