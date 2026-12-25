import type { AtlasIndex, IndexedEffect, Route } from "./atlasIndex";
import type { EffectAuthz, EffectHostKind, EntityCaller, ServiceCallStep } from "./types";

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
    | "effect"
    | "service"
    | "entity"
    | "event"
    | "repo"
    | "ledger"
    | "spawn"
    | "wake"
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
): CallGraphNode[] {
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
        out.push({
          id: dedupKey,
          kind: "effect",
          badge: capParts.join(" · "),
          crateName: ief.crateName,
          label: ef.name,
          sublabel: ef.effect_name ?? undefined,
          authz: Array.from(new Set(authz)),
          isAsync: ef.host === "job" || ef.host === "sweep" || ef.host === "subscription" || ef.host === "inbox",
          route: { view: "effect", crate: ief.crateName, name: ef.name },
          children: walk(ef.called_by ?? [], depth + 1, nextPath),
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

  return walk(directCallers, 0, new Set());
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
        if (ent) {
          if (st.kind === "entity_create" && ent.model.created_by) {
            for (const ev of ent.model.created_by.initial_events) {
              eventChildren.push({
                id: `${nodeKey}|ev|${ev.variant}`,
                kind: "event",
                badge: "emit",
                crateName: tc,
                label: ev.variant,
                route: { view: "entity", crate: tc, name: st.target, focusEvent: ev.variant },
                children: [],
              });
            }
          } else {
            const fn =
              ent.model.commands[st.method] ??
              ent.model.guards[st.method] ??
              ent.model.factories[st.method];
            if (fn) {
              for (const ev of fn.emitted_events) {
                eventChildren.push({
                  id: `${nodeKey}|ev|${ev.variant}`,
                  kind: "event",
                  badge: "emit",
                  crateName: tc,
                  label: ev.variant,
                  route: { view: "entity", crate: tc, name: st.target, focusEvent: ev.variant },
                  children: [],
                });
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
        out.push({
          id: nodeKey,
          kind: st.kind === "job_spawn" ? "spawn" : "effect",
          badge: st.kind === "job_spawn" ? "async spawn" : "sub-effect",
          crateName: tc,
          label: targetEff ? targetEff.model.name : `${st.target}::${st.method}`,
          sublabel: targetEff ? `${effectHostLabel(targetEff.model.host)} · ${targetEff.model.io}` : undefined,
          isAsync: st.kind === "job_spawn",
          route: targetEff
            ? { view: "effect", crate: targetEff.crateName, name: targetEff.model.name }
            : undefined,
          children: [],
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

      out.push({
        id: nodeKey,
        kind: st.kind === "ledger_call" ? "ledger" : "repo",
        badge: st.kind === "ledger_call" ? "ledger" : "repo",
        crateName: tc,
        label: `${st.target}::${st.method}`,
        children: [],
      });
    }

    return out;
  };

  return (ief.model.stages ?? []).map((stage) => ({
    stageKind: stage.kind,
    authz: (stage.authz ?? []).map(formatEffectAuthz),
    nodes: expandSteps(ief.crateName, stage.steps ?? [], 0, new Set()),
  }));
}
