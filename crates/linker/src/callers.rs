use std::collections::{BTreeMap, BTreeSet};

use archetype_hooks::callers::{
    ChainStep, FnCallFact, RawCall, RawChain, ReceiverBase, StructTypeFact,
};
use archetype_ir::{DomainAtlas, EntityCaller, SourceLoc, SourceMap};

/// Item #9: Populates `EntityModel::used_by` (and sourcemap locations) by resolving
/// who calls each entity's methods or creation.
pub fn attach_entity_callers(
    atlas: &mut DomainAtlas,
    sourcemap: &mut SourceMap,
    crate_deps: &BTreeMap<String, BTreeSet<String>>,
    repo_to_entity: &BTreeMap<(String, String), String>,
    struct_types: &[(String, StructTypeFact)],
    type_aliases: &[(String, String, String)],
    fn_calls: &[(String, FnCallFact)],
) {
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

    let mut entity_set: BTreeSet<(String, String)> = BTreeSet::new();
    let mut entity_methods: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut builder_to_entity: BTreeMap<(String, String), String> = BTreeMap::new();

    for (cname, cm) in &atlas.crates {
        for (ename, ent) in &cm.entities {
            entity_set.insert((cname.clone(), ename.clone()));
            type_to_crates
                .entry(ename.clone())
                .or_default()
                .insert(cname.clone());
            let mset = entity_methods
                .entry((cname.clone(), ename.clone()))
                .or_default();
            for m in ent
                .commands
                .keys()
                .chain(ent.factories.keys())
                .chain(ent.guards.keys())
                .chain(ent.queries.keys())
            {
                mset.insert(m.clone());
            }
            if let Some(cr) = &ent.created_by {
                builder_to_entity.insert((cname.clone(), cr.builder_struct.clone()), ename.clone());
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
        }
    }
    for (cname, rname) in repo_to_entity.keys() {
        type_to_crates
            .entry(rname.clone())
            .or_default()
            .insert(cname.clone());
    }

    let mut method_ret: BTreeMap<(String, String, String), String> = BTreeMap::new();
    let mut free_fn_ret: BTreeMap<(String, String), String> = BTreeMap::new();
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
        } else if let Some(ret) = &fact.return_type_ident {
            free_fn_ret.insert((cname.clone(), fact.fn_name.clone()), ret.clone());
        }
    }

    let ctx = ResolveCtx {
        crate_deps,
        struct_fields: &struct_fields,
        deref_targets: &deref_targets,
        alias_targets: &alias_targets,
        type_to_crates: &type_to_crates,
        repo_to_entity,
        entity_set: &entity_set,
        entity_methods: &entity_methods,
        method_ret: &method_ret,
    };

    let mut callers_by_entity: BTreeMap<(String, String), BTreeMap<EntityCaller, (SourceLoc, String)>> =
        BTreeMap::new();

    for (cname, fact) in fn_calls {
        let caller_name = match &fact.owner_type {
            Some(owner) => {
                if matches!(fact.caller_kind.as_str(), "effect" | "job") && fact.fn_name == "run" {
                    owner.clone()
                } else if matches!(
                    fact.caller_kind.as_str(),
                    "mutation" | "query" | "subscription"
                ) {
                    fact.fn_name.clone()
                } else {
                    format!("{owner}::{}", fact.fn_name)
                }
            }
            None => fact.fn_name.clone(),
        };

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
        for (v, fname) in &fact.local_fn_bindings {
            if !locals.contains_key(v)
                && let Some(ret_ty) = free_fn_ret.get(&(cname.clone(), fname.clone()))
                && let Some(resolved) = ctx.resolve_type(cname, ret_ty, &fact.imports)
            {
                locals.insert(v.clone(), resolved);
            }
        }
        for _ in 0..4 {
            for (var, chain) in &fact.local_expr_bindings {
                if locals.contains_key(var) {
                    continue;
                }
                if let Some(res_ty) = ctx.eval_chain(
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
                RawCall::Chain(chain, loc) => {
                    let mut hits: Vec<(String, String, String, String)> = Vec::new();
                    let _ = ctx.eval_chain(
                        cname,
                        fact.owner_type.as_deref(),
                        &fact.imports,
                        &locals,
                        chain,
                        Some(&mut hits),
                    );
                    for (ec, ename, method, anchor) in hits {
                        if fact.owner_type.as_deref() == Some(ename.as_str()) && cname == &ec {
                            continue;
                        }
                        let caller = EntityCaller {
                            caller_crate: cname.clone(),
                            caller_kind: fact.caller_kind.clone(),
                            caller_name: caller_name.clone(),
                            method,
                        };
                        callers_by_entity
                            .entry((ec, ename))
                            .or_default()
                            .entry(caller)
                            .or_insert_with(|| (loc.clone(), anchor));
                    }
                }
                RawCall::AssocCall {
                    type_name,
                    method,
                    loc,
                    ..
                } => {
                    if let Some((tc, real_ty)) = ctx.resolve_type(cname, type_name, &fact.imports) {
                        if let Some(ename) = builder_to_entity.get(&(tc.clone(), real_ty.clone())) {
                            if fact.owner_type.as_deref() == Some(ename.as_str()) && cname == &tc {
                                continue;
                            }
                            let caller = EntityCaller {
                                caller_crate: cname.clone(),
                                caller_kind: fact.caller_kind.clone(),
                                caller_name: caller_name.clone(),
                                method: "create".to_string(),
                            };
                            callers_by_entity
                                .entry((tc, ename.clone()))
                                .or_default()
                                .entry(caller)
                                .or_insert_with(|| (loc.clone(), type_name.clone()));
                        } else if entity_set.contains(&(tc.clone(), real_ty.clone())) {
                            if fact.owner_type.as_deref() == Some(real_ty.as_str()) && cname == &tc
                            {
                                continue;
                            }
                            let caller = EntityCaller {
                                caller_crate: cname.clone(),
                                caller_kind: fact.caller_kind.clone(),
                                caller_name: caller_name.clone(),
                                method: method.clone(),
                            };
                            callers_by_entity
                                .entry((tc, real_ty))
                                .or_default()
                                .entry(caller)
                                .or_insert_with(|| (loc.clone(), method.clone()));
                        }
                    }
                }
            }
        }
    }

    for ((cname, ename), caller_map) in callers_by_entity {
        if let Some(ent) = atlas
            .crates
            .get_mut(&cname)
            .and_then(|cm| cm.entities.get_mut(&ename))
        {
            for (idx, (caller, (loc, anchor))) in caller_map.into_iter().enumerate() {
                sourcemap.record(
                    format!("used_by:{cname}::{ename}::{idx}::{anchor}"),
                    loc,
                );
                ent.used_by.push(caller);
            }
        }
    }
}

struct ResolveCtx<'a> {
    crate_deps: &'a BTreeMap<String, BTreeSet<String>>,
    struct_fields: &'a BTreeMap<(String, String), BTreeMap<String, String>>,
    deref_targets: &'a BTreeMap<(String, String), String>,
    alias_targets: &'a BTreeMap<(String, String), String>,
    type_to_crates: &'a BTreeMap<String, BTreeSet<String>>,
    repo_to_entity: &'a BTreeMap<(String, String), String>,
    entity_set: &'a BTreeSet<(String, String)>,
    entity_methods: &'a BTreeMap<(String, String), BTreeSet<String>>,
    method_ret: &'a BTreeMap<(String, String, String), String>,
}

impl ResolveCtx<'_> {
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

    fn eval_chain(
        &self,
        caller_crate: &str,
        owner_type: Option<&str>,
        imports: &BTreeMap<String, (String, String)>,
        locals: &BTreeMap<String, (String, String)>,
        chain: &RawChain,
        mut hits: Option<&mut Vec<(String, String, String, String)>>,
    ) -> Option<(String, String)> {
        let (mut cur_crate, mut cur_ty) = match &chain.base {
            ReceiverBase::SelfRef => (caller_crate.to_string(), owner_type?.to_string()),
            ReceiverBase::Var(v) => locals.get(v)?.clone(),
        };

        for step in &chain.steps {
            match step {
                ChainStep::Field(f) => {
                    let next_ty = self.lookup_field(&cur_crate, &cur_ty, f)?;
                    let (next_crate, real_ty) = self
                        .resolve_type(&cur_crate, &next_ty, imports)
                        .or_else(|| self.resolve_type(caller_crate, &next_ty, imports))
                        .unwrap_or_else(|| (cur_crate.clone(), next_ty));
                    cur_crate = next_crate;
                    cur_ty = real_ty;
                }
                ChainStep::Method(name) => {
                    if let Some(ent_name) = self
                        .repo_to_entity
                        .get(&(cur_crate.clone(), cur_ty.clone()))
                    {
                        if matches!(
                            name.as_str(),
                            "create" | "create_in_op" | "create_all" | "create_all_in_op"
                        ) && let Some(out) = hits.as_deref_mut()
                        {
                            out.push((
                                cur_crate.clone(),
                                ent_name.clone(),
                                "create".to_string(),
                                name.clone(),
                            ));
                        }
                        cur_ty = ent_name.clone();
                        continue;
                    }

                    if self.entity_set.contains(&(cur_crate.clone(), cur_ty.clone()))
                        && self
                            .entity_methods
                            .get(&(cur_crate.clone(), cur_ty.clone()))
                            .is_some_and(|mset| mset.contains(name))
                    {
                        if let Some(out) = hits.as_deref_mut() {
                            out.push((
                                cur_crate.clone(),
                                cur_ty.clone(),
                                name.clone(),
                                name.clone(),
                            ));
                        }
                    }

                    if let Some(rt) =
                        self.method_ret
                            .get(&(cur_crate.clone(), cur_ty.clone(), name.clone()))
                    {
                        let (next_crate, real_ty) = self
                            .resolve_type(&cur_crate, rt, imports)
                            .or_else(|| self.resolve_type(caller_crate, rt, imports))
                            .unwrap_or_else(|| (cur_crate.clone(), rt.clone()));
                        cur_crate = next_crate;
                        cur_ty = real_ty;
                    } else if matches!(
                        name.as_str(),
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
                            | "map_err"
                            | "context"
                            | "with_context"
                            | "narrow_rejected"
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
}
