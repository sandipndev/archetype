use std::collections::{BTreeMap, BTreeSet};

use archetype_hooks::callgraph::{
    ChainStep, FnCallFact, RawCall, RawChain, ReceiverBase, StructTypeFact,
};
use archetype_ir::{CallEdge, CallEdgeKind, CallNode, CallNodeKind, DomainAtlas, SourceMap};

pub fn build_call_graph(
    atlas: &mut DomainAtlas,
    sourcemap: &mut SourceMap,
    struct_types: Vec<(String, StructTypeFact)>,
    type_aliases: Vec<(String, String, String)>,
    fn_calls: Vec<(String, FnCallFact)>,
) {
    // 1. Build global resolution tables
    let crate_deps: BTreeMap<String, BTreeSet<String>> = atlas
        .crates
        .iter()
        .map(|(k, c)| (k.clone(), c.deps.clone()))
        .collect();

    let mut struct_fields: BTreeMap<(String, String), BTreeMap<String, String>> = BTreeMap::new();
    let mut deref_targets: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut alias_targets: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut type_to_crates: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for (cname, alias, target) in type_aliases {
        if alias != target {
            alias_targets.insert((cname, alias), target);
        }
    }

    for (cname, st) in struct_types {
        type_to_crates
            .entry(st.struct_name.clone())
            .or_default()
            .insert(cname.clone());
        if let Some(dt) = st.deref_target {
            deref_targets.insert((cname.clone(), st.struct_name.clone()), dt);
        }
        struct_fields
            .entry((cname, st.struct_name))
            .or_default()
            .extend(st.fields);
    }

    // Repo -> Entity mapping, Config struct -> node_id, Effect struct -> node_id, Ledger const -> node_id
    let mut repo_to_entity: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut config_struct_to_nodes: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut effect_struct_to_nodes: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut effect_name_to_node: BTreeMap<String, String> = BTreeMap::new();
    let mut ledger_code_to_nodes: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();

    for (cname, cm) in &atlas.crates {
        for (ename, _) in &cm.entities {
            type_to_crates
                .entry(ename.clone())
                .or_default()
                .insert(cname.clone());
        }
        for (sname, _) in &cm.services {
            type_to_crates
                .entry(sname.clone())
                .or_default()
                .insert(cname.clone());
        }
        for (sname, _) in &cm.surfaces {
            type_to_crates
                .entry(sname.clone())
                .or_default()
                .insert(cname.clone());
        }
        for (rname, repo) in &cm.repos {
            repo_to_entity.insert((cname.clone(), rname.clone()), repo.entity.clone());
            type_to_crates
                .entry(rname.clone())
                .or_default()
                .insert(cname.clone());
        }
        for (key, cfg) in &cm.configs {
            let cid = format!("config:{cname}::{key}");
            atlas.call_graph.nodes.insert(
                cid.clone(),
                CallNode {
                    id: cid.clone(),
                    kind: CallNodeKind::Config,
                    crate_name: cname.clone(),
                    display: format!("config \"{key}\""),
                    is_entry_point: false,
                    body_hash: None,
                },
            );
            if let Some(sn) = &cfg.struct_name {
                type_to_crates
                    .entry(sn.clone())
                    .or_default()
                    .insert(cname.clone());
                config_struct_to_nodes
                    .entry(sn.clone())
                    .or_default()
                    .push((cname.clone(), cid));
            }
        }
        for (sname, eff) in &cm.effects {
            let eid = format!("effect:{cname}::{sname}");
            type_to_crates
                .entry(sname.clone())
                .or_default()
                .insert(cname.clone());
            effect_struct_to_nodes
                .entry(sname.clone())
                .or_default()
                .push((cname.clone(), eid.clone()));
            effect_name_to_node.insert(eff.name.clone(), eid.clone());
            atlas
                .call_graph
                .nodes
                .entry(eid.clone())
                .or_insert_with(|| CallNode {
                    id: eid,
                    kind: CallNodeKind::Effect,
                    crate_name: cname.clone(),
                    display: format!("effect \"{}\" ({sname})", eff.name),
                    is_entry_point: true,
                    body_hash: None,
                });
        }
        for (code, _) in &cm.ledger_templates {
            let lid = format!("ledger_template:{cname}::{code}");
            atlas.call_graph.nodes.insert(
                lid.clone(),
                CallNode {
                    id: lid.clone(),
                    kind: CallNodeKind::LedgerTemplate,
                    crate_name: cname.clone(),
                    display: format!("ledger {code}"),
                    is_entry_point: false,
                    body_hash: None,
                },
            );
            ledger_code_to_nodes
                .entry(code.clone())
                .or_default()
                .push((cname.clone(), lid));
        }
    }

    // 2. Register all extracted functions/methods & build method index
    let mut method_index: BTreeMap<(String, String, String), (String, Option<String>)> =
        BTreeMap::new();
    let mut free_fn_index: BTreeMap<(String, String), (String, Option<String>)> = BTreeMap::new();

    for (cname, fact) in &fn_calls {
        if let Some(owner) = &fact.owner_type {
            type_to_crates
                .entry(owner.clone())
                .or_default()
                .insert(cname.clone());
            if !fact.node_id.starts_with("effect:") && !fact.node_id.starts_with("route:") {
                method_index.insert(
                    (cname.clone(), owner.clone(), fact.fn_name.clone()),
                    (fact.node_id.clone(), fact.return_type_ident.clone()),
                );
            }
        } else {
            free_fn_index.insert(
                (cname.clone(), fact.fn_name.clone()),
                (fact.node_id.clone(), fact.return_type_ident.clone()),
            );
        }

        let (kind, display) = classify_fn_node(atlas, cname, fact);
        sourcemap
            .entries
            .entry(fact.node_id.clone())
            .or_insert_with(|| archetype_ir::SourceMapEntry {
                output_line: None,
                file: fact.loc.file.clone(),
                start_line: fact.loc.start_line,
                end_line: fact.loc.end_line,
            });

        atlas.call_graph.nodes.insert(
            fact.node_id.clone(),
            CallNode {
                id: fact.node_id.clone(),
                kind,
                crate_name: cname.clone(),
                display,
                is_entry_point: fact.is_entry_point,
                body_hash: Some(fact.body_hash),
            },
        );
    }

    // Register Trigger entry points -> target Effect edges
    let mut extra_edges: Vec<CallEdge> = Vec::new();
    for (cname, cm) in &atlas.crates {
        for (tname, tr) in &cm.triggers {
            let tid = format!("trigger:{cname}::{tname}");
            atlas.call_graph.nodes.insert(
                tid.clone(),
                CallNode {
                    id: tid.clone(),
                    kind: CallNodeKind::Trigger,
                    crate_name: cname.clone(),
                    display: format!("trigger \"{}\" ({tname})", tr.subscriber),
                    is_entry_point: true,
                    body_hash: None,
                },
            );
            if let Some(target_name) = &tr.target_effect
                && let Some(target_eid) = effect_name_to_node.get(target_name)
            {
                extra_edges.push(CallEdge {
                    from: tid,
                    to: target_eid.clone(),
                    kind: CallEdgeKind::TriggersEffect,
                });
            }
        }
        // Link Effect -> spawned effects recorded by effects hook
        for (sname, eff) in &cm.effects {
            let eid = format!("effect:{cname}::{sname}");
            for sp in &eff.spawned_effects {
                if let Some(target_eid) = effect_name_to_node.get(sp) {
                    extra_edges.push(CallEdge {
                        from: eid.clone(),
                        to: target_eid.clone(),
                        kind: CallEdgeKind::SpawnsEffect,
                    });
                } else if let Some(target_eid) =
                    pick_by_crate(&effect_struct_to_nodes, sp, cname, &crate_deps)
                {
                    extra_edges.push(CallEdge {
                        from: eid.clone(),
                        to: target_eid,
                        kind: CallEdgeKind::SpawnsEffect,
                    });
                }
            }
            // If Args is SweepChunk<SomeSweep>, link to Sweep::shards & page
            if let Some(inner) = eff
                .args_type
                .strip_prefix("SweepChunk<")
                .and_then(|s| s.strip_suffix('>'))
            {
                let sweep_ty = inner.split('<').next().unwrap_or(inner).trim();
                for m in ["shards", "page"] {
                    if let Some((sid, _)) =
                        method_index.get(&(cname.clone(), sweep_ty.to_string(), m.to_string()))
                    {
                        extra_edges.push(CallEdge {
                            from: eid.clone(),
                            to: sid.clone(),
                            kind: CallEdgeKind::Calls,
                        });
                    }
                }
            }
        }
    }

    // 3. Resolve all call sites for each FnCallFact
    let ctx = ResolveCtx {
        crate_deps: &crate_deps,
        struct_fields: &struct_fields,
        deref_targets: &deref_targets,
        alias_targets: &alias_targets,
        type_to_crates: &type_to_crates,
        repo_to_entity: &repo_to_entity,
        config_struct_to_nodes: &config_struct_to_nodes,
        effect_struct_to_nodes: &effect_struct_to_nodes,
        ledger_code_to_nodes: &ledger_code_to_nodes,
        method_index: &method_index,
        free_fn_index: &free_fn_index,
    };

    let mut edges: BTreeSet<CallEdge> = extra_edges.into_iter().collect();

    for (cname, fact) in &fn_calls {
        // Build local variable type map (params + direct hints + 3 passes of expr bindings)
        let mut locals: BTreeMap<String, (String, String)> = BTreeMap::new();
        for (p, ty) in &fact.param_types {
            if let Some(resolved) = ctx.resolve_type(cname, ty, &fact.imports) {
                locals.insert(p.clone(), resolved);
            }
        }
        for (v, ty) in &fact.local_type_hints {
            if let Some(resolved) = ctx.resolve_type(cname, ty, &fact.imports) {
                locals.insert(v.clone(), resolved);
            }
        }

        for _ in 0..3 {
            for (var, chain) in &fact.local_expr_bindings {
                if locals.contains_key(var) {
                    continue;
                }
                if let Some(res_ty) = ctx.eval_chain_type(
                    cname,
                    fact.owner_type.as_deref(),
                    &fact.imports,
                    &locals,
                    chain,
                    None,
                ) {
                    locals.insert(var.clone(), res_ty);
                }
            }
        }

        for call in &fact.calls {
            match call {
                RawCall::Chain(chain) => {
                    let mut emitted = Vec::new();
                    let _ = ctx.eval_chain_type(
                        cname,
                        fact.owner_type.as_deref(),
                        &fact.imports,
                        &locals,
                        chain,
                        Some(&mut emitted),
                    );
                    for (to, kind) in emitted {
                        if to != fact.node_id {
                            edges.insert(CallEdge {
                                from: fact.node_id.clone(),
                                to,
                                kind,
                            });
                        }
                    }
                }
                RawCall::AssocCall {
                    type_name,
                    method,
                    turbofish,
                } => {
                    if let Some((tc, real_ty)) = ctx.resolve_type(cname, type_name, &fact.imports) {
                        if let Some((target_id, _)) = ctx.lookup_method(&tc, &real_ty, method)
                            && target_id != fact.node_id
                        {
                            edges.insert(CallEdge {
                                from: fact.node_id.clone(),
                                to: target_id,
                                kind: CallEdgeKind::Calls,
                            });
                        }
                        if method == "new"
                            && let Some(eid) = pick_by_crate(
                                ctx.effect_struct_to_nodes,
                                &real_ty,
                                cname,
                                ctx.crate_deps,
                            )
                            && eid != fact.node_id
                        {
                            edges.insert(CallEdge {
                                from: fact.node_id.clone(),
                                to: eid,
                                kind: CallEdgeKind::SpawnsEffect,
                            });
                        }
                    }
                    if let Some(cid) =
                        pick_by_crate(ctx.config_struct_to_nodes, type_name, cname, ctx.crate_deps)
                    {
                        edges.insert(CallEdge {
                            from: fact.node_id.clone(),
                            to: cid,
                            kind: CallEdgeKind::ConfigRead,
                        });
                    }
                    for tf in turbofish {
                        if let Some(cid) =
                            pick_by_crate(ctx.config_struct_to_nodes, tf, cname, ctx.crate_deps)
                        {
                            edges.insert(CallEdge {
                                from: fact.node_id.clone(),
                                to: cid,
                                kind: CallEdgeKind::ConfigRead,
                            });
                        }
                    }
                }
                RawCall::FreeCall { func, turbofish } => {
                    if let Some((target_id, _)) =
                        ctx.free_fn_index.get(&(cname.clone(), func.clone()))
                        && target_id != &fact.node_id
                    {
                        edges.insert(CallEdge {
                            from: fact.node_id.clone(),
                            to: target_id.clone(),
                            kind: CallEdgeKind::Calls,
                        });
                    }
                    for tf in turbofish {
                        if let Some(cid) =
                            pick_by_crate(ctx.config_struct_to_nodes, tf, cname, ctx.crate_deps)
                        {
                            edges.insert(CallEdge {
                                from: fact.node_id.clone(),
                                to: cid,
                                kind: CallEdgeKind::ConfigRead,
                            });
                        }
                    }
                }
                RawCall::EffectSpawn { effect_type } => {
                    if let Some(eid) = pick_by_crate(
                        ctx.effect_struct_to_nodes,
                        effect_type,
                        cname,
                        ctx.crate_deps,
                    ) && eid != fact.node_id
                    {
                        edges.insert(CallEdge {
                            from: fact.node_id.clone(),
                            to: eid,
                            kind: CallEdgeKind::SpawnsEffect,
                        });
                    }
                }
                RawCall::ConstIdent(ident) => {
                    if let Some(lid) =
                        pick_by_crate(ctx.ledger_code_to_nodes, ident, cname, ctx.crate_deps)
                    {
                        edges.insert(CallEdge {
                            from: fact.node_id.clone(),
                            to: lid,
                            kind: CallEdgeKind::LedgerPost,
                        });
                    }
                }
            }
        }
    }

    // 4. Bridge OBIX publisher -> trigger causal edges into call_graph when both endpoints exist
    let mut event_emitters: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (cname, cm) in &atlas.crates {
        for (ename, ent) in &cm.entities {
            let Some(ev_enum) = &ent.event_enum else {
                continue;
            };
            for (mname, m) in ent
                .commands
                .iter()
                .chain(ent.factories.iter())
                .chain(ent.guards.iter())
            {
                let fn_id = format!("fn:{cname}::{ename}::{mname}");
                for ev in &m.emitted_events {
                    event_emitters
                        .entry(format!("{ev_enum}::{}", ev.variant))
                        .or_default()
                        .push(fn_id.clone());
                }
            }
        }
    }
    let mut pub_to_triggers: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (cname, cm) in &atlas.crates {
        for (tname, tr) in &cm.triggers {
            let tid = format!("trigger:{cname}::{tname}");
            for m in &tr.matched_events {
                let key = match &m.event_enum {
                    Some(e) => format!("{e}::{}", m.variant),
                    None => m.variant.clone(),
                };
                pub_to_triggers.entry(key).or_default().push(tid.clone());
            }
        }
    }
    for cm in atlas.crates.values() {
        for pub_m in cm.publishers.values() {
            for proj in &pub_m.mappings {
                let Some(emitters) = event_emitters.get(&proj.source_event) else {
                    continue;
                };
                let target_short = proj
                    .target_event
                    .split("::")
                    .last()
                    .unwrap_or(&proj.target_event);
                for (tkey, tids) in &pub_to_triggers {
                    if tkey == &proj.target_event || tkey.ends_with(&format!("::{target_short}")) {
                        for em in emitters {
                            for tid in tids {
                                if atlas.call_graph.nodes.contains_key(em)
                                    && atlas.call_graph.nodes.contains_key(tid)
                                {
                                    edges.insert(CallEdge {
                                        from: em.clone(),
                                        to: tid.clone(),
                                        kind: CallEdgeKind::TriggersEffect,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    atlas.call_graph.edges = edges.into_iter().collect();
}

fn classify_fn_node(atlas: &DomainAtlas, cname: &str, fact: &FnCallFact) -> (CallNodeKind, String) {
    if fact.node_id.starts_with("route:") {
        let parts: Vec<&str> = fact.node_id.split("::").collect();
        let kind = parts.get(1).copied().unwrap_or("op");
        return (CallNodeKind::Route, format!("{kind} {}", fact.fn_name));
    }
    if fact.node_id.starts_with("effect:") {
        let sname = fact.owner_type.as_deref().unwrap_or(&fact.fn_name);
        let eff_name = atlas
            .crates
            .get(cname)
            .and_then(|c| c.effects.get(sname))
            .map(|e| e.name.as_str())
            .unwrap_or(sname);
        return (
            CallNodeKind::Effect,
            format!("effect \"{eff_name}\" ({sname})"),
        );
    }
    if let Some(owner) = &fact.owner_type {
        let disp = format!("{owner}::{}", fact.fn_name);
        if let Some(cm) = atlas.crates.get(cname) {
            if cm.entities.contains_key(owner) {
                return (CallNodeKind::EntityFn, disp);
            }
            if cm.services.contains_key(owner) {
                return (CallNodeKind::ServiceFn, disp);
            }
            if cm.surfaces.contains_key(owner) {
                return (CallNodeKind::SurfaceFn, disp);
            }
        }
        return (CallNodeKind::HelperFn, disp);
    }
    (CallNodeKind::HelperFn, fact.fn_name.clone())
}

struct ResolveCtx<'a> {
    crate_deps: &'a BTreeMap<String, BTreeSet<String>>,
    struct_fields: &'a BTreeMap<(String, String), BTreeMap<String, String>>,
    deref_targets: &'a BTreeMap<(String, String), String>,
    alias_targets: &'a BTreeMap<(String, String), String>,
    type_to_crates: &'a BTreeMap<String, BTreeSet<String>>,
    repo_to_entity: &'a BTreeMap<(String, String), String>,
    config_struct_to_nodes: &'a BTreeMap<String, Vec<(String, String)>>,
    effect_struct_to_nodes: &'a BTreeMap<String, Vec<(String, String)>>,
    ledger_code_to_nodes: &'a BTreeMap<String, Vec<(String, String)>>,
    method_index: &'a BTreeMap<(String, String, String), (String, Option<String>)>,
    free_fn_index: &'a BTreeMap<(String, String), (String, Option<String>)>,
}

impl ResolveCtx<'_> {
    fn resolve_type(
        &self,
        caller_crate: &str,
        type_name: &str,
        imports: &BTreeMap<String, (String, String)>,
    ) -> Option<(String, String)> {
        // 0. Resolve crate-local type alias (e.g. `lana-app`: `pub type Fx = core_fx::CoreFx<...>`)
        let mut effective_name = self
            .alias_targets
            .get(&(caller_crate.to_string(), type_name.to_string()))
            .map(String::as_str)
            .unwrap_or(type_name);

        // 0b. Explicit crate-qualified type path (e.g. `core_credit::CurrencyPolicyService` -> `core-credit::CurrencyPolicyService`)
        if let Some((q_crate, q_ty)) = effective_name.split_once("::") {
            let unaliased = self
                .alias_targets
                .get(&(q_crate.to_string(), q_ty.to_string()))
                .map(String::as_str)
                .unwrap_or(q_ty);
            if let Some(cands) = self.type_to_crates.get(unaliased) {
                if cands.contains(q_crate) {
                    return Some((q_crate.to_string(), unaliased.to_string()));
                }
                if let Some(q_deps) = self.crate_deps.get(q_crate) {
                    let matched: Vec<&String> =
                        cands.iter().filter(|c| q_deps.contains(*c)).collect();
                    if matched.len() == 1 {
                        return Some((matched[0].clone(), unaliased.to_string()));
                    }
                }
            }
            // Fall through linearly using unqualified name (e.g. local module prefix `currency_policy::Foo`)
            effective_name = unaliased;
        }

        // 1. Explicit import in this file (handles `use core_accounting::...::CurrencyPolicyService as AccountingCurrencyPolicyService;`)
        if let Some((imp_crate, orig_name)) = imports.get(effective_name) {
            let unaliased = self
                .alias_targets
                .get(&(imp_crate.clone(), orig_name.clone()))
                .map(String::as_str)
                .unwrap_or(orig_name.as_str());
            if let Some(cands) = self.type_to_crates.get(unaliased) {
                if cands.contains(imp_crate) {
                    return Some((imp_crate.clone(), unaliased.to_string()));
                }
                if let Some(imp_deps) = self.crate_deps.get(imp_crate) {
                    let matched: Vec<&String> =
                        cands.iter().filter(|c| imp_deps.contains(*c)).collect();
                    if matched.len() == 1 {
                        return Some((matched[0].clone(), unaliased.to_string()));
                    }
                }
            }
        }

        // 2. Same crate
        if let Some(cands) = self.type_to_crates.get(effective_name) {
            if cands.contains(caller_crate) {
                return Some((caller_crate.to_string(), effective_name.to_string()));
            }
            // 3. Direct Cargo.toml dependency
            if let Some(deps) = self.crate_deps.get(caller_crate) {
                let matched: Vec<&String> = cands.iter().filter(|c| deps.contains(*c)).collect();
                if matched.len() == 1 {
                    return Some((matched[0].clone(), effective_name.to_string()));
                }
            }
            // 4. Unique type in workspace
            if cands.len() == 1 {
                return Some((cands.iter().next()?.clone(), effective_name.to_string()));
            }
        }
        None
    }

    fn lookup_field(&self, crate_name: &str, ty: &str, field: &str) -> Option<String> {
        if let Some(fields) = self
            .struct_fields
            .get(&(crate_name.to_string(), ty.to_string()))
            && let Some(ft) = fields.get(field)
        {
            return Some(ft.clone());
        }
        if let Some(dt) = self
            .deref_targets
            .get(&(crate_name.to_string(), ty.to_string()))
            && let Some(fields) = self
                .struct_fields
                .get(&(crate_name.to_string(), dt.clone()))
            && let Some(ft) = fields.get(field)
        {
            return Some(ft.clone());
        }
        None
    }

    fn lookup_method(
        &self,
        crate_name: &str,
        ty: &str,
        method: &str,
    ) -> Option<(String, Option<String>)> {
        if let Some(hit) =
            self.method_index
                .get(&(crate_name.to_string(), ty.to_string(), method.to_string()))
        {
            return Some(hit.clone());
        }
        if let Some(dt) = self
            .deref_targets
            .get(&(crate_name.to_string(), ty.to_string()))
            && let Some(hit) =
                self.method_index
                    .get(&(crate_name.to_string(), dt.clone(), method.to_string()))
        {
            return Some(hit.clone());
        }
        None
    }

    fn eval_chain_type(
        &self,
        caller_crate: &str,
        owner_type: Option<&str>,
        imports: &BTreeMap<String, (String, String)>,
        locals: &BTreeMap<String, (String, String)>,
        chain: &RawChain,
        mut emit: Option<&mut Vec<(String, CallEdgeKind)>>,
    ) -> Option<(String, String)> {
        let (mut cur_crate, mut cur_ty) = match &chain.base {
            ReceiverBase::SelfRef => (caller_crate.to_string(), owner_type?.to_string()),
            ReceiverBase::Var(v) => locals.get(v)?.clone(),
        };

        for step in &chain.steps {
            match step {
                ChainStep::Field(f) => {
                    let next_ty = self.lookup_field(&cur_crate, &cur_ty, f)?;
                    if next_ty == "InternalDomainConfigs" || next_ty == "ExposedDomainConfigs" {
                        cur_ty = next_ty;
                        continue;
                    }
                    let (next_crate, real_ty) = self
                        .resolve_type(&cur_crate, &next_ty, imports)
                        .or_else(|| self.resolve_type(caller_crate, &next_ty, imports))
                        .unwrap_or_else(|| (cur_crate.clone(), next_ty));
                    cur_crate = next_crate;
                    cur_ty = real_ty;
                }
                ChainStep::Method { name, turbofish } => {
                    // DomainConfig get/update/set/delete
                    if cur_ty == "InternalDomainConfigs" || cur_ty == "ExposedDomainConfigs" {
                        let kind = if matches!(
                            name.as_str(),
                            "update" | "set" | "upsert" | "delete" | "remove" | "insert"
                        ) {
                            CallEdgeKind::ConfigWrite
                        } else {
                            CallEdgeKind::ConfigRead
                        };
                        for tf in turbofish {
                            if let Some(cid) = pick_by_crate(
                                self.config_struct_to_nodes,
                                tf,
                                caller_crate,
                                self.crate_deps,
                            ) {
                                if let Some(out) = emit.as_deref_mut() {
                                    out.push((cid, kind));
                                }
                                let (next_crate, real_ty) = self
                                    .resolve_type(caller_crate, tf, imports)
                                    .unwrap_or_else(|| (caller_crate.to_string(), tf.clone()));
                                cur_crate = next_crate;
                                cur_ty = real_ty;
                                break;
                            }
                        }
                        continue;
                    }

                    // EsRepo lookup -> returns its Entity type!
                    if let Some(ent_name) = self
                        .repo_to_entity
                        .get(&(cur_crate.clone(), cur_ty.clone()))
                    {
                        cur_ty = ent_name.clone();
                        continue;
                    }

                    // Effect handle field (e.g. self.set_config.execute(...), self.update_collateralization.spawn_all_in_op(...))
                    if matches!(
                        name.as_str(),
                        "enqueue"
                            | "enqueue_batch"
                            | "call"
                            | "execute"
                            | "run"
                            | "dispatch"
                            | "spawn"
                            | "spawn_in_op"
                            | "spawn_all_in_op"
                            | "start"
                            | "schedule"
                    ) && let Some(eid) = pick_by_crate(
                        self.effect_struct_to_nodes,
                        &cur_ty,
                        caller_crate,
                        self.crate_deps,
                    ) {
                        if let Some(out) = emit.as_deref_mut() {
                            out.push((eid, CallEdgeKind::SpawnsEffect));
                        }
                        return None;
                    }

                    // Normal method call on (cur_crate, cur_ty)
                    if let Some((target_id, ret_ty)) = self.lookup_method(&cur_crate, &cur_ty, name)
                    {
                        if let Some(out) = emit.as_deref_mut() {
                            out.push((target_id, CallEdgeKind::Calls));
                        }
                        if let Some(rt) = ret_ty {
                            let (next_crate, real_ty) = self
                                .resolve_type(&cur_crate, &rt, imports)
                                .or_else(|| self.resolve_type(caller_crate, &rt, imports))
                                .unwrap_or_else(|| (cur_crate.clone(), rt));
                            cur_crate = next_crate;
                            cur_ty = real_ty;
                        } else {
                            return None;
                        }
                    } else if matches!(
                        name.as_str(),
                        "clone"
                            | "as_ref"
                            | "as_mut"
                            | "unwrap"
                            | "expect"
                            | "ok"
                            | "ok_or"
                            | "ok_or_else"
                            | "into_inner"
                            | "iter"
                            | "iter_mut"
                            | "into_iter"
                            | "collect"
                            | "copied"
                            | "cloned"
                            | "values"
                            | "values_mut"
                            | "last"
                            | "first"
                            | "get"
                            | "get_mut"
                            | "get_persisted"
                            | "get_persisted_mut"
                            | "find_persisted"
                            | "find_persisted_mut"
                            | "iter_persisted"
                            | "iter_persisted_mut"
                            | "entities"
                            | "entities_mut"
                            | "remove"
                            | "maybe_value"
                            | "value"
                    ) {
                        // Transparent wrapper/collection/iterator method — keep current type!
                        continue;
                    } else {
                        return None;
                    }
                }
            }
        }

        Some((cur_crate, cur_ty))
    }
}

fn pick_by_crate(
    table: &BTreeMap<String, Vec<(String, String)>>,
    key: &str,
    caller_crate: &str,
    crate_deps: &BTreeMap<String, BTreeSet<String>>,
) -> Option<String> {
    let (explicit_crate, bare_key) = match key.split_once("::") {
        Some((c, k)) => (Some(c), k),
        None => (None, key),
    };
    let entries = table.get(bare_key)?;
    if let Some(ec) = explicit_crate {
        if let Some((_, id)) = entries.iter().find(|(c, _)| c == ec) {
            return Some(id.clone());
        }
        if let Some(deps) = crate_deps.get(ec) {
            let matched: Vec<&String> = entries
                .iter()
                .filter(|(c, _)| deps.contains(c))
                .map(|(_, id)| id)
                .collect();
            if matched.len() == 1 {
                return Some(matched[0].clone());
            }
        }
    }
    if let Some((_, id)) = entries.iter().find(|(c, _)| c == caller_crate) {
        return Some(id.clone());
    }
    if let Some(deps) = crate_deps.get(caller_crate) {
        let matched: Vec<&String> = entries
            .iter()
            .filter(|(c, _)| deps.contains(c))
            .map(|(_, id)| id)
            .collect();
        if matched.len() == 1 {
            return Some(matched[0].clone());
        }
    }
    if entries.len() == 1 {
        return Some(entries[0].1.clone());
    }
    None
}
