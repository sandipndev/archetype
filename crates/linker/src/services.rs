use std::collections::{BTreeMap, BTreeSet};

use archetype_hooks::callers::{
    ChainStep, FnCallFact, RawCall, RawChain, ReceiverBase, StructTypeFact,
};
use archetype_hooks::ingress::ExternalIoMethodFact;
use archetype_hooks::services::{ServiceDefFact, ServiceImplFact, ServiceMethodFact};
use archetype_ir::{
    DomainAtlas, EntityCaller, Layer, ServiceCallStep, ServiceCtxKind, ServiceDepKind,
    ServiceDepModel, ServiceKind, ServiceMethodModel, ServiceModel, ServiceStepKind, SourceMap,
    Visibility,
};

#[allow(clippy::too_many_arguments)]
pub fn attach_services(
    atlas: &mut DomainAtlas,
    sourcemap: &mut SourceMap,
    crate_deps: &BTreeMap<String, BTreeSet<String>>,
    repo_to_entity: &BTreeMap<(String, String), String>,
    struct_types: &[(String, StructTypeFact)],
    type_aliases: &[(String, String, String)],
    fn_calls: &[(String, FnCallFact)],
    external_io_methods: &[(String, ExternalIoMethodFact)],
    service_defs: Vec<(String, ServiceDefFact)>,
    service_impls: Vec<(String, ServiceImplFact)>,
) {
    // 1. Build global type / field / deref / alias / method_ret resolution tables (same model as callers.rs)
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

    // Known entities & their method kinds
    let mut entity_set: BTreeSet<(String, String)> = BTreeSet::new();
    let mut entity_method_kind: BTreeMap<(String, String, String), ServiceStepKind> =
        BTreeMap::new();
    let mut builder_to_entity: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut excluded_types: BTreeSet<(String, String)> = BTreeSet::new();

    for (cname, cm) in &atlas.crates {
        for (ename, ent) in &cm.entities {
            entity_set.insert((cname.clone(), ename.clone()));
            excluded_types.insert((cname.clone(), ename.clone()));
            type_to_crates
                .entry(ename.clone())
                .or_default()
                .insert(cname.clone());
            for m in ent.commands.keys() {
                entity_method_kind.insert(
                    (cname.clone(), ename.clone(), m.clone()),
                    ServiceStepKind::EntityCommand,
                );
            }
            for m in ent.guards.keys() {
                entity_method_kind.insert(
                    (cname.clone(), ename.clone(), m.clone()),
                    ServiceStepKind::EntityGuard,
                );
            }
            for m in ent.factories.keys() {
                entity_method_kind.insert(
                    (cname.clone(), ename.clone(), m.clone()),
                    ServiceStepKind::EntityCreate,
                );
            }
            for m in ent.queries.keys() {
                entity_method_kind.insert(
                    (cname.clone(), ename.clone(), m.clone()),
                    ServiceStepKind::EntityQuery,
                );
            }
            if let Some(cr) = &ent.created_by {
                builder_to_entity.insert((cname.clone(), cr.builder_struct.clone()), ename.clone());
                excluded_types.insert((cname.clone(), cr.builder_struct.clone()));
                type_to_crates
                    .entry(cr.builder_struct.clone())
                    .or_default()
                    .insert(cname.clone());
            } else {
                let default_builder = format!("New{ename}");
                builder_to_entity.insert((cname.clone(), default_builder.clone()), ename.clone());
                type_to_crates
                    .entry(default_builder)
                    .or_default()
                    .insert(cname.clone());
            }
            if let Some(p) = &ent.persistence {
                excluded_types.insert((cname.clone(), p.repo_name.clone()));
            }
        }
        for vname in cm.values.keys() {
            excluded_types.insert((cname.clone(), vname.clone()));
        }
    }
    for (cname, rname) in repo_to_entity.keys() {
        excluded_types.insert((cname.clone(), rname.clone()));
        type_to_crates
            .entry(rname.clone())
            .or_default()
            .insert(cname.clone());
    }

    // Index FnCallFacts for return-type inference & service method step extraction
    let mut method_ret: BTreeMap<(String, String, String), String> = BTreeMap::new();
    let mut free_fn_ret: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut fn_call_by_method: BTreeMap<(String, String, String), &FnCallFact> = BTreeMap::new();
    for (cname, fact) in fn_calls {
        if let Some(owner) = &fact.owner_type {
            type_to_crates
                .entry(owner.clone())
                .or_default()
                .insert(cname.clone());
            if let Some(ret) = &fact.return_type_ident {
                method_ret.insert(
                    (cname.clone(), owner.clone(), fact.fn_name.clone()),
                    ret.clone(),
                );
            }
            if fact.caller_kind == "fn" {
                fn_call_by_method
                    .entry((cname.clone(), owner.clone(), fact.fn_name.clone()))
                    .or_insert(fact);
            }
        } else if let Some(ret) = &fact.return_type_ident {
            free_fn_ret.insert((cname.clone(), fact.fn_name.clone()), ret.clone());
        }
    }

    // 2. Group service defs & impls by (crate, struct_name)
    let mut defs_by_key: BTreeMap<(String, String), ServiceDefFact> = BTreeMap::new();
    for (cname, def) in service_defs {
        let key = (cname, def.name.clone());
        if excluded_types.contains(&key) {
            continue;
        }
        type_to_crates
            .entry(def.name.clone())
            .or_default()
            .insert(key.0.clone());
        defs_by_key.entry(key).or_insert(def);
    }

    let mut impls_by_key: BTreeMap<(String, String), Vec<ServiceImplFact>> = BTreeMap::new();
    for (cname, imp) in service_impls {
        let key = (cname, imp.struct_name.clone());
        impls_by_key.entry(key).or_default().push(imp);
    }

    // 3. Determine qualifying services & their public/pub(crate) vs private methods
    let mut service_set: BTreeSet<(String, String)> = BTreeSet::new();
    let mut service_public_methods: BTreeMap<(String, String), BTreeMap<String, bool>> =
        BTreeMap::new(); // method_name -> is_query
    let mut service_all_methods: BTreeMap<(String, String), Vec<(ServiceMethodFact, Vec<String>)>> =
        BTreeMap::new();

    for (key, def) in &defs_by_key {
        let (cname, sname) = key;
        if !atlas.crates.contains_key(cname) {
            continue;
        }
        let Some(impls) = impls_by_key.get(key) else {
            continue;
        };

        let mut all_methods: Vec<(ServiceMethodFact, Vec<String>)> = Vec::new();
        let mut pub_method_count = 0usize;
        let mut has_ctx_method = false;
        let mut has_authed_ctx_method = false;

        for imp in impls {
            for m in &imp.methods {
                let mut bounds = imp.impl_scope_bounds.clone();
                for b in &m.scope_bounds {
                    if !bounds.contains(b) {
                        bounds.push(b.clone());
                    }
                }
                if m.ctx_kind != ServiceCtxKind::None {
                    has_ctx_method = true;
                }
                if m.vis != Visibility::Private
                    && matches!(m.ctx_kind, ServiceCtxKind::Write | ServiceCtxKind::Query)
                {
                    has_authed_ctx_method = true;
                }
                if m.vis != Visibility::Private {
                    pub_method_count += 1;
                }
                all_methods.push((m.clone(), bounds));
            }
        }

        if pub_method_count == 0 {
            continue;
        }

        let has_domain_dep = def.fields.iter().any(|f| {
            let core = f.core_ty.as_deref().unwrap_or("");
            let bare = core.rsplit("::").next().unwrap_or(core);
            bare.ends_with("Repo")
                || bare.ends_with("Service")
                || bare.ends_with("Ledger")
                || matches!(
                    bare,
                    "JobEffect"
                        | "InboxEffect"
                        | "SweepEffect"
                        | "BatchEffect"
                        | "KeyedSubscriptions"
                )
                || bare.ends_with("Spawner")
        });

        let is_domain_crate = atlas
            .crates
            .get(cname)
            .is_some_and(|cm| cm.layer == Layer::Domain);

        let qualifies = sname.ends_with("Service")
            || (def.in_service_file && (has_domain_dep || has_ctx_method))
            || (is_domain_crate && has_authed_ctx_method);
        if !qualifies {
            continue;
        }

        service_set.insert(key.clone());
        let pub_map = service_public_methods.entry(key.clone()).or_default();
        for (m, _) in &all_methods {
            if m.vis != Visibility::Private {
                pub_map.insert(m.name.clone(), m.is_query);
            }
        }
        service_all_methods.insert(key.clone(), all_methods);
    }

    let mut ext_io_set: BTreeSet<(String, Option<String>, String)> = BTreeSet::new();
    let mut ext_io_crates: BTreeSet<String> = BTreeSet::new();
    for (ec, ef) in external_io_methods {
        ext_io_crates.insert(ec.clone());
        ext_io_set.insert((ec.clone(), ef.owner_type.clone(), ef.fn_name.clone()));
    }

    let rctx = SvcResolveCtx {
        crate_deps,
        struct_fields: &struct_fields,
        deref_targets: &deref_targets,
        alias_targets: &alias_targets,
        type_to_crates: &type_to_crates,
        repo_to_entity,
        entity_set: &entity_set,
        entity_method_kind: &entity_method_kind,
        builder_to_entity: &builder_to_entity,
        service_set: &service_set,
        service_public_methods: &service_public_methods,
        ext_io_set: &ext_io_set,
        ext_io_crates: &ext_io_crates,
        method_ret: &method_ret,
        free_fn_ret: &free_fn_ret,
        fn_call_by_method: &fn_call_by_method,
    };

    // 4. Construct ServiceModels with resolved dependencies & ordered steps
    let mut built_services: BTreeMap<(String, String), ServiceModel> = BTreeMap::new();

    for key in &service_set {
        let (cname, sname) = key;
        let def = &defs_by_key[key];
        let all_methods = &service_all_methods[key];

        // Gather imports from any method of this service for resolving dep crates
        let svc_imports: BTreeMap<String, (String, String)> = all_methods
            .iter()
            .find_map(|(m, _)| {
                fn_call_by_method
                    .get(&(cname.clone(), sname.clone(), m.name.clone()))
                    .map(|f| f.imports.clone())
            })
            .unwrap_or_default();

        let mut dependencies = Vec::new();
        let mut repo_count = 0usize;
        let mut orchestrator_dep_count = 0usize;

        for field in &def.fields {
            let core_raw = field.core_ty.as_deref().unwrap_or(field.ty.as_str());
            let resolved = rctx.resolve_type(cname, core_raw, &svc_imports);
            let bare = resolved
                .as_ref()
                .map(|(_, t)| t.as_str())
                .unwrap_or_else(|| core_raw.rsplit("::").next().unwrap_or(core_raw));
            let dep_crate = resolved
                .as_ref()
                .map(|(c, _)| c.clone())
                .filter(|c| c != cname);

            let (kind, target_entity) = if let Some((rc, rt)) = &resolved
                && let Some(ename) = repo_to_entity.get(&(rc.clone(), rt.clone()))
            {
                repo_count += 1;
                (ServiceDepKind::Repo, Some(ename.clone()))
            } else if bare.ends_with("Repo") {
                repo_count += 1;
                (ServiceDepKind::Repo, None)
            } else if let Some((sc, st)) = &resolved
                && service_set.contains(&(sc.clone(), st.clone()))
            {
                orchestrator_dep_count += 1;
                (ServiceDepKind::Service, None)
            } else if bare.ends_with("Service") {
                orchestrator_dep_count += 1;
                (ServiceDepKind::Service, None)
            } else if bare.ends_with("Ledger") || bare == "CalaLedger" {
                orchestrator_dep_count += 1;
                (ServiceDepKind::Ledger, None)
            } else if matches!(
                bare,
                "JobEffect" | "InboxEffect" | "SweepEffect" | "BatchEffect" | "KeyedSubscriptions"
            ) || field.ty.starts_with("JobEffect<")
                || field.ty.starts_with("InboxEffect<")
                || field.ty.starts_with("SweepEffect<")
                || field.ty.starts_with("BatchEffect<")
                || bare.ends_with("Spawner")
            {
                orchestrator_dep_count += 1;
                (ServiceDepKind::JobSpawner, None)
            } else {
                (ServiceDepKind::Other, None)
            };

            dependencies.push(ServiceDepModel {
                field: field.name.clone(),
                ty: field.ty.clone(),
                kind,
                target_crate: dep_crate,
                target_entity,
            });
        }

        let kind = if repo_count <= 1 && orchestrator_dep_count == 0 {
            ServiceKind::Aggregate
        } else {
            ServiceKind::Orchestrator
        };

        sourcemap.record(format!("service:{cname}::{sname}"), def.loc.clone());

        let mut operations = BTreeMap::new();
        let mut queries = BTreeMap::new();

        for (m, scope_bounds) in all_methods {
            if m.vis == Visibility::Private {
                continue;
            }
            let mut visited = BTreeSet::new();
            visited.insert(m.name.clone());
            let mut steps = rctx.extract_steps_for_method(cname, sname, &m.name, 0, &mut visited);

            for eff in &m.sub_effects {
                let st = ServiceCallStep {
                    kind: ServiceStepKind::SubEffectCall,
                    target_crate: None,
                    target: eff.clone(),
                    method: "run".to_string(),
                };
                if !steps.contains(&st) {
                    steps.push(st);
                }
            }

            let prefix = if m.is_query { "svc_query" } else { "svc_op" };
            sourcemap.record(
                format!("{prefix}:{cname}::{sname}::{}", m.name),
                m.loc.clone(),
            );

            let model = ServiceMethodModel {
                name: m.name.clone(),
                vis: m.vis,
                ctx_kind: m.ctx_kind,
                params: m.params.clone(),
                return_type: m.return_type.clone(),
                rejection: m.rejection.clone(),
                scope_bounds: scope_bounds.clone(),
                grants: m.grants.clone(),
                steps,
                flow: m.flow.clone(),
                called_by: Vec::new(),
            };

            if m.is_query {
                queries.insert(m.name.clone(), model);
            } else {
                operations.insert(m.name.clone(), model);
            }
        }

        built_services.insert(
            key.clone(),
            ServiceModel {
                name: sname.clone(),
                vis: def.vis,
                kind,
                dependencies,
                operations,
                queries,
            },
        );
    }

    // 5. Populate `called_by` on every ServiceMethodModel by scanning all fn_calls across the repo
    let mut callers_by_svc_method: BTreeMap<(String, String, String), BTreeSet<EntityCaller>> =
        BTreeMap::new();

    for (cname, fact) in fn_calls {
        let caller_kind = if let Some(owner) = &fact.owner_type
            && service_set.contains(&(cname.clone(), owner.clone()))
        {
            "service".to_string()
        } else {
            fact.caller_kind.clone()
        };

        let caller_name = match &fact.owner_type {
            Some(owner) => {
                if matches!(caller_kind.as_str(), "effect" | "job") && fact.fn_name == "run" {
                    owner.clone()
                } else if matches!(
                    caller_kind.as_str(),
                    "mutation" | "query" | "subscription"
                ) {
                    fact.fn_name.clone()
                } else {
                    format!("{owner}::{}", fact.fn_name)
                }
            }
            None => fact.fn_name.clone(),
        };

        let locals = rctx.infer_locals(cname, fact);

        for call in &fact.calls {
            let RawCall::Chain(chain, _) = call else {
                continue;
            };
            let mut svc_hits: Vec<(String, String, String)> = Vec::new();
            rctx.collect_service_call_hits(
                cname,
                fact.owner_type.as_deref(),
                &fact.imports,
                &locals,
                chain,
                &mut svc_hits,
            );
            for (sc, sname, method) in svc_hits {
                // Skip direct self-recursion
                if cname == &sc
                    && fact.owner_type.as_deref() == Some(sname.as_str())
                    && fact.fn_name == method
                {
                    continue;
                }
                callers_by_svc_method
                    .entry((sc, sname, method.clone()))
                    .or_default()
                    .insert(EntityCaller {
                        caller_crate: cname.clone(),
                        caller_kind: caller_kind.clone(),
                        caller_name: caller_name.clone(),
                        method,
                    });
            }
        }
    }

    for ((cname, sname), mut svc) in built_services {
        for (mname, m) in &mut svc.operations {
            if let Some(callers) = callers_by_svc_method.remove(&(cname.clone(), sname.clone(), mname.clone())) {
                m.called_by = callers.into_iter().collect();
            }
        }
        for (mname, m) in &mut svc.queries {
            if let Some(callers) = callers_by_svc_method.remove(&(cname.clone(), sname.clone(), mname.clone())) {
                m.called_by = callers.into_iter().collect();
            }
        }
        if let Some(cm) = atlas.crates.get_mut(&cname) {
            cm.services.insert(sname, svc);
        }
    }

    // 6. Upgrade `caller_kind` from "fn" -> "service" on EntityModel::used_by whenever the caller is a modeled service
    for cm in atlas.crates.values_mut() {
        for ent in cm.entities.values_mut() {
            for caller in &mut ent.used_by {
                if caller.caller_kind == "fn"
                    && let Some((owner, _)) = caller.caller_name.split_once("::")
                    && service_set.contains(&(caller.caller_crate.clone(), owner.to_string()))
                {
                    caller.caller_kind = "service".to_string();
                }
            }
            ent.used_by.sort();
            ent.used_by.dedup();
        }
    }
}

struct SvcResolveCtx<'a> {
    crate_deps: &'a BTreeMap<String, BTreeSet<String>>,
    struct_fields: &'a BTreeMap<(String, String), BTreeMap<String, String>>,
    deref_targets: &'a BTreeMap<(String, String), String>,
    alias_targets: &'a BTreeMap<(String, String), String>,
    type_to_crates: &'a BTreeMap<String, BTreeSet<String>>,
    repo_to_entity: &'a BTreeMap<(String, String), String>,
    entity_set: &'a BTreeSet<(String, String)>,
    entity_method_kind: &'a BTreeMap<(String, String, String), ServiceStepKind>,
    builder_to_entity: &'a BTreeMap<(String, String), String>,
    service_set: &'a BTreeSet<(String, String)>,
    service_public_methods: &'a BTreeMap<(String, String), BTreeMap<String, bool>>,
    ext_io_set: &'a BTreeSet<(String, Option<String>, String)>,
    ext_io_crates: &'a BTreeSet<String>,
    method_ret: &'a BTreeMap<(String, String, String), String>,
    free_fn_ret: &'a BTreeMap<(String, String), String>,
    fn_call_by_method: &'a BTreeMap<(String, String, String), &'a FnCallFact>,
}

impl SvcResolveCtx<'_> {
    fn has_own(&self, c: &str, t: &str, m: &str) -> bool {
        self.service_public_methods
            .get(&(c.to_string(), t.to_string()))
            .is_some_and(|x| x.contains_key(m))
            || self
                .entity_method_kind
                .contains_key(&(c.to_string(), t.to_string(), m.to_string()))
    }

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

        if let Some((q_crate, q_ty)) = effective.split_once("::") {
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
            effective = unaliased;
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
        for _ in 0..4 {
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
                    if let Some(ent_name) = self
                        .repo_to_entity
                        .get(&(cur_crate.clone(), cur_ty.clone()))
                    {
                        cur_ty = ent_name.clone();
                        continue;
                    }
                    if let Some(ret) = self
                        .method_ret
                        .get(&(cur_crate.clone(), cur_ty.clone(), name.clone()))
                    {
                        let (nc, nt) = self
                            .resolve_type(&cur_crate, ret, imports)
                            .or_else(|| self.resolve_type(caller_crate, ret, imports))
                            .unwrap_or_else(|| (cur_crate.clone(), ret.clone()));
                        cur_crate = nc;
                        cur_ty = nt;
                    } else if is_passthrough_method(name)
                        && !self.has_own(&cur_crate, &cur_ty, name)
                    {
                        continue;
                    } else {
                        return None;
                    }
                }
            }
        }
        Some((cur_crate, cur_ty))
    }

    fn extract_steps_for_method(
        &self,
        cname: &str,
        sname: &str,
        method_name: &str,
        depth: usize,
        visited: &mut BTreeSet<String>,
    ) -> Vec<ServiceCallStep> {
        if depth > 6 {
            return Vec::new();
        }
        let Some(fact) =
            self.fn_call_by_method
                .get(&(cname.to_string(), sname.to_string(), method_name.to_string()))
        else {
            return Vec::new();
        };
        let locals = self.infer_locals(cname, fact);
        let mut steps: Vec<ServiceCallStep> = Vec::new();

        for call in &fact.calls {
            match call {
                RawCall::AssocCall {
                    type_name,
                    method,
                    ..
                } => {
                    if let Some((tc, real_ty)) = self.resolve_type(cname, type_name, &fact.imports)
                    {
                        let target_crate = if tc != cname { Some(tc.clone()) } else { None };
                        if let Some(ename) = self.builder_to_entity.get(&(tc.clone(), real_ty.clone()))
                        {
                            push_unique(
                                &mut steps,
                                ServiceCallStep {
                                    kind: ServiceStepKind::EntityCreate,
                                    target_crate,
                                    target: ename.clone(),
                                    method: "create".to_string(),
                                },
                            );
                        } else if self.entity_set.contains(&(tc.clone(), real_ty.clone())) {
                            let kind = self
                                .entity_method_kind
                                .get(&(tc.clone(), real_ty.clone(), method.clone()))
                                .copied()
                                .unwrap_or(ServiceStepKind::EntityQuery);
                            push_unique(
                                &mut steps,
                                ServiceCallStep {
                                    kind,
                                    target_crate,
                                    target: real_ty,
                                    method: method.clone(),
                                },
                            );
                        }
                    }
                }
                RawCall::Chain(chain, _) => {
                    self.collect_chain_steps(
                        cname,
                        sname,
                        &fact.imports,
                        &locals,
                        chain,
                        depth,
                        visited,
                        &mut steps,
                    );
                }
            }
        }
        steps
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_chain_steps(
        &self,
        cname: &str,
        sname: &str,
        imports: &BTreeMap<String, (String, String)>,
        locals: &BTreeMap<String, (String, String)>,
        chain: &RawChain,
        depth: usize,
        visited: &mut BTreeSet<String>,
        out: &mut Vec<ServiceCallStep>,
    ) {
        let (mut cur_crate, mut cur_ty) = match &chain.base {
            ReceiverBase::SelfRef => (cname.to_string(), sname.to_string()),
            ReceiverBase::Var(v) => match locals.get(v) {
                Some(t) => t.clone(),
                None => return,
            },
        };

        for (step_idx, step) in chain.steps.iter().enumerate() {
            let is_last_step = step_idx + 1 == chain.steps.len();
            match step {
                ChainStep::Field(f) => {
                    let Some(next_ty) = self.lookup_field(&cur_crate, &cur_ty, f) else {
                        return;
                    };
                    let (nc, nt) = self
                        .resolve_type(&cur_crate, &next_ty, imports)
                        .or_else(|| self.resolve_type(cname, &next_ty, imports))
                        .unwrap_or_else(|| (cur_crate.clone(), next_ty));
                    cur_crate = nc;
                    cur_ty = nt;
                }
                ChainStep::Method(name) => {
                    if is_passthrough_method(name) && !self.has_own(&cur_crate, &cur_ty, name) {
                        continue;
                    }
                    let target_crate = if cur_crate != cname {
                        Some(cur_crate.clone())
                    } else {
                        None
                    };

                    // 1. Job / Inbox / Sweep / Batch / KeyedSubscription spawn
                    if (matches!(
                        cur_ty.as_str(),
                        "JobEffect"
                            | "InboxEffect"
                            | "SweepEffect"
                            | "BatchEffect"
                            | "KeyedSubscriptions"
                    ) || cur_ty.ends_with("Spawner"))
                        && (name == "spawn"
                            || name.starts_with("spawn_")
                            || name == "persist_and_queue"
                            || name == "persist_and_queue_in_op"
                            || name == "subscribe"
                            || name == "subscribe_in_op")
                    {
                        let target = if matches!(
                            cur_ty.as_str(),
                            "JobEffect"
                                | "InboxEffect"
                                | "SweepEffect"
                                | "BatchEffect"
                                | "KeyedSubscriptions"
                        ) {
                            // Recover field name from chain
                            chain
                                .steps
                                .iter()
                                .find_map(|s| match s {
                                    ChainStep::Field(f) => Some(f.clone()),
                                    _ => None,
                                })
                                .unwrap_or_else(|| cur_ty.clone())
                        } else {
                            cur_ty.clone()
                        };
                        push_unique(
                            out,
                            ServiceCallStep {
                                kind: ServiceStepKind::JobSpawn,
                                target_crate,
                                target,
                                method: name.clone(),
                            },
                        );
                        return;
                    }

                    // 2. Ledger call (`*Ledger` / `CalaLedger`)
                    if cur_ty.ends_with("Ledger") || cur_ty == "CalaLedger" {
                        push_unique(
                            out,
                            ServiceCallStep {
                                kind: ServiceStepKind::LedgerCall,
                                target_crate,
                                target: cur_ty.clone(),
                                method: name.clone(),
                            },
                        );
                        return;
                    }

                    // 3. Repo call
                    if let Some(ent_name) = self
                        .repo_to_entity
                        .get(&(cur_crate.clone(), cur_ty.clone()))
                    {
                        if matches!(
                            name.as_str(),
                            "create" | "create_in_op" | "create_all" | "create_all_in_op"
                        ) {
                            push_unique(
                                out,
                                ServiceCallStep {
                                    kind: ServiceStepKind::EntityCreate,
                                    target_crate: target_crate.clone(),
                                    target: ent_name.clone(),
                                    method: name.clone(),
                                },
                            );
                        } else if !matches!(name.as_str(), "new" | "pool") {
                            push_unique(
                                out,
                                ServiceCallStep {
                                    kind: ServiceStepKind::RepoOp,
                                    target_crate: target_crate.clone(),
                                    target: cur_ty.clone(),
                                    method: name.clone(),
                                },
                            );
                        }
                        cur_ty = ent_name.clone();
                        continue;
                    }

                    // 4. Entity method
                    if self.entity_set.contains(&(cur_crate.clone(), cur_ty.clone())) {
                        if let Some(kind) = self.entity_method_kind.get(&(
                            cur_crate.clone(),
                            cur_ty.clone(),
                            name.clone(),
                        )) {
                            push_unique(
                                out,
                                ServiceCallStep {
                                    kind: *kind,
                                    target_crate: target_crate.clone(),
                                    target: cur_ty.clone(),
                                    method: name.clone(),
                                },
                            );
                        }
                        if let Some(ret) = self.method_ret.get(&(
                            cur_crate.clone(),
                            cur_ty.clone(),
                            name.clone(),
                        )) {
                            let (nc, nt) = self
                                .resolve_type(&cur_crate, ret, imports)
                                .or_else(|| self.resolve_type(cname, ret, imports))
                                .unwrap_or_else(|| (cur_crate.clone(), ret.clone()));
                            cur_crate = nc;
                            cur_ty = nt;
                        }
                        continue;
                    }

                    // 5. Modeled Service method (or private self helper!)
                    if self.service_set.contains(&(cur_crate.clone(), cur_ty.clone())) {
                        let is_public_svc_method = self
                            .service_public_methods
                            .get(&(cur_crate.clone(), cur_ty.clone()))
                            .is_some_and(|m| m.contains_key(name));

                        if is_public_svc_method {
                            push_unique(
                                out,
                                ServiceCallStep {
                                    kind: ServiceStepKind::ServiceCall,
                                    target_crate: target_crate.clone(),
                                    target: cur_ty.clone(),
                                    method: name.clone(),
                                },
                            );
                        } else if cur_crate == cname
                            && cur_ty == sname
                            && visited.insert(name.clone())
                        {
                            // Inline private helper on the same service
                            let nested = self.extract_steps_for_method(
                                cname,
                                sname,
                                name,
                                depth + 1,
                                visited,
                            );
                            for st in nested {
                                push_unique(out, st);
                            }
                        }

                        if let Some(ret) = self.method_ret.get(&(
                            cur_crate.clone(),
                            cur_ty.clone(),
                            name.clone(),
                        )) {
                            let (nc, nt) = self
                                .resolve_type(&cur_crate, ret, imports)
                                .or_else(|| self.resolve_type(cname, ret, imports))
                                .unwrap_or_else(|| (cur_crate.clone(), ret.clone()));
                            cur_crate = nc;
                            cur_ty = nt;
                            continue;
                        }
                        return;
                    }

                    // 6. Structural External I/O (`IoPermit`-gated lib method or `.permit()` call on external client)
                    if (self.ext_io_crates.contains(&cur_crate)
                        && (self.ext_io_set.contains(&(
                            cur_crate.clone(),
                            Some(cur_ty.clone()),
                            name.clone(),
                        )) || chain.has_permit))
                        || (is_last_step
                            && chain.has_permit
                            && is_external_io_receiver(&cur_ty, name))
                    {
                        push_unique(
                            out,
                            ServiceCallStep {
                                kind: ServiceStepKind::ExternalIo,
                                target_crate: target_crate.clone(),
                                target: cur_ty.clone(),
                                method: name.clone(),
                            },
                        );
                        return;
                    }

                    // 7. Generic chain step (e.g. getter returning a sub-service or repo)
                    if let Some(ret) = self.method_ret.get(&(
                        cur_crate.clone(),
                        cur_ty.clone(),
                        name.clone(),
                    )) {
                        let (nc, nt) = self
                            .resolve_type(&cur_crate, ret, imports)
                            .or_else(|| self.resolve_type(cname, ret, imports))
                            .unwrap_or_else(|| (cur_crate.clone(), ret.clone()));
                        cur_crate = nc;
                        cur_ty = nt;
                    } else {
                        return;
                    }
                }
            }
        }
    }

    fn collect_service_call_hits(
        &self,
        caller_crate: &str,
        owner_type: Option<&str>,
        imports: &BTreeMap<String, (String, String)>,
        locals: &BTreeMap<String, (String, String)>,
        chain: &RawChain,
        hits: &mut Vec<(String, String, String)>,
    ) {
        let (mut cur_crate, mut cur_ty) = match &chain.base {
            ReceiverBase::SelfRef => match owner_type {
                Some(o) => (caller_crate.to_string(), o.to_string()),
                None => return,
            },
            ReceiverBase::Var(v) => match locals.get(v) {
                Some(t) => t.clone(),
                None => return,
            },
        };

        for step in &chain.steps {
            match step {
                ChainStep::Field(f) => {
                    let Some(next_ty) = self.lookup_field(&cur_crate, &cur_ty, f) else {
                        return;
                    };
                    let (nc, nt) = self
                        .resolve_type(&cur_crate, &next_ty, imports)
                        .or_else(|| self.resolve_type(caller_crate, &next_ty, imports))
                        .unwrap_or_else(|| (cur_crate.clone(), next_ty));
                    cur_crate = nc;
                    cur_ty = nt;
                }
                ChainStep::Method(name) => {
                    if is_passthrough_method(name) && !self.has_own(&cur_crate, &cur_ty, name) {
                        continue;
                    }
                    if self.service_set.contains(&(cur_crate.clone(), cur_ty.clone()))
                        && self
                            .service_public_methods
                            .get(&(cur_crate.clone(), cur_ty.clone()))
                            .is_some_and(|m| m.contains_key(name))
                    {
                        hits.push((cur_crate.clone(), cur_ty.clone(), name.clone()));
                    }
                    if let Some(ret) = self.method_ret.get(&(
                        cur_crate.clone(),
                        cur_ty.clone(),
                        name.clone(),
                    )) {
                        let (nc, nt) = self
                            .resolve_type(&cur_crate, ret, imports)
                            .or_else(|| self.resolve_type(caller_crate, ret, imports))
                            .unwrap_or_else(|| (cur_crate.clone(), ret.clone()));
                        cur_crate = nc;
                        cur_ty = nt;
                    } else {
                        return;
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

pub(crate) fn is_external_io_receiver(ty: &str, method: &str) -> bool {
    if matches!(
        method,
        "state" | "permit" | "new" | "clone" | "into" | "from" | "as_ref"
    ) {
        return false;
    }
    if ty.ends_with("Fault")
        || ty.ends_with("Error")
        || ty.ends_with("Rejection")
        || ty.ends_with("Fail")
    {
        return false;
    }
    !matches!(
        ty,
        "UseCase"
            | "InternalUseCase"
            | "Run"
            | "IoStage"
            | "TxStage"
            | "AuthedIoCtx"
            | "AuthedWriteCtx"
            | "AuthedQueryCtx"
            | "EodPhase"
            | "PiiErasurePhase"
            | "PhaseSpawner"
            | "JobEffect"
            | "InboxEffect"
            | "SweepEffect"
            | "BatchEffect"
            | "SynchronousEffect"
            | "KeyedSubscriptions"
            | "Outbox"
            | "Jobs"
            | "Actor"
            | "Op"
            | "ClockHandle"
    )
}

fn is_passthrough_method(name: &str) -> bool {
    matches!(
        name,
        "clone"
            | "as_ref"
            | "as_mut"
            | "as_deref"
            | "as_deref_mut"
            | "borrow"
            | "borrow_mut"
            | "deref"
            | "deref_mut"
            | "unwrap"
            | "unwrap_or_default"
            | "expect"
            | "ok"
            | "ok_or"
            | "ok_or_else"
            | "lift"
            | "into_fault"
            | "map"
            | "and_then"
            | "into"
            | "map_err"
            | "context"
            | "with_context"
            | "narrow_rejected"
            | "narrow_rejected_with"
            | "classify"
            | "filter"
            | "into_page"
            | "into_executed"
            | "executed"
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
            | "await"
    )
}
