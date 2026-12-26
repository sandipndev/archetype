import type {
  CrateModel,
  DomainAtlas,
  EffectModel,
  EffectTrigger,
  EmittedEvent,
  EntityCaller,
  EntityMethodModel,
  EntityModel,
  EntityPublicEvent,
  EntrypointModel,
  EventVariantModel,
  FieldChange,
  LedgerTemplateModel,
  ProcessPlanModel,
  ServiceMethodModel,
  ServiceModel,
  SqlTableModel,
  ValueObjectModel,
  VelocityLimitModel,
} from "./types";

export interface EventMeta {
  ev: EventVariantModel;
  emittedBy: Array<
    | { kind: "create"; name: string; emit: EmittedEvent }
    | { kind: "fn"; name: string; emit: EmittedEvent; fn: EntityMethodModel }
  >;
  apply: FieldChange[];
  publishes: EntityPublicEvent[];
}

export interface IndexedEntity {
  crateName: string;
  key: string;
  model: EntityModel;
  cmds: EntityMethodModel[];
  asserts: EntityMethodModel[];
  factories: EntityMethodModel[];
  otherFns: EntityMethodModel[];
  eventMeta: Map<string, EventMeta>;
  matchedTables: string[];
}

export interface IndexedValue {
  crateName: string;
  key: string;
  model: ValueObjectModel;
  hasRules: boolean;
  guardCount: number;
  methodCount: number;
}

export interface IndexedService {
  crateName: string;
  key: string;
  model: ServiceModel;
  operations: ServiceMethodModel[];
  queries: ServiceMethodModel[];
  methodCount: number;
}

export interface IndexedEffect {
  crateName: string;
  key: string;
  model: EffectModel;
  stepCount: number;
  authzCount: number;
}

export interface IndexedEntrypoint {
  crateName: string;
  key: string;
  model: EntrypointModel;
  stepCount: number;
}

export interface IndexedLedgerTemplate {
  crateName: string;
  key: string;
  model: LedgerTemplateModel;
}

export interface IndexedVelocityLimit {
  crateName: string;
  key: string;
  model: VelocityLimitModel;
}

export interface CrateEdge {
  from: string;
  to: string;
  reasons: string[];
}

export interface ExternalCallerInvocation {
  entity: IndexedEntity;
  caller: EntityCaller;
}

export type Route =
  | { view: "landscape" }
  | { view: "crate"; crate: string }
  | { view: "entity"; crate: string; name: string; focusEvent?: string; focusFn?: string }
  | { view: "value"; crate: string; name: string }
  | { view: "service"; crate: string; name: string; focusFn?: string }
  | { view: "effect"; crate: string; name: string }
  | { view: "entrypoint"; crate: string; name: string }
  | { view: "ledger_tpl"; crate: string; code: string }
  | { view: "plan"; name: string }
  | { view: "table"; name: string }
  | { view: "caller"; crate: string }
  | { view: "entities" }
  | { view: "services" }
  | { view: "effects" }
  | { view: "entrypoints" }
  | { view: "ledger" }
  | { view: "plans" }
  | { view: "values" }
  | { view: "events" }
  | { view: "commands" }
  | { view: "schema" }
  | { view: "warnings" }
  | { view: "raw" };

export interface SearchEntry {
  kind:
    | "crate"
    | "entity"
    | "service"
    | "svc_op"
    | "effect"
    | "entrypoint"
    | "ledger_tpl"
    | "plan"
    | "value"
    | "event"
    | "cmd"
    | "query"
    | "fn"
    | "table"
    | "caller";
  name: string;
  sub: string;
  route: Route;
  search: string;
}

export interface AtlasIndex {
  crates: CrateModel[];
  crateByName: Map<string, CrateModel>;
  entities: IndexedEntity[];
  entityByKey: Map<string, IndexedEntity>;
  entitiesByShort: Map<string, IndexedEntity[]>;
  values: IndexedValue[];
  valueByKey: Map<string, IndexedValue>;
  valuesByShort: Map<string, IndexedValue[]>;
  services: IndexedService[];
  serviceByKey: Map<string, IndexedService>;
  servicesByShort: Map<string, IndexedService[]>;
  effects: IndexedEffect[];
  effectByKey: Map<string, IndexedEffect>;
  effectsByShort: Map<string, IndexedEffect[]>;
  entrypoints: IndexedEntrypoint[];
  entrypointByKey: Map<string, IndexedEntrypoint>;
  ledgerTemplates: IndexedLedgerTemplate[];
  ledgerTemplateByKey: Map<string, IndexedLedgerTemplate>;
  templatesByLedgerMethod: Map<string, IndexedLedgerTemplate[]>;
  velocityLimits: IndexedVelocityLimit[];
  plans: ProcessPlanModel[];
  planByName: Map<string, ProcessPlanModel>;
  planByOrchestrator: Map<string, ProcessPlanModel>;
  effectsByPublicEvent: Map<string, Array<{ effect: IndexedEffect; trigger: EffectTrigger }>>;
  publishersByPublicEvent: Map<
    string,
    Array<{ entity: IndexedEntity; sourceEvent: string; pubEvent: EntityPublicEvent }>
  >;
  tables: SqlTableModel[];
  tableByName: Map<string, SqlTableModel>;
  tableEntities: Map<string, IndexedEntity[]>;
  crateEdges: CrateEdge[];
  crateEdgeMap: Map<string, CrateEdge>;
  externalCallers: Map<string, ExternalCallerInvocation[]>;
  allEvents: Array<{ entity: IndexedEntity; meta: EventMeta }>;
  allCommands: Array<{ entity: IndexedEntity; cmd: EntityMethodModel; callers: EntityCaller[] }>;
  searchCorpus: SearchEntry[];
  summary: {
    crates: number;
    entities: number;
    services: number;
    effects: number;
    entrypoints: number;
    ledgerTemplates: number;
    velocityLimits: number;
    plans: number;
    values: number;
    events: number;
    commands: number;
    columns: number;
    tables: number;
    warnings: number;
  };
}

function toSnake(name: string): string {
  return name.replace(/(?<!^)(?=[A-Z])/g, "_").toLowerCase();
}

function returnsUnitResult(ret: string): boolean {
  return (
    ret.startsWith("Result<()") ||
    ret.includes("::Result<()") ||
    ret.startsWith("Result<Idempotent<()>") ||
    ret.includes("::Result<Idempotent<()>")
  );
}

export function formatFieldChanges(changes: FieldChange[]): string {
  return changes
    .map((ch) => {
      if (["=", "+=", "-=", "*=", "/=", "%="].includes(ch.op)) {
        return `${ch.field} ${ch.op} ${ch.value}`;
      }
      return ch.value ? `${ch.field}.${ch.op}(${ch.value})` : `${ch.field}.${ch.op}()`;
    })
    .join(", ");
}

export function formatEmittedFields(ev: EmittedEvent): string {
  if (!ev.fields.length) return "";
  const allTuple = ev.fields.every((f) => f.name.startsWith("_"));
  const parts = ev.fields.map((f) => {
    if (f.name.startsWith("_")) return f.value;
    if (f.name === f.value) return f.name;
    return `${f.name} = ${f.value}`;
  });
  return allTuple ? `(${parts.join(", ")})` : ` { ${parts.join(", ")} }`;
}

export function buildAtlasIndex(atlas: DomainAtlas): AtlasIndex {
  const crates = Object.values(atlas.crates).sort((a, b) => a.name.localeCompare(b.name));
  const crateByName = new Map<string, CrateModel>();
  const entities: IndexedEntity[] = [];
  const entityByKey = new Map<string, IndexedEntity>();
  const entitiesByShort = new Map<string, IndexedEntity[]>();
  const values: IndexedValue[] = [];
  const valueByKey = new Map<string, IndexedValue>();
  const valuesByShort = new Map<string, IndexedValue[]>();
  const services: IndexedService[] = [];
  const serviceByKey = new Map<string, IndexedService>();
  const servicesByShort = new Map<string, IndexedService[]>();
  const effects: IndexedEffect[] = [];
  const effectByKey = new Map<string, IndexedEffect>();
  const effectsByShort = new Map<string, IndexedEffect[]>();
  const entrypoints: IndexedEntrypoint[] = [];
  const entrypointByKey = new Map<string, IndexedEntrypoint>();
  const ledgerTemplates: IndexedLedgerTemplate[] = [];
  const ledgerTemplateByKey = new Map<string, IndexedLedgerTemplate>();
  const templatesByLedgerMethod = new Map<string, IndexedLedgerTemplate[]>();
  const velocityLimits: IndexedVelocityLimit[] = [];

  const tables = Object.values(atlas.migrations?.tables ?? {}).sort((a, b) =>
    a.name.localeCompare(b.name),
  );
  const tableByName = new Map<string, SqlTableModel>();
  for (const t of tables) tableByName.set(t.name, t);

  const tableEntities = new Map<string, IndexedEntity[]>();
  const allEvents: Array<{ entity: IndexedEntity; meta: EventMeta }> = [];
  const allCommands: Array<{
    entity: IndexedEntity;
    cmd: EntityMethodModel;
    callers: EntityCaller[];
  }> = [];

  for (const c of crates) {
    crateByName.set(c.name, c);

    const entList = Object.values(c.entities).sort((a, b) => a.name.localeCompare(b.name));
    for (const e of entList) {
      const key = `${c.name}::${e.name}`;
      const cmds = Object.values(e.commands);
      const factories = Object.values(e.factories);
      const guardsAll = Object.values(e.guards);
      const asserts = guardsAll.filter((g) => returnsUnitResult(g.return_type));
      const otherFns = guardsAll.filter((g) => !returnsUnitResult(g.return_type));

      const eventMeta = new Map<string, EventMeta>();
      for (const ev of e.events) {
        eventMeta.set(ev.name, { ev, emittedBy: [], apply: [], publishes: [] });
      }
      if (e.created_by) {
        for (const em of e.created_by.initial_events) {
          eventMeta
            .get(em.variant)
            ?.emittedBy.push({ kind: "create", name: e.created_by.builder_struct, emit: em });
        }
      }
      for (const f of [...cmds, ...guardsAll, ...factories]) {
        for (const em of f.emitted_events) {
          eventMeta.get(em.variant)?.emittedBy.push({ kind: "fn", name: f.name, emit: em, fn: f });
        }
      }
      for (const [evName, changes] of Object.entries(e.hydration)) {
        const m = eventMeta.get(evName);
        if (m) m.apply.push(...changes);
      }
      for (const pub of e.public_events) {
        eventMeta.get(pub.source_event)?.publishes.push(pub);
      }

      // Match SQL tables deterministically
      const matchedTables: string[] = [];
      if (e.persistence) {
        const p = e.persistence;
        const snake = toSnake(e.name);
        const base = p.tbl_prefix ? `${p.tbl_prefix}_${snake}` : snake;
        const cands: string[] = [];
        if (p.tbl) cands.push(p.tbl);
        cands.push(`${base}s`, `${base}es`);
        if (base.endsWith("y")) cands.push(`${base.slice(0, -1)}ies`);
        cands.push(base);
        for (const cand of cands) {
          if (tableByName.has(cand) && !matchedTables.includes(cand)) {
            matchedTables.push(cand);
            const evTbl =
              p.events_tbl ??
              (cand.endsWith("ies")
                ? `${cand.slice(0, -3)}y_events`
                : `${cand.replace(/s$/, "")}_events`);
            const evTblAlt = `${base}_events`;
            if (tableByName.has(evTbl) && !matchedTables.includes(evTbl)) matchedTables.push(evTbl);
            else if (tableByName.has(evTblAlt) && !matchedTables.includes(evTblAlt))
              matchedTables.push(evTblAlt);
            const fpTbl = `${cand}_forgettable_payloads`;
            if (tableByName.has(fpTbl) && !matchedTables.includes(fpTbl)) matchedTables.push(fpTbl);
          }
        }
      }

      const ie: IndexedEntity = {
        crateName: c.name,
        key,
        model: e,
        cmds,
        asserts,
        factories,
        otherFns,
        eventMeta,
        matchedTables,
      };
      entities.push(ie);
      entityByKey.set(key, ie);
      const shortArr = entitiesByShort.get(e.name) ?? [];
      shortArr.push(ie);
      entitiesByShort.set(e.name, shortArr);

      for (const tn of matchedTables) {
        const arr = tableEntities.get(tn) ?? [];
        arr.push(ie);
        tableEntities.set(tn, arr);
      }
      for (const ev of e.events) {
        const m = eventMeta.get(ev.name)!;
        allEvents.push({ entity: ie, meta: m });
      }
      for (const cmd of cmds) {
        const callers = e.used_by.filter((u) => u.method === cmd.name);
        allCommands.push({ entity: ie, cmd, callers });
      }
    }

    const valList = Object.values(c.values ?? {}).sort((a, b) => a.name.localeCompare(b.name));
    for (const v of valList) {
      const key = `${c.name}::${v.name}`;
      const allVMethods = [
        ...Object.values(v.constructors ?? {}),
        ...Object.values(v.commands ?? {}),
        ...Object.values(v.assertions ?? {}),
        ...Object.values(v.functions ?? {}),
      ];
      const guardCount = allVMethods.reduce((s, m) => s + (m.guards?.length ?? 0), 0);
      const hasRules = allVMethods.some(
        (m) => (m.guards?.length ?? 0) > 0 || (m.idempotent_if?.length ?? 0) > 0,
      );
      const iv: IndexedValue = {
        crateName: c.name,
        key,
        model: v,
        hasRules,
        guardCount,
        methodCount: allVMethods.length,
      };
      values.push(iv);
      valueByKey.set(key, iv);
      const shortArr = valuesByShort.get(v.name) ?? [];
      shortArr.push(iv);
      valuesByShort.set(v.name, shortArr);
    }

    const svcList = Object.values(c.services ?? {}).sort((a, b) => {
      if (a.kind !== b.kind) return a.kind === "orchestrator" ? -1 : 1;
      return a.name.localeCompare(b.name);
    });
    for (const s of svcList) {
      const key = `${c.name}::${s.name}`;
      const operations = Object.values(s.operations ?? {}).sort((a, b) =>
        a.name.localeCompare(b.name),
      );
      const queries = Object.values(s.queries ?? {}).sort((a, b) => a.name.localeCompare(b.name));
      const isvc: IndexedService = {
        crateName: c.name,
        key,
        model: s,
        operations,
        queries,
        methodCount: operations.length + queries.length,
      };
      services.push(isvc);
      serviceByKey.set(key, isvc);
      const shortArr = servicesByShort.get(s.name) ?? [];
      shortArr.push(isvc);
      servicesByShort.set(s.name, shortArr);
    }

    const effList = Object.values(c.effects ?? {}).sort((a, b) => a.name.localeCompare(b.name));
    for (const ef of effList) {
      const key = `${c.name}::${ef.name}`;
      const stepCount = (ef.stages ?? []).reduce((acc, st) => acc + (st.steps?.length ?? 0), 0);
      const authzCount = (ef.stages ?? []).reduce((acc, st) => acc + (st.authz?.length ?? 0), 0);
      const ief: IndexedEffect = {
        crateName: c.name,
        key,
        model: ef,
        stepCount,
        authzCount,
      };
      effects.push(ief);
      effectByKey.set(key, ief);
      const shortArr = effectsByShort.get(ef.name) ?? [];
      shortArr.push(ief);
      effectsByShort.set(ef.name, shortArr);
    }

    const epList = Object.values(c.entrypoints ?? {}).sort((a, b) => {
      if (a.kind !== b.kind) return a.kind.localeCompare(b.kind);
      return a.name.localeCompare(b.name);
    });
    for (const ep of epList) {
      const key = `${c.name}::${ep.name}`;
      const iep: IndexedEntrypoint = {
        crateName: c.name,
        key,
        model: ep,
        stepCount: ep.steps?.length ?? 0,
      };
      entrypoints.push(iep);
      entrypointByKey.set(key, iep);
    }

    const tplList = Object.values(c.ledger_templates ?? {}).sort((a, b) =>
      a.code.localeCompare(b.code),
    );
    for (const tpl of tplList) {
      const key = `${c.name}::${tpl.code}`;
      const itpl: IndexedLedgerTemplate = { crateName: c.name, key, model: tpl };
      ledgerTemplates.push(itpl);
      ledgerTemplateByKey.set(key, itpl);
      for (const u of tpl.posted_by ?? []) {
        if (u.caller_kind === "ledger") {
          const mkey = `${u.caller_crate}::${u.caller_name}`;
          const arr = templatesByLedgerMethod.get(mkey) ?? [];
          if (!arr.some((x) => x.key === itpl.key)) {
            arr.push(itpl);
            templatesByLedgerMethod.set(mkey, arr);
          }
        }
      }
    }

    const velList = Object.values(c.velocity_limits ?? {}).sort((a, b) =>
      a.name.localeCompare(b.name),
    );
    for (const vel of velList) {
      velocityLimits.push({
        crateName: c.name,
        key: `${c.name}::${vel.name}`,
        model: vel,
      });
    }
  }

  const plans = Object.values(atlas.plans ?? {}).sort((a, b) => a.name.localeCompare(b.name));
  const planByName = new Map<string, ProcessPlanModel>();
  const planByOrchestrator = new Map<string, ProcessPlanModel>();
  for (const pl of plans) {
    planByName.set(pl.name, pl);
    if (pl.orchestrator_crate && pl.orchestrator_effect) {
      planByOrchestrator.set(`${pl.orchestrator_crate}::${pl.orchestrator_effect}`, pl);
    }
  }

  // Index PublicEvent <-> Triggered Effects and Publishing Entities
  const effectsByPublicEvent = new Map<
    string,
    Array<{ effect: IndexedEffect; trigger: EffectTrigger }>
  >();
  const addEffForEv = (evKey: string, effect: IndexedEffect, trigger: EffectTrigger) => {
    const arr = effectsByPublicEvent.get(evKey) ?? [];
    if (!arr.some((x) => x.effect.key === effect.key && x.trigger.trigger_struct === trigger.trigger_struct)) {
      arr.push({ effect, trigger });
      effectsByPublicEvent.set(evKey, arr);
    }
  };
  for (const ief of effects) {
    for (const tr of ief.model.triggered_by ?? []) {
      for (const ev of tr.events ?? []) {
        if (!ev || ev.endsWith("::*") || ev === "*") continue;
        addEffForEv(ev, ief, tr);
        const tail = ev.split("::").pop();
        if (tail && tail !== ev) addEffForEv(tail, ief, tr);
      }
    }
  }

  const publishersByPublicEvent = new Map<
    string,
    Array<{ entity: IndexedEntity; sourceEvent: string; pubEvent: EntityPublicEvent }>
  >();
  const addPubForEv = (
    evKey: string,
    entity: IndexedEntity,
    sourceEvent: string,
    pubEvent: EntityPublicEvent,
  ) => {
    const arr = publishersByPublicEvent.get(evKey) ?? [];
    if (!arr.some((x) => x.entity.key === entity.key && x.sourceEvent === sourceEvent)) {
      arr.push({ entity, sourceEvent, pubEvent });
      publishersByPublicEvent.set(evKey, arr);
    }
  };
  for (const ie of entities) {
    for (const pe of ie.model.public_events) {
      addPubForEv(pe.target_event, ie, pe.source_event, pe);
      const tail = pe.target_event.split("::").pop();
      if (tail && tail !== pe.target_event) {
        addPubForEv(tail, ie, pe.source_event, pe);
      }
    }
  }

  // Cross-crate edges & external callers
  const crateEdgeMap = new Map<string, CrateEdge>();
  const externalCallers = new Map<string, ExternalCallerInvocation[]>();

  const addEdge = (from: string, to: string, reason: string) => {
    if (from === to) return;
    const k = `${from}->${to}`;
    let edge = crateEdgeMap.get(k);
    if (!edge) {
      edge = { from, to, reasons: [] };
      crateEdgeMap.set(k, edge);
    }
    if (edge.reasons.length < 40 && !edge.reasons.includes(reason)) {
      edge.reasons.push(reason);
    }
  };

  for (const ie of entities) {
    for (const u of ie.model.used_by) {
      addEdge(u.caller_crate, ie.crateName, `${u.caller_name} -> ${ie.model.name}::${u.method}()`);
      if (!crateByName.has(u.caller_crate)) {
        const arr = externalCallers.get(u.caller_crate) ?? [];
        arr.push({ entity: ie, caller: u });
        externalCallers.set(u.caller_crate, arr);
      }
    }
  }
  for (const iv of values) {
    for (const ref of iv.model.used_by ?? []) {
      const uc = ref.split("::")[0];
      if (uc) addEdge(uc, iv.crateName, `${ref} uses ${iv.model.name}`);
    }
  }
  for (const isvc of services) {
    for (const dep of isvc.model.dependencies ?? []) {
      if (dep.target_crate) {
        addEdge(isvc.crateName, dep.target_crate, `${isvc.model.name} uses ${dep.ty}`);
      }
    }
    for (const m of [...isvc.operations, ...isvc.queries]) {
      for (const st of m.steps ?? []) {
        if (st.target_crate) {
          addEdge(
            isvc.crateName,
            st.target_crate,
            `${isvc.model.name}::${m.name} -> ${st.target}::${st.method}()`,
          );
        }
      }
    }
  }
  for (const ief of effects) {
    for (const stg of ief.model.stages ?? []) {
      for (const st of stg.steps ?? []) {
        if (st.target_crate) {
          addEdge(
            ief.crateName,
            st.target_crate,
            `${ief.model.name} -> ${st.target}::${st.method}()`,
          );
        }
      }
    }
  }
  const crateEdges = Array.from(crateEdgeMap.values()).sort((a, b) =>
    `${a.from}->${a.to}`.localeCompare(`${b.from}->${b.to}`),
  );

  // Search corpus
  const searchCorpus: SearchEntry[] = [];
  for (const itpl of ledgerTemplates) {
    const t = itpl.model;
    const accText = (t.entries ?? []).map((e) => `${e.account} ${e.entry_type ?? ""}`).join(" ");
    searchCorpus.push({
      kind: "ledger_tpl",
      name: t.code,
      sub: `${itpl.crateName}${t.side ? ` · ${t.side}` : ""} · ${(t.entries ?? []).length} legs`,
      route: { view: "ledger_tpl", crate: itpl.crateName, code: t.code },
      search: `${t.code} ${itpl.crateName} ${t.side ?? ""} ${t.entity_type ?? ""} ${accText}`.toLowerCase(),
    });
  }
  for (const c of crates) {
    searchCorpus.push({
      kind: "crate",
      name: c.name,
      sub: c.path,
      route: { view: "crate", crate: c.name },
      search: `${c.name} ${c.path} ${c.layer}`.toLowerCase(),
    });
  }
  for (const ie of entities) {
    const e = ie.model;
    searchCorpus.push({
      kind: "entity",
      name: e.name,
      sub: ie.crateName,
      route: { view: "entity", crate: ie.crateName, name: e.name },
      search: `${e.name} ${ie.crateName} ${e.id_type ?? ""} ${e.event_enum ?? ""}`.toLowerCase(),
    });
    for (const ev of e.events) {
      searchCorpus.push({
        kind: "event",
        name: `${e.name}::${ev.name}`,
        sub: ie.crateName,
        route: { view: "entity", crate: ie.crateName, name: e.name, focusEvent: ev.name },
        search: `${ev.name} ${e.name} ${ie.crateName}`.toLowerCase(),
      });
    }
    for (const cmd of ie.cmds) {
      searchCorpus.push({
        kind: "cmd",
        name: `${e.name}::${cmd.name}`,
        sub: ie.crateName,
        route: { view: "entity", crate: ie.crateName, name: e.name, focusFn: cmd.name },
        search: `${cmd.name} ${e.name} ${ie.crateName} ${cmd.guards.map((g) => g.rejection).join(" ")}`.toLowerCase(),
      });
    }
    for (const q of Object.values(e.queries)) {
      searchCorpus.push({
        kind: "query",
        name: `${e.name}::${q.name}`,
        sub: ie.crateName,
        route: { view: "entity", crate: ie.crateName, name: e.name, focusFn: q.name },
        search: `${q.name} ${e.name} ${ie.crateName}`.toLowerCase(),
      });
    }
    for (const fn of [...ie.asserts, ...ie.factories, ...ie.otherFns]) {
      searchCorpus.push({
        kind: "fn",
        name: `${e.name}::${fn.name}`,
        sub: ie.crateName,
        route: { view: "entity", crate: ie.crateName, name: e.name, focusFn: fn.name },
        search: `${fn.name} ${e.name} ${ie.crateName} ${fn.guards.map((g) => g.rejection).join(" ")}`.toLowerCase(),
      });
    }
  }
  for (const iv of values) {
    searchCorpus.push({
      kind: "value",
      name: iv.model.name,
      sub: iv.crateName,
      route: { view: "value", crate: iv.crateName, name: iv.model.name },
      search: `${iv.model.name} ${iv.crateName}`.toLowerCase(),
    });
  }
  for (const isvc of services) {
    const s = isvc.model;
    searchCorpus.push({
      kind: "service",
      name: s.name,
      sub: `${isvc.crateName} · ${s.kind}`,
      route: { view: "service", crate: isvc.crateName, name: s.name },
      search: `${s.name} ${isvc.crateName} ${s.kind}`.toLowerCase(),
    });
    for (const m of [...isvc.operations, ...isvc.queries]) {
      searchCorpus.push({
        kind: "svc_op",
        name: `${s.name}::${m.name}`,
        sub: `${isvc.crateName} · ${m.ctx_kind}`,
        route: { view: "service", crate: isvc.crateName, name: s.name, focusFn: m.name },
        search: `${m.name} ${s.name} ${isvc.crateName} ${m.rejection ?? ""}`.toLowerCase(),
      });
    }
  }
  for (const ief of effects) {
    const ef = ief.model;
    const authzText = (ef.stages ?? [])
      .flatMap((st) => st.authz ?? [])
      .map((a) => `${a.object ?? ""} ${a.action ?? ""} ${a.actor ?? ""}`)
      .join(" ");
    searchCorpus.push({
      kind: "effect",
      name: ef.name,
      sub: `${ief.crateName} · ${ef.host}`,
      route: { view: "effect", crate: ief.crateName, name: ef.name },
      search: `${ef.name} ${ef.effect_name ?? ""} ${ief.crateName} ${ef.host} ${ef.io} ${ef.rejection ?? ""} ${authzText}`.toLowerCase(),
    });
  }
  for (const iep of entrypoints) {
    const ep = iep.model;
    const stepText = (ep.steps ?? []).map((s) => `${s.target} ${s.method}`).join(" ");
    searchCorpus.push({
      kind: "entrypoint",
      name: ep.name,
      sub: `${iep.crateName} · ${ep.kind.replace(/_/g, " ")}`,
      route: { view: "entrypoint", crate: iep.crateName, name: ep.name },
      search: `${ep.name} ${iep.crateName} ${ep.kind} ${ep.return_type} ${stepText}`.toLowerCase(),
    });
  }
  for (const itpl of ledgerTemplates) {
    const t = itpl.model;
    const accText = (t.entries ?? []).map((e) => `${e.account} ${e.entry_type ?? ""}`).join(" ");
    searchCorpus.push({
      kind: "ledger_tpl",
      name: t.code,
      sub: `${itpl.crateName}${t.side ? ` · ${t.side}` : ""} · ${(t.entries ?? []).length} legs`,
      route: { view: "ledger_tpl", crate: itpl.crateName, code: t.code },
      search: `${t.code} ${itpl.crateName} ${t.side ?? ""} ${t.entity_type ?? ""} ${accText}`.toLowerCase(),
    });
  }
  for (const pl of plans) {
    const phaseText = (pl.phases ?? [])
      .map((ph) => `${ph.name} ${ph.effect ?? ""}`)
      .join(" ");
    searchCorpus.push({
      kind: "plan",
      name: pl.name,
      sub: `${pl.crate_name} · ${(pl.phases ?? []).length} phases`,
      route: { view: "plan", name: pl.name },
      search: `${pl.name} ${pl.crate_name} ${pl.orchestrator_effect ?? ""} ${phaseText}`.toLowerCase(),
    });
  }
  for (const t of tables) {
    searchCorpus.push({
      kind: "table",
      name: t.name,
      sub: t.file,
      route: { view: "table", name: t.name },
      search: `${t.name} ${t.file}`.toLowerCase(),
    });
  }
  for (const extName of Array.from(externalCallers.keys()).sort()) {
    searchCorpus.push({
      kind: "caller",
      name: extName,
      sub: "external",
      route: { view: "caller", crate: extName },
      search: `${extName} external`.toLowerCase(),
    });
  }

  const totalColumns = entities.reduce((s, ie) => s + (ie.model.persistence?.columns.length ?? 0), 0);

  return {
    crates,
    crateByName,
    entities,
    entityByKey,
    entitiesByShort,
    values,
    valueByKey,
    valuesByShort,
    services,
    serviceByKey,
    servicesByShort,
    effects,
    effectByKey,
    effectsByShort,
    entrypoints,
    entrypointByKey,
    ledgerTemplates,
    ledgerTemplateByKey,
    templatesByLedgerMethod,
    velocityLimits,
    plans,
    planByName,
    planByOrchestrator,
    effectsByPublicEvent,
    publishersByPublicEvent,
    tables,
    tableByName,
    tableEntities,
    crateEdges,
    crateEdgeMap,
    externalCallers,
    allEvents,
    allCommands,
    searchCorpus,
    summary: {
      crates: crates.length,
      entities: entities.length,
      services: services.length,
      effects: effects.length,
      entrypoints: entrypoints.length,
      ledgerTemplates: ledgerTemplates.length,
      velocityLimits: velocityLimits.length,
      plans: plans.length,
      values: values.length,
      events: allEvents.length,
      commands: allCommands.length,
      columns: totalColumns,
      tables: tables.length,
      warnings: atlas.warnings.length,
    },
  };
}
