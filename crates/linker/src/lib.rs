use std::collections::{BTreeMap, BTreeSet};

use archetype_hooks::FileFacts;
use archetype_ir::{CausalEdge, CrateModel, DomainAtlas, PublicEventModule, SourceMap};
use archetype_loader::LoadedRepo;

mod callgraph;

pub fn link(
    repo: &LoadedRepo,
    active_hooks: BTreeSet<String>,
    facts: Vec<FileFacts>,
) -> (DomainAtlas, SourceMap) {
    let mut atlas = DomainAtlas::new(repo.repo_name.clone(), repo.git_ref.clone());
    atlas.active_hooks = active_hooks;

    let mut sourcemap = SourceMap {
        git_ref: repo.git_ref.clone(),
        entries: BTreeMap::new(),
    };

    for info in repo.crates.values() {
        let mut cm = CrateModel::new(info.name.clone(), info.rel_dir.clone(), info.layer);
        cm.deps = info.deps.clone();
        atlas.crates.insert(info.name.clone(), cm);
    }

    let mut const_table: BTreeMap<String, String> = BTreeMap::new();
    let mut crate_const_table: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut job_effect_args: BTreeMap<String, (Option<String>, Option<String>)> = BTreeMap::new();
    let mut pending_impls: Vec<(String, archetype_hooks::es_entity::EntityImplFragment)> =
        Vec::new();
    let mut pending_creations: Vec<(String, String, archetype_ir::CreationModel)> = Vec::new();
    let mut pending_hydrations: Vec<(String, String, BTreeMap<String, BTreeSet<String>>)> =
        Vec::new();
    let mut raw_pub_modules: Vec<PublicEventModule> = Vec::new();
    let mut all_struct_types: Vec<(String, archetype_hooks::callgraph::StructTypeFact)> =
        Vec::new();
    let mut all_type_aliases: Vec<(String, String, String)> = Vec::new();
    let mut all_fn_calls: Vec<(String, archetype_hooks::callgraph::FnCallFact)> = Vec::new();

    for f in facts {
        for (k, v) in f.const_strings {
            crate_const_table
                .entry((f.crate_name.clone(), k.clone()))
                .or_insert_with(|| v.clone());
            const_table.entry(k).or_insert(v);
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
        for (k, v) in f.job_effect_args {
            job_effect_args.insert(k, v);
        }
        for (node_id, loc) in f.source_locs {
            sourcemap.record(node_id, loc);
        }
        atlas.warnings.extend(f.warnings);
        atlas.routes.extend(f.routes);
        atlas.causal_edges.extend(f.causal_edges);
        atlas.plans.eod_phases.extend(f.eod_phases);
        atlas.plans.pii_erasure_phases.extend(f.pii_erasure_phases);
        raw_pub_modules.extend(f.public_event_modules);

        for imp in f.entity_impls {
            pending_impls.push((f.crate_name.clone(), imp));
        }
        for (target, cr) in f.entity_creations {
            pending_creations.push((f.crate_name.clone(), target, cr));
        }
        for (target, hyd) in f.entity_hydrations {
            pending_hydrations.push((f.crate_name.clone(), target, hyd));
        }

        let Some(cm) = atlas.crates.get_mut(&f.crate_name) else {
            continue;
        };
        cm.outbox_markers.extend(f.outbox_markers);
        for e in f.entities {
            cm.entities.insert(e.name.clone(), e);
        }
        for ev in f.events {
            cm.events.insert(ev.name.clone(), ev);
        }
        for r in f.repos {
            cm.repos.insert(r.name.clone(), r);
        }
        for p in f.publishers {
            cm.publishers.insert(p.name.clone(), p);
        }
        for eff in f.effects {
            cm.effects.insert(eff.struct_name.clone(), eff);
        }
        for tr in f.triggers {
            cm.triggers.insert(tr.struct_name.clone(), tr);
        }
        for sw in f.sweeps {
            cm.sweeps.insert(sw.struct_name.clone(), sw);
        }
        cm.hosts.extend(f.hosts);
        for lp in f.ledger_purposes {
            cm.ledger_purposes.insert(lp.name.clone(), lp);
        }
        for lt in f.ledger_templates {
            cm.ledger_templates.insert(lt.code.clone(), lt);
        }
        for rej in f.rejections {
            cm.rejections.insert(rej.name.clone(), rej);
        }
        for flt in f.faults {
            cm.faults.insert(flt.name.clone(), flt);
        }
        for svc in f.services {
            cm.services.insert(svc.name.clone(), svc);
        }
        for surf in f.surfaces {
            cm.surfaces.insert(surf.name.clone(), surf);
        }
        for pol in f.policies {
            cm.policies.insert(pol.process_type.clone(), pol);
        }
        for vi in f.value_invariants {
            cm.value_invariants.insert(vi.name.clone(), vi);
        }
        for cfg in f.configs {
            cm.configs.insert(cfg.key.clone(), cfg);
        }
        for ps in f.permission_sets {
            cm.permission_sets.insert(ps.name.clone(), ps);
        }
        cm.escape_hatches.extend(f.escape_hatches);
    }

    // Attach entity impl fragments, creations, and hydrations
    for (crate_name, frag) in pending_impls {
        if let Some(cm) = atlas.crates.get_mut(&crate_name)
            && let Some(ent) = cm.entities.get_mut(&frag.struct_name)
        {
            for (name, m, loc) in frag.commands {
                sourcemap.record(format!("cmd:{crate_name}::{}::{name}", ent.name), loc);
                ent.commands.insert(name, m);
            }
            for (name, m, loc) in frag.factories {
                sourcemap.record(format!("factory:{crate_name}::{}::{name}", ent.name), loc);
                ent.factories.insert(name, m);
            }
            for (name, m, loc) in frag.guards {
                sourcemap.record(format!("guard:{crate_name}::{}::{name}", ent.name), loc);
                ent.guards.insert(name, m);
            }
            for (name, m, loc) in frag.queries {
                sourcemap.record(format!("query:{crate_name}::{}::{name}", ent.name), loc);
                ent.queries.insert(name, m);
            }
        }
    }
    for (crate_name, target, cr) in pending_creations {
        if let Some(cm) = atlas.crates.get_mut(&crate_name)
            && let Some(ent) = cm.entities.get_mut(&target)
        {
            ent.created_by = Some(cr);
        }
    }
    for (crate_name, target, hyd) in pending_hydrations {
        if let Some(cm) = atlas.crates.get_mut(&crate_name)
            && let Some(ent) = cm.entities.get_mut(&target)
        {
            for (ev, fields) in hyd {
                ent.hydration.entry(ev).or_default().extend(fields);
            }
        }
    }

    // Merge public event modules (preserve source crate + sourcemap entry)
    let mut variants_by_enum: BTreeMap<String, (String, Vec<archetype_ir::EventVariantModel>)> =
        BTreeMap::new();
    for m in &raw_pub_modules {
        if !m.variants.is_empty() {
            variants_by_enum.insert(
                m.event_enum.clone(),
                (m.module_tag.clone(), m.variants.clone()),
            );
        }
    }
    let mut matched_enums: BTreeSet<String> = BTreeSet::new();
    for m in raw_pub_modules {
        if m.variants.is_empty() {
            let (src_crate, variants) = variants_by_enum
                .get(&m.event_enum)
                .cloned()
                .unwrap_or_else(|| (m.module_tag.clone(), Vec::new()));
            matched_enums.insert(m.event_enum.clone());
            let enum_sm_key = format!("public_event_enum:{src_crate}::{}", m.event_enum);
            if let Some(entry) = sourcemap.entries.get(&enum_sm_key).cloned() {
                sourcemap
                    .entries
                    .insert(format!("public_event_module:{}", m.module_tag), entry);
            }
            atlas.public_events.insert(
                m.module_tag.clone(),
                PublicEventModule {
                    module_tag: m.module_tag,
                    event_enum: m.event_enum,
                    variants,
                },
            );
        }
    }
    // Also retain standalone public event enums not listed in a unified OutboxEvent enum
    for (ev_enum, (src_crate, variants)) in variants_by_enum {
        if !matched_enums.contains(&ev_enum) {
            let enum_sm_key = format!("public_event_enum:{src_crate}::{ev_enum}");
            if let Some(entry) = sourcemap.entries.get(&enum_sm_key).cloned() {
                sourcemap
                    .entries
                    .insert(format!("public_event_module:{ev_enum}"), entry);
            }
            atlas.public_events.insert(
                ev_enum.clone(),
                PublicEventModule {
                    module_tag: src_crate,
                    event_enum: ev_enum,
                    variants,
                },
            );
        }
    }

    // Resolve $const:FOO references & attach JobEffectArgs
    let mut effect_struct_to_name: BTreeMap<String, String> = BTreeMap::new();
    for (cname, cm) in atlas.crates.iter_mut() {
        for eff in cm.effects.values_mut() {
            eff.name = resolve_const(cname, &eff.name, &crate_const_table, &const_table);
            effect_struct_to_name.insert(eff.struct_name.clone(), eff.name.clone());
            let args_key = eff
                .args_type
                .strip_prefix("Vec<")
                .and_then(|s| s.strip_suffix('>'))
                .unwrap_or(&eff.args_type);
            if let Some((q, d)) = job_effect_args.get(args_key) {
                eff.queue_expr = q.clone();
                eff.dedup_key_expr = d.clone();
            }
        }
        for tr in cm.triggers.values_mut() {
            tr.subscriber = resolve_const(cname, &tr.subscriber, &crate_const_table, &const_table);
        }
        for sw in cm.sweeps.values_mut() {
            sw.name = resolve_const(cname, &sw.name, &crate_const_table, &const_table);
        }
        for lt in cm.ledger_templates.values_mut() {
            lt.code = resolve_const(cname, &lt.code, &crate_const_table, &const_table);
            if let Some(et) = &lt.entity_type {
                lt.entity_type = Some(resolve_const(cname, et, &crate_const_table, &const_table));
            }
            if let Some(desc) = &lt.description {
                lt.description = Some(resolve_const(cname, desc, &crate_const_table, &const_table));
            }
        }
        cm.hosts.sort();
        cm.hosts.dedup();
        cm.escape_hatches.sort();
        cm.escape_hatches.dedup();
    }

    // Link HostRegistrations -> EffectModel::hosts & TriggerModel::target_effect
    let mut effect_hosts: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut trigger_targets: BTreeMap<String, String> = BTreeMap::new();
    for cm in atlas.crates.values() {
        for reg in &cm.hosts {
            if reg.host_kind != "OutboxTriggers" && reg.host_kind != "EphemeralTriggers" {
                effect_hosts
                    .entry(reg.effect_struct.clone())
                    .or_default()
                    .insert(reg.host_kind.clone());
            }
            if let Some(trig) = &reg.trigger_struct {
                let target_name = effect_struct_to_name
                    .get(&reg.effect_struct)
                    .cloned()
                    .unwrap_or_else(|| reg.effect_struct.clone());
                trigger_targets.insert(trig.clone(), target_name);
            }
        }
    }

    for cm in atlas.crates.values_mut() {
        for eff in cm.effects.values_mut() {
            if let Some(hs) = effect_hosts.get(&eff.struct_name) {
                eff.hosts.extend(hs.iter().cloned());
            }
        }
        for tr in cm.triggers.values_mut() {
            if let Some(target) = trigger_targets.get(&tr.struct_name) {
                tr.target_effect = Some(target.clone());
            }
        }
    }

    // Build cross-module causal edges: Publisher projections & Trigger -> Effect
    for cm in atlas.crates.values() {
        for pub_m in cm.publishers.values() {
            for proj in &pub_m.mappings {
                atlas.causal_edges.push(CausalEdge {
                    from: format!("event:{}", proj.source_event),
                    relation: format!("publishes[{}]", pub_m.channel),
                    to: format!("public_event:{}", proj.target_event),
                    condition: proj.guard.clone(),
                });
            }
        }
        for tr in cm.triggers.values() {
            let target = tr.target_effect.as_deref().unwrap_or(&tr.subscriber);
            for m in &tr.matched_events {
                let ev_key = match &m.event_enum {
                    Some(en) => format!("{en}::{}", m.variant),
                    None => m.variant.clone(),
                };
                atlas.causal_edges.push(CausalEdge {
                    from: format!("public_event:{ev_key}"),
                    relation: format!("triggers[{}]", tr.channel),
                    to: format!("effect:{target}"),
                    condition: m.filter.clone(),
                });
            }
        }
    }

    // Build end-to-end typed call graph across entry points, services, entities, configs & ledger
    callgraph::build_call_graph(
        &mut atlas,
        &mut sourcemap,
        all_struct_types,
        all_type_aliases,
        all_fn_calls,
    );

    // Prune empty non-domain crates so output stays crisp
    atlas.crates.retain(|_, cm| !cm.is_empty());

    atlas.causal_edges.sort();
    atlas.causal_edges.dedup();
    atlas.routes.sort();
    atlas.routes.dedup();
    atlas.warnings.sort();
    atlas.warnings.dedup();

    (atlas, sourcemap)
}

fn resolve_const(
    crate_name: &str,
    val: &str,
    crate_table: &BTreeMap<(String, String), String>,
    table: &BTreeMap<String, String>,
) -> String {
    if let Some(ident) = val.strip_prefix("$const:") {
        if let Some(v) = crate_table.get(&(crate_name.to_string(), ident.to_string())) {
            return v.clone();
        }
        // Never resolve generic associated const names like `NAME` globally across unrelated crates
        if matches!(ident, "NAME" | "KEY" | "SUBSCRIBER" | "CODE") {
            return val.to_string();
        }
        table.get(ident).cloned().unwrap_or_else(|| val.to_string())
    } else {
        val.to_string()
    }
}
