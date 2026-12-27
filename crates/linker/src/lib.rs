use std::collections::{BTreeMap, BTreeSet};

use archetype_hooks::FileFacts;
use archetype_hooks::es_entity::{
    BranchRuleFact, CreationFragment, DerivedStateEffects, EntityImplFragment, ExtractedMethod,
    ExtractedValueMethod, HelperCall, HelperFnFact, RawEmittedEvent, RepoFragment,
    RepoImplFragment, ValueDefFact, ValueImplFact,
};
use archetype_ir::{
    CrateModel, CreationFieldModel, CreationModel, DomainAtlas, EmittedEvent, EntityModel,
    EntityPublicEvent, EventEnumModel, FieldChange, GuardRule, Layer, SourceLoc, SourceMap,
    ValueKind, ValueObjectModel, Visibility,
};
use archetype_loader::LoadedRepo;

mod callers;
mod effects;
mod event_order;
mod ingress;
mod ledger;
mod migrations;
mod services;
mod transitions;

pub fn link(repo: &LoadedRepo, facts: Vec<FileFacts>) -> (DomainAtlas, SourceMap) {
    link_internal(repo, facts, None)
}

/// Fast incremental linker for `diff`: skips symbolic transition exploration for
/// entities whose crate/module sources and referenced value types are byte-for-byte
/// identical between `base` and `head`, and builds both sides in parallel.
pub fn link_diff_pair(
    base_repo: &LoadedRepo,
    base_facts: Vec<FileFacts>,
    head_repo: &LoadedRepo,
    head_facts: Vec<FileFacts>,
) -> ((DomainAtlas, SourceMap), (DomainAtlas, SourceMap)) {
    let run_transitions_for =
        compute_entities_needing_transitions(base_repo, &base_facts, head_repo, &head_facts);

    std::thread::scope(|s| {
        let base_h =
            s.spawn(|| link_internal(base_repo, base_facts, Some(&run_transitions_for)));
        let head_h =
            s.spawn(|| link_internal(head_repo, head_facts, Some(&run_transitions_for)));
        (base_h.join().unwrap(), head_h.join().unwrap())
    })
}

/// Determine the exact set of `(crate_name, entity_name)` pairs that need symbolic
/// transition exploration during `diff`. An entity is skipped (on BOTH sides, symmetrically)
/// when neither its crate-local entity files nor any changed value/helper symbols referenced
/// by its module changed between `base` and `head`.
fn compute_entities_needing_transitions(
    base_repo: &LoadedRepo,
    base_facts: &[FileFacts],
    head_repo: &LoadedRepo,
    head_facts: &[FileFacts],
) -> BTreeSet<(String, String)> {
    let base_by_crate = group_crate_sources(base_repo);
    let head_by_crate = group_crate_sources(head_repo);

    // Map (crate, entity_name) -> defining file paths (across both base & head)
    let mut entity_dirs: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut dir_to_entities: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut changed_facts_by_file: BTreeMap<(String, String), Vec<&FileFacts>> = BTreeMap::new();

    for ff in base_facts.iter().chain(head_facts.iter()) {
        changed_facts_by_file
            .entry((ff.crate_name.clone(), ff.rel_path.clone()))
            .or_default()
            .push(ff);
        let dir = parent_dir(&ff.rel_path);
        for ent in &ff.entities {
            entity_dirs
                .entry((ff.crate_name.clone(), ent.name.clone()))
                .or_default()
                .insert(dir.clone());
            dir_to_entities
                .entry((ff.crate_name.clone(), dir.clone()))
                .or_default()
                .insert(ent.name.clone());
        }
        for imp in &ff.entity_impls {
            entity_dirs
                .entry((ff.crate_name.clone(), imp.struct_name.clone()))
                .or_default()
                .insert(dir.clone());
            dir_to_entities
                .entry((ff.crate_name.clone(), dir.clone()))
                .or_default()
                .insert(imp.struct_name.clone());
        }
    }

    let mut needed: BTreeSet<(String, String)> = BTreeSet::new();
    let all_crates: BTreeSet<&str> = base_by_crate
        .keys()
        .chain(head_by_crate.keys())
        .copied()
        .collect();

    for cname in all_crates {
        let empty: BTreeMap<&str, &str> = BTreeMap::new();
        let bf = base_by_crate.get(cname).unwrap_or(&empty);
        let hf = head_by_crate.get(cname).unwrap_or(&empty);
        if bf == hf {
            continue;
        }

        // Collect every changed `.rs` file in this crate
        let all_files: BTreeSet<&str> = bf.keys().chain(hf.keys()).copied().collect();
        let mut changed_files: Vec<&str> = Vec::new();
        for f in all_files {
            if f.ends_with(".rs") && bf.get(f) != hf.get(f) {
                changed_files.push(f);
            }
        }
        if changed_files.is_empty() {
            continue;
        }

        // Collect all entities in this crate and their source texts (for symbol reference checks)
        let crate_entities: Vec<String> = entity_dirs
            .keys()
            .filter(|(c, _)| c == cname)
            .map(|(_, e)| e.clone())
            .collect();
        if crate_entities.is_empty() {
            continue;
        }

        for cf in changed_files {
            let dir = parent_dir(cf);
            let ffs = changed_facts_by_file
                .get(&(cname.to_string(), cf.to_string()))
                .map(|v| v.as_slice())
                .unwrap_or(&[]);

            // 1. If the changed file directly touches specific entities (or sits in an entity's directory),
            //    mark only those entities!
            let mut directly_matched = false;
            if let Some(ents) = dir_to_entities.get(&(cname.to_string(), dir.clone())) {
                for e in ents {
                    needed.insert((cname.to_string(), e.clone()));
                }
                directly_matched = true;
            }
            for ff in ffs {
                for ent in &ff.entities {
                    needed.insert((cname.to_string(), ent.name.clone()));
                    directly_matched = true;
                }
                for imp in &ff.entity_impls {
                    needed.insert((cname.to_string(), imp.struct_name.clone()));
                    directly_matched = true;
                }
                for cr in &ff.entity_creations {
                    if let Some(e) = cr.builder_struct.strip_prefix("New") {
                        needed.insert((cname.to_string(), e.to_string()));
                        directly_matched = true;
                    }
                }
            }
            if directly_matched {
                continue;
            }

            // 2. Skip pure non-entity files (jobs, triggers, effects, services, outbox, ledger, repos, graphql)
            //    when they define no values or helper functions that an entity could invoke.
            let has_domain_types = ffs.iter().any(|ff| {
                !ff.events.is_empty()
                    || !ff.value_defs.is_empty()
                    || !ff.value_impls.is_empty()
                    || !ff.helper_fns.is_empty()
                    || !ff.branch_rules.is_empty()
            });
            if !has_domain_types {
                continue;
            }

            // 3. Shared value/helper file changed: mark any entity in this crate whose directory
            //    sources mention one of the changed type/helper names (or all if unnamed).
            let mut changed_names: BTreeSet<String> = BTreeSet::new();
            for ff in ffs {
                for (ev, _) in &ff.events {
                    changed_names.insert(ev.name.clone());
                }
                for vd in &ff.value_defs {
                    changed_names.insert(vd.name.clone());
                }
                for vi in &ff.value_impls {
                    changed_names.insert(vi.type_name.clone());
                }
                for h in &ff.helper_fns {
                    changed_names.insert(h.name.clone());
                }
            }

            for ename in &crate_entities {
                if changed_names.is_empty() {
                    needed.insert((cname.to_string(), ename.clone()));
                    continue;
                }
                let dirs = entity_dirs
                    .get(&(cname.to_string(), ename.clone()))
                    .cloned()
                    .unwrap_or_default();
                let referenced = hf.iter().chain(bf.iter()).any(|(p, src)| {
                    dirs.contains(&parent_dir(p))
                        && changed_names.iter().any(|sym| src.contains(sym.as_str()))
                });
                if referenced {
                    needed.insert((cname.to_string(), ename.clone()));
                }
            }
        }
    }

    needed
}

fn parent_dir(rel_path: &str) -> String {
    rel_path
        .rsplit_once('/')
        .map(|(d, _)| d.to_string())
        .unwrap_or_default()
}

fn group_crate_sources(repo: &LoadedRepo) -> BTreeMap<&str, BTreeMap<&str, &str>> {
    let mut map: BTreeMap<&str, BTreeMap<&str, &str>> = BTreeMap::new();
    for f in &repo.files {
        map.entry(f.crate_name.as_str())
            .or_default()
            .insert(f.rel_path.as_str(), f.source.as_str());
    }
    map
}

fn link_internal(
    repo: &LoadedRepo,
    facts: Vec<FileFacts>,
    only_transitions_for_entities: Option<&BTreeSet<(String, String)>>,
) -> (DomainAtlas, SourceMap) {
    let mut atlas = DomainAtlas::new(repo.repo_name.clone(), repo.git_ref.clone());
    let mut sourcemap = SourceMap {
        git_ref: repo.git_ref.clone(),
        entries: BTreeMap::new(),
    };

    let mut crate_deps: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let workspace_crate_names: BTreeSet<&str> =
        repo.crates.values().map(|c| c.name.as_str()).collect();
    for info in repo.crates.values() {
        crate_deps.insert(info.name.clone(), info.deps.clone());
        let workspace_deps: Vec<String> = info
            .deps
            .iter()
            .filter(|d| workspace_crate_names.contains(d.as_str()))
            .cloned()
            .collect();
        let external_deps: BTreeMap<String, String> = info
            .dep_versions
            .iter()
            .filter(|(k, _)| {
                !workspace_crate_names.contains(k.as_str())
                    && (k.starts_with("cala")
                        || k.starts_with("es-entity")
                        || k.starts_with("obix")
                        || k.as_str() == "job"
                        || k.starts_with("sqlx")
                        || k.starts_with("async-graphql"))
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        atlas.crate_graph.insert(
            info.name.clone(),
            archetype_ir::CrateGraphNode {
                name: info.name.clone(),
                path: info.rel_dir.clone(),
                layer: info.layer,
                workspace_deps,
                external_deps,
            },
        );
        let cm = CrateModel::new(info.name.clone(), info.rel_dir.clone(), info.layer);
        atlas.crates.insert(info.name.clone(), cm);
    }

    let mut pending_events: BTreeMap<(String, String), (EventEnumModel, BTreeMap<String, SourceLoc>)> =
        BTreeMap::new();
    let mut global_events: BTreeMap<String, (EventEnumModel, BTreeMap<String, SourceLoc>)> =
        BTreeMap::new();
    let mut pending_impls: Vec<(String, EntityImplFragment)> = Vec::new();
    let mut creation_structs: BTreeMap<(String, String), Vec<CreationFieldModel>> = BTreeMap::new();
    let mut creation_constructors: BTreeMap<(String, String), (Vec<CreationFieldModel>, SourceLoc)> =
        BTreeMap::new();
    let mut pending_creations: Vec<(String, CreationFragment)> = Vec::new();
    let mut pending_hydrations: Vec<(String, String, BTreeMap<String, Vec<(FieldChange, SourceLoc)>>)> =
        Vec::new();
    let mut pending_derived: Vec<(String, String, DerivedStateEffects)> = Vec::new();
    let mut pending_orderings: Vec<(String, String, String, SourceLoc)> = Vec::new();
    let mut crate_branch_rules: BTreeMap<String, Vec<BranchRuleFact>> = BTreeMap::new();
    let mut pending_repos: Vec<(String, RepoFragment)> = Vec::new();
    let mut pending_repo_impls: Vec<(String, RepoImplFragment)> = Vec::new();
    let mut helper_fns: BTreeMap<(String, Option<String>, String), HelperFnFact> = BTreeMap::new();
    let mut value_defs: BTreeMap<(String, String), ValueDefFact> = BTreeMap::new();
    let mut value_impls: BTreeMap<(String, String), Vec<ValueImplFact>> = BTreeMap::new();
    let mut entity_files: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut all_publishers: Vec<(String, archetype_hooks::callers::PublisherFragment)> = Vec::new();
    let mut all_struct_types: Vec<(String, archetype_hooks::callers::StructTypeFact)> = Vec::new();
    let mut all_type_aliases: Vec<(String, String, String)> = Vec::new();
    let mut all_fn_calls: Vec<(String, archetype_hooks::callers::FnCallFact)> = Vec::new();
    let mut all_service_defs: Vec<(String, archetype_hooks::services::ServiceDefFact)> = Vec::new();
    let mut all_service_impls: Vec<(String, archetype_hooks::services::ServiceImplFact)> = Vec::new();
    let mut all_effect_impls: Vec<(String, archetype_hooks::effects::EffectImplFact)> = Vec::new();
    let mut all_sweep_impls: Vec<(String, archetype_hooks::effects::SweepImplFact)> = Vec::new();
    let mut all_job_args: Vec<(String, archetype_hooks::effects::JobArgsFact)> = Vec::new();
    let mut all_host_regs: Vec<(String, archetype_hooks::effects::HostRegFact)> = Vec::new();
    let mut all_effect_handles: Vec<(String, archetype_hooks::effects::HandleFieldFact)> =
        Vec::new();
    let mut all_handle_aliases: Vec<(String, archetype_hooks::effects::HandleTypeAliasFact)> =
        Vec::new();
    let mut all_field_bindings: Vec<(String, archetype_hooks::effects::FieldEffectBindingFact)> =
        Vec::new();
    let mut all_field_call_bindings: Vec<(String, archetype_hooks::effects::FieldCallBindingFact)> =
        Vec::new();
    let mut all_str_consts: Vec<(String, String, String)> = Vec::new();
    let mut all_trigger_impls: Vec<(String, archetype_hooks::effects::TriggerImplFact)> =
        Vec::new();
    let mut all_trigger_regs: Vec<(String, archetype_hooks::effects::TriggerRegFact)> = Vec::new();
    let mut all_phase_defs: Vec<(String, archetype_hooks::effects::PhaseDefFact)> = Vec::new();
    let mut all_plan_builders: Vec<(String, archetype_hooks::effects::PlanBuilderFact)> =
        Vec::new();
    let mut all_plan_calls: Vec<(String, archetype_hooks::effects::PlanCallFact)> = Vec::new();
    let mut all_entrypoints: Vec<(String, archetype_hooks::ingress::EntrypointFact)> = Vec::new();
    let mut all_external_io_methods: Vec<(String, archetype_hooks::ingress::ExternalIoMethodFact)> =
        Vec::new();
    let mut all_ledger_templates: Vec<(String, archetype_hooks::ledger::LedgerTemplateFact)> =
        Vec::new();
    let mut all_account_structs: Vec<(String, archetype_hooks::ledger::AccountStructFact)> =
        Vec::new();
    let mut all_velocity_limits: Vec<(String, archetype_hooks::ledger::VelocityLimitFact)> =
        Vec::new();
    let mut all_ledger_method_postings: Vec<(
        String,
        archetype_hooks::ledger::LedgerMethodPostingFact,
    )> = Vec::new();
    let mut all_snapshots: Vec<(String, String, Vec<archetype_ir::FieldModel>)> = Vec::new();
    let mut all_gql_schema: Vec<(String, archetype_ir::GqlSchemaItem, SourceLoc)> = Vec::new();
    let mut all_rejections: Vec<(String, archetype_ir::RejectionModel, SourceLoc)> = Vec::new();
    let mut all_spawner_impls: Vec<(String, archetype_hooks::effects::SpawnerImplFact)> = Vec::new();
    let mut crate_scalar_consts: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();

    for f in facts {
        for (node_id, loc) in f.source_locs {
            sourcemap.record(node_id, loc);
        }
        atlas.warnings.extend(f.warnings);

        for (ev, var_locs) in f.events {
            global_events
                .entry(ev.name.clone())
                .or_insert_with(|| (ev.clone(), var_locs.clone()));
            pending_events.insert((f.crate_name.clone(), ev.name.clone()), (ev, var_locs));
        }
        for (sname, fields) in f.creation_structs {
            creation_structs.insert((f.crate_name.clone(), sname), fields);
        }
        for (sname, (fields, loc)) in f.creation_constructors {
            creation_constructors.insert((f.crate_name.clone(), sname), (fields, loc));
        }
        for imp in f.entity_impls {
            pending_impls.push((f.crate_name.clone(), imp));
        }
        for cr in f.entity_creations {
            pending_creations.push((f.crate_name.clone(), cr));
        }
        for (target, hyd) in f.entity_hydrations {
            pending_hydrations.push((f.crate_name.clone(), target, hyd));
        }
        for (target, derived) in f.entity_derived_effects {
            pending_derived.push((f.crate_name.clone(), target, derived));
        }
        for (target, ord, loc) in f.entity_orderings {
            pending_orderings.push((f.crate_name.clone(), target, ord, loc));
        }
        if !f.branch_rules.is_empty() {
            crate_branch_rules
                .entry(f.crate_name.clone())
                .or_default()
                .extend(f.branch_rules);
        }
        for repo_frag in f.repos {
            pending_repos.push((f.crate_name.clone(), repo_frag));
        }
        for repo_imp in f.repo_impls {
            pending_repo_impls.push((f.crate_name.clone(), repo_imp));
        }
        for hf in f.helper_fns {
            helper_fns
                .entry((f.crate_name.clone(), hf.owner_type.clone(), hf.name.clone()))
                .and_modify(|existing| {
                    for g in &hf.guards {
                        if !existing.guards.iter().any(|eg| eg.0 == g.0) {
                            existing.guards.push(g.clone());
                        }
                    }
                    for c in &hf.called_helpers {
                        if !existing.called_helpers.contains(c) {
                            existing.called_helpers.push(c.clone());
                        }
                    }
                })
                .or_insert(hf);
        }
        for vd in f.value_defs {
            value_defs
                .entry((f.crate_name.clone(), vd.name.clone()))
                .or_insert(vd);
        }
        for vi in f.value_impls {
            value_impls
                .entry((f.crate_name.clone(), vi.type_name.clone()))
                .or_default()
                .push(vi);
        }
        for pub_f in f.publishers {
            all_publishers.push((f.crate_name.clone(), pub_f));
        }
        for st in f.struct_types {
            all_struct_types.push((f.crate_name.clone(), st));
        }
        for (alias, target) in f.type_aliases {
            all_type_aliases.push((f.crate_name.clone(), alias, target));
        }
        for fc in f.fn_calls {
            all_fn_calls.push((f.crate_name.clone(), fc));
        }
        for sd in f.service_defs {
            all_service_defs.push((f.crate_name.clone(), sd));
        }
        for si in f.service_impls {
            all_service_impls.push((f.crate_name.clone(), si));
        }
        for ei in f.effect_impls {
            all_effect_impls.push((f.crate_name.clone(), ei));
        }
        for sw in f.sweep_impls {
            all_sweep_impls.push((f.crate_name.clone(), sw));
        }
        for ja in f.job_args {
            all_job_args.push((f.crate_name.clone(), ja));
        }
        for hr in f.host_regs {
            all_host_regs.push((f.crate_name.clone(), hr));
        }
        for eh in f.effect_handle_fields {
            all_effect_handles.push((f.crate_name.clone(), eh));
        }
        for ha in f.effect_handle_aliases {
            all_handle_aliases.push((f.crate_name.clone(), ha));
        }
        for fb in f.field_effect_bindings {
            all_field_bindings.push((f.crate_name.clone(), fb));
        }
        for fcb in f.field_call_bindings {
            all_field_call_bindings.push((f.crate_name.clone(), fcb));
        }
        for (k, v) in f.str_consts {
            all_str_consts.push((f.crate_name.clone(), k, v));
        }
        for ti in f.trigger_impls {
            all_trigger_impls.push((f.crate_name.clone(), ti));
        }
        for tr in f.trigger_regs {
            all_trigger_regs.push((f.crate_name.clone(), tr));
        }
        for pd in f.phase_defs {
            all_phase_defs.push((f.crate_name.clone(), pd));
        }
        for pb in f.plan_builders {
            all_plan_builders.push((f.crate_name.clone(), pb));
        }
        for pc in f.plan_calls {
            all_plan_calls.push((f.crate_name.clone(), pc));
        }
        for ep in f.entrypoints {
            all_entrypoints.push((f.crate_name.clone(), ep));
        }
        for eio in f.external_io_methods {
            all_external_io_methods.push((f.crate_name.clone(), eio));
        }
        for lt in f.ledger_templates {
            all_ledger_templates.push((f.crate_name.clone(), lt));
        }
        for ast in f.account_structs {
            all_account_structs.push((f.crate_name.clone(), ast));
        }
        for vl in f.velocity_limits {
            all_velocity_limits.push((f.crate_name.clone(), vl));
        }
        for lmp in f.ledger_method_postings {
            all_ledger_method_postings.push((f.crate_name.clone(), lmp));
        }
        for (sname, sfields) in f.snapshots {
            all_snapshots.push((f.crate_name.clone(), sname, sfields));
        }
        for (gitem, gloc) in f.gql_schema {
            all_gql_schema.push((f.crate_name.clone(), gitem, gloc));
        }
        for (rmodel, rloc) in f.rejections {
            all_rejections.push((f.crate_name.clone(), rmodel, rloc));
        }
        for sp in f.spawner_impls {
            all_spawner_impls.push((f.crate_name.clone(), sp));
        }
        for (ck, cv) in f.file_consts {
            if !matches!(ck.as_str(), "NAME" | "SUBSCRIBER" | "ACTOR" | "CODE") {
                crate_scalar_consts
                    .entry(f.crate_name.clone())
                    .or_default()
                    .entry(ck)
                    .or_insert(cv);
            }
        }

        if let Some(cm) = atlas.crates.get_mut(&f.crate_name) {
            for e in f.entities {
                entity_files.insert((f.crate_name.clone(), e.name.clone()), f.rel_path.clone());
                cm.entities.insert(e.name.clone(), e);
            }
        }
    }

    // 1. Attach EventEnum variants directly to each EntityModel (Item #2) + variant SourceLocs
    let mut entity_valid_variants: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut entity_event_locs: BTreeMap<(String, String, String), SourceLoc> = BTreeMap::new();
    for (cname, cm) in atlas.crates.iter_mut() {
        for (ename, ent) in cm.entities.iter_mut() {
            if let Some(ev_name) = &ent.event_enum {
                let ev_entry = pending_events
                    .get(&(cname.clone(), ev_name.clone()))
                    .or_else(|| global_events.get(ev_name));
                if let Some((ev_model, var_locs)) = ev_entry {
                    ent.events = ev_model.variants.clone();
                    let vset: BTreeSet<String> =
                        ev_model.variants.iter().map(|v| v.name.clone()).collect();
                    entity_valid_variants.insert((cname.clone(), ename.clone()), vset);
                    for (vname, loc) in var_locs {
                        sourcemap.record(format!("event:{cname}::{ename}::{vname}"), loc.clone());
                        entity_event_locs.insert(
                            (cname.clone(), ename.clone(), vname.clone()),
                            loc.clone(),
                        );
                    }
                }
            }
        }
    }

    // 2. Group inherent impls by (crate, struct_name)
    let mut impls_by_struct: BTreeMap<(String, String), Vec<EntityImplFragment>> = BTreeMap::new();
    for (cname, frag) in pending_impls {
        impls_by_struct
            .entry((cname, frag.struct_name.clone()))
            .or_default()
            .push(frag);
    }

    // Track exact emit locations per (crate, entity, cmd_or_create, variant) AND fallback per variant
    let mut emit_locs_by_cmd: BTreeMap<(String, String, String, String), SourceLoc> =
        BTreeMap::new();
    let mut emit_locs_by_variant: BTreeMap<(String, String, String), SourceLoc> = BTreeMap::new();

    // 3. Attach Entity inherent impls with transitive helper propagation
    for (cname, cm) in atlas.crates.iter_mut() {
        let empty_rules: Vec<BranchRuleFact> = Vec::new();
        let branch_rules = crate_branch_rules.get(cname).unwrap_or(&empty_rules);

        for (ename, ent) in cm.entities.iter_mut() {
            let valid_variants = entity_valid_variants.get(&(cname.clone(), ename.clone()));
            let ev_enum_name = ent.event_enum.as_deref();

            let Some(frags) = impls_by_struct.get(&(cname.clone(), ename.clone())) else {
                continue;
            };

            let mut all_self_methods: BTreeMap<String, ExtractedMethod> = BTreeMap::new();
            let mut cmds: Vec<(String, ExtractedMethod)> = Vec::new();
            let mut facs: Vec<(String, ExtractedMethod)> = Vec::new();
            let mut grds: Vec<(String, ExtractedMethod)> = Vec::new();
            let mut assocs: Vec<(String, ExtractedMethod)> = Vec::new();

            for frag in frags {
                for (mname, em) in &frag.commands {
                    all_self_methods.insert(mname.clone(), em.clone());
                    cmds.push((mname.clone(), em.clone()));
                }
                for (mname, em) in &frag.factories {
                    all_self_methods.insert(mname.clone(), em.clone());
                    facs.push((mname.clone(), em.clone()));
                }
                for (mname, em) in &frag.guards {
                    all_self_methods.insert(mname.clone(), em.clone());
                    grds.push((mname.clone(), em.clone()));
                }
                for (mname, em) in &frag.assoc_fns {
                    all_self_methods.insert(mname.clone(), em.clone());
                    assocs.push((mname.clone(), em.clone()));
                }
                for (qname, q, loc) in &frag.queries {
                    sourcemap.record(format!("query:{cname}::{ename}::{qname}"), loc.clone());
                    ent.queries.insert(qname.clone(), q.clone());
                }
            }

            let mut inlined_private_cmds: BTreeSet<String> = BTreeSet::new();
            let mut cmd_locs: BTreeMap<String, MethodSubLocs> = BTreeMap::new();

            for (mname, mut em) in cmds {
                let sublocs = finalize_method(
                    cname,
                    ename,
                    ev_enum_name,
                    valid_variants,
                    &mut em,
                    &all_self_methods,
                    &helper_fns,
                    branch_rules,
                    &ent.queries,
                    &mut inlined_private_cmds,
                );
                let is_pure_private_helper =
                    em.model.vis == Visibility::Private && inlined_private_cmds.contains(&mname);
                if !is_pure_private_helper {
                    sourcemap.record(format!("cmd:{cname}::{ename}::{mname}"), em.loc.clone());
                    for (ev, loc) in em.model.emitted_events.iter().zip(sublocs.emit_locs.iter()) {
                        emit_locs_by_cmd
                            .entry((cname.clone(), ename.clone(), mname.clone(), ev.variant.clone()))
                            .or_insert_with(|| loc.clone());
                        emit_locs_by_variant
                            .entry((cname.clone(), ename.clone(), ev.variant.clone()))
                            .or_insert_with(|| loc.clone());
                    }
                    cmd_locs.insert(mname.clone(), sublocs);
                    ent.commands.insert(mname, em.model);
                }
            }

            for helper_name in &inlined_private_cmds {
                if let Some(m) = ent.commands.get(helper_name)
                    && m.vis == Visibility::Private
                {
                    ent.commands.remove(helper_name);
                    cmd_locs.remove(helper_name);
                }
            }

            for (mname, sublocs) in cmd_locs {
                if let Some(m) = ent.commands.get(&mname) {
                    record_method_sublocs(&mut sourcemap, cname, ename, "cmd", &mname, m, &sublocs);
                }
            }

            for (mname, mut em) in facs {
                let sublocs = finalize_method(
                    cname,
                    ename,
                    ev_enum_name,
                    valid_variants,
                    &mut em,
                    &all_self_methods,
                    &helper_fns,
                    branch_rules,
                    &ent.queries,
                    &mut inlined_private_cmds,
                );
                sourcemap.record(format!("factory:{cname}::{ename}::{mname}"), em.loc.clone());
                record_method_sublocs(
                    &mut sourcemap,
                    cname,
                    ename,
                    "factory",
                    &mname,
                    &em.model,
                    &sublocs,
                );
                ent.factories.insert(mname, em.model);
            }

            // Keep ALL guard methods (even private ones) so rule coverage is 100%,
            // while still inlining their refusals into calling commands!
            for (mname, mut em) in grds {
                let sublocs = finalize_method(
                    cname,
                    ename,
                    ev_enum_name,
                    valid_variants,
                    &mut em,
                    &all_self_methods,
                    &helper_fns,
                    branch_rules,
                    &ent.queries,
                    &mut inlined_private_cmds,
                );
                sourcemap.record(format!("guard:{cname}::{ename}::{mname}"), em.loc.clone());
                record_method_sublocs(
                    &mut sourcemap,
                    cname,
                    ename,
                    "guard",
                    &mname,
                    &em.model,
                    &sublocs,
                );
                ent.guards.insert(mname, em.model);
            }

            for (mname, mut em) in assocs {
                let ret = &em.model.return_type;
                let is_ctor = mname == "new"
                    || mname.starts_with("new_")
                    || mname.starts_with("create")
                    || ret.contains(&format!("New{ename}"))
                    || ret == "Self"
                    || ret.starts_with("Result<Self");
                if is_ctor && (!em.model.guards.is_empty() || !em.called_helpers.is_empty()) {
                    let sublocs = finalize_method(
                        cname,
                        ename,
                        ev_enum_name,
                        valid_variants,
                        &mut em,
                        &all_self_methods,
                        &helper_fns,
                        branch_rules,
                        &ent.queries,
                        &mut inlined_private_cmds,
                    );
                    if !em.model.guards.is_empty() || !em.model.emitted_events.is_empty() {
                        sourcemap.record(
                            format!("factory:{cname}::{ename}::{mname}"),
                            em.loc.clone(),
                        );
                        record_method_sublocs(
                            &mut sourcemap,
                            cname,
                            ename,
                            "factory",
                            &mname,
                            &em.model,
                            &sublocs,
                        );
                        ent.factories.insert(mname, em.model);
                    }
                }
            }
        }
    }

    // 4. Attach Creation (`New<Entity>` real builder inputs, checks, initial events + expanded rules)
    for (cname, cr) in pending_creations {
        let empty_rules: Vec<BranchRuleFact> = Vec::new();
        let branch_rules = crate_branch_rules.get(&cname).unwrap_or(&empty_rules);

        let Some(cm) = atlas.crates.get_mut(&cname) else {
            continue;
        };
        let target_name = if cm.entities.contains_key(&cr.target_entity) {
            cr.target_entity.clone()
        } else if let Some(ev_name) = &cr.event_enum
            && let Some((found, _)) = cm
                .entities
                .iter()
                .find(|(_, e)| e.event_enum.as_deref() == Some(ev_name.as_str()))
        {
            found.clone()
        } else {
            continue;
        };

        let valid_variants = entity_valid_variants.get(&(cname.clone(), target_name.clone()));
        let Some(ent) = cm.entities.get_mut(&target_name) else {
            continue;
        };

        let (fields, needs_loc) = if let Some((cf, cloc)) =
            creation_constructors.get(&(cname.clone(), cr.builder_struct.clone()))
        {
            (cf.clone(), cloc.clone())
        } else {
            (
                creation_structs
                    .get(&(cname.clone(), cr.builder_struct.clone()))
                    .cloned()
                    .unwrap_or_default(),
                cr.loc.clone(),
            )
        };

        sourcemap.record(
            format!("create:{cname}::{target_name}::{}", cr.builder_struct),
            cr.loc.clone(),
        );
        if let Some(first_f) = fields.first() {
            sourcemap.record(
                format!("create_needs:{cname}::{target_name}::{}", first_f.name),
                needs_loc,
            );
        }

        let mut guards_with_locs = cr.guards;
        let mut called_helpers = cr.called_helpers;
        let mut recv_calls = cr.receiver_method_calls;

        if let Some(builder_frags) = impls_by_struct.get(&(cname.clone(), cr.builder_struct.clone()))
        {
            for bf in builder_frags {
                for (_, em) in bf
                    .guards
                    .iter()
                    .chain(bf.assoc_fns.iter())
                    .chain(bf.commands.iter())
                    .chain(bf.factories.iter())
                {
                    for (g, gloc) in em.model.guards.iter().zip(em.guard_locs.iter()) {
                        if !guards_with_locs.iter().any(|(eg, _)| eg == g) {
                            guards_with_locs.push((g.clone(), gloc.clone()));
                        }
                    }
                    for h in &em.called_helpers {
                        if !called_helpers.contains(h) {
                            called_helpers.push(h.clone());
                        }
                    }
                    for rc in &em.receiver_method_calls {
                        if !recv_calls.contains(rc) {
                            recv_calls.push(rc.clone());
                        }
                    }
                }
            }
        }

        let mut visited = BTreeSet::new();
        let mut extra_guards = Vec::new();
        for h in &called_helpers {
            collect_helper_guards(
                &cname,
                &cr.builder_struct,
                h,
                &BTreeMap::new(),
                &helper_fns,
                &mut visited,
                0,
                &mut extra_guards,
            );
        }
        for (g, gloc) in extra_guards {
            if !guards_with_locs.iter().any(|(eg, _)| eg == &g) {
                guards_with_locs.push((g, gloc));
            }
        }

        // Also look up field receiver matching `ent.fields` for `next_step` substitution
        // e.g. if `NewObligation` calls `dates.next_step(...)` and `Obligation` has field `dates`
        let mut create_recv_calls = recv_calls;
        for f in &ent.fields {
            create_recv_calls.push((format!("self.{}", f.name), String::new()));
        }

        let (mut initial_events, init_locs) = filter_emitted_events_with_locs(
            &cr.initial_events,
            ent.event_enum.as_deref(),
            valid_variants,
        );
        for (idx, (ev, loc)) in initial_events.iter_mut().zip(init_locs.iter()).enumerate() {
            if let Some(cond) = &ev.condition
                && let Some(expanded) =
                    expand_condition_via_branch_rules(cond, branch_rules, &create_recv_calls, ent)
            {
                ev.condition = Some(expanded);
            }
            sourcemap.record(
                format!("create_emit:{cname}::{target_name}::{idx}::{}", ev.variant),
                loc.clone(),
            );
            emit_locs_by_cmd
                .entry((
                    cname.clone(),
                    target_name.clone(),
                    "create".to_string(),
                    ev.variant.clone(),
                ))
                .or_insert_with(|| loc.clone());
            emit_locs_by_variant
                .entry((cname.clone(), target_name.clone(), ev.variant.clone()))
                .or_insert_with(|| loc.clone());
        }

        let mut guards = Vec::new();
        for (idx, (g, gloc)) in guards_with_locs.into_iter().enumerate() {
            let anchor = rejection_anchor(&g.rejection);
            sourcemap.record(
                format!("create_reject:{cname}::{target_name}::{idx}::{anchor}"),
                gloc,
            );
            guards.push(g);
        }

        ent.created_by = Some(CreationModel {
            builder_struct: cr.builder_struct,
            fields,
            guards,
            initial_events,
        });
    }

    // 5. Attach Hydration (`TryFromEvents`) AND Event-Derived State (`status()`, `outstanding()`)
    for (cname, target, hyd) in pending_hydrations {
        if let Some(cm) = atlas.crates.get_mut(&cname)
            && let Some(ent) = cm.entities.get_mut(&target)
        {
            for (ev, changes) in hyd {
                let entry = ent.hydration.entry(ev.clone()).or_default();
                for (ch, loc) in changes {
                    sourcemap
                        .entries
                        .entry(format!("apply:{cname}::{target}::{ev}"))
                        .or_insert(archetype_ir::SourceMapEntry {
                            output_line: None,
                            file: loc.file,
                            start_line: loc.start_line,
                            end_line: loc.end_line,
                        });
                    if !entry.contains(&ch) {
                        entry.push(ch);
                    }
                }
            }
        }
    }
    for (cname, target, derived) in pending_derived {
        if let Some(cm) = atlas.crates.get_mut(&cname)
            && let Some(ent) = cm.entities.get_mut(&target)
        {
            merge_derived_effects(&cname, &target, ent, derived, &mut sourcemap);
        }
    }

    // 5b. Attach Entity Ordering (`impl Ord`), keeping unmatched orderings for Value Objects
    let mut value_orderings: BTreeMap<(String, String), (String, SourceLoc)> = BTreeMap::new();
    for (cname, target, ord, loc) in pending_orderings {
        if let Some(cm) = atlas.crates.get_mut(&cname)
            && let Some(ent) = cm.entities.get_mut(&target)
        {
            sourcemap.record(format!("ord:{cname}::{target}::cmp"), loc);
            ent.ordering = Some(ord);
        } else {
            value_orderings.insert((cname, target), (ord, loc));
        }
    }

    // 6. Attach Persistence / DB Columns (`EsRepo`) directly to each EntityModel
    let mut repo_to_entity: BTreeMap<(String, String), String> = BTreeMap::new();
    for (cname, repo_frag) in pending_repos {
        let Some(cm) = atlas.crates.get_mut(&cname) else {
            continue;
        };
        let target = if cm.entities.contains_key(&repo_frag.entity) {
            Some(repo_frag.entity.clone())
        } else if let Some(id_ty) = &repo_frag.id_type {
            cm.entities
                .iter()
                .find(|(_, e)| e.id_type.as_deref() == Some(id_ty.as_str()))
                .map(|(n, _)| n.clone())
        } else {
            None
        };

        if let Some(ent_name) = target {
            repo_to_entity.insert(
                (cname.clone(), repo_frag.persistence.repo_name.clone()),
                ent_name.clone(),
            );
            sourcemap.record(
                format!("repo:{cname}::{ent_name}::{}", repo_frag.persistence.repo_name),
                repo_frag.loc,
            );
            for (col_name, col_loc) in repo_frag.col_locs {
                sourcemap.record(format!("col:{cname}::{ent_name}::{col_name}"), col_loc);
            }
            if let Some(ent) = cm.entities.get_mut(&ent_name) {
                ent.persistence = Some(repo_frag.persistence);
            }
        }
    }

    // 6b. Attach custom repo methods & SQL queries onto their entity's persistence model
    for (cname, repo_imp) in pending_repo_impls {
        let Some(ent_name) = repo_to_entity.get(&(cname.clone(), repo_imp.repo_name.clone()))
        else {
            continue;
        };
        let Some(ent) = atlas
            .crates
            .get_mut(&cname)
            .and_then(|cm| cm.entities.get_mut(ent_name))
        else {
            continue;
        };
        let Some(p) = &mut ent.persistence else {
            continue;
        };
        let hook_name = p.post_persist_hook.as_deref();
        for (fname, fmodel, floc) in repo_imp.fns {
            if hook_name == Some(fname.as_str()) && fmodel.sql_queries.is_empty() {
                continue;
            }
            sourcemap.record(format!("repo_fn:{cname}::{ent_name}::{fname}"), floc);
            p.custom_fns.insert(fname, fmodel);
        }
    }

    // 7. Attach Public Events emitted by each EntityModel
    let mut event_enum_to_entities: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (cname, cm) in &atlas.crates {
        for (ename, ent) in &cm.entities {
            if let Some(ev_enum) = &ent.event_enum {
                event_enum_to_entities
                    .entry(ev_enum.clone())
                    .or_default()
                    .push((cname.clone(), ename.clone()));
            }
        }
    }
    let mut pub_locs: BTreeMap<(String, String, EntityPublicEvent), SourceLoc> = BTreeMap::new();
    for (pub_crate, pub_frag) in all_publishers {
        for proj in pub_frag.mappings {
            let Some((ev_enum, variant)) = proj.source_event.split_once("::") else {
                continue;
            };
            let Some(targets) = event_enum_to_entities.get(ev_enum) else {
                continue;
            };
            let chosen = targets
                .iter()
                .find(|(c, _)| c == &pub_crate)
                .or_else(|| if targets.len() == 1 { targets.first() } else { None });
            if let Some((tc, te)) = chosen
                && let Some(ent) = atlas
                    .crates
                    .get_mut(tc)
                    .and_then(|cm| cm.entities.get_mut(te))
            {
                let resolved_variant = if variant == "*" && ent.events.len() == 1 {
                    ent.events[0].name.clone()
                } else {
                    variant.to_string()
                };
                let item = EntityPublicEvent {
                    source_event: resolved_variant,
                    guard: proj.guard,
                    target_event: proj.target_event,
                    channel: pub_frag.channel.clone(),
                };
                if !ent.public_events.contains(&item) {
                    pub_locs.insert((tc.clone(), te.clone(), item.clone()), proj.loc);
                    ent.public_events.push(item);
                }
            }
        }
    }

    // 8. Run deterministic symbolic transition explorer across all (non-skipped) entities!
    let mut targets: Vec<transitions::EntityTarget> = Vec::new();
    for (cname, cm) in &atlas.crates {
        for (ename, ent) in &cm.entities {
            if let Some(allowed) = only_transitions_for_entities
                && !allowed.contains(&(cname.clone(), ename.clone()))
            {
                continue;
            }
            let Some(ev_enum) = &ent.event_enum else {
                continue;
            };
            let builder_struct = ent
                .created_by
                .as_ref()
                .map(|c| c.builder_struct.clone())
                .unwrap_or_else(|| format!("New{ename}"));
            targets.push(transitions::EntityTarget {
                crate_name: cname.clone(),
                entity_name: ename.clone(),
                event_enum: ev_enum.clone(),
                builder_struct,
            });
        }
    }
    let sym_results = transitions::analyze_all(repo, &targets);

    let file_sources: BTreeMap<&str, &str> = repo
        .files
        .iter()
        .map(|f| (f.rel_path.as_str(), f.source.as_str()))
        .collect();

    for (cname, cm) in atlas.crates.iter_mut() {
        for (ename, ent) in cm.entities.iter_mut() {
            ent.public_events.sort();
            for (idx, pe) in ent.public_events.iter().enumerate() {
                if let Some(loc) = pub_locs.get(&(cname.clone(), ename.clone(), pe.clone())) {
                    let anchor = pe
                        .target_event
                        .rsplit("::")
                        .next()
                        .unwrap_or(&pe.source_event);
                    sourcemap.record(
                        format!("publishes:{cname}::{ename}::{idx}::{anchor}"),
                        loc.clone(),
                    );
                }
            }

            if let Some(analysis) = sym_results.get(&(cname.clone(), ename.clone())) {
                // Sort `create` initial_events into actual execution order (not source text order)
                if let Some(cr) = &mut ent.created_by
                    && !analysis.create_event_order.is_empty()
                {
                    let order = &analysis.create_event_order;
                    let mut paired: Vec<(EmittedEvent, Option<SourceLoc>)> = cr
                        .initial_events
                        .drain(..)
                        .enumerate()
                        .map(|(idx, ev)| {
                            let key = format!("create_emit:{cname}::{ename}::{idx}::{}", ev.variant);
                            let loc = sourcemap.entries.remove(&key).map(|e| SourceLoc {
                                file: e.file,
                                start_line: e.start_line,
                                end_line: e.end_line,
                            });
                            (ev, loc)
                        })
                        .collect();
                    paired.sort_by_key(|(ev, _)| {
                        order
                            .iter()
                            .position(|n| n == &ev.variant)
                            .unwrap_or(usize::MAX)
                    });
                    for (idx, (ev, loc)) in paired.into_iter().enumerate() {
                        if let Some(l) = loc {
                            sourcemap.record(
                                format!("create_emit:{cname}::{ename}::{idx}::{}", ev.variant),
                                l,
                            );
                        }
                        cr.initial_events.push(ev);
                    }
                }

                // Supplement any missed recorded events & refusals discovered by symbolic execution!
                for (cmd_name, ev_set) in &analysis.cmd_events {
                    if let Some(cmd) = ent.commands.get_mut(cmd_name) {
                        for ev_name in ev_set {
                            if !cmd.emitted_events.iter().any(|e| e.variant == *ev_name) {
                                let idx = cmd.emitted_events.len();
                                cmd.emitted_events.push(EmittedEvent {
                                    variant: ev_name.clone(),
                                    fields: Vec::new(),
                                    condition: None,
                                });
                                if let Some(loc) = entity_event_locs
                                    .get(&(cname.clone(), ename.clone(), ev_name.clone()))
                                {
                                    sourcemap.record(
                                        format!("emit:cmd:{cname}::{ename}::{cmd_name}::{idx}::{ev_name}"),
                                        loc.clone(),
                                    );
                                }
                            }
                        }
                    }
                }
                for (cmd_name, rej_map) in &analysis.cmd_rejections {
                    if let Some(cmd) = ent.commands.get_mut(cmd_name) {
                        for (rej_name, rej_info) in rej_map {
                            let already = cmd.guards.iter().any(|g| {
                                rejection_anchor(&g.rejection) == *rej_name
                            });
                            if !already {
                                let idx = cmd.guards.len();
                                let cond = rej_info
                                    .condition
                                    .clone()
                                    .unwrap_or_else(|| format!("{rej_name} rejected"));
                                cmd.guards.push(GuardRule {
                                    condition: cond,
                                    rejection: rej_name.clone(),
                                    via_helper: rej_info.via_helper.clone(),
                                    is_fault: archetype_hooks::ast_util::is_fault_return_type(
                                        &cmd.return_type,
                                    ) || rej_name == "Fatal"
                                        || rej_name.ends_with("Fault"),
                                });
                                if let Some(loc) = &rej_info.loc {
                                    let anchor = rejection_anchor(rej_name);
                                    sourcemap.record(
                                        format!("reject:cmd:{cname}::{ename}::{cmd_name}::{idx}::{anchor}"),
                                        loc.clone(),
                                    );
                                }
                            }
                        }
                    }
                }

                ent.event_order = analysis.transitions.clone();
                ent.event_order_incomplete = analysis.capped;
                if analysis.capped {
                    atlas.warnings.push(archetype_ir::ParserWarning {
                        hook: "transitions".to_string(),
                        crate_name: cname.clone(),
                        file: entity_files
                            .get(&(cname.clone(), ename.clone()))
                            .cloned(),
                        message: format!(
                            "event order for {ename} is incomplete (symbolic exploration hit budget)"
                        ),
                    });
                }
            } else {
                // Fast deterministic FSM inference (~<1ms/entity) so even untouched entities
                // in PR base snapshots have complete lifecycle transitions without adding
                // symbolic-exploration latency or spurious diff noise (identical on base & head).
                ent.event_order = event_order::infer_event_order(ent);
            }

            // Record order sourcemap entries pointing to the EXACT function named in `via`!
            for (idx, tr) in ent.event_order.iter().enumerate() {
                let first_ev = tr
                    .to
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .and_then(|s| s.split(',').next())
                    .map(str::trim)
                    .unwrap_or(tr.to.as_str())
                    .to_string();
                let first_via = tr.via.split(", ").next().unwrap_or("");
                let via_loc = tr
                    .via
                    .split(", ")
                    .find_map(|v| {
                        emit_locs_by_cmd.get(&(
                            cname.clone(),
                            ename.clone(),
                            v.to_string(),
                            first_ev.clone(),
                        ))
                    })
                    .or_else(|| {
                        emit_locs_by_cmd.get(&(
                            cname.clone(),
                            ename.clone(),
                            first_via.to_string(),
                            first_ev.clone(),
                        ))
                    })
                    .or_else(|| {
                        emit_locs_by_variant.get(&(cname.clone(), ename.clone(), first_ev.clone()))
                    })
                    .or_else(|| {
                        entity_event_locs.get(&(cname.clone(), ename.clone(), first_ev.clone()))
                    });
                if let Some(loc) = via_loc {
                    sourcemap.record(
                        format!("order:{cname}::{ename}::{idx}::{first_ev}"),
                        loc.clone(),
                    );
                }
            }
        }
    }

    // 9. Attach "Who uses it" callers onto every entity (Item #9) + caller SourceLocs
    callers::attach_entity_callers(
        &mut atlas,
        &mut sourcemap,
        &crate_deps,
        &repo_to_entity,
        &all_struct_types,
        &all_type_aliases,
        &all_fn_calls,
    );

    // 9b. Attach first-class Value Objects at the crate level (DDD: zero duplication across entities!).
    // Scope to Value Objects in Domain crates (or crates with entities) that either:
    //   - have domain methods (`value_impls`), OR
    //   - are pure-data domain enums/named-field structs (`value_defs`, e.g. status enums like
    //     `AltCreditFacilityProposalStatus`) directly referenced by an entity or included VO.
    let domain_crates: BTreeSet<String> = atlas
        .crates
        .iter()
        .filter(|(_, cm)| cm.layer == Layer::Domain || !cm.entities.is_empty())
        .map(|(cn, _)| cn.clone())
        .collect();

    let mut excluded_entity_aux: BTreeSet<(String, String)> = BTreeSet::new();
    for (cname, cm) in &atlas.crates {
        for (ename, ent) in &cm.entities {
            excluded_entity_aux.insert((cname.clone(), ename.clone()));
            if let Some(ev) = &ent.event_enum {
                excluded_entity_aux.insert((cname.clone(), ev.clone()));
            }
            if let Some(sn) = &ent.snapshot_type {
                excluded_entity_aux.insert((cname.clone(), sn.clone()));
            }
            if let Some(cr) = &ent.created_by {
                excluded_entity_aux.insert((cname.clone(), cr.builder_struct.clone()));
            }
        }
    }

    let mut candidate_vo_set: BTreeSet<(String, String)> = BTreeSet::new();
    for key @ (vc, _) in value_impls.keys() {
        if domain_crates.contains(vc) && !excluded_entity_aux.contains(key) {
            candidate_vo_set.insert(key.clone());
        }
    }
    for (key @ (vc, _), def) in &value_defs {
        if !domain_crates.contains(vc) || excluded_entity_aux.contains(key) {
            continue;
        }
        let is_domain_enum = def.kind == ValueKind::Enum && !def.variants.is_empty();
        let is_named_struct = def.kind == ValueKind::Struct
            && !def.fields.is_empty()
            && !def.fields.iter().all(|(f, _)| f.name.starts_with('_'));
        if is_domain_enum || is_named_struct {
            candidate_vo_set.insert(key.clone());
        }
    }
    let candidate_vo_keys: Vec<(String, String)> = candidate_vo_set.into_iter().collect();

    let mut vo_used_by: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut included_vos: BTreeSet<(String, String)> = BTreeSet::new();

    // Build exact per-file line slices so reference checks ONLY inspect each type's own
    // definition & impl spans (never unrelated sibling types in the same file!).
    let file_lines: BTreeMap<&str, Vec<&str>> = file_sources
        .iter()
        .map(|(p, src)| (*p, src.lines().collect()))
        .collect();
    let slice_loc = |file: &str, start_line: usize, end_line: usize| -> String {
        let Some(lines) = file_lines.get(file) else {
            return String::new();
        };
        let s = start_line.saturating_sub(1).min(lines.len());
        let e = end_line.min(lines.len());
        if s >= e {
            return String::new();
        }
        lines[s..e].join("\n")
    };

    // Collect exact source text for every Entity from its own struct, events, creation, impls, apply, ord.
    let mut entity_own_text: BTreeMap<(String, String), String> = BTreeMap::new();
    for (key, entry) in &sourcemap.entries {
        let Some((prefix, rest)) = key.split_once(':') else {
            continue;
        };
        if !matches!(
            prefix,
            "entity" | "event" | "create" | "cmd" | "guard" | "factory" | "query" | "apply" | "ord"
        ) {
            continue;
        }
        let mut parts = rest.split("::");
        let (Some(ec), Some(ename)) = (parts.next(), parts.next()) else {
            continue;
        };
        if !atlas
            .crates
            .get(ec)
            .is_some_and(|cm| cm.entities.contains_key(ename))
        {
            continue;
        }
        let snippet = slice_loc(&entry.file, entry.start_line, entry.end_line);
        if !snippet.is_empty() {
            let buf = entity_own_text
                .entry((ec.to_string(), ename.to_string()))
                .or_default();
            buf.push('\n');
            buf.push_str(&snippet);
        }
    }

    // Collect exact source text for every candidate Value Object from its own def + impl spans.
    let mut vo_own_text: BTreeMap<(String, String), String> = BTreeMap::new();
    for key in &candidate_vo_keys {
        let mut buf = String::new();
        if let Some(def) = value_defs.get(key) {
            buf.push_str(&slice_loc(&def.loc.file, def.loc.start_line, def.loc.end_line));
            buf.push('\n');
        }
        if let Some(impls) = value_impls.get(key) {
            for imp in impls {
                buf.push_str(&slice_loc(
                    &imp.impl_loc.file,
                    imp.impl_loc.start_line,
                    imp.impl_loc.end_line,
                ));
                buf.push('\n');
            }
        }
        vo_own_text.insert(key.clone(), buf);
    }

    // Direct references from every Entity's own spans (within its crate or its workspace dependencies)
    for ((ec, ename), ent_src) in &entity_own_text {
        let deps = crate_deps.get(ec);
        for (vc, vname) in &candidate_vo_keys {
            if (vc == ec || deps.is_some_and(|d| d.contains(vc)))
                && contains_word(ent_src, vname)
            {
                included_vos.insert((vc.clone(), vname.clone()));
                vo_used_by
                    .entry((vc.clone(), vname.clone()))
                    .or_default()
                    .insert(format!("{ec}::{ename}"));
            }
        }
    }

    // Transitive references from included Value Objects to other Value Objects in their crate/deps
    for _ in 0..2 {
        let current: Vec<(String, String)> = included_vos.iter().cloned().collect();
        let mut added = false;
        for (c1, v1) in current {
            let Some(v1_src) = vo_own_text.get(&(c1.clone(), v1.clone())) else {
                continue;
            };
            let deps = crate_deps.get(&c1);
            for (c2, v2) in &candidate_vo_keys {
                if c2 == &c1 && v2 == &v1 {
                    continue;
                }
                if !(c2 == &c1 || deps.is_some_and(|d| d.contains(c2))) {
                    continue;
                }
                if contains_word(v1_src, v2) {
                    if included_vos.insert((c2.clone(), v2.clone())) {
                        added = true;
                    }
                    vo_used_by
                        .entry((c2.clone(), v2.clone()))
                        .or_default()
                        .insert(format!("{c1}::{v1}"));
                }
            }
        }
        if !added {
            break;
        }
    }

    for (vc, vname) in included_vos {
        let Some(cm) = atlas.crates.get_mut(&vc) else {
            continue;
        };
        let impls = value_impls
            .remove(&(vc.clone(), vname.clone()))
            .unwrap_or_default();
        let def = value_defs.get(&(vc.clone(), vname.clone()));
        if def.is_none() && impls.is_empty() {
            continue;
        }

        let mut vo = ValueObjectModel {
            name: vname.clone(),
            vis: def.map(|d| d.vis).unwrap_or(Visibility::Private),
            kind: def.map(|d| d.kind).unwrap_or(ValueKind::Struct),
            fields: Vec::new(),
            variants: Vec::new(),
            constructors: BTreeMap::new(),
            commands: BTreeMap::new(),
            assertions: BTreeMap::new(),
            functions: BTreeMap::new(),
            ordering: None,
            used_by: vo_used_by
                .remove(&(vc.clone(), vname.clone()))
                .map(|s| s.into_iter().collect())
                .unwrap_or_default(),
            serde_attr: def.and_then(|d| d.serde_attr.clone()),
            unit_def: def.and_then(|d| d.unit_def.clone()),
            consts: def.map(|d| d.consts.clone()).unwrap_or_default(),
        };

        if let Some(d) = def {
            sourcemap.record(format!("value:{vc}::{vname}"), d.loc.clone());
            for (f, floc) in &d.fields {
                if !f.name.starts_with('_') {
                    sourcemap.record(
                        format!("vfield:{vc}::{vname}::{}", f.name),
                        floc.clone(),
                    );
                }
                vo.fields.push(f.clone());
            }
            for (v, vloc) in &d.variants {
                sourcemap.record(
                    format!("vvariant:{vc}::{vname}::{}", v.name),
                    vloc.clone(),
                );
                vo.variants.push(v.clone());
            }
        } else if let Some(first_imp) = impls.first() {
            sourcemap.record(format!("value:{vc}::{vname}"), first_imp.impl_loc.clone());
        }

        if let Some((ord, oloc)) = value_orderings.remove(&(vc.clone(), vname.clone())) {
            sourcemap.record(format!("vord:{vc}::{vname}::cmp"), oloc);
            vo.ordering = Some(ord);
        }

        for imp in impls {
            for (mname, mut em) in imp.constructors {
                finalize_value_method(&vc, &vname, &mut em, &helper_fns);
                record_value_method_locs(&mut sourcemap, &vc, &vname, "vcreate", &mname, &em);
                vo.constructors.insert(mname, em.model);
            }
            for (mname, mut em) in imp.commands {
                finalize_value_method(&vc, &vname, &mut em, &helper_fns);
                record_value_method_locs(&mut sourcemap, &vc, &vname, "vcmd", &mname, &em);
                vo.commands.insert(mname, em.model);
            }
            for (mname, mut em) in imp.assertions {
                finalize_value_method(&vc, &vname, &mut em, &helper_fns);
                record_value_method_locs(&mut sourcemap, &vc, &vname, "vassert", &mname, &em);
                vo.assertions.insert(mname, em.model);
            }
            for (mname, mut em) in imp.functions {
                finalize_value_method(&vc, &vname, &mut em, &helper_fns);
                record_value_method_locs(&mut sourcemap, &vc, &vname, "vfn", &mname, &em);
                vo.functions.insert(mname, em.model);
            }
        }

        cm.values.insert(vname, vo);
    }

    // 9c. Attach Domain Services (`*Service`) with resolved dependencies, ordered call steps, and `called_by`
    services::attach_services(
        &mut atlas,
        &mut sourcemap,
        &crate_deps,
        &repo_to_entity,
        &all_struct_types,
        &all_type_aliases,
        &all_fn_calls,
        &all_external_io_methods,
        all_service_defs,
        all_service_impls,
    );

    // 9d. Attach Effects, Sweeps, Event Triggers, and Process Plans (`EodPlan`, `PiiErasurePlan`)
    let handle_field_to_effect = effects::attach_effects(
        &mut atlas,
        &mut sourcemap,
        &crate_deps,
        &repo_to_entity,
        &all_struct_types,
        &all_type_aliases,
        &all_fn_calls,
        &all_external_io_methods,
        all_effect_impls,
        all_sweep_impls,
        all_job_args,
        all_host_regs,
        all_effect_handles,
        all_handle_aliases,
        all_field_bindings,
        all_field_call_bindings,
        all_str_consts.clone(),
        all_trigger_impls,
        all_trigger_regs,
        all_phase_defs,
        all_plan_builders,
        all_plan_calls,
        all_spawner_impls,
    );

    // 9e. Attach Ingress Entrypoints (GraphQL Query/Mutation/Subscription + HTTP routes) and back-link Effects/Services
    ingress::attach_entrypoints(
        &mut atlas,
        &mut sourcemap,
        &crate_deps,
        &repo_to_entity,
        &all_struct_types,
        &all_type_aliases,
        &all_fn_calls,
        &handle_field_to_effect,
        all_entrypoints,
    );

    // 9f. Attach Ledger Transaction Templates, T-Account Postings, and Velocity Limits
    ledger::attach_ledger(
        &mut atlas,
        &mut sourcemap,
        &crate_deps,
        &all_str_consts,
        all_ledger_templates,
        all_account_structs,
        all_velocity_limits,
        all_ledger_method_postings,
    );

    // 10. Parse SQL migration schema (`*/migrations/*.sql`)
    atlas.migrations = migrations::extract_migrations(repo, &mut sourcemap);

    // 10b. Attach EsSnapshot fields, GraphQL schema items, and Rejection definitions
    let mut snap_by_key: BTreeMap<(String, String), Vec<archetype_ir::FieldModel>> =
        BTreeMap::new();
    let mut snap_by_short: BTreeMap<String, Vec<archetype_ir::FieldModel>> = BTreeMap::new();
    for (cname, sname, sfields) in all_snapshots {
        snap_by_key.insert((cname, sname.clone()), sfields.clone());
        snap_by_short.entry(sname).or_insert(sfields);
    }
    for (cname, cm) in &mut atlas.crates {
        for ent in cm.entities.values_mut() {
            if let Some(st) = &ent.snapshot_type {
                let short = st.rsplit("::").next().unwrap_or(st);
                if let Some(fields) = snap_by_key
                    .get(&(cname.clone(), short.to_string()))
                    .or_else(|| snap_by_short.get(short))
                {
                    ent.snapshot_fields = fields.clone();
                }
            }
        }
    }
    for (cname, item, loc) in all_gql_schema {
        if let Some(cm) = atlas.crates.get_mut(&cname) {
            sourcemap.record(format!("gql_schema:{cname}::{}", item.name), loc);
            cm.gql_schema.insert(item.name.clone(), item);
        }
    }
    for (cname, rej, loc) in all_rejections {
        if let Some(cm) = atlas.crates.get_mut(&cname) {
            sourcemap.record(format!("rejection:{cname}::{}", rej.name), loc);
            cm.rejections.insert(rej.name.clone(), rej);
        }
    }

    // 10c. Propagate crate-level scalar/duration/string constants into all Flow IR statements
    // (resolving cross-file constants like `CREDIT_FACILITY_TENANT ("credit_facility")` and `EC_ROLLUP_DEADLINE (6h)`).
    for (cname, cm) in &mut atlas.crates {
        let Some(cconsts) = crate_scalar_consts.get(cname) else {
            continue;
        };
        if cconsts.is_empty() {
            continue;
        }
        for ent in cm.entities.values_mut() {
            for m in ent
                .commands
                .values_mut()
                .chain(ent.guards.values_mut())
                .chain(ent.factories.values_mut())
            {
                archetype_hooks::flow_ir::inline_consts_in_flow(&mut m.flow, cconsts);
            }
        }
        for vo in cm.values.values_mut() {
            for m in vo
                .constructors
                .values_mut()
                .chain(vo.commands.values_mut())
                .chain(vo.assertions.values_mut())
                .chain(vo.functions.values_mut())
            {
                archetype_hooks::flow_ir::inline_consts_in_flow(&mut m.flow, cconsts);
            }
        }
        for svc in cm.services.values_mut() {
            for m in svc
                .operations
                .values_mut()
                .chain(svc.queries.values_mut())
            {
                archetype_hooks::flow_ir::inline_consts_in_flow(&mut m.flow, cconsts);
            }
        }
        for eff in cm.effects.values_mut() {
            archetype_hooks::flow_ir::inline_consts_in_flow(&mut eff.on_spawn, cconsts);
            archetype_hooks::flow_ir::inline_consts_in_flow(&mut eff.run_flow, cconsts);
            for tr in &mut eff.triggered_by {
                archetype_hooks::flow_ir::inline_consts_in_flow(&mut tr.flow, cconsts);
            }
        }
    }

    // 11. Prune crates with no entities and no domain value objects
    atlas.crates.retain(|_, cm| !cm.is_empty());
    atlas.warnings.sort();
    atlas.warnings.dedup();

    (atlas, sourcemap)
}

struct MethodSubLocs {
    idem_locs: Vec<(SourceLoc, String)>,
    guard_locs: Vec<SourceLoc>,
    emit_locs: Vec<SourceLoc>,
    mut_locs: Vec<SourceLoc>,
}

fn finalize_value_method(
    crate_name: &str,
    type_name: &str,
    em: &mut ExtractedValueMethod,
    helper_fns: &BTreeMap<(String, Option<String>, String), HelperFnFact>,
) {
    let mut visited = BTreeSet::new();
    visited.insert((Some(type_name.to_string()), em.model.name.clone()));
    let empty_self = BTreeMap::new();
    let mut extra_guards = Vec::new();
    for call in &em.called_helpers {
        collect_helper_guards(
            crate_name,
            type_name,
            call,
            &empty_self,
            helper_fns,
            &mut visited,
            0,
            &mut extra_guards,
        );
    }
    for (g, gloc) in extra_guards {
        if !em
            .model
            .guards
            .iter()
            .any(|eg| eg.condition == g.condition && eg.rejection == g.rejection)
        {
            em.model.guards.push(g);
            em.guard_locs.push(gloc);
        }
    }
}

fn record_value_method_locs(
    sourcemap: &mut SourceMap,
    cname: &str,
    vname: &str,
    kind: &str,
    mname: &str,
    em: &ExtractedValueMethod,
) {
    sourcemap.record(format!("{kind}:{cname}::{vname}::{mname}"), em.loc.clone());
    for (idx, (loc, anchor)) in em.idem_locs.iter().enumerate() {
        sourcemap.record(
            format!("videm:{kind}:{cname}::{vname}::{mname}::{idx}::{anchor}"),
            loc.clone(),
        );
    }
    for (idx, (g, loc)) in em.model.guards.iter().zip(em.guard_locs.iter()).enumerate() {
        let anchor = rejection_anchor(&g.rejection);
        sourcemap.record(
            format!("vreject:{kind}:{cname}::{vname}::{mname}::{idx}::{anchor}"),
            loc.clone(),
        );
    }
    if let (Some(first_m), Some(mloc)) = (em.model.mutated_fields.first(), em.mut_locs.first()) {
        sourcemap.record(
            format!("vmut:{kind}:{cname}::{vname}::{mname}::{}", first_m.field),
            mloc.clone(),
        );
    }
}

fn record_method_sublocs(
    sourcemap: &mut SourceMap,
    cname: &str,
    ename: &str,
    kind: &str,
    mname: &str,
    m: &archetype_ir::EntityMethodModel,
    sub: &MethodSubLocs,
) {
    for (idx, (_, (loc, anchor))) in m.idempotent_if.iter().zip(sub.idem_locs.iter()).enumerate() {
        sourcemap.record(
            format!("idem:{kind}:{cname}::{ename}::{mname}::{idx}::{anchor}"),
            loc.clone(),
        );
    }
    for (idx, (g, loc)) in m.guards.iter().zip(sub.guard_locs.iter()).enumerate() {
        let anchor = rejection_anchor(&g.rejection);
        sourcemap.record(
            format!("reject:{kind}:{cname}::{ename}::{mname}::{idx}::{anchor}"),
            loc.clone(),
        );
    }
    for (idx, (ev, loc)) in m.emitted_events.iter().zip(sub.emit_locs.iter()).enumerate() {
        sourcemap.record(
            format!("emit:{kind}:{cname}::{ename}::{mname}::{idx}::{}", ev.variant),
            loc.clone(),
        );
    }
    if let (Some(first_mut), Some(first_loc)) = (m.mutated_fields.first(), sub.mut_locs.first()) {
        sourcemap.record(
            format!("mut:{kind}:{cname}::{ename}::{mname}::{}", first_mut.field),
            first_loc.clone(),
        );
    }
}

fn contains_word(haystack: &str, word: &str) -> bool {
    let bytes = haystack.as_bytes();
    let wlen = word.len();
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(word) {
        let idx = start + pos;
        let before_ok = idx == 0 || !is_ident_byte(bytes[idx - 1]);
        let after_ok = idx + wlen == bytes.len() || !is_ident_byte(bytes[idx + wlen]);
        if before_ok && after_ok {
            return true;
        }
        start = idx + wlen;
    }
    false
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn rejection_anchor(rej: &str) -> String {
    let tail = rej.rsplit("::").next().unwrap_or(rej);
    let ident: String = tail
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if ident.is_empty() {
        "Err".to_string()
    } else {
        ident
    }
}

fn merge_derived_effects(
    cname: &str,
    ename: &str,
    ent: &mut EntityModel,
    derived: DerivedStateEffects,
    sourcemap: &mut SourceMap,
) {
    let valid: BTreeSet<&str> = ent.events.iter().map(|v| v.name.as_str()).collect();
    for (ev, changes) in derived.per_event {
        if !valid.is_empty() && !valid.contains(ev.as_str()) {
            continue;
        }
        let entry = ent.hydration.entry(ev.clone()).or_default();
        for (ch, loc) in changes {
            sourcemap
                .entries
                .entry(format!("apply:{cname}::{ename}::{ev}"))
                .or_insert(archetype_ir::SourceMapEntry {
                    output_line: None,
                    file: loc.file,
                    start_line: loc.start_line,
                    end_line: loc.end_line,
                });
            if !entry.iter().any(|e| e.field == ch.field && e.value == ch.value) {
                entry.push(ch);
            }
        }
    }
    if !derived.initial_defaults.is_empty() {
        let init_ev = ent
            .created_by
            .as_ref()
            .and_then(|c| c.initial_events.first().map(|e| e.variant.clone()))
            .or_else(|| {
                ent.events
                    .iter()
                    .find(|v| v.name == "Initialized" || v.name == "Created")
                    .map(|v| v.name.clone())
            });
        if let Some(init_name) = init_ev {
            let entry = ent.hydration.entry(init_name).or_default();
            for (ch, _) in derived.initial_defaults {
                if !entry.iter().any(|e| e.field == ch.field) {
                    entry.push(ch);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn finalize_method(
    crate_name: &str,
    entity_name: &str,
    ev_enum_name: Option<&str>,
    valid_variants: Option<&BTreeSet<String>>,
    em: &mut ExtractedMethod,
    all_self_methods: &BTreeMap<String, ExtractedMethod>,
    helper_fns: &BTreeMap<(String, Option<String>, String), HelperFnFact>,
    branch_rules: &[BranchRuleFact],
    entity_queries: &BTreeMap<String, archetype_ir::EntityQueryModel>,
    inlined_private_cmds: &mut BTreeSet<String>,
) -> MethodSubLocs {
    let (emitted, mut emit_locs) =
        filter_emitted_events_with_locs(&em.raw_emitted, ev_enum_name, valid_variants);
    em.model.emitted_events = emitted;

    let mut visited = BTreeSet::new();
    visited.insert((Some(entity_name.to_string()), em.model.name.clone()));

    let mut extra_guards: Vec<(GuardRule, SourceLoc)> = Vec::new();
    let mut extra_events: Vec<RawEmittedEvent> = Vec::new();
    let mut extra_idem: Vec<(archetype_ir::IdempotencyRule, SourceLoc, String)> = Vec::new();
    let mut extra_muts: Vec<(FieldChange, SourceLoc)> = Vec::new();

    // Propagate emitted events, guards, idempotency, and mutations from ANY `self.<method>(...)`
    // on the same entity (both private AND public/pub(crate) delegating commands like `record_use` / `skip_duplicate`)!
    // Only mark `Visibility::Private` methods in `inlined_private_cmds` so public delegated commands stay visible too.
    let mut self_visited: BTreeSet<String> = BTreeSet::new();
    self_visited.insert(em.model.name.clone());
    let mut pending_self: Vec<(String, Option<String>)> = em
        .called_self_methods
        .iter()
        .map(|sc| (sc.method.clone(), sc.condition.clone()))
        .collect();

    while let Some((callee, outer_cond)) = pending_self.pop() {
        if !self_visited.insert(callee.clone()) {
            continue;
        }
        let Some(hm) = all_self_methods.get(&callee) else {
            continue;
        };
        if hm.model.vis == Visibility::Private {
            inlined_private_cmds.insert(callee.clone());
        }
        // When an outer command has other events/helpers and delegates to an idempotent helper
        // (e.g. `let _ = self.grant(role)` or `self.update_thresholds().did_execute()`),
        // the helper's events are conditional on its idempotency guard not firing.
        let helper_idem_cond = if !hm.model.idempotent_if.is_empty()
            && (!em.raw_emitted.is_empty()
                || em.called_self_methods.len() > 1
                || !em.model.idempotent_if.is_empty())
        {
            let first = &hm.model.idempotent_if[0].already_applied;
            let clean = first.strip_prefix("when ").unwrap_or(first);
            Some(format!("not ({clean})"))
        } else {
            None
        };
        for raw_ev in &hm.raw_emitted {
            let mut ev_copy = raw_ev.clone();
            let eff_outer = combine_conditions(outer_cond.as_deref(), helper_idem_cond.as_deref());
            ev_copy.condition =
                combine_conditions(eff_outer.as_deref(), ev_copy.condition.as_deref());
            extra_events.push(ev_copy);
        }
        // Only hoist a callee's `idempotent_if` when the outer command is a thin wrapper
        // around that single sub-command (never for composite commands like `replace_role`
        // calling `grant` + `revoke`, where a sub-command's no-op is NOT an outer no-op!).
        let is_thin_wrapper = em.raw_emitted.is_empty()
            && em.called_self_methods.len() == 1
            && em.model.idempotent_if.is_empty()
            && outer_cond.is_none();
        if is_thin_wrapper {
            for (idem, (iloc, ianchor)) in hm.model.idempotent_if.iter().zip(hm.idem_locs.iter()) {
                if !extra_idem.iter().any(|(i, _, _)| i == idem) {
                    extra_idem.push((idem.clone(), iloc.clone(), ianchor.clone()));
                }
            }
        }
        for (mf, mloc) in hm.model.mutated_fields.iter().zip(hm.mut_locs.iter()) {
            if !extra_muts.iter().any(|(m, _)| m == mf) {
                extra_muts.push((mf.clone(), mloc.clone()));
            }
        }
        collect_helper_guards(
            crate_name,
            entity_name,
            &HelperCall::SelfMethod(callee.clone()),
            all_self_methods,
            helper_fns,
            &mut visited,
            0,
            &mut extra_guards,
        );
        // Transitively follow nested `self.<method>()` calls (up to self_visited cycle protection)
        for nested in &hm.called_self_methods {
            if !self_visited.contains(&nested.method) {
                pending_self.push((
                    nested.method.clone(),
                    combine_conditions(outer_cond.as_deref(), nested.condition.as_deref()),
                ));
            }
        }
    }

    for call in &em.called_helpers {
        collect_helper_guards(
            crate_name,
            entity_name,
            call,
            all_self_methods,
            helper_fns,
            &mut visited,
            0,
            &mut extra_guards,
        );
    }

    for (g, gloc) in extra_guards {
        if !em
            .model
            .guards
            .iter()
            .any(|eg| eg.condition == g.condition && eg.rejection == g.rejection)
        {
            em.model.guards.push(g);
            em.guard_locs.push(gloc);
        }
    }
    for (idem, iloc, ianchor) in extra_idem {
        if !em.model.idempotent_if.contains(&idem) {
            em.model.idempotent_if.push(idem);
            em.idem_locs.push((iloc, ianchor));
        }
    }
    let (filtered_extra, extra_emit_locs) =
        filter_emitted_events_with_locs(&extra_events, ev_enum_name, valid_variants);
    for (ev, eloc) in filtered_extra.into_iter().zip(extra_emit_locs) {
        if !em.model.emitted_events.contains(&ev) {
            em.model.emitted_events.push(ev);
            emit_locs.push(eloc);
        }
    }
    for (mf, mloc) in extra_muts {
        if !em.model.mutated_fields.contains(&mf) {
            em.model.mutated_fields.push(mf);
            em.mut_locs.push(mloc);
        }
    }

    // Expand branch rules (substituting `self.` with the actual receiver expression like `self.dates.`)
    let dummy_ent_fields: Vec<archetype_ir::FieldModel> = Vec::new();
    let _ = dummy_ent_fields;
    for ev in &mut em.model.emitted_events {
        if let Some(cond) = &ev.condition
            && let Some(expanded) =
                expand_condition_with_receiver(cond, branch_rules, &em.receiver_method_calls)
        {
            ev.condition = Some(expanded);
        }
    }
    for g in &mut em.model.guards {
        if let Some(expanded) =
            expand_none_guard_via_branch_rules(&g.condition, entity_queries, branch_rules)
        {
            g.condition = expanded;
        }
    }

    MethodSubLocs {
        idem_locs: em.idem_locs.clone(),
        guard_locs: em.guard_locs.clone(),
        emit_locs,
        mut_locs: em.mut_locs.clone(),
    }
}

fn combine_conditions(outer: Option<&str>, inner: Option<&str>) -> Option<String> {
    match (outer, inner) {
        (Some(o), Some(i)) => Some(format!("{o} && {i}")),
        (Some(o), None) => Some(o.to_string()),
        (None, Some(i)) => Some(i.to_string()),
        (None, None) => None,
    }
}

fn expand_condition_with_receiver(
    cond: &str,
    rules: &[BranchRuleFact],
    recv_calls: &[(String, String)],
) -> Option<String> {
    let (_, pat) = cond.split_once(" matches ")?;
    let head = pat
        .split('(')
        .next()
        .unwrap_or(pat)
        .split('{')
        .next()
        .unwrap_or(pat)
        .trim();
    if !head.contains("::") {
        return None;
    }
    let matched: Vec<&BranchRuleFact> = rules.iter().filter(|r| r.result_variant == head).collect();
    if matched.len() != 1 {
        return None;
    }
    let rule = matched[0];
    let mut expanded = rule.condition.clone();
    // If this method was called on a field like `self.dates.next_step(...)`, rewrite `self.` -> `self.dates.`
    if let Some((recv, _)) = recv_calls.iter().find(|(_, m)| m == &rule.fn_name) {
        expanded = expanded.replace("self.", &format!("{recv}."));
    }
    Some(expanded)
}

fn expand_condition_via_branch_rules(
    cond: &str,
    rules: &[BranchRuleFact],
    recv_calls: &[(String, String)],
    ent: &EntityModel,
) -> Option<String> {
    let (_, pat) = cond.split_once(" matches ")?;
    let head = pat
        .split('(')
        .next()
        .unwrap_or(pat)
        .split('{')
        .next()
        .unwrap_or(pat)
        .trim();
    if !head.contains("::") {
        return None;
    }
    let matched: Vec<&BranchRuleFact> = rules.iter().filter(|r| r.result_variant == head).collect();
    if matched.len() != 1 {
        return None;
    }
    let rule = matched[0];
    let mut expanded = rule.condition.clone();
    if let Some((recv, _)) = recv_calls.iter().find(|(_, m)| m == &rule.fn_name) {
        expanded = expanded.replace("self.", &format!("{recv}."));
    } else if let Some(owner) = &rule.owner_type
        && let Some(f) = ent.fields.iter().find(|f| f.ty == *owner)
    {
        expanded = expanded.replace("self.", &format!("self.{}.", f.name));
    }
    Some(expanded)
}

fn expand_none_guard_via_branch_rules(
    cond: &str,
    entity_queries: &BTreeMap<String, archetype_ir::EntityQueryModel>,
    rules: &[BranchRuleFact],
) -> Option<String> {
    let target = cond.strip_suffix(" is None")?.trim();
    let method_name = target.strip_prefix("self.")?.strip_suffix("()")?;
    let q = entity_queries.get(method_name)?;
    let callee = q
        .rule
        .split('(')
        .next()?
        .rsplit("::")
        .next()?
        .rsplit('.')
        .next()?
        .trim();
    let none_rules: Vec<&str> = rules
        .iter()
        .filter(|r| r.fn_name == callee && r.result_variant == "None")
        .map(|r| r.condition.as_str())
        .collect();
    if none_rules.len() == 1 {
        return Some(format!("{} (via {method_name})", none_rules[0]));
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn collect_helper_guards(
    crate_name: &str,
    entity_name: &str,
    call: &HelperCall,
    all_self_methods: &BTreeMap<String, ExtractedMethod>,
    helper_fns: &BTreeMap<(String, Option<String>, String), HelperFnFact>,
    visited: &mut BTreeSet<(Option<String>, String)>,
    depth: usize,
    out: &mut Vec<(GuardRule, SourceLoc)>,
) {
    if depth >= 5 {
        return;
    }

    let (owner_key, fn_name, label, guards, nested_calls): (
        Option<String>,
        String,
        String,
        Vec<(GuardRule, SourceLoc)>,
        Vec<HelperCall>,
    ) = match call {
        HelperCall::SelfMethod(m) => {
            if let Some(em) = all_self_methods.get(m) {
                let gs = em
                    .model
                    .guards
                    .iter()
                    .cloned()
                    .zip(em.guard_locs.iter().cloned())
                    .collect();
                (
                    Some(entity_name.to_string()),
                    m.clone(),
                    m.clone(),
                    gs,
                    em.called_helpers.clone(),
                )
            } else if let Some(hf) = helper_fns.get(&(
                crate_name.to_string(),
                Some(entity_name.to_string()),
                m.clone(),
            )) {
                (
                    Some(entity_name.to_string()),
                    m.clone(),
                    m.clone(),
                    hf.guards.clone(),
                    hf.called_helpers.clone(),
                )
            } else {
                return;
            }
        }
        HelperCall::TypeFn(ty, m) => {
            let Some(hf) = helper_fns.get(&(crate_name.to_string(), Some(ty.clone()), m.clone()))
            else {
                return;
            };
            (
                Some(ty.clone()),
                m.clone(),
                format!("{ty}::{m}"),
                hf.guards.clone(),
                hf.called_helpers.clone(),
            )
        }
        HelperCall::FreeFn(f) => {
            let Some(hf) = helper_fns.get(&(crate_name.to_string(), None, f.clone())) else {
                return;
            };
            (
                None,
                f.clone(),
                f.clone(),
                hf.guards.clone(),
                hf.called_helpers.clone(),
            )
        }
    };

    if !visited.insert((owner_key, fn_name)) {
        return;
    }

    for (mut g, gloc) in guards {
        if g.via_helper.is_none() {
            g.via_helper = Some(label.clone());
        }
        if !out
            .iter()
            .any(|(eg, _)| eg.condition == g.condition && eg.rejection == g.rejection)
        {
            out.push((g, gloc));
        }
    }

    for nested in &nested_calls {
        collect_helper_guards(
            crate_name,
            entity_name,
            nested,
            all_self_methods,
            helper_fns,
            visited,
            depth + 1,
            out,
        );
    }
}

fn filter_emitted_events_with_locs(
    raw: &[RawEmittedEvent],
    ev_enum_name: Option<&str>,
    valid_variants: Option<&BTreeSet<String>>,
) -> (Vec<EmittedEvent>, Vec<SourceLoc>) {
    let mut out = Vec::new();
    let mut locs = Vec::new();
    for r in raw {
        if let (Some(expected), Some(hint)) = (ev_enum_name, &r.enum_hint)
            && expected != hint
        {
            continue;
        }
        if let Some(valid) = valid_variants
            && !valid.contains(&r.variant)
        {
            continue;
        }
        let ev = EmittedEvent {
            variant: r.variant.clone(),
            fields: r.fields.clone(),
            condition: r.condition.clone(),
        };
        if !out.contains(&ev) {
            out.push(ev);
            locs.push(r.loc.clone());
        }
    }
    (out, locs)
}
