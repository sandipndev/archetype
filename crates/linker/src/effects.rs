use std::collections::{BTreeMap, BTreeSet};

use archetype_hooks::callers::{
    ChainStep, FnCallFact, RawCall, RawChain, ReceiverBase, StructTypeFact,
};
use archetype_hooks::effects::{
    EffectImplFact, FieldCallBindingFact, FieldEffectBindingFact, HandleFieldFact,
    HandleTypeAliasFact, HostRegFact, JobArgsFact, PhaseDefFact, PlanBuilderFact, PlanCallFact,
    SpawnerImplFact, SweepImplFact, TriggerImplFact, TriggerRegFact,
};
use archetype_hooks::ingress::ExternalIoMethodFact;
use archetype_ir::{
    DomainAtlas, EffectHostKind, EffectHostMeta, EffectIo, EffectModel, EffectPause, EffectStage,
    EffectStageKind, EffectTrigger, EntityCaller, PlanPhaseModel, ProcessPlanModel,
    ServiceCallStep, ServiceStepKind, SourceMap,
};

#[allow(clippy::too_many_arguments)]
pub fn attach_effects(
    atlas: &mut DomainAtlas,
    sourcemap: &mut SourceMap,
    crate_deps: &BTreeMap<String, BTreeSet<String>>,
    repo_to_entity: &BTreeMap<(String, String), String>,
    struct_types: &[(String, StructTypeFact)],
    type_aliases: &[(String, String, String)],
    fn_calls: &[(String, FnCallFact)],
    external_io_methods: &[(String, ExternalIoMethodFact)],
    effect_impls: Vec<(String, EffectImplFact)>,
    sweep_impls: Vec<(String, SweepImplFact)>,
    job_args: Vec<(String, JobArgsFact)>,
    host_regs: Vec<(String, HostRegFact)>,
    handle_fields: Vec<(String, HandleFieldFact)>,
    handle_aliases: Vec<(String, HandleTypeAliasFact)>,
    field_bindings: Vec<(String, FieldEffectBindingFact)>,
    field_call_bindings: Vec<(String, FieldCallBindingFact)>,
    str_consts: Vec<(String, String, String)>,
    trigger_impls: Vec<(String, TriggerImplFact)>,
    trigger_regs: Vec<(String, TriggerRegFact)>,
    phase_defs: Vec<(String, PhaseDefFact)>,
    plan_builders: Vec<(String, PlanBuilderFact)>,
    plan_calls: Vec<(String, PlanCallFact)>,
    spawner_impls: Vec<(String, SpawnerImplFact)>,
) -> BTreeMap<(String, String, String), (String, String)> {
    // 1. Build global type resolution tables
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

    // Index Entities & Services already in atlas
    let mut entity_set: BTreeSet<(String, String)> = BTreeSet::new();
    let mut entity_method_kind: BTreeMap<(String, String, String), ServiceStepKind> =
        BTreeMap::new();
    let mut builder_to_entity: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut service_set: BTreeSet<(String, String)> = BTreeSet::new();
    let mut service_public_methods: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();

    for (cname, cm) in &atlas.crates {
        for (ename, ent) in &cm.entities {
            entity_set.insert((cname.clone(), ename.clone()));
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
    }
    for (cname, rname) in repo_to_entity.keys() {
        type_to_crates
            .entry(rname.clone())
            .or_default()
            .insert(cname.clone());
    }

    // Index FnCallFacts
    let mut method_ret: BTreeMap<(String, String, String), String> = BTreeMap::new();
    let mut free_fn_ret: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut effect_run_facts: BTreeMap<(String, String), &FnCallFact> = BTreeMap::new();
    let mut sweep_fn_facts: BTreeMap<(String, String), Vec<&FnCallFact>> = BTreeMap::new();
    let mut helper_fn_facts: BTreeMap<(String, String, String), &FnCallFact> = BTreeMap::new();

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
            if fact.caller_kind == "effect" && fact.fn_name == "run" {
                effect_run_facts.insert((cname.clone(), owner.clone()), fact);
            } else if fact.caller_kind == "sweep" {
                sweep_fn_facts
                    .entry((cname.clone(), owner.clone()))
                    .or_default()
                    .push(fact);
            } else {
                helper_fn_facts
                    .entry((cname.clone(), owner.clone(), fact.fn_name.clone()))
                    .or_insert(fact);
            }
        } else if let Some(ret) = &fact.return_type_ident {
            free_fn_ret.insert((cname.clone(), fact.fn_name.clone()), ret.clone());
        }
    }

    // 2. Index Effect & Sweep impls + JobArgs
    let mut eff_facts: BTreeMap<(String, String), EffectImplFact> = BTreeMap::new();
    let mut eff_by_short: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut args_by_crate: BTreeMap<(String, String), (String, String)> = BTreeMap::new();
    let mut args_by_short: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();

    for (cname, ef) in effect_impls {
        if !atlas.crates.contains_key(&cname) {
            continue;
        }
        type_to_crates
            .entry(ef.struct_name.clone())
            .or_default()
            .insert(cname.clone());
        eff_by_short
            .entry(ef.struct_name.clone())
            .or_default()
            .push(cname.clone());
        if let Some(aid) = &ef.args_ident
            && aid != "()"
            && aid != "EodContext"
        {
            args_by_crate.insert(
                (cname.clone(), aid.clone()),
                (cname.clone(), ef.struct_name.clone()),
            );
            args_by_short
                .entry(aid.clone())
                .or_default()
                .push((cname.clone(), ef.struct_name.clone()));
        }
        if let Some(inner_id) = &ef.args_inner_ident
            && inner_id != "()"
            && inner_id != "EodContext"
            && ef.args_ident.as_deref() != Some(inner_id.as_str())
            && !matches!(inner_id.as_str(), "Iam" | "I" | "E")
        {
            args_by_crate
                .entry((cname.clone(), inner_id.clone()))
                .or_insert_with(|| (cname.clone(), ef.struct_name.clone()));
            args_by_short
                .entry(inner_id.clone())
                .or_default()
                .push((cname.clone(), ef.struct_name.clone()));
        }
        eff_facts.insert((cname, ef.struct_name.clone()), ef);
    }

    let mut sweep_facts: BTreeMap<(String, String), SweepImplFact> = BTreeMap::new();
    let mut sweep_by_short: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (cname, sf) in sweep_impls {
        if !atlas.crates.contains_key(&cname) {
            continue;
        }
        type_to_crates
            .entry(sf.struct_name.clone())
            .or_default()
            .insert(cname.clone());
        sweep_by_short
            .entry(sf.struct_name.clone())
            .or_default()
            .push(cname.clone());
        sweep_facts.insert((cname, sf.struct_name.clone()), sf);
    }

    let mut job_args_by_crate: BTreeMap<(String, String), JobArgsFact> = BTreeMap::new();
    let mut job_args_by_short: BTreeMap<String, JobArgsFact> = BTreeMap::new();
    for (cname, ja) in job_args {
        job_args_by_short
            .entry(ja.args_struct.clone())
            .or_insert_with(|| ja.clone());
        job_args_by_crate.insert((cname, ja.args_struct.clone()), ja);
    }

    // Helper: resolve Effect (crate, struct) by struct name or Args struct name
    let resolve_effect_by_name = |from_crate: &str, name: &str| -> Option<(String, String)> {
        if eff_facts.contains_key(&(from_crate.to_string(), name.to_string())) {
            return Some((from_crate.to_string(), name.to_string()));
        }
        if let Some(cs) = eff_by_short.get(name) {
            if let Some(deps) = crate_deps.get(from_crate) {
                let matched: Vec<&String> = cs.iter().filter(|c| deps.contains(*c)).collect();
                if matched.len() == 1 {
                    return Some((matched[0].clone(), name.to_string()));
                }
            }
            if cs.len() == 1 {
                return Some((cs[0].clone(), name.to_string()));
            }
        }
        None
    };

    // 3. Build handle-field -> Effect map (SynchronousEffect, JobEffect, InboxEffect, SweepEffect, BatchEffect, KeyedSubscriptions + aliases + *Spawner wrappers!)
    let mut handle_field_to_effect: BTreeMap<(String, String, String), (String, String)> =
        BTreeMap::new();
    let mut spawner_struct_to_effect: BTreeMap<(String, String), (String, String)> =
        BTreeMap::new();

    // Index Sweep::Args -> ItemEffect via HostRegFact (so SweepEffect<SweepArgs> resolves!)
    for (reg_crate, reg) in &host_regs {
        if reg.host_kind == EffectHostKind::Sweep
            && let Some(sw_name) = &reg.sweep_struct
            && let Some(eff_key) = resolve_effect_by_name(reg_crate, &reg.effect_struct)
            && let Some(sf) = sweep_facts
                .get(&(reg_crate.clone(), sw_name.clone()))
                .or_else(|| sweep_facts.get(&(eff_key.0.clone(), sw_name.clone())))
            && let Some(sw_args) = &sf.args
        {
            let bare_args = sw_args
                .split('<')
                .next()
                .unwrap_or(sw_args)
                .rsplit("::")
                .next()
                .unwrap_or(sw_args)
                .trim()
                .to_string();
            if !bare_args.is_empty() && bare_args != "()" && bare_args != "EodContext" {
                args_by_crate
                    .entry((eff_key.0.clone(), bare_args.clone()))
                    .or_insert_with(|| eff_key.clone());
                let entry = args_by_short.entry(bare_args).or_default();
                if !entry.contains(&eff_key) {
                    entry.push(eff_key);
                }
            }
        }
    }

    let resolve_effect_by_args = |from_crate: &str,
                                  args_name: &str,
                                  qualifier: Option<&str>|
     -> Option<(String, String)> {
        if let Some(hit) = args_by_crate.get(&(from_crate.to_string(), args_name.to_string())) {
            return Some(hit.clone());
        }
        if let Some(cands) = args_by_short.get(args_name) {
            if let Some(q) = qualifier {
                let q_kebab = q.replace('_', "-");
                let by_q: Vec<&(String, String)> = cands
                    .iter()
                    .filter(|(c, e)| {
                        c == q
                            || c.ends_with(&format!("-{q_kebab}"))
                            || c.contains(&q_kebab)
                            || eff_facts
                                .get(&(c.clone(), e.clone()))
                                .is_some_and(|ef| {
                                    ef.loc.file.contains(&format!("/{q}/"))
                                        || ef.loc.file.contains(&format!("/{q}.rs"))
                                })
                    })
                    .collect();
                if by_q.len() == 1 {
                    return Some(by_q[0].clone());
                }
            }
            if let Some(deps) = crate_deps.get(from_crate) {
                let matched: Vec<&(String, String)> =
                    cands.iter().filter(|(c, _)| deps.contains(c)).collect();
                if matched.len() == 1 {
                    return Some(matched[0].clone());
                }
            }
            if cands.len() == 1 {
                return Some(cands[0].clone());
            }
        }
        None
    };

    // Index cross-crate handle type aliases (e.g. `type FetchProviderStatementEffect = JobEffect<FetchProviderStatementArgs, ...>`)
    let mut handle_alias_map: BTreeMap<
        (String, String),
        (String, String, Option<String>, Option<(String, String)>),
    > = BTreeMap::new();
    let mut handle_alias_short: BTreeMap<
        String,
        (String, String, Option<String>, Option<(String, String)>),
    > = BTreeMap::new();
    for (cname, ha) in &handle_aliases {
        let direct_eff = ha
            .alias_name
            .strip_suffix("Effect")
            .and_then(|stem| resolve_effect_by_name(cname, stem));
        let val = (
            ha.handle_kind.clone(),
            ha.inner_type.clone(),
            ha.qualifier.clone(),
            direct_eff,
        );
        handle_alias_map.insert((cname.clone(), ha.alias_name.clone()), val.clone());
        handle_alias_short
            .entry(ha.alias_name.clone())
            .or_insert(val);
    }

    let mut all_handle_fields = handle_fields;
    for (cname, st) in struct_types {
        for (fname, fty) in &st.fields {
            let bare = fty.rsplit("::").next().unwrap_or(fty);
            if let Some((hk, inner, qual, direct_eff)) = handle_alias_map
                .get(&(cname.clone(), bare.to_string()))
                .or_else(|| handle_alias_short.get(bare))
            {
                if let Some(eff_key) = direct_eff {
                    handle_field_to_effect.insert(
                        (cname.clone(), st.struct_name.clone(), fname.clone()),
                        eff_key.clone(),
                    );
                } else {
                    all_handle_fields.push((
                        cname.clone(),
                        HandleFieldFact {
                            owner_struct: st.struct_name.clone(),
                            field_name: fname.clone(),
                            handle_kind: hk.clone(),
                            inner_type: inner.clone(),
                            qualifier: qual.clone(),
                        },
                    ));
                }
            }
        }
    }

    // Index trigger_struct -> target_effect from TriggerRegFact so KeyedSubscriptions<Sub, P> resolves!
    let mut trigger_to_effect: BTreeMap<(String, String), (String, String)> = BTreeMap::new();
    let mut trigger_short_to_effect: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (cname, treg) in &trigger_regs {
        if let Some(te) = &treg.target_effect
            && let Some(eff_key) = resolve_effect_by_name(cname, te)
        {
            trigger_to_effect.insert((cname.clone(), treg.trigger_struct.clone()), eff_key.clone());
            trigger_short_to_effect
                .entry(treg.trigger_struct.clone())
                .or_insert(eff_key);
        }
    }

    for (cname, hf) in &all_handle_fields {
        let target = if hf.handle_kind == "sync" {
            resolve_effect_by_name(cname, &hf.inner_type)
        } else if hf.handle_kind == "keyed_sub" {
            trigger_to_effect
                .get(&(cname.clone(), hf.inner_type.clone()))
                .or_else(|| trigger_short_to_effect.get(&hf.inner_type))
                .cloned()
                .or_else(|| resolve_effect_by_name(cname, &hf.inner_type))
        } else {
            resolve_effect_by_args(cname, &hf.inner_type, hf.qualifier.as_deref())
                .or_else(|| resolve_effect_by_name(cname, &hf.inner_type))
        };
        if let Some(tgt) = target {
            handle_field_to_effect
                .entry((cname.clone(), hf.owner_struct.clone(), hf.field_name.clone()))
                .or_insert_with(|| tgt.clone());
            // If the owner struct itself is a thin `*Spawner` wrapper, record it too!
            if hf.owner_struct.ends_with("Spawner") {
                spawner_struct_to_effect.insert((cname.clone(), hf.owner_struct.clone()), tgt);
            }
        }
    }

    // Helper: resolve Effect OR standalone Sweep name
    let resolve_effect_or_sweep = |from_crate: &str, name: &str| -> Option<(String, String)> {
        if let Some(hit) = resolve_effect_by_name(from_crate, name) {
            return Some(hit);
        }
        if sweep_facts.contains_key(&(from_crate.to_string(), name.to_string())) {
            return Some((from_crate.to_string(), name.to_string()));
        }
        if let Some(cs) = sweep_by_short.get(name) {
            if let Some(deps) = crate_deps.get(from_crate) {
                let matched: Vec<&String> = cs.iter().filter(|c| deps.contains(*c)).collect();
                if matched.len() == 1 {
                    return Some((matched[0].clone(), name.to_string()));
                }
            }
            if cs.len() == 1 {
                return Some((cs[0].clone(), name.to_string()));
            }
        }
        None
    };

    // Explicit struct-literal field bindings (disambiguates multiple SweepEffect<SameArgs> fields like ProcessInterestEod::{capture, calculator}!)
    for (cname, fb) in &field_bindings {
        if let Some(tgt) = resolve_effect_or_sweep(cname, &fb.effect_struct) {
            handle_field_to_effect.insert(
                (cname.clone(), fb.owner_struct.clone(), fb.field_name.clone()),
                tgt,
            );
        }
    }

    // Indirect `register*()` return bindings (e.g. `let catch_up = effects::register_catch_up_sweep(...)`)
    let mut reg_by_stem_fn: BTreeMap<(String, String, String), (String, String)> = BTreeMap::new();
    let mut reg_by_fn: BTreeMap<(String, String), (String, String)> = BTreeMap::new();
    let mut reg_by_fn_global: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (rc, reg) in &host_regs {
        if let Some(ekey) = resolve_effect_or_sweep(rc, &reg.effect_struct) {
            reg_by_stem_fn
                .entry((rc.clone(), reg.file_stem.clone(), reg.fn_name.clone()))
                .or_insert_with(|| ekey.clone());
            if reg.fn_name != "register" && reg.fn_name != "init" && reg.fn_name != "new" {
                reg_by_fn
                    .entry((rc.clone(), reg.fn_name.clone()))
                    .or_insert_with(|| ekey.clone());
                let g = reg_by_fn_global.entry(reg.fn_name.clone()).or_default();
                if !g.contains(&ekey) {
                    g.push(ekey);
                }
            }
        }
    }
    for (cname, fcb) in &field_call_bindings {
        if handle_field_to_effect.contains_key(&(
            cname.clone(),
            fcb.owner_struct.clone(),
            fcb.field_name.clone(),
        )) {
            continue;
        }
        let mut resolved = None;
        if let Some(cmod) = &fcb.callee_mod {
            resolved = reg_by_stem_fn
                .get(&(cname.clone(), cmod.clone(), fcb.callee_fn.clone()))
                .cloned();
            if resolved.is_none()
                && let Some(deps) = crate_deps.get(cname)
            {
                for d in deps {
                    if let Some(hit) =
                        reg_by_stem_fn.get(&(d.clone(), cmod.clone(), fcb.callee_fn.clone()))
                    {
                        resolved = Some(hit.clone());
                        break;
                    }
                }
            }
        }
        if resolved.is_none() {
            resolved = reg_by_fn
                .get(&(cname.clone(), fcb.callee_fn.clone()))
                .cloned();
        }
        if resolved.is_none()
            && let Some(g) = reg_by_fn_global.get(&fcb.callee_fn)
            && g.len() == 1
        {
            resolved = Some(g[0].clone());
        }
        if let Some(tgt) = resolved {
            handle_field_to_effect.insert(
                (cname.clone(), fcb.owner_struct.clone(), fcb.field_name.clone()),
                tgt,
            );
        }
    }
    // Second pass for field_call_bindings: inherit from sub-component getter in same crate (e.g. `let interest_accruals = facilities.interest_accruals().clone()`)
    for (cname, fcb) in &field_call_bindings {
        if handle_field_to_effect.contains_key(&(
            cname.clone(),
            fcb.owner_struct.clone(),
            fcb.field_name.clone(),
        )) {
            continue;
        }
        let mut cands: Vec<(String, String)> = handle_field_to_effect
            .iter()
            .filter(|((c, owner, f), _)| {
                c == cname && owner != &fcb.owner_struct && f == &fcb.callee_fn
            })
            .map(|(_, v)| v.clone())
            .collect();
        cands.sort();
        cands.dedup();
        if cands.len() == 1 {
            handle_field_to_effect.insert(
                (cname.clone(), fcb.owner_struct.clone(), fcb.field_name.clone()),
                cands[0].clone(),
            );
        }
    }
    // Second pass: resolve fields whose type is a thin `*Spawner` struct (e.g. `ProviderReconciliationSpawner`)
    for (cname, st) in struct_types {
        for (fname, fty) in &st.fields {
            let bare = fty.rsplit("::").next().unwrap_or(fty);
            if bare.ends_with("Spawner") {
                if let Some(tgt) = spawner_struct_to_effect
                    .get(&(cname.clone(), bare.to_string()))
                    .or_else(|| {
                        spawner_struct_to_effect
                            .iter()
                            .find(|((_, s), _)| s == bare)
                            .map(|(_, v)| v)
                    })
                {
                    handle_field_to_effect
                        .entry((cname.clone(), st.struct_name.clone(), fname.clone()))
                        .or_insert_with(|| tgt.clone());
                }
            }
        }
    }

    // 4. Match HostRegFacts to Effects (and pair Sweeps!)
    let mut host_by_effect: BTreeMap<(String, String), (EffectHostKind, EffectHostMeta)> =
        BTreeMap::new();
    let mut paired_sweeps: BTreeSet<(String, String)> = BTreeSet::new();

    for (reg_crate, reg) in &host_regs {
        let Some(eff_key) = resolve_effect_by_name(reg_crate, &reg.effect_struct) else {
            continue;
        };
        sourcemap.record(
            format!("effect_host:{}::{}", eff_key.0, eff_key.1),
            reg.loc.clone(),
        );
        let entry = host_by_effect
            .entry(eff_key.clone())
            .or_insert_with(|| (reg.host_kind, EffectHostMeta::default()));
        // Prefer non-Synchronous host when an effect is registered on both Job/Batch/Sweep and Synchronous
        if reg.host_kind != EffectHostKind::Synchronous {
            entry.0 = reg.host_kind;
        }
        if let Some(mc) = &reg.max_concurrent {
            entry.1.max_concurrent = Some(mc.clone());
        }
        if let Some(sw_name) = &reg.sweep_struct {
            entry.1.sweep_struct = Some(sw_name.clone());
            // Find matching SweepImplFact
            let sw_key = if sweep_facts.contains_key(&(reg_crate.clone(), sw_name.clone())) {
                Some((reg_crate.clone(), sw_name.clone()))
            } else if sweep_facts.contains_key(&(eff_key.0.clone(), sw_name.clone())) {
                Some((eff_key.0.clone(), sw_name.clone()))
            } else if let Some(cs) = sweep_by_short.get(sw_name)
                && cs.len() == 1
            {
                Some((cs[0].clone(), sw_name.clone()))
            } else {
                None
            };
            if let Some(sk) = sw_key {
                if let Some(sf) = sweep_facts.get(&sk) {
                    entry.1.sweep_item = sf.item.clone();
                    entry.1.sweep_shard = sf.shard.clone();
                }
                paired_sweeps.insert(sk);
            }
        }
    }

    let mut ext_io_set: BTreeSet<(String, Option<String>, String)> = BTreeSet::new();
    let mut ext_io_crates: BTreeSet<String> = BTreeSet::new();
    for (ec, ef) in external_io_methods {
        ext_io_crates.insert(ec.clone());
        ext_io_set.insert((ec.clone(), ef.owner_type.clone(), ef.fn_name.clone()));
    }

    let rctx = EffResolveCtx {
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
        eff_facts: &eff_facts,
        eff_by_short: &eff_by_short,
        handle_field_to_effect: &handle_field_to_effect,
        spawner_struct_to_effect: &spawner_struct_to_effect,
        method_ret: &method_ret,
        free_fn_ret: &free_fn_ret,
        helper_fn_facts: &helper_fn_facts,
    };

    // 5. Build EffectModels from impl Effect
    let mut built_effects: BTreeMap<(String, String), EffectModel> = BTreeMap::new();

    for (key, ef) in &eff_facts {
        let (cname, ename) = key;
        sourcemap.record(format!("effect:{cname}::{ename}"), ef.loc.clone());

        let (mut host, mut meta) = host_by_effect
            .get(key)
            .cloned()
            .unwrap_or_else(|| (EffectHostKind::Unregistered, EffectHostMeta::default()));

        // Attach JobEffectArgs metadata if present
        if let Some(aid) = &ef.args_ident
            && let Some(ja) = job_args_by_crate
                .get(&(cname.clone(), aid.clone()))
                .or_else(|| job_args_by_short.get(aid))
        {
            if host == EffectHostKind::Unregistered {
                host = EffectHostKind::Job;
            }
            if meta.queue.is_none() {
                meta.queue = ja.queue.clone();
            }
            if meta.key.is_none() {
                meta.key = ja.key.clone();
            }
            if meta.dedup_key.is_none() {
                meta.dedup_key = ja.dedup_key.clone();
            }
        }
        if host == EffectHostKind::Unregistered && ef.inherits.is_some() {
            host = EffectHostKind::SubEffect;
        }

        // Build ordered EffectStages from stage_markers + FnCallFact calls + loose_authz + wakes + sub_effects
        let mut stages: Vec<(usize, EffectStage)> = ef
            .stage_markers
            .iter()
            .map(|m| {
                (
                    m.start_line,
                    EffectStage {
                        kind: m.kind,
                        authz: m.authz.clone(),
                        steps: Vec::new(),
                    },
                )
            })
            .collect();
        stages.sort_by_key(|(ln, _)| *ln);
        if stages.is_empty() {
            let default_kind = if ef.io == EffectIo::WithIo {
                EffectStageKind::Io
            } else {
                EffectStageKind::Tx
            };
            stages.push((
                ef.loc.start_line,
                EffectStage {
                    kind: default_kind,
                    authz: Vec::new(),
                    steps: Vec::new(),
                },
            ));
        }

        let stage_idx_for_line = |stages: &[(usize, EffectStage)], line: usize| -> usize {
            let mut chosen = 0usize;
            for (idx, (sln, _)) in stages.iter().enumerate() {
                if line >= *sln {
                    chosen = idx;
                }
            }
            chosen
        };

        for (line, a) in &ef.loose_authz {
            let idx = stage_idx_for_line(&stages, *line);
            if !stages[idx].1.authz.contains(a) {
                stages[idx].1.authz.push(a.clone());
            }
        }

        // Resolve calls inside Effect::run
        if let Some(run_fact) = effect_run_facts.get(key) {
            let mut visited = BTreeSet::new();
            visited.insert("run".to_string());
            let resolved_calls = rctx.extract_calls_with_lines(cname, ename, run_fact, 0, &mut visited);
            for (line, step) in resolved_calls {
                let idx = stage_idx_for_line(&stages, line);
                push_unique(&mut stages[idx].1.steps, step);
            }
        }

        for (line, eff_target) in &ef.sub_effects {
            let idx = stage_idx_for_line(&stages, *line);
            let resolved = rctx.resolve_effect_name(cname, eff_target);
            let (tc, tname) = match resolved {
                Some((c, n)) => (if c != *cname { Some(c) } else { None }, n),
                None => (None, eff_target.clone()),
            };
            push_unique(
                &mut stages[idx].1.steps,
                ServiceCallStep {
                    kind: ServiceStepKind::SubEffectCall,
                    target_crate: tc,
                    target: tname,
                    method: "run".to_string(),
                },
            );
        }

        for (line, wake_desc) in &ef.wakes {
            let idx = stage_idx_for_line(&stages, *line);
            push_unique(
                &mut stages[idx].1.steps,
                ServiceCallStep {
                    kind: ServiceStepKind::Wake,
                    target_crate: None,
                    target: "Wake".to_string(),
                    method: wake_desc.clone(),
                },
            );
        }

        // If paired with a Sweep struct, prepend the sweep's shards/page steps & authz cleanly
        if let Some(sw_name) = &meta.sweep_struct {
            let own = (cname.clone(), sw_name.clone());
            let sw_key = sweep_facts
                .keys()
                .find(|k| **k == own)
                .or_else(|| {
                    sweep_facts.keys().find(|(sc, sn)| {
                        sn == sw_name && (sc == cname || paired_sweeps.contains(&(sc.clone(), sn.clone())))
                    })
                })
                .cloned();
            if let Some(sk) = sw_key {
                if let Some(sf) = sweep_facts.get(&sk) {
                    for a in &sf.authz {
                        if !stages[0].1.authz.contains(a) {
                            stages[0].1.authz.push(a.clone());
                        }
                    }
                }
                if let Some(sfacts) = sweep_fn_facts.get(&sk) {
                    for sfact in sfacts {
                        let mut vis_set = BTreeSet::new();
                        for (_, step) in rctx.extract_calls_with_lines(&sk.0, &sk.1, sfact, 0, &mut vis_set) {
                            push_unique(&mut stages[0].1.steps, step);
                        }
                    }
                }
            }
        }

        // Drop empty stages only if at least one non-empty stage exists
        let mut final_stages: Vec<EffectStage> = stages.into_iter().map(|(_, s)| s).collect();
        if final_stages.len() > 1 {
            let non_empty: Vec<EffectStage> = final_stages
                .iter()
                .filter(|s| !s.authz.is_empty() || !s.steps.is_empty())
                .cloned()
                .collect();
            if !non_empty.is_empty() {
                final_stages = non_empty;
            }
        }

        built_effects.insert(
            key.clone(),
            EffectModel {
                name: ename.clone(),
                effect_name: ef.effect_name.clone(),
                vis: ef.vis,
                host,
                host_meta: if meta.is_empty() { None } else { Some(meta) },
                io: ef.io,
                pause: ef.pause,
                inherits: ef.inherits.clone(),
                args: ef.args.clone(),
                done: ef.done.clone(),
                rejection: ef.rejection.clone(),
                scope_bounds: ef.scope_bounds.clone(),
                stages: final_stages,
                spawner_struct: None,
                on_spawn: Vec::new(),
                run_flow: ef.run_flow.clone(),
                consts: ef.consts.clone(),
                triggered_by: Vec::new(),
                called_by: Vec::new(),
            },
        );
    }

    // 6. Add standalone unpaired `impl Sweep` structs (e.g. generic cross-crate sweep wrappers like `AltCreditRevaluationSweep`)
    for (key, sf) in &sweep_facts {
        if paired_sweeps.contains(key) || built_effects.contains_key(key) {
            continue;
        }
        let (cname, sname) = key;
        sourcemap.record(format!("effect:{cname}::{sname}"), sf.loc.clone());

        let mut steps = Vec::new();
        if let Some(sfacts) = sweep_fn_facts.get(key) {
            for sfact in sfacts {
                let mut vis_set = BTreeSet::new();
                for (_, st) in rctx.extract_calls_with_lines(cname, sname, sfact, 0, &mut vis_set) {
                    push_unique(&mut steps, st);
                }
            }
        }

        let meta = EffectHostMeta {
            sweep_item: sf.item.clone(),
            sweep_shard: sf.shard.clone(),
            ..Default::default()
        };

        built_effects.insert(
            key.clone(),
            EffectModel {
                name: sname.clone(),
                effect_name: sf.effect_name.clone(),
                vis: sf.vis,
                host: EffectHostKind::Sweep,
                host_meta: if meta.is_empty() { None } else { Some(meta) },
                io: EffectIo::DbOnly,
                pause: EffectPause::NeverPauses,
                inherits: None,
                args: sf.args.clone(),
                done: None,
                rejection: None,
                scope_bounds: Vec::new(),
                stages: vec![EffectStage {
                    kind: EffectStageKind::Tx,
                    authz: sf.authz.clone(),
                    steps,
                }],
                spawner_struct: None,
                on_spawn: Vec::new(),
                run_flow: Vec::new(),
                consts: Vec::new(),
                triggered_by: Vec::new(),
                called_by: Vec::new(),
            },
        );
    }

    // 7. Upgrade `JobSpawn` and `SubEffectCall` targets on existing ServiceMethodModels using our resolved Effect map!
    for (cname, cm) in &mut atlas.crates {
        for (sname, svc) in &mut cm.services {
            for m in svc
                .operations
                .values_mut()
                .chain(svc.queries.values_mut())
            {
                for st in &mut m.steps {
                    if st.kind == ServiceStepKind::JobSpawn {
                        if let Some((ec, en)) = handle_field_to_effect
                            .get(&(cname.clone(), sname.clone(), st.target.clone()))
                            .or_else(|| {
                                spawner_struct_to_effect.get(&(cname.clone(), st.target.clone()))
                            })
                            .or_else(|| {
                                spawner_struct_to_effect
                                    .iter()
                                    .find(|((_, sp), _)| sp == &st.target)
                                    .map(|(_, v)| v)
                            })
                        {
                            st.target_crate = if ec != cname { Some(ec.clone()) } else { None };
                            st.target = en.clone();
                        }
                    } else if st.kind == ServiceStepKind::SubEffectCall
                        && st.target_crate.is_none()
                        && let Some((ec, en)) = rctx.resolve_effect_name(cname, &st.target)
                    {
                        st.target_crate = if &ec != cname { Some(ec) } else { None };
                        st.target = en;
                    }
                }
            }
        }
    }

    // 8. Populate `called_by` on every EffectModel (facades calling SyncEffect, services/effects spawning JobEffect, callers calling SubEffect)
    let mut callers_by_effect: BTreeMap<(String, String), BTreeSet<EntityCaller>> =
        BTreeMap::new();

    // 8a. From ServiceMethodModel.steps (JobSpawn / SubEffectCall)
    for (cname, cm) in &atlas.crates {
        for (sname, svc) in &cm.services {
            for (mname, m) in svc.operations.iter().chain(svc.queries.iter()) {
                for st in &m.steps {
                    if matches!(
                        st.kind,
                        ServiceStepKind::JobSpawn | ServiceStepKind::SubEffectCall
                    ) {
                        let tc = st.target_crate.as_deref().unwrap_or(cname.as_str()).to_string();
                        if built_effects.contains_key(&(tc.clone(), st.target.clone())) {
                            callers_by_effect
                                .entry((tc, st.target.clone()))
                                .or_default()
                                .insert(EntityCaller {
                                    caller_crate: cname.clone(),
                                    caller_kind: "service".to_string(),
                                    caller_name: format!("{sname}::{mname}"),
                                    method: st.method.clone(),
                                });
                        }
                    }
                }
            }
        }
    }

    // 8b. From EffectModel.stages (JobSpawn / SubEffectCall)
    for ((ec, en), eff) in &built_effects {
        for stage in &eff.stages {
            for st in &stage.steps {
                if matches!(
                    st.kind,
                    ServiceStepKind::JobSpawn | ServiceStepKind::SubEffectCall
                ) {
                    let tc = st.target_crate.as_deref().unwrap_or(ec.as_str()).to_string();
                    if built_effects.contains_key(&(tc.clone(), st.target.clone()))
                        && !(tc == *ec && st.target == *en)
                    {
                        callers_by_effect
                            .entry((tc, st.target.clone()))
                            .or_default()
                            .insert(EntityCaller {
                                caller_crate: ec.clone(),
                                caller_kind: "effect".to_string(),
                                caller_name: en.clone(),
                                method: st.method.clone(),
                            });
                    }
                }
            }
        }
    }

    // 8c. From all fn_calls across the repo calling `.execute()` / `.spawn*()` / `.run()` on SynchronousEffect / JobEffect / *Spawner fields
    for (cname, fact) in fn_calls {
        let Some(owner) = &fact.owner_type else {
            continue;
        };
        let caller_kind = if service_set.contains(&(cname.clone(), owner.clone())) {
            "service".to_string()
        } else if built_effects.contains_key(&(cname.clone(), owner.clone())) {
            "effect".to_string()
        } else {
            fact.caller_kind.clone()
        };
        let caller_name = if caller_kind == "effect" && fact.fn_name == "run" {
            owner.clone()
        } else if matches!(caller_kind.as_str(), "mutation" | "query" | "subscription") {
            fact.fn_name.clone()
        } else {
            format!("{owner}::{}", fact.fn_name)
        };

        for call in &fact.calls {
            let RawCall::Chain(chain, _) = call else {
                continue;
            };
            if !matches!(chain.base, ReceiverBase::SelfRef) {
                continue;
            }
            if let Some(ChainStep::Field(f)) = chain.steps.first()
                && let Some(target_eff) =
                    handle_field_to_effect.get(&(cname.clone(), owner.clone(), f.clone()))
            {
                let invoked_method = chain.steps.iter().find_map(|s| match s {
                    ChainStep::Method(m)
                        if matches!(
                            m.as_str(),
                            "execute"
                                | "run"
                                | "spawn"
                                | "spawn_in_op"
                                | "spawn_all"
                                | "spawn_all_in_op"
                                | "persist_and_queue"
                                | "persist_and_queue_in_op"
                                | "subscribe"
                                | "subscribe_in_op"
                                | "call"
                        ) || m.starts_with("spawn_") =>
                    {
                        Some(m.clone())
                    }
                    _ => None,
                });
                if let Some(im) = invoked_method
                    && built_effects.contains_key(target_eff)
                    && !(target_eff.0 == *cname && target_eff.1 == *owner)
                {
                    callers_by_effect
                        .entry(target_eff.clone())
                        .or_default()
                        .insert(EntityCaller {
                            caller_crate: cname.clone(),
                            caller_kind: caller_kind.clone(),
                            caller_name: caller_name.clone(),
                            method: im,
                        });
                }
            }
        }
    }

    // 8d. Attach Event Triggers (`OutboxTrigger` / `EphemeralTrigger` / `KeyedSubscription`) onto target Effects
    let mut subscriber_to_effect: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (ekey, eff) in &built_effects {
        if let Some(en) = &eff.effect_name {
            subscriber_to_effect.insert(en.clone(), ekey.clone());
        }
    }

    for (tcrate, trig) in &trigger_impls {
        let target_eff = trigger_to_effect
            .get(&(tcrate.clone(), trig.trigger_struct.clone()))
            .or_else(|| trigger_short_to_effect.get(&trig.trigger_struct))
            .cloned()
            .or_else(|| {
                trig.args_ident
                    .as_deref()
                    .and_then(|aid| resolve_effect_by_args(tcrate, aid, None))
            })
            .or_else(|| {
                trig.subscriber
                    .as_deref()
                    .and_then(|sub| subscriber_to_effect.get(sub).cloned())
            });
        if let Some(ekey) = target_eff
            && let Some(eff) = built_effects.get_mut(&ekey)
        {
            let et = EffectTrigger {
                trigger_struct: trig.trigger_struct.clone(),
                subscriber: trig.subscriber.clone(),
                events: trig.events.clone(),
                flow: trig.flow.clone(),
            };
            if !eff.triggered_by.contains(&et) {
                eff.triggered_by.push(et);
            }
            sourcemap.record(
                format!("trigger:{}::{}::{}", ekey.0, ekey.1, trig.trigger_struct),
                trig.loc.clone(),
            );
        }
    }

    // 8d-2. Attach `impl EffectSpawner` (`on_spawn`) onto matching EffectModels
    for (scrate, sp) in &spawner_impls {
        let target_key = sp
            .target_effect
            .as_ref()
            .and_then(|te| {
                if built_effects.contains_key(&(scrate.clone(), te.clone())) {
                    Some((scrate.clone(), te.clone()))
                } else {
                    built_effects
                        .keys()
                        .find(|(_, en)| en == te)
                        .cloned()
                }
            })
            .or_else(|| {
                built_effects
                    .keys()
                    .find(|(c, en)| c == scrate && sp.spawner_struct.ends_with(en.as_str()))
                    .cloned()
            });
        if let Some(ekey) = target_key
            && let Some(eff) = built_effects.get_mut(&ekey)
        {
            eff.spawner_struct = Some(sp.spawner_struct.clone());
            eff.on_spawn = sp.on_spawn.clone();
            sourcemap.record(
                format!("spawner:{}::{}::{}", ekey.0, ekey.1, sp.spawner_struct),
                sp.loc.clone(),
            );
        }
    }

    // 8e. Build Process Plans (`EodPlan`, `PiiErasurePlan`) and link phase Effects back to their orchestrator!
    let mut crate_str_consts: BTreeMap<(String, String), String> = BTreeMap::new();
    for (sc, k, v) in str_consts {
        crate_str_consts.insert((sc, k), v);
    }

    let mut phase_def_by_fn: BTreeMap<String, Vec<(String, PhaseDefFact)>> = BTreeMap::new();
    let mut phase_def_by_name: BTreeMap<String, (String, PhaseDefFact)> = BTreeMap::new();
    for (pcrate, mut pd) in phase_defs {
        let tail = pd
            .phase_name
            .rsplit("::")
            .next()
            .unwrap_or(&pd.phase_name)
            .to_string();
        if let Some(resolved_const) = crate_str_consts.get(&(pcrate.clone(), tail)) {
            pd.phase_name = resolved_const.clone();
        }
        phase_def_by_fn
            .entry(pd.fn_name.clone())
            .or_default()
            .push((pcrate.clone(), pd.clone()));
        phase_def_by_name.insert(pd.phase_name.clone(), (pcrate, pd));
    }

    let plan_call_by_fn: BTreeMap<String, Vec<String>> = plan_calls
        .into_iter()
        .map(|(_, pc)| (pc.fn_name, pc.arg_methods))
        .collect();

    let resolve_phase_handle = |pcrate: &str, pd: &PhaseDefFact| -> Option<(String, String)> {
        if let Some(owner) = &pd.owner_struct {
            let mut cur_crate = pcrate.to_string();
            let mut cur_ty = owner.clone();
            for seg in pd.handle_chain.iter().skip(1) {
                if let Some(eff) =
                    handle_field_to_effect.get(&(cur_crate.clone(), cur_ty.clone(), seg.clone()))
                {
                    return Some(eff.clone());
                }
                if let Some(ft) = rctx.lookup_field(&cur_crate, &cur_ty, seg) {
                    if let Some((nc, nt)) = rctx.resolve_type(&cur_crate, &ft, &BTreeMap::new()) {
                        cur_crate = nc;
                        cur_ty = nt;
                        continue;
                    }
                }
                if let Some(ret) = method_ret.get(&(cur_crate.clone(), cur_ty.clone(), seg.clone()))
                {
                    if let Some(eff) = resolve_effect_by_name(&cur_crate, ret) {
                        return Some(eff);
                    }
                    if let Some((nc, nt)) = rctx.resolve_type(&cur_crate, ret, &BTreeMap::new()) {
                        cur_crate = nc;
                        cur_ty = nt;
                        continue;
                    }
                }
                // Check if getter method on cur_ty directly returns a handle field of cur_ty
                if let Some(hfact) = helper_fn_facts.get(&(cur_crate.clone(), cur_ty.clone(), seg.clone())) {
                    for call in &hfact.calls {
                        if let RawCall::Chain(ch, _) = call
                            && matches!(ch.base, ReceiverBase::SelfRef)
                            && let Some(ChainStep::Field(f)) = ch.steps.first()
                            && let Some(eff) =
                                handle_field_to_effect.get(&(cur_crate.clone(), cur_ty.clone(), f.clone()))
                        {
                            return Some(eff.clone());
                        }
                    }
                }
            }
            // Fallback: check if phase_name matches any effect's `effect_name` suffix
            let snake = pd.phase_name.replace('-', "_");
            for ((ec, en), eff) in &built_effects {
                if ec == pcrate
                    && eff
                        .effect_name
                        .as_deref()
                        .is_some_and(|n| n.ends_with(&pd.phase_name) || n.ends_with(&snake))
                {
                    return Some((ec.clone(), en.clone()));
                }
            }
        }
        None
    };

    for (pl_crate, pb) in &plan_builders {
        sourcemap.record(format!("plan::{}", pb.plan_name), pb.loc.clone());
        let call_args = plan_call_by_fn.get(&pb.fn_name);
        let mut var_to_phase_name: BTreeMap<String, String> = BTreeMap::new();
        let mut raw_resolved: Vec<(String, bool, Option<(String, String)>, Vec<String>)> =
            Vec::new();

        for (idx, ph) in pb.phases.iter().enumerate() {
            let mut canonical_name = ph
                .phase_name
                .clone()
                .unwrap_or_else(|| ph.var_name.replace('_', "-"));
            let mut blocking = true;
            let mut target_eff: Option<(String, String)> = None;

            if let Some(aid) = &ph.args_ident {
                target_eff = resolve_effect_by_args(pl_crate, aid, None);
            } else {
                // Match via build_eod_plan positional arg method name or kebab-case phase_name
                let matched_pd = call_args
                    .and_then(|args| args.get(idx))
                    .and_then(|mname| {
                        let list = phase_def_by_fn.get(mname)?;
                        if list.len() == 1 {
                            Some(list[0].clone())
                        } else {
                            // Disambiguate credit vs alt-credit by var_name prefix
                            let want_alt = ph.var_name.contains("alt_credit");
                            list.iter()
                                .find(|(c, _)| c.contains("alt-credit") == want_alt)
                                .cloned()
                                .or_else(|| list.first().cloned())
                        }
                    })
                    .or_else(|| phase_def_by_name.get(&canonical_name).cloned());

                if let Some((pcrate, pd)) = matched_pd {
                    canonical_name = pd.phase_name.clone();
                    blocking = pd.blocking;
                    target_eff = resolve_phase_handle(&pcrate, &pd);
                }
            }

            var_to_phase_name.insert(ph.var_name.clone(), canonical_name.clone());
            raw_resolved.push((canonical_name, blocking, target_eff, ph.after_vars.clone()));
        }

        let (orch_crate, orch_effect) = if pb.plan_name == "EodPlan" {
            let hit = resolve_effect_by_name(pl_crate, "EodProcessManager");
            (hit.as_ref().map(|(c, _)| c.clone()), hit.map(|(_, e)| e))
        } else if pb.plan_name == "PiiErasurePlan" {
            let hit = resolve_effect_by_name(pl_crate, "PiiErasureProcessManager");
            (hit.as_ref().map(|(c, _)| c.clone()), hit.map(|(_, e)| e))
        } else {
            (None, None)
        };

        let mut phases = Vec::new();
        for (pname, blocking, target_eff, after_vars) in raw_resolved {
            let after: Vec<String> = after_vars
                .iter()
                .map(|v| {
                    var_to_phase_name
                        .get(v)
                        .cloned()
                        .unwrap_or_else(|| v.replace('_', "-"))
                })
                .collect();

            if let (Some((ec, en)), Some(oc), Some(oe)) =
                (&target_eff, &orch_crate, &orch_effect)
                && built_effects.contains_key(&(ec.clone(), en.clone()))
            {
                callers_by_effect
                    .entry((ec.clone(), en.clone()))
                    .or_default()
                    .insert(EntityCaller {
                        caller_crate: oc.clone(),
                        caller_kind: "effect".to_string(),
                        caller_name: oe.clone(),
                        method: pname.clone(),
                    });
            }

            phases.push(PlanPhaseModel {
                name: pname,
                blocking,
                effect_crate: target_eff.as_ref().map(|(c, _)| c.clone()),
                effect: target_eff.map(|(_, e)| e),
                after,
            });
        }

        atlas.plans.insert(
            pb.plan_name.clone(),
            ProcessPlanModel {
                name: pb.plan_name.clone(),
                crate_name: pl_crate.clone(),
                orchestrator_crate: orch_crate,
                orchestrator_effect: orch_effect,
                phases,
            },
        );
    }

    // 9. Attach built effects onto CrateModel.effects
    for ((cname, ename), mut eff) in built_effects {
        if let Some(callers) = callers_by_effect.remove(&(cname.clone(), ename.clone())) {
            eff.called_by = callers.into_iter().collect();
        }
        if let Some(cm) = atlas.crates.get_mut(&cname) {
            cm.effects.insert(ename, eff);
        }
    }

    handle_field_to_effect
}

struct EffResolveCtx<'a> {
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
    service_public_methods: &'a BTreeMap<(String, String), BTreeSet<String>>,
    ext_io_set: &'a BTreeSet<(String, Option<String>, String)>,
    ext_io_crates: &'a BTreeSet<String>,
    eff_facts: &'a BTreeMap<(String, String), EffectImplFact>,
    eff_by_short: &'a BTreeMap<String, Vec<String>>,
    handle_field_to_effect: &'a BTreeMap<(String, String, String), (String, String)>,
    spawner_struct_to_effect: &'a BTreeMap<(String, String), (String, String)>,
    method_ret: &'a BTreeMap<(String, String, String), String>,
    free_fn_ret: &'a BTreeMap<(String, String), String>,
    helper_fn_facts: &'a BTreeMap<(String, String, String), &'a FnCallFact>,
}

impl EffResolveCtx<'_> {
    fn has_own(&self, c: &str, t: &str, m: &str) -> bool {
        self.service_public_methods
            .get(&(c.to_string(), t.to_string()))
            .is_some_and(|x| x.contains(m))
            || self
                .entity_method_kind
                .contains_key(&(c.to_string(), t.to_string(), m.to_string()))
    }

    fn resolve_effect_name(&self, from_crate: &str, name: &str) -> Option<(String, String)> {
        if self
            .eff_facts
            .contains_key(&(from_crate.to_string(), name.to_string()))
        {
            return Some((from_crate.to_string(), name.to_string()));
        }
        if let Some(cs) = self.eff_by_short.get(name) {
            if let Some(deps) = self.crate_deps.get(from_crate) {
                let matched: Vec<&String> = cs.iter().filter(|c| deps.contains(*c)).collect();
                if matched.len() == 1 {
                    return Some((matched[0].clone(), name.to_string()));
                }
            }
            if cs.len() == 1 {
                return Some((cs[0].clone(), name.to_string()));
            }
        }
        None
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
                    } else if is_passthrough(name) && !self.has_own(&cur_crate, &cur_ty, name) {
                        continue;
                    } else {
                        return None;
                    }
                }
            }
        }
        Some((cur_crate, cur_ty))
    }

    fn extract_calls_with_lines(
        &self,
        cname: &str,
        owner: &str,
        fact: &FnCallFact,
        depth: usize,
        visited: &mut BTreeSet<String>,
    ) -> Vec<(usize, ServiceCallStep)> {
        if depth > 6 {
            return Vec::new();
        }
        let locals = self.infer_locals(cname, fact);
        let mut out: Vec<(usize, ServiceCallStep)> = Vec::new();

        for call in &fact.calls {
            match call {
                RawCall::AssocCall {
                    type_name,
                    method,
                    has_permit,
                    loc,
                } => {
                    if let Some((tc, real_ty)) = self.resolve_type(cname, type_name, &fact.imports)
                    {
                        let target_crate = if tc != cname { Some(tc.clone()) } else { None };
                        if let Some(ename) =
                            self.builder_to_entity.get(&(tc.clone(), real_ty.clone()))
                        {
                            out.push((
                                loc.start_line,
                                ServiceCallStep {
                                    kind: ServiceStepKind::EntityCreate,
                                    target_crate,
                                    target: ename.clone(),
                                    method: "create".to_string(),
                                },
                            ));
                        } else if self.entity_set.contains(&(tc.clone(), real_ty.clone())) {
                            let kind = self
                                .entity_method_kind
                                .get(&(tc.clone(), real_ty.clone(), method.clone()))
                                .copied()
                                .unwrap_or(ServiceStepKind::EntityQuery);
                            out.push((
                                loc.start_line,
                                ServiceCallStep {
                                    kind,
                                    target_crate,
                                    target: real_ty,
                                    method: method.clone(),
                                },
                            ));
                        } else if (*has_permit && self.ext_io_crates.contains(&tc))
                            || self.ext_io_set.contains(&(
                                tc.clone(),
                                Some(real_ty.clone()),
                                method.clone(),
                            ))
                        {
                            out.push((
                                loc.start_line,
                                ServiceCallStep {
                                    kind: ServiceStepKind::ExternalIo,
                                    target_crate,
                                    target: real_ty,
                                    method: method.clone(),
                                },
                            ));
                        }
                    }
                }
                RawCall::Chain(chain, loc) => {
                    self.collect_chain_steps(
                        cname,
                        owner,
                        &fact.imports,
                        &locals,
                        chain,
                        loc.start_line,
                        depth,
                        visited,
                        &mut out,
                    );
                }
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_chain_steps(
        &self,
        cname: &str,
        owner: &str,
        imports: &BTreeMap<String, (String, String)>,
        locals: &BTreeMap<String, (String, String)>,
        chain: &RawChain,
        line: usize,
        depth: usize,
        visited: &mut BTreeSet<String>,
        out: &mut Vec<(usize, ServiceCallStep)>,
    ) {
        // Direct check: `self.<handle_field>.spawn*` / `.persist_and_queue*` / `.subscribe*` / `.execute`
        if matches!(chain.base, ReceiverBase::SelfRef)
            && let Some(ChainStep::Field(f)) = chain.steps.first()
            && let Some((ec, en)) = self.handle_field_to_effect.get(&(
                cname.to_string(),
                owner.to_string(),
                f.clone(),
            ))
            && let Some(m) = chain.steps.iter().find_map(|s| match s {
                ChainStep::Method(m)
                    if m == "spawn"
                        || m.starts_with("spawn_")
                        || m == "persist_and_queue"
                        || m == "persist_and_queue_in_op"
                        || m == "subscribe"
                        || m == "subscribe_in_op"
                        || m == "execute"
                        || m == "call" =>
                {
                    Some(m.clone())
                }
                _ => None,
            })
        {
            let kind = if m == "spawn"
                || m.starts_with("spawn_")
                || m == "persist_and_queue"
                || m == "persist_and_queue_in_op"
                || m == "subscribe"
                || m == "subscribe_in_op"
            {
                ServiceStepKind::JobSpawn
            } else {
                ServiceStepKind::SubEffectCall
            };
            out.push((
                line,
                ServiceCallStep {
                    kind,
                    target_crate: if ec != cname { Some(ec.clone()) } else { None },
                    target: en.clone(),
                    method: m,
                },
            ));
            return;
        }

        let (mut cur_crate, mut cur_ty) = match &chain.base {
            ReceiverBase::SelfRef => (cname.to_string(), owner.to_string()),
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
                    if is_passthrough(name) && !self.has_own(&cur_crate, &cur_ty, name) {
                        continue;
                    }
                    let target_crate = if cur_crate != cname {
                        Some(cur_crate.clone())
                    } else {
                        None
                    };

                    // Spawner / JobEffect / InboxEffect / SweepEffect / BatchEffect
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
                        let (tc, tgt) = self
                            .spawner_struct_to_effect
                            .get(&(cur_crate.clone(), cur_ty.clone()))
                            .map(|(ec, en)| {
                                (if ec != cname { Some(ec.clone()) } else { None }, en.clone())
                            })
                            .unwrap_or_else(|| (target_crate.clone(), cur_ty.clone()));
                        out.push((
                            line,
                            ServiceCallStep {
                                kind: ServiceStepKind::JobSpawn,
                                target_crate: tc,
                                target: tgt,
                                method: name.clone(),
                            },
                        ));
                        return;
                    }

                    // Ledger
                    if cur_ty.ends_with("Ledger") || cur_ty == "CalaLedger" {
                        out.push((
                            line,
                            ServiceCallStep {
                                kind: ServiceStepKind::LedgerCall,
                                target_crate,
                                target: cur_ty.clone(),
                                method: name.clone(),
                            },
                        ));
                        return;
                    }

                    // Repo
                    if let Some(ent_name) = self
                        .repo_to_entity
                        .get(&(cur_crate.clone(), cur_ty.clone()))
                    {
                        if matches!(
                            name.as_str(),
                            "create" | "create_in_op" | "create_all" | "create_all_in_op"
                        ) {
                            out.push((
                                line,
                                ServiceCallStep {
                                    kind: ServiceStepKind::EntityCreate,
                                    target_crate: target_crate.clone(),
                                    target: ent_name.clone(),
                                    method: name.clone(),
                                },
                            ));
                        } else if !matches!(name.as_str(), "new" | "pool") {
                            out.push((
                                line,
                                ServiceCallStep {
                                    kind: ServiceStepKind::RepoOp,
                                    target_crate: target_crate.clone(),
                                    target: cur_ty.clone(),
                                    method: name.clone(),
                                },
                            ));
                        }
                        cur_ty = ent_name.clone();
                        continue;
                    }

                    // Entity
                    if self.entity_set.contains(&(cur_crate.clone(), cur_ty.clone())) {
                        if let Some(kind) = self.entity_method_kind.get(&(
                            cur_crate.clone(),
                            cur_ty.clone(),
                            name.clone(),
                        )) {
                            out.push((
                                line,
                                ServiceCallStep {
                                    kind: *kind,
                                    target_crate: target_crate.clone(),
                                    target: cur_ty.clone(),
                                    method: name.clone(),
                                },
                            ));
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

                    // Service
                    if self.service_set.contains(&(cur_crate.clone(), cur_ty.clone())) {
                        if self
                            .service_public_methods
                            .get(&(cur_crate.clone(), cur_ty.clone()))
                            .is_some_and(|m| m.contains(name))
                        {
                            out.push((
                                line,
                                ServiceCallStep {
                                    kind: ServiceStepKind::ServiceCall,
                                    target_crate: target_crate.clone(),
                                    target: cur_ty.clone(),
                                    method: name.clone(),
                                },
                            ));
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

                    // Private helper on the same Effect struct
                    if cur_crate == cname
                        && cur_ty == owner
                        && visited.insert(name.clone())
                        && let Some(hfact) = self.helper_fn_facts.get(&(
                            cname.to_string(),
                            owner.to_string(),
                            name.clone(),
                        ))
                    {
                        for (_, st) in
                            self.extract_calls_with_lines(cname, owner, hfact, depth + 1, visited)
                        {
                            out.push((line, st));
                        }
                        return;
                    }

                    // Structural External I/O (`IoPermit`-gated lib method or `.permit()` call on external client)
                    if (self.ext_io_crates.contains(&cur_crate)
                        && (self.ext_io_set.contains(&(
                            cur_crate.clone(),
                            Some(cur_ty.clone()),
                            name.clone(),
                        )) || chain.has_permit))
                        || (is_last_step
                            && chain.has_permit
                            && crate::services::is_external_io_receiver(&cur_ty, name))
                    {
                        out.push((
                            line,
                            ServiceCallStep {
                                kind: ServiceStepKind::ExternalIo,
                                target_crate: target_crate.clone(),
                                target: cur_ty.clone(),
                                method: name.clone(),
                            },
                        ));
                        return;
                    }

                    // Follow method return type (e.g. `self.service.facilities().find_by_id(...)`)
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
}

fn push_unique(vec: &mut Vec<ServiceCallStep>, item: ServiceCallStep) {
    if !vec.contains(&item) {
        vec.push(item);
    }
}

fn is_passthrough(name: &str) -> bool {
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
            | "ctx"
            | "done"
    )
}
