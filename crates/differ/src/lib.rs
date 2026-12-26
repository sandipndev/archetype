use std::collections::{BTreeMap, BTreeSet};

use archetype_ir::{
    ChangeKind, CreationModel, DiffItem, DiffSourceMap, DiffSourceMapEntry, DomainAtlas,
    DomainDiff, EffectAuthz, EffectModel, EffectTrigger, EmittedEvent, EntityMethodModel,
    EntityModel, EntityPersistenceModel, EntityQueryModel, EntrypointModel, EventVariantModel,
    FieldChange, GuardRule, IdempotencyRule, LedgerPostingEntry, LedgerTemplateModel,
    MigrationSchema, PlanPhaseModel, ProcessPlanModel, RepoCustomFnModel, RepoSqlQuery,
    ServiceCallStep, ServiceMethodModel, ServiceModel, SourceLoc, SourceMap, SqlIndexModel,
    SqlTableModel, ValueMethodModel, ValueObjectModel, VelocityLimitModel,
};

pub fn diff(
    base: &DomainAtlas,
    base_map: &SourceMap,
    head: &DomainAtlas,
    head_map: &SourceMap,
) -> (DomainDiff, DiffSourceMap) {
    let mut out = DomainDiff {
        repo_name: head.repo_name.clone(),
        base_ref: base.git_ref.clone(),
        head_ref: head.git_ref.clone(),
        entities: Vec::new(),
        values: Vec::new(),
        services: Vec::new(),
        effects: Vec::new(),
        entrypoints: Vec::new(),
        plans: Vec::new(),
        ledger: Vec::new(),
        migrations: Vec::new(),
        warnings: Vec::new(),
    };
    let mut dmap = DiffSourceMap {
        base_ref: base.git_ref.clone(),
        head_ref: head.git_ref.clone(),
        changed_files: BTreeSet::new(),
        entries: BTreeMap::new(),
    };

    let all_crates: BTreeSet<&String> = base.crates.keys().chain(head.crates.keys()).collect();
    for crate_name in all_crates {
        let empty = BTreeMap::new();
        let b_ents = base
            .crates
            .get(crate_name)
            .map(|c| &c.entities)
            .unwrap_or(&empty);
        let h_ents = head
            .crates
            .get(crate_name)
            .map(|c| &c.entities)
            .unwrap_or(&empty);

        for name in b_ents
            .keys()
            .chain(h_ents.keys())
            .cloned()
            .collect::<BTreeSet<_>>()
        {
            diff_entity(
                crate_name,
                &name,
                b_ents.get(&name),
                h_ents.get(&name),
                &mut out,
            );
        }

        let empty_vals = BTreeMap::new();
        let b_vals = base
            .crates
            .get(crate_name)
            .map(|c| &c.values)
            .unwrap_or(&empty_vals);
        let h_vals = head
            .crates
            .get(crate_name)
            .map(|c| &c.values)
            .unwrap_or(&empty_vals);

        for name in b_vals
            .keys()
            .chain(h_vals.keys())
            .cloned()
            .collect::<BTreeSet<_>>()
        {
            diff_value_object(
                crate_name,
                &name,
                b_vals.get(&name),
                h_vals.get(&name),
                &mut out,
            );
        }

        let empty_svcs = BTreeMap::new();
        let b_svcs = base
            .crates
            .get(crate_name)
            .map(|c| &c.services)
            .unwrap_or(&empty_svcs);
        let h_svcs = head
            .crates
            .get(crate_name)
            .map(|c| &c.services)
            .unwrap_or(&empty_svcs);

        for name in b_svcs
            .keys()
            .chain(h_svcs.keys())
            .cloned()
            .collect::<BTreeSet<_>>()
        {
            diff_service(
                crate_name,
                &name,
                b_svcs.get(&name),
                h_svcs.get(&name),
                &mut out,
            );
        }

        let empty_effs = BTreeMap::new();
        let b_effs = base
            .crates
            .get(crate_name)
            .map(|c| &c.effects)
            .unwrap_or(&empty_effs);
        let h_effs = head
            .crates
            .get(crate_name)
            .map(|c| &c.effects)
            .unwrap_or(&empty_effs);

        for name in b_effs
            .keys()
            .chain(h_effs.keys())
            .cloned()
            .collect::<BTreeSet<_>>()
        {
            diff_effect(
                crate_name,
                &name,
                b_effs.get(&name),
                h_effs.get(&name),
                &mut out,
            );
        }

        let empty_eps = BTreeMap::new();
        let b_eps = base
            .crates
            .get(crate_name)
            .map(|c| &c.entrypoints)
            .unwrap_or(&empty_eps);
        let h_eps = head
            .crates
            .get(crate_name)
            .map(|c| &c.entrypoints)
            .unwrap_or(&empty_eps);

        for name in b_eps
            .keys()
            .chain(h_eps.keys())
            .cloned()
            .collect::<BTreeSet<_>>()
        {
            diff_entrypoint(
                crate_name,
                &name,
                b_eps.get(&name),
                h_eps.get(&name),
                &mut out,
            );
        }

        let empty_tpls = BTreeMap::new();
        let b_tpls = base
            .crates
            .get(crate_name)
            .map(|c| &c.ledger_templates)
            .unwrap_or(&empty_tpls);
        let h_tpls = head
            .crates
            .get(crate_name)
            .map(|c| &c.ledger_templates)
            .unwrap_or(&empty_tpls);

        for code in b_tpls
            .keys()
            .chain(h_tpls.keys())
            .cloned()
            .collect::<BTreeSet<_>>()
        {
            diff_ledger_template(
                crate_name,
                &code,
                b_tpls.get(&code),
                h_tpls.get(&code),
                &mut out,
            );
        }

        let empty_vels = BTreeMap::new();
        let b_vels = base
            .crates
            .get(crate_name)
            .map(|c| &c.velocity_limits)
            .unwrap_or(&empty_vels);
        let h_vels = head
            .crates
            .get(crate_name)
            .map(|c| &c.velocity_limits)
            .unwrap_or(&empty_vels);

        for name in b_vels
            .keys()
            .chain(h_vels.keys())
            .cloned()
            .collect::<BTreeSet<_>>()
        {
            diff_velocity_limit(
                crate_name,
                &name,
                b_vels.get(&name),
                h_vels.get(&name),
                &mut out,
            );
        }
    }

    diff_plans(&base.plans, &head.plans, &mut out);
    diff_migrations(&base.migrations, &head.migrations, &mut out);

    for item in out
        .entities
        .iter()
        .chain(out.values.iter())
        .chain(out.services.iter())
        .chain(out.effects.iter())
        .chain(out.entrypoints.iter())
        .chain(out.plans.iter())
        .chain(out.ledger.iter())
        .chain(out.migrations.iter())
    {
        let mut ids_to_map = vec![item.node_id.clone()];
        // Also ensure parent `entity:{crate}::{name}`, `value:{crate}::{name}`, `service:{crate}::{name}`, or `effect:{crate}::{name}` is mapped for HTML SpecDiffBlock!
        if let Some((prefix, rest)) = item.node_id.split_once(':')
            && !matches!(
                prefix,
                "entity"
                    | "value"
                    | "service"
                    | "effect"
                    | "entrypoint"
                    | "plan"
                    | "ledger_tpl"
                    | "velocity"
                    | "table"
                    | "sql_enum"
                    | "sql_obj"
            )
        {
            let parts: Vec<&str> = rest.split("::").collect();
            if parts.len() >= 2 {
                let parent_kind = if prefix.starts_with("svc_") {
                    "service"
                } else if prefix.starts_with("effect_") {
                    "effect"
                } else if prefix.starts_with('v') {
                    "value"
                } else {
                    "entity"
                };
                ids_to_map.push(format!("{parent_kind}:{}::{}", parts[0], parts[1]));
            }
        }
        for map_id in ids_to_map {
            if dmap.entries.contains_key(&map_id) {
                continue;
            }
            let b_loc = base_map.entries.get(&map_id).map(|e| SourceLoc {
                file: e.file.clone(),
                start_line: e.start_line,
                end_line: e.end_line,
            });
            let h_loc = head_map.entries.get(&map_id).map(|e| SourceLoc {
                file: e.file.clone(),
                start_line: e.start_line,
                end_line: e.end_line,
            });
            if let Some(l) = &h_loc {
                dmap.changed_files.insert(l.file.clone());
            } else if let Some(l) = &b_loc {
                dmap.changed_files.insert(l.file.clone());
            }
            if b_loc.is_some() || h_loc.is_some() {
                dmap.entries.insert(
                    map_id,
                    DiffSourceMapEntry {
                        output_line: None,
                        base: b_loc,
                        head: h_loc,
                    },
                );
            }
        }
    }

    // Only surface warnings relevant to entities/files actually touched by this diff.
    let changed_entity_keys: BTreeSet<(String, String)> = out
        .entities
        .iter()
        .filter_map(|item| {
            let (_, rest) = item.node_id.split_once(':')?;
            let mut parts = rest.split("::");
            let c = parts.next()?;
            let e = parts.next()?;
            Some((c.to_string(), e.to_string()))
        })
        .collect();
    for w in &head.warnings {
        let relevant_file = w
            .file
            .as_ref()
            .is_some_and(|f| dmap.changed_files.contains(f));
        let relevant_entity = changed_entity_keys
            .iter()
            .any(|(c, e)| c == &w.crate_name && w.message.contains(e.as_str()));
        if relevant_file || relevant_entity {
            out.warnings
                .push(format!("[{}] {}: {}", w.hook, w.crate_name, w.message));
        }
    }

    out.entities.sort();
    out.values.sort();
    out.warnings.sort();
    out.warnings.dedup();

    (out, dmap)
}

fn diff_entity(
    crate_name: &str,
    name: &str,
    base: Option<&EntityModel>,
    head: Option<&EntityModel>,
    out: &mut DomainDiff,
) {
    let id = format!("entity:{crate_name}::{name}");
    match (base, head) {
        (None, Some(e)) => out.entities.push(DiffItem {
            kind: ChangeKind::Added,
            node_id: id,
            crate_name: crate_name.to_string(),
            summary: format!(
                "entity {name} ({} fields, {} events, {} cmds)",
                e.fields.len(),
                e.events.len(),
                e.commands.len()
            ),
            details: Vec::new(),
        }),
        (Some(_), None) => out.entities.push(DiffItem {
            kind: ChangeKind::Removed,
            node_id: id,
            crate_name: crate_name.to_string(),
            summary: format!("entity {name}"),
            details: Vec::new(),
        }),
        (Some(be), Some(he)) if be != he => {
            let mut details = Vec::new();

            if be.vis != he.vis {
                details.push(format!(
                    "visibility: {} -> {}",
                    be.vis.as_str(),
                    he.vis.as_str()
                ));
            }
            if be.id_type != he.id_type {
                details.push(format!(
                    "id_type: {} -> {}",
                    be.id_type.as_deref().unwrap_or("none"),
                    he.id_type.as_deref().unwrap_or("none")
                ));
            }
            if be.event_enum != he.event_enum {
                details.push(format!(
                    "event_enum: {} -> {}",
                    be.event_enum.as_deref().unwrap_or("none"),
                    he.event_enum.as_deref().unwrap_or("none")
                ));
            }
            if be.snapshot_type != he.snapshot_type {
                details.push(format!(
                    "snapshot_type: {} -> {}",
                    be.snapshot_type.as_deref().unwrap_or("none"),
                    he.snapshot_type.as_deref().unwrap_or("none")
                ));
            }
            if be.event_order_incomplete != he.event_order_incomplete {
                details.push(format!(
                    "event_order_incomplete: {} -> {}",
                    be.event_order_incomplete, he.event_order_incomplete
                ));
            }
            if be.contracts != he.contracts {
                for c in &be.contracts {
                    if !he.contracts.contains(c) {
                        details.push(format!("- contract {}: {}", c.kind, c.expr));
                    }
                }
                for c in &he.contracts {
                    if !be.contracts.contains(c) {
                        details.push(format!("+ contract {}: {}", c.kind, c.expr));
                    }
                }
            }

            // 1. Fields & Nested
            if be.fields != he.fields {
                let bf: BTreeMap<_, _> = be.fields.iter().map(|f| (&f.name, f)).collect();
                let hf: BTreeMap<_, _> = he.fields.iter().map(|f| (&f.name, f)).collect();
                for fname in bf.keys().chain(hf.keys()).cloned().collect::<BTreeSet<_>>() {
                    match (bf.get(fname), hf.get(fname)) {
                        (None, Some(f)) => {
                            details.push(format!("+ field {}", format_field_model(f)));
                        }
                        (Some(f), None) => {
                            details.push(format!("- field {}", format_field_model(f)));
                        }
                        (Some(o), Some(n)) if o != n => {
                            details.push(format!(
                                "~ field {}: {} -> {}",
                                n.name,
                                format_field_model(o),
                                format_field_model(n)
                            ));
                        }
                        _ => {}
                    }
                }
            }
            if be.nested != he.nested {
                for n in &be.nested {
                    if !he.nested.contains(n) {
                        let sd = if n.soft_delete { " [soft_delete]" } else { "" };
                        details.push(format!("- nested {}: {}{sd}", n.field, n.child_type));
                    }
                }
                for n in &he.nested {
                    if !be.nested.contains(n) {
                        let sd = if n.soft_delete { " [soft_delete]" } else { "" };
                        details.push(format!("+ nested {}: {}{sd}", n.field, n.child_type));
                    }
                }
            }

            // 2. Events
            if be.events != he.events {
                diff_events("event", &be.events, &he.events, &mut details);
            }

            // 3. Creation
            if be.created_by != he.created_by {
                diff_creation(be.created_by.as_ref(), he.created_by.as_ref(), &mut details);
            }

            // 6. Order of events
            if be.event_order != he.event_order {
                for tr in &be.event_order {
                    if !he.event_order.contains(tr) {
                        let cond = tr
                            .condition
                            .as_deref()
                            .map(|c| format!(" [{c}]"))
                            .unwrap_or_default();
                        details.push(format!(
                            "- order {} -> {} (via {}){cond}",
                            tr.from, tr.to, tr.via
                        ));
                    }
                }
                for tr in &he.event_order {
                    if !be.event_order.contains(tr) {
                        let cond = tr
                            .condition
                            .as_deref()
                            .map(|c| format!(" [{c}]"))
                            .unwrap_or_default();
                        details.push(format!(
                            "+ order {} -> {} (via {}){cond}",
                            tr.from, tr.to, tr.via
                        ));
                    }
                }
            }

            // 7. Hydration (what each event changes)
            if be.hydration != he.hydration {
                for ev in be
                    .hydration
                    .keys()
                    .chain(he.hydration.keys())
                    .cloned()
                    .collect::<BTreeSet<_>>()
                {
                    match (be.hydration.get(&ev), he.hydration.get(&ev)) {
                        (None, Some(chs)) => {
                            details.push(format!("+ apply {ev}: {}", format_changes(chs)));
                        }
                        (Some(chs), None) => {
                            details.push(format!("- apply {ev}: {}", format_changes(chs)));
                        }
                        (Some(o), Some(n)) if o != n => {
                            for ch in o {
                                if !n.contains(ch) {
                                    details.push(format!("- apply {ev}: {}", format_change(ch)));
                                }
                            }
                            for ch in n {
                                if !o.contains(ch) {
                                    details.push(format!("+ apply {ev}: {}", format_change(ch)));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }

            // 8b. Entity ordering (`impl Ord`)
            if be.ordering != he.ordering {
                match (&be.ordering, &he.ordering) {
                    (None, Some(h)) => details.push(format!("+ ord: {h}")),
                    (Some(b), None) => details.push(format!("- ord: {b}")),
                    (Some(b), Some(h)) => {
                        details.push(format!("- ord: {b}"));
                        details.push(format!("+ ord: {h}"));
                    }
                    (None, None) => {}
                }
            }

            // 9. Who uses it
            if be.used_by != he.used_by {
                for c in &be.used_by {
                    if !he.used_by.contains(c) {
                        details.push(format!(
                            "- used_by [{}] {} {} -> {}()",
                            c.caller_crate, c.caller_kind, c.caller_name, c.method
                        ));
                    }
                }
                for c in &he.used_by {
                    if !be.used_by.contains(c) {
                        details.push(format!(
                            "+ used_by [{}] {} {} -> {}()",
                            c.caller_crate, c.caller_kind, c.caller_name, c.method
                        ));
                    }
                }
            }

            // 10a. Public events
            if be.public_events != he.public_events {
                for pe in &be.public_events {
                    if !he.public_events.contains(pe) {
                        let g = pe
                            .guard
                            .as_deref()
                            .map(|g| format!(" [if {g}]"))
                            .unwrap_or_default();
                        details.push(format!(
                            "- publishes {}{g} => {} [{}]",
                            pe.source_event, pe.target_event, pe.channel
                        ));
                    }
                }
                for pe in &he.public_events {
                    if !be.public_events.contains(pe) {
                        let g = pe
                            .guard
                            .as_deref()
                            .map(|g| format!(" [if {g}]"))
                            .unwrap_or_default();
                        details.push(format!(
                            "+ publishes {}{g} => {} [{}]",
                            pe.source_event, pe.target_event, pe.channel
                        ));
                    }
                }
            }

            // 10b. Database columns & persistence
            if be.persistence != he.persistence {
                diff_persistence(
                    be.persistence.as_ref(),
                    he.persistence.as_ref(),
                    &mut details,
                );
            }

            if !details.is_empty() {
                out.entities.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("entity {name}"),
                    details,
                });
            }

            let empty_rfns = BTreeMap::new();
            let b_rfns = be
                .persistence
                .as_ref()
                .map(|p| &p.custom_fns)
                .unwrap_or(&empty_rfns);
            let h_rfns = he
                .persistence
                .as_ref()
                .map(|p| &p.custom_fns)
                .unwrap_or(&empty_rfns);
            if b_rfns != h_rfns {
                diff_repo_custom_fns(crate_name, name, b_rfns, h_rfns, out);
            }

            // 4 & 5. All methods diffed uniformly as `fn` with `[likely ...]` tags
            diff_entity_methods(
                crate_name,
                name,
                "cmd",
                Some("likely cmd"),
                &be.commands,
                &he.commands,
                out,
            );
            diff_entity_methods(
                crate_name,
                name,
                "factory",
                Some("likely create"),
                &be.factories,
                &he.factories,
                out,
            );
            diff_entity_methods(
                crate_name,
                name,
                "guard",
                Some("likely assert"),
                &be.guards,
                &he.guards,
                out,
            );

            // 8. Pure domain queries (`fn ... [likely query]`)
            diff_entity_queries(
                crate_name,
                name,
                "query",
                Some("likely query"),
                &be.queries,
                &he.queries,
                out,
            );
        }
        _ => {}
    }
}

fn diff_events(
    kind: &str,
    base: &[EventVariantModel],
    head: &[EventVariantModel],
    details: &mut Vec<String>,
) {
    let bv: BTreeMap<_, _> = base.iter().map(|v| (&v.name, v)).collect();
    let hv: BTreeMap<_, _> = head.iter().map(|v| (&v.name, v)).collect();
    for vn in bv.keys().chain(hv.keys()).cloned().collect::<BTreeSet<_>>() {
        match (bv.get(vn), hv.get(vn)) {
            (None, Some(v)) => details.push(format!("+ {kind} {}", format_variant_sig(v))),
            (Some(_), None) => details.push(format!("- {kind} {vn}")),
            (Some(b), Some(h)) if b != h => {
                details.push(format_variant_field_diff(kind, vn, b, h));
            }
            _ => {}
        }
    }
}

fn diff_creation(
    base: Option<&CreationModel>,
    head: Option<&CreationModel>,
    details: &mut Vec<String>,
) {
    match (base, head) {
        (None, Some(h)) => {
            details.push(format!("+ create {}", h.builder_struct));
            for f in &h.fields {
                details.push(format!("+ create needs {}", format_creation_field(f)));
            }
            for g in &h.guards {
                details.push(format!("+ create {} {}", guard_verb(g), format_guard(g)));
            }
            for ev in &h.initial_events {
                details.push(format!("+ create emit {}", format_emitted(ev)));
            }
        }
        (Some(b), None) => details.push(format!("- create {}", b.builder_struct)),
        (Some(b), Some(h)) => {
            if b.builder_struct != h.builder_struct {
                details.push(format!(
                    "create builder: {} -> {}",
                    b.builder_struct, h.builder_struct
                ));
            }
            if b.fields != h.fields {
                let bf: BTreeMap<_, _> = b.fields.iter().map(|f| (&f.name, f)).collect();
                let hf: BTreeMap<_, _> = h.fields.iter().map(|f| (&f.name, f)).collect();
                for fname in bf.keys().chain(hf.keys()).cloned().collect::<BTreeSet<_>>() {
                    match (bf.get(fname), hf.get(fname)) {
                        (None, Some(f)) => {
                            details.push(format!("+ create needs {}", format_creation_field(f)))
                        }
                        (Some(f), None) => {
                            details.push(format!("- create needs {}", format_creation_field(f)))
                        }
                        (Some(o), Some(n)) if o != n => {
                            details.push(format!(
                                "~ create needs {}: {} -> {}",
                                n.name,
                                format_creation_field(o),
                                format_creation_field(n)
                            ))
                        }
                        _ => {}
                    }
                }
            }
            for g in &b.guards {
                if !h.guards.contains(g) {
                    details.push(format!("- create {} {}", guard_verb(g), format_guard(g)));
                }
            }
            for g in &h.guards {
                if !b.guards.contains(g) {
                    details.push(format!("+ create {} {}", guard_verb(g), format_guard(g)));
                }
            }
            for ev in &b.initial_events {
                if !h.initial_events.contains(ev) {
                    details.push(format!("- create emit {}", format_emitted(ev)));
                }
            }
            for ev in &h.initial_events {
                if !b.initial_events.contains(ev) {
                    details.push(format!("+ create emit {}", format_emitted(ev)));
                }
            }
        }
        (None, None) => {}
    }
}

fn diff_persistence(
    base: Option<&EntityPersistenceModel>,
    head: Option<&EntityPersistenceModel>,
    details: &mut Vec<String>,
) {
    match (base, head) {
        (None, Some(h)) => {
            details.push(format!(
                "+ repo {} ({} columns)",
                h.repo_name,
                h.columns.len()
            ));
        }
        (Some(b), None) => details.push(format!("- repo {}", b.repo_name)),
        (Some(b), Some(h)) => {
            if b.repo_name != h.repo_name {
                details.push(format!("repo: {} -> {}", b.repo_name, h.repo_name));
            }
            if b.tbl_prefix != h.tbl_prefix {
                details.push(format!(
                    "tbl_prefix: {} -> {}",
                    b.tbl_prefix.as_deref().unwrap_or("none"),
                    h.tbl_prefix.as_deref().unwrap_or("none")
                ));
            }
            if b.tbl != h.tbl {
                details.push(format!(
                    "tbl: {} -> {}",
                    b.tbl.as_deref().unwrap_or("none"),
                    h.tbl.as_deref().unwrap_or("none")
                ));
            }
            if b.events_tbl != h.events_tbl {
                details.push(format!(
                    "events_tbl: {} -> {}",
                    b.events_tbl.as_deref().unwrap_or("none"),
                    h.events_tbl.as_deref().unwrap_or("none")
                ));
            }
            if b.post_persist_hook != h.post_persist_hook {
                details.push(format!(
                    "post_persist_hook: {} -> {}",
                    b.post_persist_hook.as_deref().unwrap_or("none"),
                    h.post_persist_hook.as_deref().unwrap_or("none")
                ));
            }
            if b.in_op_only != h.in_op_only {
                details.push(format!("in_op_only: {} -> {}", b.in_op_only, h.in_op_only));
            }
            if b.forgettable != h.forgettable {
                details.push(format!(
                    "forgettable: {} -> {}",
                    b.forgettable, h.forgettable
                ));
            }
            if b.soft_delete != h.soft_delete {
                details.push(format!("soft_delete: {} -> {}", b.soft_delete, h.soft_delete));
            }
            if b.snapshot != h.snapshot {
                details.push(format!("snapshot: {} -> {}", b.snapshot, h.snapshot));
            }
            let bc: BTreeMap<_, _> = b.columns.iter().map(|c| (&c.name, c)).collect();
            let hc: BTreeMap<_, _> = h.columns.iter().map(|c| (&c.name, c)).collect();
            for cname in bc.keys().chain(hc.keys()).cloned().collect::<BTreeSet<_>>() {
                match (bc.get(cname), hc.get(cname)) {
                    (None, Some(c)) => details.push(format!("+ col {}", format_repo_col(c))),
                    (Some(c), None) => details.push(format!("- col {}", format_repo_col(c))),
                    (Some(o), Some(n)) if o != n => details.push(format!(
                        "~ col {}: {} -> {}",
                        n.name,
                        format_repo_col(o),
                        format_repo_col(n)
                    )),
                    _ => {}
                }
            }
        }
        (None, None) => {}
    }
}

fn guard_verb(g: &GuardRule) -> &'static str {
    if g.is_fault { "fault" } else { "reject" }
}

fn returns_unit_result(ret: &str) -> bool {
    ret.starts_with("Result<()")
        || ret.contains("::Result<()")
        || ret.starts_with("Result<Idempotent<()>")
        || ret.contains("::Result<Idempotent<()>")
}

fn diff_entity_methods(
    crate_name: &str,
    entity_name: &str,
    node_kind: &str,
    role_tag: Option<&str>,
    base: &BTreeMap<String, EntityMethodModel>,
    head: &BTreeMap<String, EntityMethodModel>,
    out: &mut DomainDiff,
) {
    let resolved_tag = |ret: &str| -> String {
        if node_kind == "guard" && !returns_unit_result(ret) {
            String::new()
        } else {
            role_tag.map(|t| format!(" [{t}]")).unwrap_or_default()
        }
    };
    let mut added_guards: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
    for (mname, hm) in head {
        let bm = base.get(mname);
        for g in &hm.guards {
            let was_in_base = bm.is_some_and(|b| {
                b.guards
                    .iter()
                    .any(|bg| bg.rejection == g.rejection && bg.condition == g.condition)
            });
            if !was_in_base {
                added_guards
                    .entry((g.rejection.as_str(), g.condition.as_str()))
                    .or_default()
                    .push(mname.as_str());
            }
        }
    }

    for name in base
        .keys()
        .chain(head.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("{node_kind}:{crate_name}::{entity_name}::{name}");
        match (base.get(&name), head.get(&name)) {
            (None, Some(m)) => {
                let mut details = Vec::new();
                for idem in &m.idempotent_if {
                    details.push(format!("idempotent_if: {}", format_idem(idem)));
                }
                for g in &m.guards {
                    details.push(format!("{} {}", guard_verb(g), format_guard(g)));
                }
                for e in &m.emitted_events {
                    details.push(format!("emit {}", format_emitted(e)));
                }
                for ch in &m.mutated_fields {
                    details.push(format!("mut {}", format_change(ch)));
                }
                for c in &m.contracts {
                    details.push(format!("contract {}: {}", c.kind, c.expr));
                }
                let tag = resolved_tag(&m.return_type);
                out.entities.push(DiffItem {
                    kind: ChangeKind::Added,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!(
                        "fn {} {entity_name}::{name}({}) -> {}{tag}",
                        m.vis.as_str(),
                        format_params(&m.params),
                        m.return_type
                    ),
                    details,
                });
            }
            (Some(bm), None) => {
                let tag = resolved_tag(&bm.return_type);
                out.entities.push(DiffItem {
                    kind: ChangeKind::Removed,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("fn {entity_name}::{name}{tag}"),
                    details: Vec::new(),
                });
            }
            (Some(bm), Some(hm)) if bm != hm => {
                let mut details = Vec::new();
                if bm.vis != hm.vis {
                    details.push(format!(
                        "visibility: {} -> {}",
                        bm.vis.as_str(),
                        hm.vis.as_str()
                    ));
                }
                if bm.params != hm.params {
                    details.push(format!(
                        "params: ({}) -> ({})",
                        format_params(&bm.params),
                        format_params(&hm.params)
                    ));
                }
                if bm.contracts != hm.contracts {
                    for c in &bm.contracts {
                        if !hm.contracts.contains(c) {
                            details.push(format!("- contract {}: {}", c.kind, c.expr));
                        }
                    }
                    for c in &hm.contracts {
                        if !bm.contracts.contains(c) {
                            details.push(format!("+ contract {}: {}", c.kind, c.expr));
                        }
                    }
                }
                if bm.idempotent_if != hm.idempotent_if {
                    for old in &bm.idempotent_if {
                        if !hm.idempotent_if.contains(old) {
                            details.push(format!("- idempotent_if: {}", format_idem(old)));
                        }
                    }
                    for new in &hm.idempotent_if {
                        if !bm.idempotent_if.contains(new) {
                            details.push(format!("+ idempotent_if: {}", format_idem(new)));
                        }
                    }
                }
                if bm.guards != hm.guards {
                    for g in &bm.guards {
                        if !hm.guards.contains(g) {
                            let moved_note = added_guards
                                .get(&(g.rejection.as_str(), g.condition.as_str()))
                                .map(|targets| {
                                    let others: Vec<&str> = targets
                                        .iter()
                                        .copied()
                                        .filter(|t| *t != name.as_str())
                                        .collect();
                                    if others.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" [moved -> {}]", others.join(", "))
                                    }
                                })
                                .unwrap_or_default();
                            details.push(format!(
                                "- {} {}{moved_note}",
                                guard_verb(g),
                                format_guard(g)
                            ));
                        }
                    }
                    for g in &hm.guards {
                        if !bm.guards.contains(g) {
                            details.push(format!("+ {} {}", guard_verb(g), format_guard(g)));
                        }
                    }
                }
                if bm.emitted_events != hm.emitted_events {
                    for ev in &bm.emitted_events {
                        if !hm.emitted_events.contains(ev) {
                            details.push(format!("- emit {}", format_emitted(ev)));
                        }
                    }
                    for ev in &hm.emitted_events {
                        if !bm.emitted_events.contains(ev) {
                            details.push(format!("+ emit {}", format_emitted(ev)));
                        }
                    }
                }
                if bm.mutated_fields != hm.mutated_fields {
                    for ch in &bm.mutated_fields {
                        if !hm.mutated_fields.contains(ch) {
                            details.push(format!("- mut {}", format_change(ch)));
                        }
                    }
                    for ch in &hm.mutated_fields {
                        if !bm.mutated_fields.contains(ch) {
                            details.push(format!("+ mut {}", format_change(ch)));
                        }
                    }
                }
                if bm.return_type != hm.return_type {
                    details.push(format!("return: {} -> {}", bm.return_type, hm.return_type));
                }
                if !details.is_empty() {
                    let tag = resolved_tag(&hm.return_type);
                    out.entities.push(DiffItem {
                        kind: ChangeKind::Modified,
                        node_id: id,
                        crate_name: crate_name.to_string(),
                        summary: format!("fn {entity_name}::{name}{tag}"),
                        details,
                    });
                }
            }
            _ => {}
        }
    }
}

fn diff_entity_queries(
    crate_name: &str,
    entity_name: &str,
    node_kind: &str,
    role_tag: Option<&str>,
    base: &BTreeMap<String, EntityQueryModel>,
    head: &BTreeMap<String, EntityQueryModel>,
    out: &mut DomainDiff,
) {
    let tag = role_tag.map(|t| format!(" [{t}]")).unwrap_or_default();
    for name in base
        .keys()
        .chain(head.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("{node_kind}:{crate_name}::{entity_name}::{name}");
        match (base.get(&name), head.get(&name)) {
            (None, Some(q)) => out.entities.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!(
                    "fn {} {entity_name}::{name}({}) -> {}{tag}",
                    q.vis.as_str(),
                    format_params(&q.params),
                    q.return_type
                ),
                details: vec![format!("body: {}", q.rule)],
            }),
            (Some(_), None) => out.entities.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("fn {entity_name}::{name}{tag}"),
                details: Vec::new(),
            }),
            (Some(bq), Some(hq)) if bq != hq => {
                let mut details = Vec::new();
                if bq.vis != hq.vis {
                    details.push(format!(
                        "visibility: {} -> {}",
                        bq.vis.as_str(),
                        hq.vis.as_str()
                    ));
                }
                if bq.params != hq.params {
                    details.push(format!(
                        "params: ({}) -> ({})",
                        format_params(&bq.params),
                        format_params(&hq.params)
                    ));
                }
                if bq.return_type != hq.return_type {
                    details.push(format!("return: {} -> {}", bq.return_type, hq.return_type));
                }
                if bq.rule != hq.rule {
                    details.push(format!("- body: {}", bq.rule));
                    details.push(format!("+ body: {}", hq.rule));
                }
                out.entities.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("fn {entity_name}::{name}{tag}"),
                    details,
                });
            }
            _ => {}
        }
    }
}

fn diff_value_object(
    crate_name: &str,
    name: &str,
    base: Option<&ValueObjectModel>,
    head: Option<&ValueObjectModel>,
    out: &mut DomainDiff,
) {
    let id = format!("value:{crate_name}::{name}");
    match (base, head) {
        (None, Some(v)) => out.values.push(DiffItem {
            kind: ChangeKind::Added,
            node_id: id,
            crate_name: crate_name.to_string(),
            summary: format!(
                "value {name} ({} create, {} cmd, {} assert, {} fn)",
                v.constructors.len(),
                v.commands.len(),
                v.assertions.len(),
                v.functions.len()
            ),
            details: Vec::new(),
        }),
        (Some(_), None) => out.values.push(DiffItem {
            kind: ChangeKind::Removed,
            node_id: id,
            crate_name: crate_name.to_string(),
            summary: format!("value {name}"),
            details: Vec::new(),
        }),
        (Some(bv), Some(hv)) if bv != hv => {
            let mut details = Vec::new();
            if bv.vis != hv.vis {
                details.push(format!(
                    "visibility: {} -> {}",
                    bv.vis.as_str(),
                    hv.vis.as_str()
                ));
            }
            if bv.fields != hv.fields {
                let bf: BTreeMap<_, _> = bv.fields.iter().map(|f| (&f.name, f)).collect();
                let hf: BTreeMap<_, _> = hv.fields.iter().map(|f| (&f.name, f)).collect();
                for fname in bf.keys().chain(hf.keys()).cloned().collect::<BTreeSet<_>>() {
                    match (bf.get(fname), hf.get(fname)) {
                        (None, Some(f)) => {
                            details.push(format!("+ field {}", format_field_model(f)));
                        }
                        (Some(f), None) => {
                            details.push(format!("- field {}", format_field_model(f)));
                        }
                        (Some(o), Some(n)) if o != n => {
                            details.push(format!(
                                "~ field {}: {} -> {}",
                                n.name,
                                format_field_model(o),
                                format_field_model(n)
                            ));
                        }
                        _ => {}
                    }
                }
            }
            if bv.variants != hv.variants {
                diff_events("variant", &bv.variants, &hv.variants, &mut details);
            }
            if bv.ordering != hv.ordering {
                match (&bv.ordering, &hv.ordering) {
                    (None, Some(h)) => details.push(format!("+ ord: {h}")),
                    (Some(b), None) => details.push(format!("- ord: {b}")),
                    (Some(b), Some(h)) => {
                        details.push(format!("- ord: {b}"));
                        details.push(format!("+ ord: {h}"));
                    }
                    (None, None) => {}
                }
            }
            if bv.used_by != hv.used_by {
                for u in &bv.used_by {
                    if !hv.used_by.contains(u) {
                        details.push(format!("- used_by {u}"));
                    }
                }
                for u in &hv.used_by {
                    if !bv.used_by.contains(u) {
                        details.push(format!("+ used_by {u}"));
                    }
                }
            }
            if !details.is_empty() {
                out.values.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("value {name}"),
                    details,
                });
            }

            diff_value_methods(
                crate_name,
                name,
                "vcreate",
                Some("likely create"),
                &bv.constructors,
                &hv.constructors,
                out,
            );
            diff_value_methods(
                crate_name,
                name,
                "vcmd",
                Some("likely cmd"),
                &bv.commands,
                &hv.commands,
                out,
            );
            diff_value_methods(
                crate_name,
                name,
                "vassert",
                Some("likely assert"),
                &bv.assertions,
                &hv.assertions,
                out,
            );
            diff_value_methods(
                crate_name,
                name,
                "vfn",
                Some("likely query"),
                &bv.functions,
                &hv.functions,
                out,
            );
        }
        _ => {}
    }
}

fn diff_value_methods(
    crate_name: &str,
    value_name: &str,
    node_kind: &str,
    role_tag: Option<&str>,
    base: &BTreeMap<String, ValueMethodModel>,
    head: &BTreeMap<String, ValueMethodModel>,
    out: &mut DomainDiff,
) {
    let resolved_tag = |ret: &str| -> String {
        if node_kind == "vfn" && (ret.starts_with("Result<") || ret.contains("::Result<")) {
            String::new()
        } else {
            role_tag.map(|t| format!(" [{t}]")).unwrap_or_default()
        }
    };
    for name in base
        .keys()
        .chain(head.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("{node_kind}:{crate_name}::{value_name}::{name}");
        match (base.get(&name), head.get(&name)) {
            (None, Some(m)) => {
                let mut details = Vec::new();
                for idem in &m.idempotent_if {
                    details.push(format!("idempotent_if: {}", format_idem(idem)));
                }
                for g in &m.guards {
                    details.push(format!("{} {}", guard_verb(g), format_guard(g)));
                }
                for ch in &m.mutated_fields {
                    details.push(format!("mut {}", format_change(ch)));
                }
                if let Some(body) = &m.body {
                    details.push(format!("body: {body}"));
                }
                let tag = resolved_tag(&m.return_type);
                out.values.push(DiffItem {
                    kind: ChangeKind::Added,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!(
                        "fn {} {value_name}::{name}({}) -> {}{tag}",
                        m.vis.as_str(),
                        format_params(&m.params),
                        m.return_type
                    ),
                    details,
                });
            }
            (Some(bm), None) => {
                let tag = resolved_tag(&bm.return_type);
                out.values.push(DiffItem {
                    kind: ChangeKind::Removed,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("fn {value_name}::{name}{tag}"),
                    details: Vec::new(),
                });
            }
            (Some(bm), Some(hm)) if bm != hm => {
                let mut details = Vec::new();
                if bm.vis != hm.vis {
                    details.push(format!(
                        "visibility: {} -> {}",
                        bm.vis.as_str(),
                        hm.vis.as_str()
                    ));
                }
                if bm.params != hm.params {
                    details.push(format!(
                        "params: ({}) -> ({})",
                        format_params(&bm.params),
                        format_params(&hm.params)
                    ));
                }
                if bm.return_type != hm.return_type {
                    details.push(format!("return: {} -> {}", bm.return_type, hm.return_type));
                }
                if bm.idempotent_if != hm.idempotent_if {
                    for old in &bm.idempotent_if {
                        if !hm.idempotent_if.contains(old) {
                            details.push(format!("- idempotent_if: {}", format_idem(old)));
                        }
                    }
                    for new in &hm.idempotent_if {
                        if !bm.idempotent_if.contains(new) {
                            details.push(format!("+ idempotent_if: {}", format_idem(new)));
                        }
                    }
                }
                if bm.guards != hm.guards {
                    for g in &bm.guards {
                        if !hm.guards.contains(g) {
                            details.push(format!("- {} {}", guard_verb(g), format_guard(g)));
                        }
                    }
                    for g in &hm.guards {
                        if !bm.guards.contains(g) {
                            details.push(format!("+ {} {}", guard_verb(g), format_guard(g)));
                        }
                    }
                }
                if bm.mutated_fields != hm.mutated_fields {
                    for ch in &bm.mutated_fields {
                        if !hm.mutated_fields.contains(ch) {
                            details.push(format!("- mut {}", format_change(ch)));
                        }
                    }
                    for ch in &hm.mutated_fields {
                        if !bm.mutated_fields.contains(ch) {
                            details.push(format!("+ mut {}", format_change(ch)));
                        }
                    }
                }
                if bm.body != hm.body {
                    if let Some(b) = &bm.body {
                        details.push(format!("- body: {b}"));
                    }
                    if let Some(h) = &hm.body {
                        details.push(format!("+ body: {h}"));
                    }
                }
                if !details.is_empty() {
                    let tag = resolved_tag(&hm.return_type);
                    out.values.push(DiffItem {
                        kind: ChangeKind::Modified,
                        node_id: id,
                        crate_name: crate_name.to_string(),
                        summary: format!("fn {value_name}::{name}{tag}"),
                        details,
                    });
                }
            }
            _ => {}
        }
    }
}

fn format_sql_query(q: &RepoSqlQuery) -> String {
    if q.args.is_empty() {
        q.sql.clone()
    } else {
        let binds: Vec<String> = q
            .args
            .iter()
            .enumerate()
            .map(|(i, a)| format!("${}={a}", i + 1))
            .collect();
        format!("{} [{}]", q.sql, binds.join(", "))
    }
}

fn diff_repo_custom_fns(
    crate_name: &str,
    entity_name: &str,
    base: &BTreeMap<String, RepoCustomFnModel>,
    head: &BTreeMap<String, RepoCustomFnModel>,
    out: &mut DomainDiff,
) {
    for fname in base
        .keys()
        .chain(head.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("repo_fn:{crate_name}::{entity_name}::{fname}");
        match (base.get(&fname), head.get(&fname)) {
            (None, Some(f)) => {
                let mut details = Vec::new();
                for q in &f.sql_queries {
                    details.push(format!("sql: {}", format_sql_query(q)));
                }
                if let Some(b) = &f.body {
                    details.push(format!("body: {b}"));
                }
                out.entities.push(DiffItem {
                    kind: ChangeKind::Added,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!(
                        "repo fn {} {entity_name}::{fname}({}) -> {}",
                        f.vis.as_str(),
                        format_params(&f.params),
                        f.return_type
                    ),
                    details,
                });
            }
            (Some(_), None) => out.entities.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("repo fn {entity_name}::{fname}"),
                details: Vec::new(),
            }),
            (Some(bf), Some(hf)) if bf != hf => {
                let mut details = Vec::new();
                if bf.vis != hf.vis {
                    details.push(format!(
                        "visibility: {} -> {}",
                        bf.vis.as_str(),
                        hf.vis.as_str()
                    ));
                }
                if bf.params != hf.params {
                    details.push(format!(
                        "params: ({}) -> ({})",
                        format_params(&bf.params),
                        format_params(&hf.params)
                    ));
                }
                if bf.return_type != hf.return_type {
                    details.push(format!("return: {} -> {}", bf.return_type, hf.return_type));
                }
                if bf.sql_queries != hf.sql_queries {
                    for q in &bf.sql_queries {
                        if !hf.sql_queries.contains(q) {
                            details.push(format!("- sql: {}", format_sql_query(q)));
                        }
                    }
                    for q in &hf.sql_queries {
                        if !bf.sql_queries.contains(q) {
                            details.push(format!("+ sql: {}", format_sql_query(q)));
                        }
                    }
                }
                if bf.body != hf.body {
                    if let Some(b) = &bf.body {
                        details.push(format!("- body: {b}"));
                    }
                    if let Some(h) = &hf.body {
                        details.push(format!("+ body: {h}"));
                    }
                }
                if !details.is_empty() {
                    out.entities.push(DiffItem {
                        kind: ChangeKind::Modified,
                        node_id: id,
                        crate_name: crate_name.to_string(),
                        summary: format!("repo fn {entity_name}::{fname}"),
                        details,
                    });
                }
            }
            _ => {}
        }
    }
}

fn format_sql_index(idx: &SqlIndexModel) -> String {
    let prefix = if idx.unique { "unique index" } else { "index" };
    let mut s = format!("{prefix} {} ({})", idx.name, idx.columns);
    if let Some(inc) = &idx.include {
        s.push_str(&format!(" INCLUDE ({inc})"));
    }
    if let Some(wh) = &idx.where_clause {
        s.push_str(&format!(" WHERE {wh}"));
    }
    s
}

fn diff_migrations(base: &MigrationSchema, head: &MigrationSchema, out: &mut DomainDiff) {
    // 1. Tables (columns, constraints, indexes, partitioning)
    for tname in base
        .tables
        .keys()
        .chain(head.tables.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("table::{tname}");
        match (base.tables.get(&tname), head.tables.get(&tname)) {
            (None, Some(t)) => {
                let mut details = Vec::new();
                for c in &t.columns {
                    details.push(format!("col {}: {}", c.name, c.definition));
                }
                for con in &t.constraints {
                    details.push(format!("constraint {con}"));
                }
                if let Some(pb) = &t.partition_by {
                    details.push(format!("partition_by: {pb}"));
                }
                for idx in &t.indexes {
                    details.push(format_sql_index(idx));
                }
                out.migrations.push(DiffItem {
                    kind: ChangeKind::Added,
                    node_id: id,
                    crate_name: t.crate_name.clone(),
                    summary: format!("table {tname}"),
                    details,
                });
            }
            (Some(t), None) => out.migrations.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: t.crate_name.clone(),
                summary: format!("table {tname}"),
                details: Vec::new(),
            }),
            (Some(bt), Some(ht)) if bt != ht => {
                let details = diff_sql_table(bt, ht);
                if !details.is_empty() {
                    out.migrations.push(DiffItem {
                        kind: ChangeKind::Modified,
                        node_id: id,
                        crate_name: ht.crate_name.clone(),
                        summary: format!("table {tname}"),
                        details,
                    });
                }
            }
            _ => {}
        }
    }

    // 2. SQL Enums
    for ename in base
        .enums
        .keys()
        .chain(head.enums.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("sql_enum::{ename}");
        match (base.enums.get(&ename), head.enums.get(&ename)) {
            (None, Some(e)) => out.migrations.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: e.crate_name.clone(),
                summary: format!("enum {ename} ({})", e.variants.join(", ")),
                details: Vec::new(),
            }),
            (Some(e), None) => out.migrations.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: e.crate_name.clone(),
                summary: format!("enum {ename}"),
                details: Vec::new(),
            }),
            (Some(be), Some(he)) if be.variants != he.variants => {
                let mut details = Vec::new();
                for v in &be.variants {
                    if !he.variants.contains(v) {
                        details.push(format!("- variant {v}"));
                    }
                }
                for v in &he.variants {
                    if !be.variants.contains(v) {
                        details.push(format!("+ variant {v}"));
                    }
                }
                if !details.is_empty() {
                    out.migrations.push(DiffItem {
                        kind: ChangeKind::Modified,
                        node_id: id,
                        crate_name: he.crate_name.clone(),
                        summary: format!("enum {ename}"),
                        details,
                    });
                }
            }
            _ => {}
        }
    }

    // 3. Sequences, triggers, functions, views
    for key in base
        .objects
        .keys()
        .chain(head.objects.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        match (base.objects.get(&key), head.objects.get(&key)) {
            (None, Some(o)) => out.migrations.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: format!("sql_obj:{}::{}", o.kind, o.name),
                crate_name: o.crate_name.clone(),
                summary: format!("{} {}", o.kind, o.name),
                details: vec![o.definition.clone()],
            }),
            (Some(o), None) => out.migrations.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: format!("sql_obj:{}::{}", o.kind, o.name),
                crate_name: o.crate_name.clone(),
                summary: format!("{} {}", o.kind, o.name),
                details: Vec::new(),
            }),
            (Some(bo), Some(ho)) if bo.definition != ho.definition => {
                out.migrations.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: format!("sql_obj:{}::{}", ho.kind, ho.name),
                    crate_name: ho.crate_name.clone(),
                    summary: format!("{} {}", ho.kind, ho.name),
                    details: vec![
                        format!("- {}", bo.definition),
                        format!("+ {}", ho.definition),
                    ],
                });
            }
            _ => {}
        }
    }
}

fn diff_sql_table(bt: &SqlTableModel, ht: &SqlTableModel) -> Vec<String> {
    let mut details = Vec::new();
    let bc: BTreeMap<_, _> = bt.columns.iter().map(|c| (&c.name, &c.definition)).collect();
    let hc: BTreeMap<_, _> = ht.columns.iter().map(|c| (&c.name, &c.definition)).collect();
    for cname in bc.keys().chain(hc.keys()).cloned().collect::<BTreeSet<_>>() {
        match (bc.get(cname), hc.get(cname)) {
            (None, Some(def)) => details.push(format!("+ col {cname}: {def}")),
            (Some(def), None) => details.push(format!("- col {cname}: {def}")),
            (Some(bd), Some(hd)) if bd != hd => {
                details.push(format!("~ col {cname}: {bd} -> {hd}"));
            }
            _ => {}
        }
    }
    for c in &bt.constraints {
        if !ht.constraints.contains(c) {
            details.push(format!("- constraint {c}"));
        }
    }
    for c in &ht.constraints {
        if !bt.constraints.contains(c) {
            details.push(format!("+ constraint {c}"));
        }
    }
    if bt.partition_by != ht.partition_by {
        details.push(format!(
            "partition_by: {} -> {}",
            bt.partition_by.as_deref().unwrap_or("none"),
            ht.partition_by.as_deref().unwrap_or("none")
        ));
    }
    for idx in &bt.indexes {
        if !ht.indexes.contains(idx) {
            details.push(format!("- {}", format_sql_index(idx)));
        }
    }
    for idx in &ht.indexes {
        if !bt.indexes.contains(idx) {
            details.push(format!("+ {}", format_sql_index(idx)));
        }
    }
    details
}

fn format_params(params: &[archetype_ir::ParamModel]) -> String {
    params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty))
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_field_model(f: &archetype_ir::FieldModel) -> String {
    let mut flags = Vec::new();
    if f.is_optional {
        flags.push("optional");
    }
    if f.is_default {
        flags.push("default");
    }
    let fstr = if flags.is_empty() {
        String::new()
    } else {
        format!(" [{}]", flags.join(", "))
    };
    format!("{} {}: {}{fstr}", f.vis.as_str(), f.name, f.ty)
}

fn format_creation_field(f: &archetype_ir::CreationFieldModel) -> String {
    let mut flags = Vec::new();
    if f.is_start_fn {
        flags.push("start_fn");
    }
    if f.is_optional {
        flags.push("optional");
    }
    if f.has_default {
        flags.push("default");
    }
    let fstr = if flags.is_empty() {
        String::new()
    } else {
        format!(" [{}]", flags.join(", "))
    };
    format!("{}: {}{fstr}", f.name, f.ty)
}

fn format_repo_col(c: &archetype_ir::RepoColumnModel) -> String {
    let mut cf = Vec::new();
    if let Some(sc) = &c.scope {
        cf.push(format!("scope:{sc}"));
    }
    if c.find_by {
        cf.push("find_by".to_string());
    }
    if c.list_by {
        cf.push("list_by".to_string());
    }
    if c.list_for {
        cf.push("list_for".to_string());
    }
    if c.immutable {
        cf.push("immutable".to_string());
    }
    if c.nullable {
        cf.push("nullable".to_string());
    }
    if c.parent {
        cf.push("parent".to_string());
    }
    if let Some(v) = &c.virtual_expr {
        cf.push(format!("virtual={v}"));
    }
    let ty = c.ty.as_deref().unwrap_or("?");
    let cflags = if cf.is_empty() {
        String::new()
    } else {
        format!(" [{}]", cf.join(", "))
    };
    format!("{}: {}{cflags}", c.name, ty)
}

fn format_guard(g: &GuardRule) -> String {
    match &g.via_helper {
        Some(h) => format!("{} when {} (via {h})", g.rejection, g.condition),
        None => format!("{} when {}", g.rejection, g.condition),
    }
}

fn format_idem(rule: &IdempotencyRule) -> String {
    let mut s = rule.already_applied.clone();
    if let Some(r) = &rule.resets_on {
        s.push_str(&format!(" resets_on: {r}"));
    }
    if let Some(snap) = &rule.snapshot {
        s.push_str(&format!(" snapshot: {snap}"));
    }
    s
}

fn format_emitted(ev: &EmittedEvent) -> String {
    let mut s = ev.variant.clone();
    if !ev.fields.is_empty() {
        let fs: Vec<String> = ev
            .fields
            .iter()
            .map(|f| {
                if f.name.starts_with('_') {
                    f.value.clone()
                } else if f.name == f.value {
                    f.name.clone()
                } else {
                    format!("{} = {}", f.name, f.value)
                }
            })
            .collect();
        if ev.fields.iter().all(|f| f.name.starts_with('_')) {
            s.push_str(&format!("({})", fs.join(", ")));
        } else {
            s.push_str(&format!(" {{ {} }}", fs.join(", ")));
        }
    }
    if let Some(c) = &ev.condition {
        s.push_str(&format!(" when {c}"));
    }
    s
}

fn format_change(ch: &FieldChange) -> String {
    if matches!(ch.op.as_str(), "=" | "+=" | "-=" | "*=" | "/=" | "%=") {
        format!("{} {} {}", ch.field, ch.op, ch.value)
    } else if ch.value.is_empty() {
        format!("{}.{}()", ch.field, ch.op)
    } else {
        format!("{}.{}({})", ch.field, ch.op, ch.value)
    }
}

fn format_changes(chs: &[FieldChange]) -> String {
    chs.iter().map(format_change).collect::<Vec<_>>().join(", ")
}

fn format_variant_sig(v: &EventVariantModel) -> String {
    if v.fields.is_empty() {
        return v.name.clone();
    }
    let fs: Vec<String> = v
        .fields
        .iter()
        .map(|f| {
            if f.name.starts_with('_') {
                f.ty.clone()
            } else {
                format!("{}: {}", f.name, f.ty)
            }
        })
        .collect();
    if v.fields.iter().all(|f| f.name.starts_with('_')) {
        format!("{}({})", v.name, fs.join(", "))
    } else {
        format!("{} {{ {} }}", v.name, fs.join(", "))
    }
}

fn format_variant_field_diff(
    kind: &str,
    vn: &str,
    bv: &EventVariantModel,
    hv: &EventVariantModel,
) -> String {
    let bf: BTreeMap<&str, &str> = bv
        .fields
        .iter()
        .map(|f| (f.name.as_str(), f.ty.as_str()))
        .collect();
    let hf: BTreeMap<&str, &str> = hv
        .fields
        .iter()
        .map(|f| (f.name.as_str(), f.ty.as_str()))
        .collect();
    let mut parts = Vec::new();
    for k in bf.keys().chain(hf.keys()).copied().collect::<BTreeSet<_>>() {
        match (bf.get(k), hf.get(k)) {
            (None, Some(ty)) => parts.push(format!("+ {k}: {ty}")),
            (Some(ty), None) => parts.push(format!("- {k}: {ty}")),
            (Some(bt), Some(ht)) if bt != ht => parts.push(format!("~ {k}: {bt} -> {ht}")),
            _ => {}
        }
    }
    if parts.is_empty() {
        format!("~ {kind} {vn} payload changed")
    } else {
        format!("~ {kind} {vn}: {}", parts.join(", "))
    }
}

fn diff_service(
    crate_name: &str,
    name: &str,
    base: Option<&ServiceModel>,
    head: Option<&ServiceModel>,
    out: &mut DomainDiff,
) {
    match (base, head) {
        (None, Some(h)) => {
            let mut details = Vec::new();
            details.push(format!("kind: {}", h.kind.as_str()));
            for d in &h.dependencies {
                details.push(format!("+ dep {}: {} [{}]", d.field, d.ty, d.kind.as_str()));
            }
            for m in h.operations.values() {
                details.push(format!(
                    "+ {} {}({}) -> {}",
                    m.ctx_kind.as_str(),
                    m.name,
                    format_params(&m.params),
                    m.return_type
                ));
            }
            for m in h.queries.values() {
                details.push(format!(
                    "+ query {}({}) -> {}",
                    m.name,
                    format_params(&m.params),
                    m.return_type
                ));
            }
            out.services.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: format!("service:{crate_name}::{name}"),
                crate_name: crate_name.to_string(),
                summary: format!("service {name} added ({})", h.kind.as_str()),
                details,
            });
        }
        (Some(b), None) => {
            out.services.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: format!("service:{crate_name}::{name}"),
                crate_name: crate_name.to_string(),
                summary: format!("service {name} removed ({})", b.kind.as_str()),
                details: Vec::new(),
            });
        }
        (Some(b), Some(h)) => {
            let mut header_details = Vec::new();
            if b.kind != h.kind {
                header_details.push(format!(
                    "~ kind: {} -> {}",
                    b.kind.as_str(),
                    h.kind.as_str()
                ));
            }
            let b_deps: BTreeMap<&str, (&str, &str)> = b
                .dependencies
                .iter()
                .map(|d| (d.field.as_str(), (d.ty.as_str(), d.kind.as_str())))
                .collect();
            let h_deps: BTreeMap<&str, (&str, &str)> = h
                .dependencies
                .iter()
                .map(|d| (d.field.as_str(), (d.ty.as_str(), d.kind.as_str())))
                .collect();
            for f in b_deps
                .keys()
                .chain(h_deps.keys())
                .copied()
                .collect::<BTreeSet<_>>()
            {
                match (b_deps.get(f), h_deps.get(f)) {
                    (None, Some((ty, k))) => header_details.push(format!("+ dep {f}: {ty} [{k}]")),
                    (Some((ty, k)), None) => header_details.push(format!("- dep {f}: {ty} [{k}]")),
                    (Some((bt, _)), Some((ht, _))) if bt != ht => {
                        header_details.push(format!("~ dep {f}: {bt} -> {ht}"));
                    }
                    _ => {}
                }
            }
            if !header_details.is_empty() {
                out.services.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: format!("service:{crate_name}::{name}"),
                    crate_name: crate_name.to_string(),
                    summary: format!("service {name} dependencies changed"),
                    details: header_details,
                });
            }

            diff_service_method_map(
                crate_name,
                name,
                "svc_op",
                "operation",
                &b.operations,
                &h.operations,
                out,
            );
            diff_service_method_map(
                crate_name,
                name,
                "svc_query",
                "query",
                &b.queries,
                &h.queries,
                out,
            );
        }
        (None, None) => {}
    }
}

fn diff_service_method_map(
    crate_name: &str,
    svc_name: &str,
    prefix: &str,
    label: &str,
    base: &BTreeMap<String, ServiceMethodModel>,
    head: &BTreeMap<String, ServiceMethodModel>,
    out: &mut DomainDiff,
) {
    for mname in base
        .keys()
        .chain(head.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        match (base.get(&mname), head.get(&mname)) {
            (None, Some(h)) => {
                let mut details = Vec::new();
                for sb in &h.scope_bounds {
                    details.push(format!("+ scope {sb}"));
                }
                for st in &h.steps {
                    details.push(format!("+ step {}", format_service_step(st)));
                }
                out.services.push(DiffItem {
                    kind: ChangeKind::Added,
                    node_id: format!("{prefix}:{crate_name}::{svc_name}::{mname}"),
                    crate_name: crate_name.to_string(),
                    summary: format!(
                        "{svc_name}.{mname} ({label}) added: ({}) -> {}",
                        format_params(&h.params),
                        h.return_type
                    ),
                    details,
                });
            }
            (Some(_), None) => {
                out.services.push(DiffItem {
                    kind: ChangeKind::Removed,
                    node_id: format!("{prefix}:{crate_name}::{svc_name}::{mname}"),
                    crate_name: crate_name.to_string(),
                    summary: format!("{svc_name}.{mname} ({label}) removed"),
                    details: Vec::new(),
                });
            }
            (Some(b), Some(h)) => {
                let mut details = Vec::new();
                if b.ctx_kind != h.ctx_kind {
                    details.push(format!(
                        "~ ctx: {} -> {}",
                        b.ctx_kind.as_str(),
                        h.ctx_kind.as_str()
                    ));
                }
                let bs = format!("({}) -> {}", format_params(&b.params), b.return_type);
                let hs = format!("({}) -> {}", format_params(&h.params), h.return_type);
                if bs != hs {
                    details.push(format!("~ sig: {bs} -> {hs}"));
                }
                if b.rejection != h.rejection {
                    details.push(format!(
                        "~ rejection: {} -> {}",
                        b.rejection.as_deref().unwrap_or("none"),
                        h.rejection.as_deref().unwrap_or("none")
                    ));
                }
                let b_sc: BTreeSet<&str> = b.scope_bounds.iter().map(String::as_str).collect();
                let h_sc: BTreeSet<&str> = h.scope_bounds.iter().map(String::as_str).collect();
                for s in h_sc.difference(&b_sc) {
                    details.push(format!("+ scope {s}"));
                }
                for s in b_sc.difference(&h_sc) {
                    details.push(format!("- scope {s}"));
                }
                let b_gr: BTreeSet<&str> = b.grants.iter().map(String::as_str).collect();
                let h_gr: BTreeSet<&str> = h.grants.iter().map(String::as_str).collect();
                for g in h_gr.difference(&b_gr) {
                    details.push(format!("+ grant {g}"));
                }
                for g in b_gr.difference(&h_gr) {
                    details.push(format!("- grant {g}"));
                }
                let b_steps: Vec<String> = b.steps.iter().map(format_service_step).collect();
                let h_steps: Vec<String> = h.steps.iter().map(format_service_step).collect();
                if b_steps != h_steps {
                    let b_set: BTreeSet<&str> = b_steps.iter().map(String::as_str).collect();
                    let h_set: BTreeSet<&str> = h_steps.iter().map(String::as_str).collect();
                    for s in h_set.difference(&b_set) {
                        details.push(format!("+ step {s}"));
                    }
                    for s in b_set.difference(&h_set) {
                        details.push(format!("- step {s}"));
                    }
                    if b_set == h_set {
                        details.push(format!(
                            "~ step order: [{}] -> [{}]",
                            b_steps.join(" -> "),
                            h_steps.join(" -> ")
                        ));
                    }
                }
                if !details.is_empty() {
                    out.services.push(DiffItem {
                        kind: ChangeKind::Modified,
                        node_id: format!("{prefix}:{crate_name}::{svc_name}::{mname}"),
                        crate_name: crate_name.to_string(),
                        summary: format!("{svc_name}.{mname} ({label}) changed"),
                        details,
                    });
                }
            }
            (None, None) => {}
        }
    }
}

fn format_service_step(st: &ServiceCallStep) -> String {
    let target = match &st.target_crate {
        Some(c) => format!("{c}::{}", st.target),
        None => st.target.clone(),
    };
    format!("[{}] {target}::{}", st.kind.as_str(), st.method)
}

fn format_effect_authz(a: &EffectAuthz) -> String {
    if let Some(actor) = &a.actor {
        format!("{}({actor})", a.kind)
    } else {
        match (&a.object, &a.action) {
            (Some(obj), Some(act)) => format!("{}({obj}, {act})", a.kind),
            (Some(obj), None) => format!("{}({obj})", a.kind),
            (None, Some(act)) => format!("{}({act})", a.kind),
            (None, None) => a.kind.clone(),
        }
    }
}

fn diff_effect(
    crate_name: &str,
    name: &str,
    base: Option<&EffectModel>,
    head: Option<&EffectModel>,
    out: &mut DomainDiff,
) {
    match (base, head) {
        (None, Some(h)) => {
            let mut details = Vec::new();
            details.push(format!(
                "caps: [{}, {}{}]",
                h.host.as_str(),
                h.io.as_str(),
                if h.pause == archetype_ir::EffectPause::MayPause {
                    ", may_pause"
                } else {
                    ""
                }
            ));
            if let Some(en) = &h.effect_name {
                details.push(format!("name: \"{en}\""));
            }
            for st in &h.stages {
                for a in &st.authz {
                    details.push(format!("+ authz {}", format_effect_authz(a)));
                }
                for s in &st.steps {
                    details.push(format!(
                        "+ [{}] {}",
                        st.kind.as_str(),
                        format_service_step(s)
                    ));
                }
            }
            out.effects.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: format!("effect:{crate_name}::{name}"),
                crate_name: crate_name.to_string(),
                summary: format!("effect {name} added [{}]", h.host.as_str()),
                details,
            });
        }
        (Some(b), None) => {
            out.effects.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: format!("effect:{crate_name}::{name}"),
                crate_name: crate_name.to_string(),
                summary: format!("effect {name} removed [{}]", b.host.as_str()),
                details: Vec::new(),
            });
        }
        (Some(b), Some(h)) => {
            let mut details = Vec::new();
            if b.host != h.host {
                details.push(format!(
                    "~ host: {} -> {}",
                    b.host.as_str(),
                    h.host.as_str()
                ));
            }
            if b.host_meta != h.host_meta {
                details.push("~ host_meta changed".to_string());
            }
            if b.io != h.io {
                details.push(format!("~ io: {} -> {}", b.io.as_str(), h.io.as_str()));
            }
            if b.pause != h.pause {
                details.push(format!(
                    "~ pause: {} -> {}",
                    b.pause.as_str(),
                    h.pause.as_str()
                ));
            }
            if b.inherits != h.inherits {
                details.push(format!(
                    "~ inherits: {} -> {}",
                    b.inherits.as_deref().unwrap_or("mints"),
                    h.inherits.as_deref().unwrap_or("mints")
                ));
            }
            if b.effect_name != h.effect_name {
                details.push(format!(
                    "~ name: {} -> {}",
                    b.effect_name.as_deref().unwrap_or("none"),
                    h.effect_name.as_deref().unwrap_or("none")
                ));
            }
            if b.args != h.args || b.done != h.done {
                details.push(format!(
                    "~ sig: {} -> {}  ==>  {} -> {}",
                    b.args.as_deref().unwrap_or("()"),
                    b.done.as_deref().unwrap_or("()"),
                    h.args.as_deref().unwrap_or("()"),
                    h.done.as_deref().unwrap_or("()")
                ));
            }
            if b.rejection != h.rejection {
                details.push(format!(
                    "~ rejection: {} -> {}",
                    b.rejection.as_deref().unwrap_or("none"),
                    h.rejection.as_deref().unwrap_or("none")
                ));
            }
            let b_sc: BTreeSet<&str> = b.scope_bounds.iter().map(String::as_str).collect();
            let h_sc: BTreeSet<&str> = h.scope_bounds.iter().map(String::as_str).collect();
            for s in h_sc.difference(&b_sc) {
                details.push(format!("+ scope {s}"));
            }
            for s in b_sc.difference(&h_sc) {
                details.push(format!("- scope {s}"));
            }

            let b_authz: BTreeSet<String> = b
                .stages
                .iter()
                .flat_map(|st| st.authz.iter().map(format_effect_authz))
                .collect();
            let h_authz: BTreeSet<String> = h
                .stages
                .iter()
                .flat_map(|st| st.authz.iter().map(format_effect_authz))
                .collect();
            for a in h_authz.difference(&b_authz) {
                details.push(format!("+ authz {a}"));
            }
            for a in b_authz.difference(&h_authz) {
                details.push(format!("- authz {a}"));
            }

            let b_steps: Vec<String> = b
                .stages
                .iter()
                .flat_map(|st| {
                    st.steps
                        .iter()
                        .map(move |s| format!("[{}] {}", st.kind.as_str(), format_service_step(s)))
                })
                .collect();
            let h_steps: Vec<String> = h
                .stages
                .iter()
                .flat_map(|st| {
                    st.steps
                        .iter()
                        .map(move |s| format!("[{}] {}", st.kind.as_str(), format_service_step(s)))
                })
                .collect();
            if b_steps != h_steps {
                let b_set: BTreeSet<&str> = b_steps.iter().map(String::as_str).collect();
                let h_set: BTreeSet<&str> = h_steps.iter().map(String::as_str).collect();
                for s in h_set.difference(&b_set) {
                    details.push(format!("+ step {s}"));
                }
                for s in b_set.difference(&h_set) {
                    details.push(format!("- step {s}"));
                }
            }

            let b_trigs: BTreeSet<String> = b.triggered_by.iter().map(format_trigger).collect();
            let h_trigs: BTreeSet<String> = h.triggered_by.iter().map(format_trigger).collect();
            for t in h_trigs.difference(&b_trigs) {
                details.push(format!("+ trigger {t}"));
            }
            for t in b_trigs.difference(&h_trigs) {
                details.push(format!("- trigger {t}"));
            }

            if !details.is_empty() {
                out.effects.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: format!("effect:{crate_name}::{name}"),
                    crate_name: crate_name.to_string(),
                    summary: format!("effect {name} changed [{}]", h.host.as_str()),
                    details,
                });
            }
        }
        (None, None) => {}
    }
}

fn format_trigger(t: &EffectTrigger) -> String {
    let evs = if t.events.is_empty() {
        "*".to_string()
    } else {
        t.events.join(", ")
    };
    format!("{evs} (via {})", t.trigger_struct)
}

fn format_plan_phase(p: &PlanPhaseModel) -> String {
    let eff = match (&p.effect_crate, &p.effect) {
        (Some(c), Some(e)) => format!(" -> {c}::{e}"),
        (None, Some(e)) => format!(" -> {e}"),
        _ => String::new(),
    };
    let after = if p.after.is_empty() {
        String::new()
    } else {
        format!(" after [{}]", p.after.join(", "))
    };
    let mode = if p.blocking { "blocking" } else { "non_blocking" };
    format!("{} [{mode}]{eff}{after}", p.name)
}

fn diff_plans(
    base: &BTreeMap<String, ProcessPlanModel>,
    head: &BTreeMap<String, ProcessPlanModel>,
    out: &mut DomainDiff,
) {
    for name in base.keys().chain(head.keys()).cloned().collect::<BTreeSet<_>>() {
        match (base.get(&name), head.get(&name)) {
            (None, Some(h)) => {
                out.plans.push(DiffItem {
                    kind: ChangeKind::Added,
                    node_id: format!("plan::{name}"),
                    crate_name: h.crate_name.clone(),
                    summary: format!("plan {name} added ({} phases)", h.phases.len()),
                    details: h
                        .phases
                        .iter()
                        .map(|p| format!("+ phase {}", format_plan_phase(p)))
                        .collect(),
                });
            }
            (Some(b), None) => {
                out.plans.push(DiffItem {
                    kind: ChangeKind::Removed,
                    node_id: format!("plan::{name}"),
                    crate_name: b.crate_name.clone(),
                    summary: format!("plan {name} removed"),
                    details: Vec::new(),
                });
            }
            (Some(b), Some(h)) => {
                let b_map: BTreeMap<&str, &PlanPhaseModel> =
                    b.phases.iter().map(|p| (p.name.as_str(), p)).collect();
                let h_map: BTreeMap<&str, &PlanPhaseModel> =
                    h.phases.iter().map(|p| (p.name.as_str(), p)).collect();
                let mut details = Vec::new();
                for pname in b_map
                    .keys()
                    .chain(h_map.keys())
                    .copied()
                    .collect::<BTreeSet<_>>()
                {
                    match (b_map.get(pname), h_map.get(pname)) {
                        (None, Some(hp)) => details.push(format!("+ phase {}", format_plan_phase(hp))),
                        (Some(bp), None) => details.push(format!("- phase {}", format_plan_phase(bp))),
                        (Some(bp), Some(hp)) if bp != hp => {
                            details.push(format!(
                                "~ phase {pname}: {} -> {}",
                                format_plan_phase(bp),
                                format_plan_phase(hp)
                            ));
                        }
                        _ => {}
                    }
                }
                if !details.is_empty() {
                    out.plans.push(DiffItem {
                        kind: ChangeKind::Modified,
                        node_id: format!("plan::{name}"),
                        crate_name: h.crate_name.clone(),
                        summary: format!("plan {name} changed"),
                        details,
                    });
                }
            }
            (None, None) => {}
        }
    }
}

fn diff_entrypoint(
    crate_name: &str,
    name: &str,
    base: Option<&EntrypointModel>,
    head: Option<&EntrypointModel>,
    out: &mut DomainDiff,
) {
    let node_id = format!("entrypoint:{crate_name}::{name}");
    match (base, head) {
        (None, Some(h)) => {
            let mut details = Vec::new();
            for st in &h.steps {
                details.push(format!("+ step {}", format_service_step(st)));
            }
            for ev in &h.events {
                details.push(format!("+ on {ev}"));
            }
            out.entrypoints.push(DiffItem {
                kind: ChangeKind::Added,
                node_id,
                crate_name: crate_name.to_string(),
                summary: format!("{} {name} added -> {}", h.kind.as_str(), h.return_type),
                details,
            });
        }
        (Some(b), None) => {
            out.entrypoints.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id,
                crate_name: crate_name.to_string(),
                summary: format!("{} {name} removed", b.kind.as_str()),
                details: Vec::new(),
            });
        }
        (Some(b), Some(h)) => {
            let mut details = Vec::new();
            if b.params != h.params || b.return_type != h.return_type || b.kind != h.kind {
                let b_sig = format!(
                    "{}({}) -> {}",
                    b.kind.as_str(),
                    b.params
                        .iter()
                        .map(|p| format!("{}: {}", p.name, p.ty))
                        .collect::<Vec<_>>()
                        .join(", "),
                    b.return_type
                );
                let h_sig = format!(
                    "{}({}) -> {}",
                    h.kind.as_str(),
                    h.params
                        .iter()
                        .map(|p| format!("{}: {}", p.name, p.ty))
                        .collect::<Vec<_>>()
                        .join(", "),
                    h.return_type
                );
                details.push(format!("~ sig: {b_sig} => {h_sig}"));
            }
            let b_steps: BTreeSet<String> = b.steps.iter().map(format_service_step).collect();
            let h_steps: BTreeSet<String> = h.steps.iter().map(format_service_step).collect();
            for s in h_steps.difference(&b_steps) {
                details.push(format!("+ step {s}"));
            }
            for s in b_steps.difference(&h_steps) {
                details.push(format!("- step {s}"));
            }
            let b_evs: BTreeSet<&str> = b.events.iter().map(String::as_str).collect();
            let h_evs: BTreeSet<&str> = h.events.iter().map(String::as_str).collect();
            for ev in h_evs.difference(&b_evs) {
                details.push(format!("+ on {ev}"));
            }
            for ev in b_evs.difference(&h_evs) {
                details.push(format!("- on {ev}"));
            }
            if !details.is_empty() {
                out.entrypoints.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id,
                    crate_name: crate_name.to_string(),
                    summary: format!("{} {name} changed", h.kind.as_str()),
                    details,
                });
            }
        }
        (None, None) => {}
    }
}

fn format_posting_entry(e: &LedgerPostingEntry) -> String {
    let dir = match e.direction.as_str() {
        "DEBIT" => "DR",
        "CREDIT" => "CR",
        other => other,
    };
    let mut s = format!("{dir} [{}] {}", e.layer, e.account);
    if let Some(u) = &e.units {
        s.push_str(&format!(" ({u})"));
    }
    if let Some(c) = &e.currency {
        s.push_str(&format!(" [{c}]"));
    }
    s
}

fn diff_ledger_template(
    crate_name: &str,
    code: &str,
    base: Option<&LedgerTemplateModel>,
    head: Option<&LedgerTemplateModel>,
    out: &mut DomainDiff,
) {
    let node_id = format!("ledger_tpl:{crate_name}::{code}");
    match (base, head) {
        (None, Some(h)) => {
            let side = h
                .side
                .as_deref()
                .map(|s| format!(" [{s}]"))
                .unwrap_or_default();
            out.ledger.push(DiffItem {
                kind: ChangeKind::Added,
                node_id,
                crate_name: crate_name.to_string(),
                summary: format!("tx_template {code}{side} added ({} legs)", h.entries.len()),
                details: h
                    .entries
                    .iter()
                    .map(|e| format!("+ {}", format_posting_entry(e)))
                    .collect(),
            });
        }
        (Some(_), None) => {
            out.ledger.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id,
                crate_name: crate_name.to_string(),
                summary: format!("tx_template {code} removed"),
                details: Vec::new(),
            });
        }
        (Some(b), Some(h)) => {
            let mut details = Vec::new();
            if b.side != h.side {
                details.push(format!(
                    "~ side: {} -> {}",
                    b.side.as_deref().unwrap_or("none"),
                    h.side.as_deref().unwrap_or("none")
                ));
            }
            if b.journal != h.journal {
                details.push(format!(
                    "~ journal: {} -> {}",
                    b.journal.as_deref().unwrap_or("none"),
                    h.journal.as_deref().unwrap_or("none")
                ));
            }
            if b.effective != h.effective {
                details.push(format!(
                    "~ effective: {} -> {}",
                    b.effective.as_deref().unwrap_or("none"),
                    h.effective.as_deref().unwrap_or("none")
                ));
            }
            let b_entries: BTreeSet<String> = b.entries.iter().map(format_posting_entry).collect();
            let h_entries: BTreeSet<String> = h.entries.iter().map(format_posting_entry).collect();
            for e in h_entries.difference(&b_entries) {
                details.push(format!("+ {e}"));
            }
            for e in b_entries.difference(&h_entries) {
                details.push(format!("- {e}"));
            }
            if !details.is_empty() {
                out.ledger.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id,
                    crate_name: crate_name.to_string(),
                    summary: format!("tx_template {code} changed"),
                    details,
                });
            }
        }
        (None, None) => {}
    }
}

fn diff_velocity_limit(
    crate_name: &str,
    name: &str,
    base: Option<&VelocityLimitModel>,
    head: Option<&VelocityLimitModel>,
    out: &mut DomainDiff,
) {
    let node_id = format!("velocity:{crate_name}::{name}");
    let fmt = |v: &VelocityLimitModel| {
        let cond = v
            .condition
            .as_deref()
            .map(|c| format!(" [{c}]"))
            .unwrap_or_default();
        format!("{} [{}] <= {}{cond}", v.direction, v.layer, v.amount)
    };
    match (base, head) {
        (None, Some(h)) => {
            out.ledger.push(DiffItem {
                kind: ChangeKind::Added,
                node_id,
                crate_name: crate_name.to_string(),
                summary: format!("velocity_limit \"{name}\" added: {}", fmt(h)),
                details: Vec::new(),
            });
        }
        (Some(_), None) => {
            out.ledger.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id,
                crate_name: crate_name.to_string(),
                summary: format!("velocity_limit \"{name}\" removed"),
                details: Vec::new(),
            });
        }
        (Some(b), Some(h)) if b != h => {
            out.ledger.push(DiffItem {
                kind: ChangeKind::Modified,
                node_id,
                crate_name: crate_name.to_string(),
                summary: format!("velocity_limit \"{name}\" changed"),
                details: vec![format!("- {}", fmt(b)), format!("+ {}", fmt(h))],
            });
        }
        _ => {}
    }
}
