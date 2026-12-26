import type { AtlasIndex, IndexedEffect, IndexedEntrypoint, Route } from "./atlasIndex";
import type {
  EffectAuthz,
  EffectHostKind,
  EffectTrigger,
  EntityCaller,
  EntrypointKind,
  ServiceCallStep,
} from "./types";

export function entrypointKindLabel(kind: EntrypointKind | string): string {
  switch (kind) {
    case "gql_mutation":
      return "gql mutation";
    case "gql_query":
      return "gql query";
    case "gql_subscription":
      return "gql sub";
    case "http_route":
      return "http";
    default:
      return kind.replace(/_/g, " ");
  }
}

export function formatEffectAuthz(a: EffectAuthz): string {
  if (a.actor) return `${a.kind}(${a.actor})`;
  if (a.object && a.action) return `${a.kind}(${a.object}, ${a.action})`;
  if (a.object) return `${a.kind}(${a.object})`;
  if (a.action) return `${a.kind}(${a.action})`;
  return a.kind;
}

export function effectHostLabel(host: EffectHostKind): string {
  switch (host) {
    case "synchronous":
      return "sync";
    case "keyed_subscription":
      return "keyed_sub";
    case "unregistered":
      return "effect";
    default:
      return host;
  }
}

export interface CallGraphNode {
  id: string;
  kind:
    | "entrypoint"
    | "effect"
    | "service"
    | "entity"
    | "event"
    | "repo"
    | "ledger"
    | "spawn"
    | "wake"
    | "external_io"
    | "caller";
  badge: string;
  crateName?: string;
  label: string;
  sublabel?: string;
  authz?: string[];
  isAsync?: boolean;
  isAggregate?: boolean;
  route?: Route;
  children: CallGraphNode[];
}

function findServiceMethod(idx: AtlasIndex, crateName: string, svcName: string, method: string) {
  const isvc = idx.serviceByKey.get(`${crateName}::${svcName}`);
  if (!isvc) return null;
  const m =
    isvc.model.operations?.[method] ?? isvc.model.queries?.[method] ?? null;
  return m ? { isvc, method: m } : null;
}

/**
 * Walk backwards from direct callers (`Entity::used_by` or `ServiceMethod::called_by` or `Effect::called_by`)
 * up through Services -> Effects [Sync/Job/Sweep + Authz] -> Facades / Ingress.
 */
export function buildReverseCalledByTree(
  idx: AtlasIndex,
  directCallers: EntityCaller[],
  maxDepth = 5,
  directTriggers?: EffectTrigger[],
): CallGraphNode[] {
  const walkTriggers = (
    triggers: EffectTrigger[],
    depth: number,
    pathSeen: Set<string>,
  ): CallGraphNode[] => {
    if (depth > maxDepth) return [];
    const out: CallGraphNode[] = [];
    const seenEv = new Set<string>();
    for (const tr of triggers) {
      const evs = (tr.events ?? []).filter((e) => e && e !== "*" && !e.endsWith("::*"));
      if (evs.length === 0) {
        const key = `trig|${tr.trigger_struct}`;
        if (pathSeen.has(key) || seenEv.has(key)) continue;
        seenEv.add(key);
        out.push({
          id: key,
          kind: "event",
          badge: "on event",
          label: (tr.events ?? []).join(", ") || "*",
          sublabel: `via ${tr.trigger_struct}`,
          isAsync: true,
          children: [],
        });
        continue;
      }
      for (const evName of evs) {
        const key = `ev|${evName}|${tr.trigger_struct}`;
        if (pathSeen.has(key) || seenEv.has(key)) continue;
        seenEv.add(key);
        const nextPath = new Set(pathSeen);
        nextPath.add(key);

        const tail = evName.split("::").pop() ?? evName;
        const pubs =
          idx.publishersByPublicEvent.get(evName) ??
          idx.publishersByPublicEvent.get(tail) ??
          [];

        const pubChildren: CallGraphNode[] = [];
        for (const pub of pubs) {
          const pubKey = `pub|${pub.entity.key}|${pub.sourceEvent}`;
          if (nextPath.has(pubKey)) continue;
          const pubPath = new Set(nextPath);
          pubPath.add(pubKey);

          const meta = pub.entity.eventMeta.get(pub.sourceEvent);
          const emitters = meta?.emittedBy ?? [];
          const emitterCallers: EntityCaller[] = [];
          for (const em of emitters) {
            if (em.kind === "fn") {
              emitterCallers.push(
                ...pub.entity.model.used_by.filter((u) => u.method === em.name),
              );
            } else {
              emitterCallers.push(
                ...pub.entity.model.used_by.filter(
                  (u) => u.method === "create" || u.method === "create_in_op",
                ),
              );
            }
          }
          pubChildren.push({
            id: pubKey,
            kind: "entity",
            badge: "publishes",
            crateName: pub.entity.crateName,
            label: `${pub.entity.model.name}::${pub.sourceEvent}`,
            route: {
              view: "entity",
              crate: pub.entity.crateName,
              name: pub.entity.model.name,
              focusEvent: pub.sourceEvent,
            },
            children: walk(emitterCallers, depth + 2, pubPath),
          });
        }

        out.push({
          id: key,
          kind: "event",
          badge: "on event",
          label: evName,
          sublabel: `via ${tr.trigger_struct}`,
          isAsync: true,
          children: pubChildren,
        });
      }
    }
    return out;
  };

  const walk = (
    callers: EntityCaller[],
    depth: number,
    pathSeen: Set<string>,
  ): CallGraphNode[] => {
    if (depth > maxDepth) return [];
    const out: CallGraphNode[] = [];
    const levelSeen = new Set<string>();

    for (const u of callers) {
      const dedupKey = `${u.caller_crate}::${u.caller_kind}::${u.caller_name}`;
      if (levelSeen.has(dedupKey) || pathSeen.has(dedupKey)) continue;
      levelSeen.add(dedupKey);

      const nextPath = new Set(pathSeen);
      nextPath.add(dedupKey);

      // 0. Check if caller is a modeled Ingress Entrypoint (GraphQL / HTTP)
      if (
        u.caller_kind === "gql_mutation" ||
        u.caller_kind === "gql_query" ||
        u.caller_kind === "gql_subscription" ||
        u.caller_kind === "http_route"
      ) {
        const iep = idx.entrypointByKey.get(`${u.caller_crate}::${u.caller_name}`);
        out.push({
          id: dedupKey,
          kind: "entrypoint",
          badge: entrypointKindLabel(u.caller_kind),
          crateName: u.caller_crate,
          label: u.caller_name,
          route: iep
            ? { view: "entrypoint", crate: iep.crateName, name: iep.model.name }
            : undefined,
          children: [],
        });
        continue;
      }

      // 1. Check if caller is a modeled Effect
      const effName = u.caller_name.includes("::")
        ? u.caller_name.split("::")[0]
        : u.caller_name;
      const ief = idx.effectByKey.get(`${u.caller_crate}::${effName}`);
      if (ief && (u.caller_kind === "effect" || u.caller_kind === "sweep" || !u.caller_name.includes("::"))) {
        const ef = ief.model;
        const authz = (ef.stages ?? [])
          .flatMap((s) => s.authz ?? [])
          .map(formatEffectAuthz);
        const capParts = [effectHostLabel(ef.host), ef.io];
        if (ef.pause === "may_pause") capParts.push("may_pause");
        const callerChildren = walk(ef.called_by ?? [], depth + 1, nextPath);
        const triggerChildren = walkTriggers(ef.triggered_by ?? [], depth + 1, nextPath);
        out.push({
          id: dedupKey,
          kind: "effect",
          badge: capParts.join(" · "),
          crateName: ief.crateName,
          label: ef.name,
          sublabel: ef.effect_name ?? undefined,
          authz: Array.from(new Set(authz)),
          isAsync:
            ef.host === "job" ||
            ef.host === "sweep" ||
            ef.host === "subscription" ||
            ef.host === "keyed_subscription" ||
            ef.host === "inbox" ||
            ef.host === "batch",
          route: { view: "effect", crate: ief.crateName, name: ef.name },
          children: [...callerChildren, ...triggerChildren],
        });
        continue;
      }

      // 2. Check if caller is a modeled Service method
      const sep = u.caller_name.indexOf("::");
      if (sep >= 0) {
        const svcName = u.caller_name.slice(0, sep);
        const fnName = u.caller_name.slice(sep + 2);
        const hit = findServiceMethod(idx, u.caller_crate, svcName, fnName);
        if (hit) {
          out.push({
            id: dedupKey,
            kind: "service",
            badge: hit.isvc.model.kind === "aggregate" ? "agg svc" : "service",
            crateName: hit.isvc.crateName,
            label: `${svcName}::${fnName}`,
            isAggregate: hit.isvc.model.kind === "aggregate",
            route: { view: "service", crate: hit.isvc.crateName, name: svcName, focusFn: fnName },
            children: walk(hit.method.called_by ?? [], depth + 1, nextPath),
          });
          continue;
        }
      }

      // 3. Fallback: Facade / Ingress / external caller
      out.push({
        id: dedupKey,
        kind: "caller",
        badge: u.caller_kind,
        crateName: u.caller_crate,
        label: u.caller_name,
        route: idx.crateByName.has(u.caller_crate)
          ? { view: "crate", crate: u.caller_crate }
          : { view: "caller", crate: u.caller_crate },
        children: [],
      });
    }
    return out;
  };

  const base = walk(directCallers, 0, new Set());
  if (directTriggers && directTriggers.length > 0) {
    return [...base, ...walkTriggers(directTriggers, 0, new Set())];
  }
  return base;
}

/**
 * Walk forward from an Effect's stages -> Services -> Sub-services -> Entity Commands/Events -> Async Spawns.
 */
export function buildForwardExecutionTree(
  idx: AtlasIndex,
  ief: IndexedEffect,
  opts: { collapseAggregates?: boolean; maxDepth?: number } = {},
): Array<{
  stageKind: "tx" | "io";
  authz: string[];
  nodes: CallGraphNode[];
}> {
  const maxDepth = opts.maxDepth ?? 4;
  const collapseAgg = opts.collapseAggregates ?? false;

  const expandSteps = (
    currentCrate: string,
    steps: ServiceCallStep[],
    depth: number,
    pathSeen: Set<string>,
  ): CallGraphNode[] => {
    if (depth > maxDepth) return [];
    const out: CallGraphNode[] = [];

    for (const st of steps) {
      const tc = st.target_crate ?? currentCrate;
      const nodeKey = `${st.kind}|${tc}|${st.target}|${st.method}`;
      if (pathSeen.has(nodeKey)) continue;
      const nextPath = new Set(pathSeen);
      nextPath.add(nodeKey);

      if (st.kind === "service_call") {
        const hit = findServiceMethod(idx, tc, st.target, st.method);
        if (hit) {
          const children = expandSteps(
            hit.isvc.crateName,
            hit.method.steps ?? [],
            depth + 1,
            nextPath,
          );
          if (collapseAgg && hit.isvc.model.kind === "aggregate" && children.length > 0) {
            out.push(...children);
          } else {
            out.push({
              id: nodeKey,
              kind: "service",
              badge: hit.isvc.model.kind === "aggregate" ? "agg svc" : "service",
              crateName: tc,
              label: `${st.target}::${st.method}`,
              isAggregate: hit.isvc.model.kind === "aggregate",
              route: { view: "service", crate: tc, name: st.target, focusFn: st.method },
              children,
            });
          }
          continue;
        }
      }

      if (
        st.kind === "entity_create" ||
        st.kind === "entity_command" ||
        st.kind === "entity_guard" ||
        st.kind === "entity_query"
      ) {
        const ent = idx.entityByKey.get(`${tc}::${st.target}`);
        const eventChildren: CallGraphNode[] = [];
        const addEmittedEventNode = (variant: string) => {
          const evNodeId = `${nodeKey}|ev|${variant}`;
          const triggeredNodes: CallGraphNode[] = [];
          if (ent) {
            const pubs = ent.model.public_events.filter((pe) => pe.source_event === variant);
            const seenEff = new Set<string>();
            for (const pe of pubs) {
              const tail = pe.target_event.split("::").pop() ?? pe.target_event;
              const hits =
                idx.effectsByPublicEvent.get(pe.target_event) ??
                idx.effectsByPublicEvent.get(tail) ??
                [];
              for (const hit of hits) {
                const effNodeKey = `trig_eff|${hit.effect.key}`;
                if (seenEff.has(effNodeKey) || nextPath.has(effNodeKey)) continue;
                seenEff.add(effNodeKey);
                let trigChildren: CallGraphNode[] = [];
                if (depth + 1 < maxDepth) {
                  const trigPath = new Set(nextPath);
                  trigPath.add(effNodeKey);
                  const allSteps = (hit.effect.model.stages ?? []).flatMap((s) => s.steps ?? []);
                  trigChildren = expandSteps(hit.effect.crateName, allSteps, depth + 2, trigPath);
                }
                triggeredNodes.push({
                  id: `${evNodeId}|${effNodeKey}`,
                  kind: "effect",
                  badge: `async · ${effectHostLabel(hit.effect.model.host)}`,
                  crateName: hit.effect.crateName,
                  label: hit.effect.model.name,
                  sublabel: `on ${pe.target_event}`,
                  isAsync: true,
                  route: {
                    view: "effect",
                    crate: hit.effect.crateName,
                    name: hit.effect.model.name,
                  },
                  children: trigChildren,
                });
              }
            }
          }
          eventChildren.push({
            id: evNodeId,
            kind: "event",
            badge: "emit",
            crateName: tc,
            label: variant,
            route: { view: "entity", crate: tc, name: st.target, focusEvent: variant },
            children: triggeredNodes,
          });
        };
        if (ent) {
          if (st.kind === "entity_create" && ent.model.created_by) {
            for (const ev of ent.model.created_by.initial_events) {
              addEmittedEventNode(ev.variant);
            }
          } else {
            const fn =
              ent.model.commands[st.method] ??
              ent.model.guards[st.method] ??
              ent.model.factories[st.method];
            if (fn) {
              for (const ev of fn.emitted_events) {
                addEmittedEventNode(ev.variant);
              }
            }
          }
        }
        out.push({
          id: nodeKey,
          kind: "entity",
          badge: st.kind.replace("entity_", ""),
          crateName: tc,
          label: `${st.target}::${st.method}`,
          route: ent
            ? {
                view: "entity",
                crate: tc,
                name: st.target,
                focusFn: st.kind === "entity_create" ? undefined : st.method,
              }
            : undefined,
          children: eventChildren,
        });
        continue;
      }

      if (st.kind === "job_spawn" || st.kind === "sub_effect_call") {
        const targetEff = idx.effectByKey.get(`${tc}::${st.target}`);
        const effNodeKey = targetEff ? `trig_eff|${targetEff.key}` : nodeKey;
        let effChildren: CallGraphNode[] = [];
        let effAuthz: string[] | undefined;
        if (targetEff && depth < maxDepth && !nextPath.has(effNodeKey)) {
          const effPath = new Set(nextPath);
          effPath.add(effNodeKey);
          effAuthz = Array.from(
            new Set(
              (targetEff.model.stages ?? [])
                .flatMap((s) => s.authz ?? [])
                .map(formatEffectAuthz),
            ),
          );
          const allTargetSteps = (targetEff.model.stages ?? []).flatMap((s) => s.steps ?? []);
          effChildren = expandSteps(targetEff.crateName, allTargetSteps, depth + 1, effPath);
        }
        out.push({
          id: nodeKey,
          kind: st.kind === "job_spawn" ? "spawn" : "effect",
          badge:
            st.kind === "job_spawn"
              ? `async · ${targetEff ? effectHostLabel(targetEff.model.host) : "spawn"}`
              : targetEff
                ? `${effectHostLabel(targetEff.model.host)} · ${targetEff.model.io}`
                : "sub-effect",
          crateName: tc,
          label: targetEff ? targetEff.model.name : `${st.target}::${st.method}`,
          sublabel: targetEff?.model.effect_name ?? undefined,
          authz: effAuthz,
          isAsync: st.kind === "job_spawn",
          route: targetEff
            ? { view: "effect", crate: targetEff.crateName, name: targetEff.model.name }
            : undefined,
          children: effChildren,
        });
        continue;
      }

      if (st.kind === "wake") {
        out.push({
          id: nodeKey,
          kind: "wake",
          badge: "wake",
          label: st.method,
          isAsync: true,
          children: [],
        });
        continue;
      }

      if (st.kind === "external_io") {
        out.push({
          id: nodeKey,
          kind: "external_io",
          badge: "external io",
          crateName: st.target_crate ?? undefined,
          label: `${st.target}::${st.method}`,
          children: [],
        });
        continue;
      }

      if (st.kind === "ledger_call") {
        const postedTpls = idx.templatesByLedgerMethod.get(`${tc}::${st.target}::${st.method}`) ?? [];
        const tplChildren: CallGraphNode[] = postedTpls.map((itpl) => ({
          id: `${nodeKey}|tpl|${itpl.key}`,
          kind: "ledger" as const,
          badge: itpl.model.side ? `tx · ${itpl.model.side}` : "tx template",
          crateName: itpl.crateName,
          label: itpl.model.code,
          route: { view: "ledger_tpl", crate: itpl.crateName, code: itpl.model.code },
          children: (itpl.model.entries ?? []).map((e, ei) => ({
            id: `${nodeKey}|tpl|${itpl.key}|e|${ei}`,
            kind: "ledger" as const,
            badge: e.direction === "DEBIT" ? `DR · ${e.layer}` : e.direction === "CREDIT" ? `CR · ${e.layer}` : `${e.direction} · ${e.layer}`,
            label: e.account,
            sublabel: [e.units, e.currency].filter(Boolean).join(" · ") || undefined,
            children: [],
          })),
        }));
        out.push({
          id: nodeKey,
          kind: "ledger",
          badge: "ledger",
          crateName: tc,
          label: `${st.target}::${st.method}`,
          children: tplChildren,
        });
        continue;
      }

      out.push({
        id: nodeKey,
        kind: "repo",
        badge: "repo",
        crateName: tc,
        label: `${st.target}::${st.method}`,
        children: [],
      });
    }

    return out;
  };

  const rootPath = new Set<string>([`trig_eff|${ief.key}`]);
  const stages = (ief.model.stages ?? []).map((stage) => ({
    stageKind: stage.kind,
    authz: (stage.authz ?? []).map(formatEffectAuthz),
    nodes: expandSteps(ief.crateName, stage.steps ?? [], 0, rootPath),
  }));

  const plan = idx.planByOrchestrator.get(ief.key);
  if (plan && (plan.phases?.length ?? 0) > 0) {
    stages.push({
      stageKind: "tx",
      authz: [`plan(${plan.name})`],
      nodes: (plan.phases ?? []).map((ph) => {
        const eff =
          ph.effect_crate && ph.effect
            ? idx.effectByKey.get(`${ph.effect_crate}::${ph.effect}`)
            : undefined;
        return {
          id: `plan|${plan.name}|${ph.name}`,
          kind: "spawn" as const,
          badge: ph.blocking ? "phase · blocking" : "phase · non-blocking",
          crateName: eff?.crateName ?? ph.effect_crate ?? undefined,
          label: eff ? `${ph.name} -> ${eff.model.name}` : ph.name,
          sublabel:
            (ph.after?.length ?? 0) > 0 ? `after: ${ph.after!.join(", ")}` : undefined,
          isAsync: true,
          route: eff
            ? { view: "effect", crate: eff.crateName, name: eff.model.name }
            : { view: "plan", name: plan.name },
          children: [],
        };
      }),
    });
  }

  return stages;
}

/**
 * Walk the ENTIRE end-to-end forward DAG from a GraphQL Mutation/Query/Subscription or HTTP Route:
 * Entrypoint -> Effect [Sync/Job + Authz] -> Service -> Entity -> Emitted Event -> (async) Triggered Effects -> [io] External Clients.
 */
export function buildEntrypointForwardTree(
  idx: AtlasIndex,
  iep: IndexedEntrypoint,
  opts: { collapseAggregates?: boolean; maxDepth?: number } = {},
): CallGraphNode[] {
  const maxDepth = opts.maxDepth ?? 6;
  const collapseAgg = opts.collapseAggregates ?? true;

  const syntheticEffect: IndexedEffect = {
    crateName: iep.crateName,
    key: `ep|${iep.key}`,
    model: {
      name: iep.model.name,
      vis: "pub",
      host: "synchronous",
      io: "db_only",
      pause: "never_pauses",
      stages: [{ kind: "tx", steps: iep.model.steps ?? [] }],
    },
    stepCount: iep.stepCount,
    authzCount: 0,
  };

  const stages = buildForwardExecutionTree(idx, syntheticEffect, {
    collapseAggregates: collapseAgg,
    maxDepth,
  });
  return stages.flatMap((s) => s.nodes);
}
