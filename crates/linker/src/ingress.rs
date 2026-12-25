use std::collections::{BTreeMap, BTreeSet};

use archetype_hooks::callers::{
    ChainStep, FnCallFact, RawCall, RawChain, ReceiverBase, StructTypeFact,
};
use archetype_hooks::ingress::EntrypointFact;
use archetype_ir::{
    DomainAtlas, EntityCaller, EntrypointKind, EntrypointModel, ServiceCallStep, ServiceStepKind,
    SourceMap,
};

#[allow(clippy::too_many_arguments)]
pub fn attach_entrypoints(
    atlas: &mut DomainAtlas,
    sourcemap: &mut SourceMap,
    crate_deps: &BTreeMap<String, BTreeSet<String>>,
    repo_to_entity: &BTreeMap<(String, String), String>,
    struct_types: &[(String, StructTypeFact)],
    type_aliases: &[(String, String, String)],
    fn_calls: &[(String, FnCallFact)],
    handle_field_to_effect: &BTreeMap<(String, String, String), (String, String)>,
    entrypoints: Vec<(String, EntrypointFact)>,
) {
    if entrypoints.is_empty() {
        return;
    }

    // 1. Build type/deref/field/method_ret resolution tables
    let mut struct_fields: BTreeMap<(String, String), BTreeMap<String, String>> = BTreeMap::new();
    let mut deref_targets: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut alias_targets: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut type_to_crates: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for (cname, alias, target) in type_aliases {
        if alias != target {
            alias_targets.insert((cname.clone(), alias.clone()), target.clone());
        }
    }
    for (cname, st) in struct_types {
        type_to_crates
            .entry(st.struct_name.clone())
            .or_default()
            .insert(cname.clone());
        if let Some(dt) = &st.deref_target {
            deref_targets.insert((cname.clone(), st.struct_name.clone()), dt.clone());
        }
        struct_fields
            .entry((cname.clone(), st.struct_name.clone()))
            .or_default()
            .extend(st.fields.clone());
    }

    // Modeled entities, services, and effects
    let mut entity_set: BTreeSet<(String, String)> = BTreeSet::new();
    let mut service_set: BTreeSet<(String, String)> = BTreeSet::new();
    let mut service_public_methods: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut effect_set: BTreeSet<(String, String)> = BTreeSet::new();

    for (cname, cm) in &atlas.crates {
        for ename in cm.entities.keys() {
            entity_set.insert((cname.clone(), ename.clone()));
            type_to_crates
                .entry(ename.clone())
                .or_default()
                .insert(cname.clone());
        }
        for (sname, svc) in &cm.services {
            service_set.insert((cname.clone(), sname.clone()));
            type_to_crates
                .entry(sname.clone())
                .or_default()
                .insert(cname.clone());
            let mset = service_public_methods
                .entry((cname.clone(), sname.clone()))
                .or_default();
            for m in svc.operations.keys().chain(svc.queries.keys()) {
                mset.insert(m.clone());
            }
        }
        for ename in cm.effects.keys() {
            effect_set.insert((cname.clone(), ename.clone()));
            type_to_crates
                .entry(ename.clone())
                .or_default()
                .insert(cname.clone());
        }
    }

    // Index method return types & facade FnCallFacts
    let mut method_ret: BTreeMap<(String, String, String), String> = BTreeMap::new();
    let mut free_fn_ret: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut facade_fn_facts: BTreeMap<(String, String, String), &FnCallFact> = BTreeMap::new();
    let mut ep_fn_by_file: BTreeMap<(String, String, Option<String>, String), &FnCallFact> =
        BTreeMap::new();

    for (cname, fact) in fn_calls {
        if let Some(owner) = &fact.owner_type {
            type_to_crates
                .entry(owner.clone())
                .or_default()
                .insert(cname.clone());
            if let Some(ret) = &fact.return_type_ident {
                method_ret
                    .entry((cname.clone(), owner.clone(), fact.fn_name.clone()))
                    .or_insert_with(|| ret.clone());
            }
            if !entity_set.contains(&(cname.clone(), owner.clone()))
                && !service_set.contains(&(cname.clone(), owner.clone()))
                && !effect_set.contains(&(cname.clone(), owner.clone()))
            {
                facade_fn_facts
                    .entry((cname.clone(), owner.clone(), fact.fn_name.clone()))
                    .or_insert(fact);
            }
        } else if let Some(ret) = &fact.return_type_ident {
            free_fn_ret
                .entry((cname.clone(), fact.fn_name.clone()))
                .or_insert_with(|| ret.clone());
        }
        ep_fn_by_file.insert(
            (
                cname.clone(),
                fact.file.clone(),
                fact.owner_type.clone(),
                fact.fn_name.clone(),
            ),
            fact,
        );
    }

    let rctx = IngressResolveCtx {
        crate_deps,
        struct_fields: &struct_fields,
        deref_targets: &deref_targets,
        alias_targets: &alias_targets,
        type_to_crates: &type_to_crates,
        repo_to_entity,
        service_set: &service_set,
        service_public_methods: &service_public_methods,
        effect_set: &effect_set,
        handle_field_to_effect,
        method_ret: &method_ret,
        free_fn_ret: &free_fn_ret,
        facade_fn_facts: &facade_fn_facts,
    };

    // Track back-edges to attach onto EffectModel.called_by and ServiceMethodModel.called_by
    let mut effect_ep_callers: BTreeMap<(String, String), BTreeSet<EntityCaller>> = BTreeMap::new();
    let mut service_ep_callers: BTreeMap<(String, String, String), BTreeSet<EntityCaller>> =
        BTreeMap::new();

    for (ep_crate, ep) in entrypoints {
        let Some(cm) = atlas.crates.get_mut(&ep_crate) else {
            continue;
        };

        let mut steps: Vec<ServiceCallStep> = Vec::new();
        if let Some(fact) = ep_fn_by_file.get(&(
            ep_crate.clone(),
            ep.file.clone(),
            ep.owner_type.clone(),
            ep.handler_fn.clone(),
        )) {
            let mut visited = BTreeSet::new();
            rctx.extract_steps(&ep_crate, fact, 0, &mut visited, &mut steps);
        }

        // For HTTP routes, skip pure health/static/infra routes with no resolved domain steps
        if ep.kind == EntrypointKind::HttpRoute && steps.is_empty() {
            continue;
        }

        // Back-link every target Effect and ServiceMethod
        for st in &steps {
            let tc = st
                .target_crate
                .as_deref()
                .unwrap_or(ep_crate.as_str())
                .to_string();
            match st.kind {
                ServiceStepKind::SubEffectCall | ServiceStepKind::JobSpawn => {
                    if effect_set.contains(&(tc.clone(), st.target.clone())) {
                        effect_ep_callers
                            .entry((tc, st.target.clone()))
                            .or_default()
                            .insert(EntityCaller {
                                caller_crate: ep_crate.clone(),
                                caller_kind: ep.kind.as_str().to_string(),
                                caller_name: ep.name.clone(),
                                method: st.method.clone(),
                            });
                    }
                }
                ServiceStepKind::ServiceCall => {
                    if service_set.contains(&(tc.clone(), st.target.clone())) {
                        service_ep_callers
                            .entry((tc, st.target.clone(), st.method.clone()))
                            .or_default()
                            .insert(EntityCaller {
                                caller_crate: ep_crate.clone(),
                                caller_kind: ep.kind.as_str().to_string(),
                                caller_name: ep.name.clone(),
                                method: st.method.clone(),
                            });
                    }
                }
                _ => {}
            }
        }

        sourcemap.record(format!("entrypoint:{ep_crate}::{}", ep.name), ep.loc);
        cm.entrypoints.insert(
            ep.name.clone(),
            EntrypointModel {
                name: ep.name,
                kind: ep.kind,
                params: ep.params,
                return_type: ep.return_type,
                steps,
                events: ep.events,
            },
        );
    }

    // Attach entrypoint callers onto EffectModel.called_by and ServiceMethodModel.called_by
    for ((ec, en), callers) in effect_ep_callers {
        if let Some(eff) = atlas
            .crates
            .get_mut(&ec)
            .and_then(|c| c.effects.get_mut(&en))
        {
            for c in callers {
                if !eff.called_by.contains(&c) {
                    eff.called_by.push(c);
                }
            }
            eff.called_by.sort();
        }
    }
    for ((sc, sn, sm), callers) in service_ep_callers {
        if let Some(svc) = atlas
            .crates
            .get_mut(&sc)
            .and_then(|c| c.services.get_mut(&sn))
        {
            if let Some(m) = svc
                .operations
                .get_mut(&sm)
                .or_else(|| svc.queries.get_mut(&sm))
            {
                for c in callers {
                    if !m.called_by.contains(&c) {
                        m.called_by.push(c);
                    }
                }
                m.called_by.sort();
            }
        }
    }
}

struct IngressResolveCtx<'a> {
    crate_deps: &'a BTreeMap<String, BTreeSet<String>>,
    struct_fields: &'a BTreeMap<(String, String), BTreeMap<String, String>>,
    deref_targets: &'a BTreeMap<(String, String), String>,
    alias_targets: &'a BTreeMap<(String, String), String>,
    type_to_crates: &'a BTreeMap<String, BTreeSet<String>>,
    repo_to_entity: &'a BTreeMap<(String, String), String>,
    service_set: &'a BTreeSet<(String, String)>,
    service_public_methods: &'a BTreeMap<(String, String), BTreeSet<String>>,
    effect_set: &'a BTreeSet<(String, String)>,
    handle_field_to_effect: &'a BTreeMap<(String, String, String), (String, String)>,
    method_ret: &'a BTreeMap<(String, String, String), String>,
    free_fn_ret: &'a BTreeMap<(String, String), String>,
    facade_fn_facts: &'a BTreeMap<(String, String, String), &'a FnCallFact>,
}

impl IngressResolveCtx<'_> {
    fn resolve_type(
        &self,
        caller_crate: &str,
        type_name: &str,
        imports: &BTreeMap<String, (String, String)>,
    ) -> Option<(String, String)> {
        let mut effective = self
            .alias_targets
            .get(&(caller_crate.to_string(), type_name.to_string()))
            .map(String::as_str)
            .unwrap_or(type_name);

        // Follow up to 2 hops of module-qualified or crate-qualified aliases (e.g. `pay::Pay` -> `Pay` -> `core-pay::CorePay`)
        for _ in 0..2 {
            if let Some((q_crate, q_ty)) = effective.split_once("::") {
                if let Some(next_alias) = self
                    .alias_targets
                    .get(&(q_crate.to_string(), q_ty.to_string()))
                    .or_else(|| self.alias_targets.get(&(caller_crate.to_string(), q_ty.to_string())))
                {
                    effective = next_alias.as_str();
                    continue;
                }
                if let Some(cands) = self.type_to_crates.get(q_ty) {
                    if cands.contains(q_crate) {
                        return Some((q_crate.to_string(), q_ty.to_string()));
                    }
                    if let Some(q_deps) = self.crate_deps.get(q_crate) {
                        let matched: Vec<&String> =
                            cands.iter().filter(|c| q_deps.contains(*c)).collect();
                        if matched.len() == 1 {
                            return Some((matched[0].clone(), q_ty.to_string()));
                        }
                    }
                }
                effective = q_ty;
            }
            if let Some(next_alias) = self
                .alias_targets
                .get(&(caller_crate.to_string(), effective.to_string()))
            {
                effective = next_alias.as_str();
            } else {
                break;
            }
        }

        if let Some((imp_crate, orig_name)) = imports.get(effective) {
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

        if let Some(cands) = self.type_to_crates.get(effective) {
            if cands.contains(caller_crate) {
                return Some((caller_crate.to_string(), effective.to_string()));
            }
            if let Some(deps) = self.crate_deps.get(caller_crate) {
                let matched: Vec<&String> = cands.iter().filter(|c| deps.contains(*c)).collect();
                if matched.len() == 1 {
                    return Some((matched[0].clone(), effective.to_string()));
                }
            }
            if cands.len() == 1 {
                return Some((cands.iter().next()?.clone(), effective.to_string()));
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

    fn lookup_method_ret(&self, crate_name: &str, ty: &str, method: &str) -> Option<(String, String)> {
        if let Some(ret) = self
            .method_ret
            .get(&(crate_name.to_string(), ty.to_string(), method.to_string()))
        {
            return Some((crate_name.to_string(), ret.clone()));
        }
        if let Some(dt) = self
            .deref_targets
            .get(&(crate_name.to_string(), ty.to_string()))
            && let Some(ret) =
                self.method_ret
                    .get(&(crate_name.to_string(), dt.clone(), method.to_string()))
        {
            return Some((crate_name.to_string(), ret.clone()));
        }
        None
    }

    fn lookup_facade_fn(&self, crate_name: &str, ty: &str, method: &str) -> Option<(String, &FnCallFact)> {
        if let Some(f) = self
            .facade_fn_facts
            .get(&(crate_name.to_string(), ty.to_string(), method.to_string()))
        {
            return Some((crate_name.to_string(), *f));
        }
        if let Some(dt) = self
            .deref_targets
            .get(&(crate_name.to_string(), ty.to_string()))
            && let Some(f) =
                self.facade_fn_facts
                    .get(&(crate_name.to_string(), dt.clone(), method.to_string()))
        {
            return Some((crate_name.to_string(), *f));
        }
        None
    }

    fn infer_locals(&self, cname: &str, fact: &FnCallFact) -> BTreeMap<String, (String, String)> {
        let mut locals: BTreeMap<String, (String, String)> = BTreeMap::new();
        for (p, ty) in &fact.param_types {
            if let Some(resolved) = self.resolve_type(cname, ty, &fact.imports) {
                locals.insert(p.clone(), resolved);
            }
        }
        for (v, ty) in &fact.local_type_hints {
            if let Some(resolved) = self.resolve_type(cname, ty, &fact.imports) {
                locals.insert(v.clone(), resolved);
            }
        }
        for (v, fname) in &fact.local_fn_bindings {
            if !locals.contains_key(v)
                && let Some(ret_ty) = self.free_fn_ret.get(&(cname.to_string(), fname.clone()))
                && let Some(resolved) = self.resolve_type(cname, ret_ty, &fact.imports)
            {
                locals.insert(v.clone(), resolved);
            }
        }
        for _ in 0..3 {
            for (var, chain) in &fact.local_expr_bindings {
                if locals.contains_key(var) {
                    continue;
                }
                if let Some(res_ty) = self.eval_chain_type(
                    cname,
                    fact.owner_type.as_deref(),
                    &fact.imports,
                    &locals,
                    chain,
                ) {
                    locals.insert(var.clone(), res_ty);
                }
            }
        }
        locals
    }

    fn eval_chain_type(
        &self,
        caller_crate: &str,
        owner_type: Option<&str>,
        imports: &BTreeMap<String, (String, String)>,
        locals: &BTreeMap<String, (String, String)>,
        chain: &RawChain,
    ) -> Option<(String, String)> {
        let (mut cur_crate, mut cur_ty) = match &chain.base {
            ReceiverBase::SelfRef => (caller_crate.to_string(), owner_type?.to_string()),
            ReceiverBase::Var(v) => locals.get(v)?.clone(),
        };
        for step in &chain.steps {
            match step {
                ChainStep::Field(f) => {
                    let next_ty = self.lookup_field(&cur_crate, &cur_ty, f)?;
                    let (nc, nt) = self
                        .resolve_type(&cur_crate, &next_ty, imports)
                        .or_else(|| self.resolve_type(caller_crate, &next_ty, imports))
                        .unwrap_or_else(|| (cur_crate.clone(), next_ty));
                    cur_crate = nc;
                    cur_ty = nt;
                }
                ChainStep::Method(name) => {
                    if let Some((rc, ret)) = self.lookup_method_ret(&cur_crate, &cur_ty, name) {
                        let (nc, nt) = self
                            .resolve_type(&rc, &ret, imports)
                            .or_else(|| self.resolve_type(caller_crate, &ret, imports))
                            .unwrap_or_else(|| (rc, ret));
                        cur_crate = nc;
                        cur_ty = nt;
                    } else if matches!(
                        name.as_str(),
                        "clone" | "as_ref" | "deref" | "await" | "unwrap" | "ok"
                    ) {
                        continue;
                    } else {
                        return None;
                    }
                }
            }
        }
        Some((cur_crate, cur_ty))
    }

    fn extract_steps(
        &self,
        cname: &str,
        fact: &FnCallFact,
        depth: usize,
        visited: &mut BTreeSet<(String, String, String)>,
        out: &mut Vec<ServiceCallStep>,
    ) {
        if depth > 4 {
            return;
        }
        let locals = self.infer_locals(cname, fact);

        for call in &fact.calls {
            let RawCall::Chain(chain, _) = call else {
                continue;
            };

            // Direct `self.<handle_field>.execute()` / `.spawn*()` / `.persist_and_queue*()` inside a facade method!
            if matches!(chain.base, ReceiverBase::SelfRef)
                && let Some(owner) = &fact.owner_type
                && let Some(ChainStep::Field(f)) = chain.steps.first()
                && let Some((ec, en)) = self.handle_field_to_effect.get(&(
                    cname.to_string(),
                    owner.clone(),
                    f.clone(),
                ))
                && let Some(m) = chain.steps.iter().find_map(|s| match s {
                    ChainStep::Method(m)
                        if matches!(
                            m.as_str(),
                            "execute"
                                | "call"
                                | "spawn"
                                | "spawn_in_op"
                                | "spawn_all"
                                | "spawn_all_in_op"
                                | "persist_and_queue"
                                | "persist_and_queue_in_op"
                                | "subscribe"
                                | "subscribe_in_op"
                        ) || m.starts_with("spawn_") =>
                    {
                        Some(m.clone())
                    }
                    _ => None,
                })
            {
                let kind = if m == "execute" || m == "call" {
                    ServiceStepKind::SubEffectCall
                } else {
                    ServiceStepKind::JobSpawn
                };
                if self.effect_set.contains(&(ec.clone(), en.clone())) {
                    push_unique(
                        out,
                        ServiceCallStep {
                            kind,
                            target_crate: Some(ec.clone()),
                            target: en.clone(),
                            method: m,
                        },
                    );
                }
                continue;
            }

            let (mut cur_crate, mut cur_ty) = match &chain.base {
                ReceiverBase::SelfRef => match &fact.owner_type {
                    Some(o) => (cname.to_string(), o.clone()),
                    None => continue,
                },
                ReceiverBase::Var(v) => match locals.get(v) {
                    Some(t) => t.clone(),
                    None => continue,
                },
            };

            for (idx, step) in chain.steps.iter().enumerate() {
                let is_last = idx + 1 == chain.steps.len();
                match step {
                    ChainStep::Field(f) => {
                        // Check handle field on dereferenced struct too
                        if let Some((ec, en)) = self
                            .handle_field_to_effect
                            .get(&(cur_crate.clone(), cur_ty.clone(), f.clone()))
                            .or_else(|| {
                                self.deref_targets
                                    .get(&(cur_crate.clone(), cur_ty.clone()))
                                    .and_then(|dt| {
                                        self.handle_field_to_effect.get(&(
                                            cur_crate.clone(),
                                            dt.clone(),
                                            f.clone(),
                                        ))
                                    })
                            })
                        {
                            if let Some(m) = chain.steps[idx + 1..].iter().find_map(|s| match s {
                                ChainStep::Method(m)
                                    if matches!(
                                        m.as_str(),
                                        "execute"
                                            | "call"
                                            | "spawn"
                                            | "spawn_in_op"
                                            | "persist_and_queue"
                                            | "persist_and_queue_in_op"
                                    ) || m.starts_with("spawn_") =>
                                {
                                    Some(m.clone())
                                }
                                _ => None,
                            }) {
                                let kind = if m == "execute" || m == "call" {
                                    ServiceStepKind::SubEffectCall
                                } else {
                                    ServiceStepKind::JobSpawn
                                };
                                push_unique(
                                    out,
                                    ServiceCallStep {
                                        kind,
                                        target_crate: Some(ec.clone()),
                                        target: en.clone(),
                                        method: m,
                                    },
                                );
                                break;
                            }
                        }

                        let Some(next_ty) = self.lookup_field(&cur_crate, &cur_ty, f) else {
                            break;
                        };
                        let (nc, nt) = self
                            .resolve_type(&cur_crate, &next_ty, &fact.imports)
                            .or_else(|| self.resolve_type(cname, &next_ty, &fact.imports))
                            .unwrap_or_else(|| (cur_crate.clone(), next_ty));
                        cur_crate = nc;
                        cur_ty = nt;
                    }
                    ChainStep::Method(name) => {
                        // 1. Modeled Service
                        if self.service_set.contains(&(cur_crate.clone(), cur_ty.clone())) {
                            if self
                                .service_public_methods
                                .get(&(cur_crate.clone(), cur_ty.clone()))
                                .is_some_and(|m| m.contains(name))
                            {
                                push_unique(
                                    out,
                                    ServiceCallStep {
                                        kind: ServiceStepKind::ServiceCall,
                                        target_crate: Some(cur_crate.clone()),
                                        target: cur_ty.clone(),
                                        method: name.clone(),
                                    },
                                );
                                break;
                            }
                        }

                        // 2. Modeled Repo
                        if self
                            .repo_to_entity
                            .contains_key(&(cur_crate.clone(), cur_ty.clone()))
                        {
                            if !matches!(name.as_str(), "new" | "pool") {
                                push_unique(
                                    out,
                                    ServiceCallStep {
                                        kind: ServiceStepKind::RepoOp,
                                        target_crate: Some(cur_crate.clone()),
                                        target: cur_ty.clone(),
                                        method: name.clone(),
                                    },
                                );
                            }
                            break;
                        }

                        // 3. Facade method delegation (e.g. `app.credit().create_facility_proposal_at_product_terms(...)` or `app.handle_payments_webhook(...)`)
                        // If this is the final step in the chain (or its return type is not a known sub-facade), inline the facade method!
                        let ret_resolved = self
                            .lookup_method_ret(&cur_crate, &cur_ty, name)
                            .and_then(|(rc, ret)| {
                                self.resolve_type(&rc, &ret, &fact.imports)
                                    .or_else(|| self.resolve_type(cname, &ret, &fact.imports))
                            });

                        if is_last || ret_resolved.is_none() {
                            if let Some((fc, ffact)) =
                                self.lookup_facade_fn(&cur_crate, &cur_ty, name)
                            {
                                let key = (
                                    fc.clone(),
                                    ffact.owner_type.clone().unwrap_or_default(),
                                    name.clone(),
                                );
                                if visited.insert(key) {
                                    self.extract_steps(&fc, ffact, depth + 1, visited, out);
                                }
                                break;
                            }
                        }

                        // 4. Advance chain through getter (e.g. `app.credit()` -> `CoreCredit`, `app.scoring()` -> `CoreScoring`)
                        if let Some((nc, nt)) = ret_resolved {
                            cur_crate = nc;
                            cur_ty = nt;
                            continue;
                        }
                        if matches!(
                            name.as_str(),
                            "clone" | "as_ref" | "deref" | "await" | "unwrap" | "ok"
                        ) {
                            continue;
                        }
                        break;
                    }
                }
            }
        }
    }
}

fn push_unique(vec: &mut Vec<ServiceCallStep>, item: ServiceCallStep) {
    if !vec.contains(&item) {
        vec.push(item);
    }
}
