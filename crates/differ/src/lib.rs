use std::collections::{BTreeMap, BTreeSet};

use archetype_ir::{
    BlastRadiusItem, ChangeKind, CrateModel, DiffItem, DiffSourceMap, DiffSourceMapEntry,
    DomainAtlas, DomainDiff, EntityMethodModel, SourceMap,
};

mod callgraph;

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
        crate_deps: Vec::new(),
        reroutes: Vec::new(),
        use_cases: Vec::new(),
        internal_changes: Vec::new(),
        invariants: Vec::new(),
        ledger: Vec::new(),
        events_and_effects: Vec::new(),
        boundaries_and_authz: Vec::new(),
        escape_hatches: Vec::new(),
        plans: Vec::new(),
        blast_radius: Vec::new(),
        verify_in_rust: Vec::new(),
        warnings: Vec::new(),
    };
    let mut dmap = DiffSourceMap {
        base_ref: base.git_ref.clone(),
        head_ref: head.git_ref.clone(),
        changed_files: BTreeSet::new(),
        entries: BTreeMap::new(),
    };

    let mut touched_public_events: BTreeSet<String> = BTreeSet::new();
    let mut touched_eod_phases: BTreeSet<String> = BTreeSet::new();

    let all_crates: BTreeSet<&String> = base.crates.keys().chain(head.crates.keys()).collect();
    for crate_name in all_crates {
        let b = base.crates.get(crate_name);
        let h = head.crates.get(crate_name);
        diff_crate(crate_name, b, h, &mut out, &mut touched_public_events);
    }

    // Diff public event enums (OBIX contract changes)
    for mod_tag in base
        .public_events
        .keys()
        .chain(head.public_events.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("public_event_module:{mod_tag}");
        match (
            base.public_events.get(&mod_tag),
            head.public_events.get(&mod_tag),
        ) {
            (None, Some(pm)) => {
                for v in &pm.variants {
                    touched_public_events.insert(format!("{}::{}", pm.event_enum, v.name));
                }
                out.events_and_effects.push(DiffItem {
                    kind: ChangeKind::Added,
                    node_id: id,
                    crate_name: mod_tag.clone(),
                    summary: format!(
                        "public_events {} ({} variants)",
                        pm.event_enum,
                        pm.variants.len()
                    ),
                    details: pm
                        .variants
                        .iter()
                        .map(|v| format!("+ {}", format_variant_sig(v)))
                        .collect(),
                });
            }
            (Some(pm), None) => {
                for v in &pm.variants {
                    touched_public_events.insert(format!("{}::{}", pm.event_enum, v.name));
                }
                out.events_and_effects.push(DiffItem {
                    kind: ChangeKind::Removed,
                    node_id: id,
                    crate_name: mod_tag.clone(),
                    summary: format!("public_events {}", pm.event_enum),
                    details: Vec::new(),
                });
            }
            (Some(bp), Some(hp)) if bp != hp => {
                let b_vars: BTreeMap<_, _> = bp.variants.iter().map(|v| (&v.name, v)).collect();
                let h_vars: BTreeMap<_, _> = hp.variants.iter().map(|v| (&v.name, v)).collect();
                let mut details = Vec::new();
                for vn in b_vars
                    .keys()
                    .chain(h_vars.keys())
                    .cloned()
                    .collect::<BTreeSet<_>>()
                {
                    match (b_vars.get(vn), h_vars.get(vn)) {
                        (None, Some(v)) => {
                            touched_public_events.insert(format!("{}::{vn}", hp.event_enum));
                            details.push(format!("+ {}", format_variant_sig(v)));
                        }
                        (Some(v), None) => {
                            touched_public_events.insert(format!("{}::{vn}", bp.event_enum));
                            details.push(format!("- {}", format_variant_sig(v)));
                        }
                        (Some(bv), Some(hv)) if bv != hv => {
                            touched_public_events.insert(format!("{}::{vn}", hp.event_enum));
                            details.push(format_variant_field_diff(vn, bv, hv));
                        }
                        _ => {}
                    }
                }
                if !details.is_empty() {
                    out.events_and_effects.push(DiffItem {
                        kind: ChangeKind::Modified,
                        node_id: id,
                        crate_name: mod_tag.clone(),
                        summary: format!("public_events {}", hp.event_enum),
                        details,
                    });
                }
            }
            _ => {}
        }
    }

    // Diff ingress routes
    let base_routes: BTreeMap<String, &archetype_ir::IngressRoute> = base
        .routes
        .iter()
        .map(|r| {
            (
                format!("route:{}::{}::{}", r.server_crate, r.op_kind, r.op_name),
                r,
            )
        })
        .collect();
    let head_routes: BTreeMap<String, &archetype_ir::IngressRoute> = head
        .routes
        .iter()
        .map(|r| {
            (
                format!("route:{}::{}::{}", r.server_crate, r.op_kind, r.op_name),
                r,
            )
        })
        .collect();
    for id in base_routes
        .keys()
        .chain(head_routes.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        match (base_routes.get(&id), head_routes.get(&id)) {
            (None, Some(r)) => out.boundaries_and_authz.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: r.server_crate.clone(),
                summary: format!(
                    "route {} {} -> [{}]",
                    r.op_kind,
                    r.op_name,
                    r.target_calls.join(", ")
                ),
                details: r
                    .rejection_family
                    .iter()
                    .map(|f| format!("rejects_family: {f}"))
                    .collect(),
            }),
            (Some(r), None) => out.boundaries_and_authz.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: r.server_crate.clone(),
                summary: format!("route {} {}", r.op_kind, r.op_name),
                details: Vec::new(),
            }),
            (Some(br), Some(hr)) if br != hr => {
                let mut details = Vec::new();
                if br.target_calls != hr.target_calls {
                    details.push(format!(
                        "targets: [{}] -> [{}]",
                        br.target_calls.join(", "),
                        hr.target_calls.join(", ")
                    ));
                }
                if br.rejection_family != hr.rejection_family {
                    details.push(format!(
                        "rejects_family: {} -> {}",
                        br.rejection_family.as_deref().unwrap_or("none"),
                        hr.rejection_family.as_deref().unwrap_or("none")
                    ));
                }
                out.boundaries_and_authz.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: hr.server_crate.clone(),
                    summary: format!("route {} {}", hr.op_kind, hr.op_name),
                    details,
                });
            }
            _ => {}
        }
    }

    // Diff plans (EOD & PII)
    diff_plan_list(
        "eod",
        &base.plans.eod_phases,
        &head.plans.eod_phases,
        &mut out.plans,
        Some(&mut touched_eod_phases),
    );
    diff_plan_list(
        "pii",
        &base.plans.pii_erasure_phases,
        &head.plans.pii_erasure_phases,
        &mut out.plans,
        None,
    );

    // Compute 1-hop blast radius for touched public events & EOD phases
    for edge in &head.causal_edges {
        if let Some(ev) = edge.from.strip_prefix("public_event:")
            && (touched_public_events.contains(ev)
                || touched_public_events
                    .iter()
                    .any(|t| ev.ends_with(&format!("::{t}")) || t.ends_with(&format!("::{ev}"))))
        {
            out.blast_radius.push(BlastRadiusItem {
                touched_node: edge.from.clone(),
                relation: edge.relation.clone(),
                impacted_node: edge.to.clone(),
                note: edge
                    .condition
                    .clone()
                    .unwrap_or_else(|| "downstream subscriber".to_string()),
            });
        }
    }
    for phase in &head.plans.eod_phases {
        for dep in &phase.after {
            if touched_eod_phases.contains(dep) {
                out.blast_radius.push(BlastRadiusItem {
                    touched_node: format!("plan:eod::{dep}"),
                    relation: "precedes".to_string(),
                    impacted_node: format!("plan:eod::{}", phase.name),
                    note: "downstream EOD phase".to_string(),
                });
            }
        }
    }

    // Attach DiffSourceMap entries for all diff items
    for item in out
        .invariants
        .iter()
        .chain(out.ledger.iter())
        .chain(out.events_and_effects.iter())
        .chain(out.boundaries_and_authz.iter())
        .chain(out.escape_hatches.iter())
        .chain(out.plans.iter())
    {
        let b_loc = base_map
            .entries
            .get(&item.node_id)
            .map(|e| archetype_ir::SourceLoc {
                file: e.file.clone(),
                start_line: e.start_line,
                end_line: e.end_line,
            });
        let h_loc = head_map
            .entries
            .get(&item.node_id)
            .map(|e| archetype_ir::SourceLoc {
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
                item.node_id.clone(),
                DiffSourceMapEntry {
                    output_line: None,
                    base: b_loc,
                    head: h_loc,
                },
            );
        }
    }

    for w in &head.warnings {
        out.warnings
            .push(format!("[{}] {}: {}", w.hook, w.crate_name, w.message));
    }

    // Compose call-path reroutes, crate dependency shifts, affected use cases & internal logic changes
    callgraph::compose_call_path_diff(base, base_map, head, head_map, &mut out, &mut dmap);

    out.invariants.sort();
    out.ledger.sort();
    out.events_and_effects.sort();
    out.boundaries_and_authz.sort();
    out.escape_hatches.sort();
    out.plans.sort();
    out.blast_radius.sort();
    out.blast_radius.dedup();
    out.warnings.sort();
    out.warnings.dedup();

    (out, dmap)
}

fn diff_crate(
    crate_name: &str,
    base: Option<&CrateModel>,
    head: Option<&CrateModel>,
    out: &mut DomainDiff,
    touched_public_events: &mut BTreeSet<String>,
) {
    // 1. Entities & entity commands/factories/guards/queries
    let empty_entities = BTreeMap::new();
    let b_ents = base.map(|c| &c.entities).unwrap_or(&empty_entities);
    let h_ents = head.map(|c| &c.entities).unwrap_or(&empty_entities);
    for name in b_ents
        .keys()
        .chain(h_ents.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("entity:{crate_name}::{name}");
        match (b_ents.get(&name), h_ents.get(&name)) {
            (None, Some(e)) => out.invariants.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!(
                    "entity {name} ({} cmds, {} factories, {} guards)",
                    e.commands.len(),
                    e.factories.len(),
                    e.guards.len()
                ),
                details: Vec::new(),
            }),
            (Some(_), None) => out.invariants.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("entity {name}"),
                details: Vec::new(),
            }),
            (Some(be), Some(he)) if be != he => {
                if be.vis != he.vis {
                    out.boundaries_and_authz.push(DiffItem {
                        kind: ChangeKind::Modified,
                        node_id: id.clone(),
                        crate_name: crate_name.to_string(),
                        summary: format!(
                            "visibility entity {name}: {} -> {}",
                            be.vis.as_str(),
                            he.vis.as_str()
                        ),
                        details: Vec::new(),
                    });
                }
                if be.fields != he.fields || be.nested != he.nested || be.hydration != he.hydration
                {
                    let mut details = Vec::new();
                    if be.fields != he.fields {
                        let bf: BTreeMap<_, _> = be.fields.iter().map(|f| (&f.name, f)).collect();
                        let hf: BTreeMap<_, _> = he.fields.iter().map(|f| (&f.name, f)).collect();
                        for fname in bf.keys().chain(hf.keys()).cloned().collect::<BTreeSet<_>>() {
                            match (bf.get(fname), hf.get(fname)) {
                                (None, Some(f)) => details.push(format!(
                                    "+ field {} {}: {}",
                                    f.vis.as_str(),
                                    f.name,
                                    f.ty
                                )),
                                (Some(f), None) => details.push(format!(
                                    "- field {} {}: {}",
                                    f.vis.as_str(),
                                    f.name,
                                    f.ty
                                )),
                                (Some(o), Some(n)) if o != n => details
                                    .push(format!("~ field {}: {} -> {}", n.name, o.ty, n.ty)),
                                _ => {}
                            }
                        }
                    }
                    if be.nested != he.nested {
                        details.push("nested child entities changed".to_string());
                    }
                    if be.hydration != he.hydration {
                        for ev in be
                            .hydration
                            .keys()
                            .chain(he.hydration.keys())
                            .cloned()
                            .collect::<BTreeSet<_>>()
                        {
                            match (be.hydration.get(&ev), he.hydration.get(&ev)) {
                                (None, Some(fs)) => details.push(format!(
                                    "+ hydrate {ev} -> {}",
                                    fs.iter().cloned().collect::<Vec<_>>().join(", ")
                                )),
                                (Some(fs), None) => details.push(format!(
                                    "- hydrate {ev} -> {}",
                                    fs.iter().cloned().collect::<Vec<_>>().join(", ")
                                )),
                                (Some(o), Some(n)) if o != n => details.push(format!(
                                    "~ hydrate {ev}: {} -> {}",
                                    o.iter().cloned().collect::<Vec<_>>().join(", "),
                                    n.iter().cloned().collect::<Vec<_>>().join(", ")
                                )),
                                _ => {}
                            }
                        }
                    }
                    out.invariants.push(DiffItem {
                        kind: ChangeKind::Modified,
                        node_id: id,
                        crate_name: crate_name.to_string(),
                        summary: format!("entity {name} structure/hydration"),
                        details,
                    });
                }
                diff_entity_methods(crate_name, &name, "cmd", &be.commands, &he.commands, out);
                diff_entity_methods(
                    crate_name,
                    &name,
                    "factory",
                    &be.factories,
                    &he.factories,
                    out,
                );
                diff_entity_methods(crate_name, &name, "guard", &be.guards, &he.guards, out);
                diff_entity_methods(crate_name, &name, "query", &be.queries, &he.queries, out);
            }
            _ => {}
        }
    }

    // 2. Event enums
    let empty_events = BTreeMap::new();
    let b_evs = base.map(|c| &c.events).unwrap_or(&empty_events);
    let h_evs = head.map(|c| &c.events).unwrap_or(&empty_events);
    for name in b_evs
        .keys()
        .chain(h_evs.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("event_enum:{crate_name}::{name}");
        match (b_evs.get(&name), h_evs.get(&name)) {
            (None, Some(ev)) => out.invariants.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("event_enum {name} ({} variants)", ev.variants.len()),
                details: ev
                    .variants
                    .iter()
                    .map(|v| format!("+ {}", v.name))
                    .collect(),
            }),
            (Some(_), None) => out.invariants.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("event_enum {name}"),
                details: Vec::new(),
            }),
            (Some(bev), Some(hev)) if bev != hev => {
                let b_vars: BTreeMap<_, _> = bev.variants.iter().map(|v| (&v.name, v)).collect();
                let h_vars: BTreeMap<_, _> = hev.variants.iter().map(|v| (&v.name, v)).collect();
                let mut details = Vec::new();
                for vn in b_vars
                    .keys()
                    .chain(h_vars.keys())
                    .cloned()
                    .collect::<BTreeSet<_>>()
                {
                    match (b_vars.get(vn), h_vars.get(vn)) {
                        (None, Some(v)) => {
                            details.push(format!("+ variant {}", format_variant_sig(v)))
                        }
                        (Some(_), None) => details.push(format!("- variant {vn}")),
                        (Some(bv), Some(hv)) if bv != hv => {
                            details.push(format_variant_field_diff(vn, bv, hv));
                        }
                        _ => {}
                    }
                }
                out.invariants.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("event_enum {name}"),
                    details,
                });
            }
            _ => {}
        }
    }

    // 3. Repos
    let empty_repos = BTreeMap::new();
    let b_repos = base.map(|c| &c.repos).unwrap_or(&empty_repos);
    let h_repos = head.map(|c| &c.repos).unwrap_or(&empty_repos);
    for name in b_repos
        .keys()
        .chain(h_repos.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("repo:{crate_name}::{name}");
        match (b_repos.get(&name), h_repos.get(&name)) {
            (None, Some(r)) => out.boundaries_and_authz.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("repo {name} for {}", r.entity),
                details: Vec::new(),
            }),
            (Some(_), None) => out.boundaries_and_authz.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("repo {name}"),
                details: Vec::new(),
            }),
            (Some(br), Some(hr)) if br != hr => {
                let mut details = Vec::new();
                if br.post_persist_hook != hr.post_persist_hook {
                    details.push(format!(
                        "post_persist_hook: {} -> {}",
                        br.post_persist_hook.as_deref().unwrap_or("none"),
                        hr.post_persist_hook.as_deref().unwrap_or("none")
                    ));
                }
                if br.columns != hr.columns {
                    details.push("columns/scopes changed".to_string());
                }
                if br.in_op_only != hr.in_op_only {
                    details.push(format!(
                        "in_op_only: {} -> {}",
                        br.in_op_only, hr.in_op_only
                    ));
                }
                out.boundaries_and_authz.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("repo {name}"),
                    details,
                });
            }
            _ => {}
        }
    }

    // 4. Ledger purposes & templates
    let empty_lp = BTreeMap::new();
    let b_lp = base.map(|c| &c.ledger_purposes).unwrap_or(&empty_lp);
    let h_lp = head.map(|c| &c.ledger_purposes).unwrap_or(&empty_lp);
    for name in b_lp
        .keys()
        .chain(h_lp.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("ledger_purpose:{crate_name}::{name}");
        match (b_lp.get(&name), h_lp.get(&name)) {
            (None, Some(p)) => out.ledger.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!(
                    "purpose {name}: {}, {}, entity={}",
                    p.normal_balance, p.balance_sheet_side, p.entity_account
                ),
                details: Vec::new(),
            }),
            (Some(_), None) => out.ledger.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("purpose {name}"),
                details: Vec::new(),
            }),
            (Some(bp), Some(hp)) if bp != hp => out.ledger.push(DiffItem {
                kind: ChangeKind::Modified,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("purpose {name}"),
                details: vec![format!(
                    "{}/{}/entity={} -> {}/{}/entity={}",
                    bp.normal_balance,
                    bp.balance_sheet_side,
                    bp.entity_account,
                    hp.normal_balance,
                    hp.balance_sheet_side,
                    hp.entity_account
                )],
            }),
            _ => {}
        }
    }

    let empty_lt = BTreeMap::new();
    let b_lt = base.map(|c| &c.ledger_templates).unwrap_or(&empty_lt);
    let h_lt = head.map(|c| &c.ledger_templates).unwrap_or(&empty_lt);
    for code in b_lt
        .keys()
        .chain(h_lt.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("ledger_template:{crate_name}::{code}");
        match (b_lt.get(&code), h_lt.get(&code)) {
            (None, Some(t)) => out.ledger.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("template {code} ({}, {} legs)", t.kind, t.legs.len()),
                details: t
                    .legs
                    .iter()
                    .map(|l| format!("{} {} [{}]", l.direction, l.account, l.layer))
                    .collect(),
            }),
            (Some(_), None) => out.ledger.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("template {code}"),
                details: Vec::new(),
            }),
            (Some(bt), Some(ht)) if bt != ht => {
                let mut details = Vec::new();
                for leg in &bt.legs {
                    if !ht.legs.contains(leg) {
                        details.push(format!(
                            "- leg {} {} [{}]",
                            leg.direction, leg.account, leg.layer
                        ));
                    }
                }
                for leg in &ht.legs {
                    if !bt.legs.contains(leg) {
                        details.push(format!(
                            "+ leg {} {} [{}]",
                            leg.direction, leg.account, leg.layer
                        ));
                    }
                }
                if details.is_empty() {
                    details.push(format!("legs: {} -> {}", bt.legs.len(), ht.legs.len()));
                }
                out.ledger.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("template {code}"),
                    details,
                });
            }
            _ => {}
        }
    }

    // 5. Publishers, Effects, Triggers
    let empty_pubs = BTreeMap::new();
    let b_pubs = base.map(|c| &c.publishers).unwrap_or(&empty_pubs);
    let h_pubs = head.map(|c| &c.publishers).unwrap_or(&empty_pubs);
    for name in b_pubs
        .keys()
        .chain(h_pubs.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("publisher:{crate_name}::{name}");
        match (b_pubs.get(&name), h_pubs.get(&name)) {
            (None, Some(p)) => {
                for m in &p.mappings {
                    touched_public_events.insert(m.target_event.clone());
                }
                out.events_and_effects.push(DiffItem {
                    kind: ChangeKind::Added,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("publisher {name} [{}]", p.channel),
                    details: p
                        .mappings
                        .iter()
                        .map(|m| format!("{} => {}", m.source_event, m.target_event))
                        .collect(),
                });
            }
            (Some(p), None) => {
                for m in &p.mappings {
                    touched_public_events.insert(m.target_event.clone());
                }
                out.events_and_effects.push(DiffItem {
                    kind: ChangeKind::Removed,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("publisher {name}"),
                    details: Vec::new(),
                });
            }
            (Some(bp), Some(hp)) if bp != hp => {
                let mut details = Vec::new();
                for m in &bp.mappings {
                    if !hp.mappings.contains(m) {
                        touched_public_events.insert(m.target_event.clone());
                        let g = m
                            .guard
                            .as_deref()
                            .map(|g| format!(" [if {g}]"))
                            .unwrap_or_default();
                        details.push(format!("- {}{} => {}", m.source_event, g, m.target_event));
                    }
                }
                for m in &hp.mappings {
                    if !bp.mappings.contains(m) {
                        touched_public_events.insert(m.target_event.clone());
                        let g = m
                            .guard
                            .as_deref()
                            .map(|g| format!(" [if {g}]"))
                            .unwrap_or_default();
                        details.push(format!("+ {}{} => {}", m.source_event, g, m.target_event));
                    }
                }
                out.events_and_effects.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("publisher {name}"),
                    details,
                });
            }
            _ => {}
        }
    }

    let empty_effs = BTreeMap::new();
    let b_effs = base.map(|c| &c.effects).unwrap_or(&empty_effs);
    let h_effs = head.map(|c| &c.effects).unwrap_or(&empty_effs);
    for name in b_effs
        .keys()
        .chain(h_effs.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("effect:{crate_name}::{name}");
        match (b_effs.get(&name), h_effs.get(&name)) {
            (None, Some(e)) => out.events_and_effects.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!(
                    "effect \"{}\" ({name}) [{}, {}, {}]",
                    e.name, e.io_cap, e.pause_cap, e.authority_cap
                ),
                details: Vec::new(),
            }),
            (Some(e), None) => out.events_and_effects.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("effect \"{}\" ({name})", e.name),
                details: Vec::new(),
            }),
            (Some(be), Some(he)) if be != he => {
                let mut details = Vec::new();
                if be.io_cap != he.io_cap
                    || be.pause_cap != he.pause_cap
                    || be.authority_cap != he.authority_cap
                {
                    details.push(format!(
                        "caps: ({}, {}, {}) -> ({}, {}, {})",
                        be.io_cap,
                        be.pause_cap,
                        be.authority_cap,
                        he.io_cap,
                        he.pause_cap,
                        he.authority_cap
                    ));
                }
                if be.hosts != he.hosts {
                    for h in be.hosts.difference(&he.hosts) {
                        details.push(format!("- host {h}"));
                    }
                    for h in he.hosts.difference(&be.hosts) {
                        details.push(format!("+ host {h}"));
                    }
                }
                if be.args_type != he.args_type {
                    details.push(format!("args: {} -> {}", be.args_type, he.args_type));
                }
                if be.done_type != he.done_type {
                    details.push(format!("done: {} -> {}", be.done_type, he.done_type));
                }
                if be.error_type != he.error_type {
                    details.push(format!("error: {} -> {}", be.error_type, he.error_type));
                }
                if be.phases != he.phases {
                    details.push(format!(
                        "phases: [{}] -> [{}]",
                        be.phases.join(" -> "),
                        he.phases.join(" -> ")
                    ));
                }
                if be.authz_mints != he.authz_mints {
                    details.push("authz mints changed".to_string());
                }
                if be.spawned_effects != he.spawned_effects {
                    for s in be.spawned_effects.difference(&he.spawned_effects) {
                        details.push(format!("- spawn {s}"));
                    }
                    for s in he.spawned_effects.difference(&be.spawned_effects) {
                        details.push(format!("+ spawn {s}"));
                    }
                }
                if be.called_services != he.called_services {
                    for s in be.called_services.difference(&he.called_services) {
                        details.push(format!("- calls {s}"));
                    }
                    for s in he.called_services.difference(&be.called_services) {
                        details.push(format!("+ calls {s}"));
                    }
                }
                if be.inline_calls != he.inline_calls {
                    for s in be.inline_calls.difference(&he.inline_calls) {
                        details.push(format!("- inline {s}"));
                    }
                    for s in he.inline_calls.difference(&be.inline_calls) {
                        details.push(format!("+ inline {s}"));
                    }
                }
                if be.queue_expr != he.queue_expr {
                    details.push(format!(
                        "queue: {} -> {}",
                        be.queue_expr.as_deref().unwrap_or("none"),
                        he.queue_expr.as_deref().unwrap_or("none")
                    ));
                }
                if be.dedup_key_expr != he.dedup_key_expr {
                    details.push(format!(
                        "dedup: {} -> {}",
                        be.dedup_key_expr.as_deref().unwrap_or("none"),
                        he.dedup_key_expr.as_deref().unwrap_or("none")
                    ));
                }
                if be.uses_io_permit != he.uses_io_permit {
                    details.push(format!(
                        "io_permit: {} -> {}",
                        be.uses_io_permit, he.uses_io_permit
                    ));
                }
                out.events_and_effects.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("effect \"{}\" ({name})", he.name),
                    details,
                });
            }
            _ => {}
        }
    }

    let empty_trigs = BTreeMap::new();
    let b_trigs = base.map(|c| &c.triggers).unwrap_or(&empty_trigs);
    let h_trigs = head.map(|c| &c.triggers).unwrap_or(&empty_trigs);
    for name in b_trigs
        .keys()
        .chain(h_trigs.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("trigger:{crate_name}::{name}");
        match (b_trigs.get(&name), h_trigs.get(&name)) {
            (None, Some(t)) => out.events_and_effects.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!(
                    "trigger \"{}\" ({name}) -> {}",
                    t.subscriber,
                    t.target_effect.as_deref().unwrap_or("unresolved")
                ),
                details: t
                    .matched_events
                    .iter()
                    .map(|m| {
                        let ev = match &m.event_enum {
                            Some(e) => format!("{e}::{}", m.variant),
                            None => m.variant.clone(),
                        };
                        format!("on {ev}")
                    })
                    .collect(),
            }),
            (Some(t), None) => out.events_and_effects.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("trigger \"{}\" ({name})", t.subscriber),
                details: Vec::new(),
            }),
            (Some(bt), Some(ht)) if bt != ht => {
                let mut details = Vec::new();
                if bt.target_effect != ht.target_effect {
                    details.push(format!(
                        "target: {} -> {}",
                        bt.target_effect.as_deref().unwrap_or("unresolved"),
                        ht.target_effect.as_deref().unwrap_or("unresolved")
                    ));
                }
                if bt.channel != ht.channel {
                    details.push(format!("channel: {} -> {}", bt.channel, ht.channel));
                }
                if bt.matched_events != ht.matched_events {
                    for m in &bt.matched_events {
                        if !ht.matched_events.contains(m) {
                            details.push(format!("- on {}", m.variant));
                        }
                    }
                    for m in &ht.matched_events {
                        if !bt.matched_events.contains(m) {
                            details.push(format!("+ on {}", m.variant));
                        }
                    }
                }
                out.events_and_effects.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("trigger \"{}\" ({name})", ht.subscriber),
                    details,
                });
            }
            _ => {}
        }
    }

    // 6. Rejections & Decision Policies
    let empty_rejs = BTreeMap::new();
    let b_rejs = base.map(|c| &c.rejections).unwrap_or(&empty_rejs);
    let h_rejs = head.map(|c| &c.rejections).unwrap_or(&empty_rejs);
    for name in b_rejs
        .keys()
        .chain(h_rejs.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("rejection:{crate_name}::{name}");
        match (b_rejs.get(&name), h_rejs.get(&name)) {
            (None, Some(r)) => out.invariants.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("rejection {name}"),
                details: r.codes.iter().map(|c| format!("code {}", c.code)).collect(),
            }),
            (Some(_), None) => out.invariants.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("rejection {name}"),
                details: Vec::new(),
            }),
            (Some(br), Some(hr)) if br != hr => {
                let mut details = Vec::new();
                let bc: BTreeSet<&str> = br.codes.iter().map(|c| c.code.as_str()).collect();
                let hc: BTreeSet<&str> = hr.codes.iter().map(|c| c.code.as_str()).collect();
                for c in bc.difference(&hc) {
                    details.push(format!("- code {c}"));
                }
                for c in hc.difference(&bc) {
                    details.push(format!("+ code {c}"));
                }
                for d in br.delegates.difference(&hr.delegates) {
                    details.push(format!("- delegate {d}"));
                }
                for d in hr.delegates.difference(&br.delegates) {
                    details.push(format!("+ delegate {d}"));
                }
                for c in br.composes.difference(&hr.composes) {
                    details.push(format!("- compose {c}"));
                }
                for c in hr.composes.difference(&br.composes) {
                    details.push(format!("+ compose {c}"));
                }
                out.invariants.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("rejection {name}"),
                    details,
                });
            }
            _ => {}
        }
    }

    let empty_pols = BTreeMap::new();
    let b_pols = base.map(|c| &c.policies).unwrap_or(&empty_pols);
    let h_pols = head.map(|c| &c.policies).unwrap_or(&empty_pols);
    for name in b_pols
        .keys()
        .chain(h_pols.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("policy:{crate_name}::{name}");
        match (b_pols.get(&name), h_pols.get(&name)) {
            (None, Some(_)) => out.invariants.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("decision_policy \"{name}\""),
                details: Vec::new(),
            }),
            (Some(_), None) => out.invariants.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("decision_policy \"{name}\""),
                details: Vec::new(),
            }),
            (Some(bp), Some(hp)) if bp != hp => out.invariants.push(DiffItem {
                kind: ChangeKind::Modified,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("decision_policy \"{name}\""),
                details: Vec::new(),
            }),
            _ => {}
        }
    }

    // 7. Services & Surfaces (authz / visibility / steps)
    let empty_svcs = BTreeMap::new();
    let b_svcs = base.map(|c| &c.services).unwrap_or(&empty_svcs);
    let h_svcs = head.map(|c| &c.services).unwrap_or(&empty_svcs);
    for name in b_svcs
        .keys()
        .chain(h_svcs.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        if let (Some(bs), Some(hs)) = (b_svcs.get(&name), h_svcs.get(&name)) {
            for mname in bs
                .methods
                .keys()
                .chain(hs.methods.keys())
                .cloned()
                .collect::<BTreeSet<_>>()
            {
                let id = format!("service_fn:{crate_name}::{name}::{mname}");
                match (bs.methods.get(&mname), hs.methods.get(&mname)) {
                    (None, Some(m)) => out.boundaries_and_authz.push(DiffItem {
                        kind: ChangeKind::Added,
                        node_id: id,
                        crate_name: crate_name.to_string(),
                        summary: format!("service {} {name}::{mname}", m.vis.as_str()),
                        details: Vec::new(),
                    }),
                    (Some(_), None) => out.boundaries_and_authz.push(DiffItem {
                        kind: ChangeKind::Removed,
                        node_id: id,
                        crate_name: crate_name.to_string(),
                        summary: format!("service {name}::{mname}"),
                        details: Vec::new(),
                    }),
                    (Some(bm), Some(hm)) if bm != hm => {
                        let mut details = Vec::new();
                        if bm.vis != hm.vis {
                            details.push(format!(
                                "vis: {} -> {}",
                                bm.vis.as_str(),
                                hm.vis.as_str()
                            ));
                        }
                        if bm.authz_checks != hm.authz_checks {
                            details.push("authz checks changed".to_string());
                        }
                        if bm.scopes != hm.scopes {
                            for s in bm.scopes.difference(&hm.scopes) {
                                details.push(format!("- scope {s}"));
                            }
                            for s in hm.scopes.difference(&bm.scopes) {
                                details.push(format!("+ scope {s}"));
                            }
                        }
                        if bm.ledger_posts != hm.ledger_posts {
                            for l in &bm.ledger_posts {
                                if !hm.ledger_posts.contains(l) {
                                    details.push(format!("- ledger_post {l}"));
                                }
                            }
                            for l in &hm.ledger_posts {
                                if !bm.ledger_posts.contains(l) {
                                    details.push(format!("+ ledger_post {l}"));
                                }
                            }
                        }
                        if !details.is_empty() {
                            out.boundaries_and_authz.push(DiffItem {
                                kind: ChangeKind::Modified,
                                node_id: id,
                                crate_name: crate_name.to_string(),
                                summary: format!("service {name}::{mname}"),
                                details,
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // 7b. Domain Configs (define_internal_config! / define_exposed_config!)
    let empty_cfgs = BTreeMap::new();
    let b_cfgs = base.map(|c| &c.configs).unwrap_or(&empty_cfgs);
    let h_cfgs = head.map(|c| &c.configs).unwrap_or(&empty_cfgs);
    for key in b_cfgs
        .keys()
        .chain(h_cfgs.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
    {
        let id = format!("config:{crate_name}::{key}");
        match (b_cfgs.get(&key), h_cfgs.get(&key)) {
            (None, Some(c)) => out.boundaries_and_authz.push(DiffItem {
                kind: ChangeKind::Added,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("config \"{key}\" [{}]: {}", c.visibility, c.ty),
                details: c
                    .fields
                    .iter()
                    .map(|f| format!("+ field {}: {}", f.name, f.ty))
                    .collect(),
            }),
            (Some(c), None) => out.boundaries_and_authz.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("config \"{key}\" [{}]", c.visibility),
                details: Vec::new(),
            }),
            (Some(bc), Some(hc)) if bc != hc => {
                let mut details = Vec::new();
                if bc.struct_name != hc.struct_name {
                    details.push(format!(
                        "struct: {} -> {}",
                        bc.struct_name.as_deref().unwrap_or("?"),
                        hc.struct_name.as_deref().unwrap_or("?")
                    ));
                }
                let bf: BTreeMap<_, _> = bc.fields.iter().map(|f| (&f.name, f)).collect();
                let hf: BTreeMap<_, _> = hc.fields.iter().map(|f| (&f.name, f)).collect();
                for fname in bf.keys().chain(hf.keys()).cloned().collect::<BTreeSet<_>>() {
                    match (bf.get(fname), hf.get(fname)) {
                        (None, Some(f)) => details.push(format!("+ field {}: {}", f.name, f.ty)),
                        (Some(f), None) => details.push(format!("- field {}: {}", f.name, f.ty)),
                        (Some(o), Some(n)) if o.ty != n.ty => {
                            details.push(format!("~ field {}: {} -> {}", n.name, o.ty, n.ty))
                        }
                        _ => {}
                    }
                }
                out.boundaries_and_authz.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!("config \"{key}\" [{}]", hc.visibility),
                    details,
                });
            }
            _ => {}
        }
    }

    // 8. Escape hatches
    let empty_hatches = Vec::new();
    let b_h: BTreeSet<_> = base
        .map(|c| &c.escape_hatches)
        .unwrap_or(&empty_hatches)
        .iter()
        .collect();
    let h_h: BTreeSet<_> = head
        .map(|c| &c.escape_hatches)
        .unwrap_or(&empty_hatches)
        .iter()
        .collect();
    for hatch in h_h.difference(&b_h) {
        out.escape_hatches.push(DiffItem {
            kind: ChangeKind::Added,
            node_id: format!("hatch:{crate_name}::{}::{}", hatch.kind, hatch.symbol),
            crate_name: crate_name.to_string(),
            summary: format!("{} in {}: {}", hatch.kind, hatch.symbol, hatch.detail),
            details: Vec::new(),
        });
    }
    for hatch in b_h.difference(&h_h) {
        out.escape_hatches.push(DiffItem {
            kind: ChangeKind::Removed,
            node_id: format!("hatch:{crate_name}::{}::{}", hatch.kind, hatch.symbol),
            crate_name: crate_name.to_string(),
            summary: format!("{} in {}: {}", hatch.kind, hatch.symbol, hatch.detail),
            details: Vec::new(),
        });
    }
}

fn diff_entity_methods(
    crate_name: &str,
    entity_name: &str,
    kind: &str,
    base: &BTreeMap<String, EntityMethodModel>,
    head: &BTreeMap<String, EntityMethodModel>,
    out: &mut DomainDiff,
) {
    // Index guards added in any method of this entity to detect guard moves (refactors)
    let mut added_guards: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
    for (mname, hm) in head {
        let bm = base.get(mname);
        for g in &hm.guards {
            let was_in_base = bm.is_some_and(|b| b.guards.contains(g));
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
        let id = format!("{kind}:{crate_name}::{entity_name}::{name}");
        match (base.get(&name), head.get(&name)) {
            (None, Some(m)) => {
                let mut details = Vec::new();
                for g in &m.guards {
                    details.push(format!("reject {} when {}", g.rejection, g.condition));
                }
                for e in &m.emitted_events {
                    details.push(format!("emit {}", e.variant));
                }
                out.invariants.push(DiffItem {
                    kind: ChangeKind::Added,
                    node_id: id,
                    crate_name: crate_name.to_string(),
                    summary: format!(
                        "{kind} {} {entity_name}::{name} -> {}",
                        m.vis.as_str(),
                        m.return_type
                    ),
                    details,
                });
            }
            (Some(_), None) => out.invariants.push(DiffItem {
                kind: ChangeKind::Removed,
                node_id: id,
                crate_name: crate_name.to_string(),
                summary: format!("{kind} {entity_name}::{name}"),
                details: Vec::new(),
            }),
            (Some(bm), Some(hm)) if bm != hm => {
                if bm.vis != hm.vis {
                    out.boundaries_and_authz.push(DiffItem {
                        kind: ChangeKind::Modified,
                        node_id: id.clone(),
                        crate_name: crate_name.to_string(),
                        summary: format!(
                            "visibility {kind} {entity_name}::{name}: {} -> {}",
                            bm.vis.as_str(),
                            hm.vis.as_str()
                        ),
                        details: Vec::new(),
                    });
                }
                let mut details = Vec::new();
                if bm.idempotent_if != hm.idempotent_if {
                    for old in &bm.idempotent_if {
                        if !hm.idempotent_if.contains(old) {
                            details.push(format!("- idempotent_if: {old}"));
                        }
                    }
                    for new in &hm.idempotent_if {
                        if !bm.idempotent_if.contains(new) {
                            details.push(format!("+ idempotent_if: {new}"));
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
                                "- reject {} when {}{moved_note}",
                                g.rejection, g.condition
                            ));
                        }
                    }
                    for g in &hm.guards {
                        if !bm.guards.contains(g) {
                            details.push(format!("+ reject {} when {}", g.rejection, g.condition));
                        }
                    }
                }
                if bm.emitted_events != hm.emitted_events {
                    let b_ev: Vec<&str> = bm
                        .emitted_events
                        .iter()
                        .map(|e| e.variant.as_str())
                        .collect();
                    let h_ev: Vec<&str> = hm
                        .emitted_events
                        .iter()
                        .map(|e| e.variant.as_str())
                        .collect();
                    for v in &b_ev {
                        if !h_ev.contains(v) {
                            details.push(format!("- emit {v}"));
                        }
                    }
                    for v in &h_ev {
                        if !b_ev.contains(v) {
                            details.push(format!("+ emit {v}"));
                        }
                    }
                }
                if bm.return_type != hm.return_type {
                    details.push(format!("return: {} -> {}", bm.return_type, hm.return_type));
                }
                if !details.is_empty() {
                    out.invariants.push(DiffItem {
                        kind: ChangeKind::Modified,
                        node_id: id,
                        crate_name: crate_name.to_string(),
                        summary: format!("{kind} {entity_name}::{name}"),
                        details,
                    });
                }
            }
            _ => {}
        }
    }
}

fn diff_plan_list(
    plan_kind: &str,
    base: &[archetype_ir::PlanPhase],
    head: &[archetype_ir::PlanPhase],
    out: &mut Vec<DiffItem>,
    mut touched: Option<&mut BTreeSet<String>>,
) {
    let bm: BTreeMap<_, _> = base.iter().map(|p| (&p.name, p)).collect();
    let hm: BTreeMap<_, _> = head.iter().map(|p| (&p.name, p)).collect();
    for name in bm.keys().chain(hm.keys()).cloned().collect::<BTreeSet<_>>() {
        let id = format!("plan:{plan_kind}::{name}");
        match (bm.get(name), hm.get(name)) {
            (None, Some(p)) => {
                if let Some(t) = touched.as_deref_mut() {
                    t.insert(name.clone());
                }
                out.push(DiffItem {
                    kind: ChangeKind::Added,
                    node_id: id,
                    crate_name: "plans".to_string(),
                    summary: format!("{plan_kind} phase {name} after [{}]", p.after.join(", ")),
                    details: Vec::new(),
                });
            }
            (Some(_), None) => {
                if let Some(t) = touched.as_deref_mut() {
                    t.insert(name.clone());
                }
                out.push(DiffItem {
                    kind: ChangeKind::Removed,
                    node_id: id,
                    crate_name: "plans".to_string(),
                    summary: format!("{plan_kind} phase {name}"),
                    details: Vec::new(),
                });
            }
            (Some(bp), Some(hp)) if bp != hp => {
                if let Some(t) = touched.as_deref_mut() {
                    t.insert(name.clone());
                }
                out.push(DiffItem {
                    kind: ChangeKind::Modified,
                    node_id: id,
                    crate_name: "plans".to_string(),
                    summary: format!("{plan_kind} phase {name}"),
                    details: vec![format!(
                        "after: [{}] -> [{}]",
                        bp.after.join(", "),
                        hp.after.join(", ")
                    )],
                });
            }
            _ => {}
        }
    }
}

fn format_variant_sig(v: &archetype_ir::EventVariantModel) -> String {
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
    vn: &str,
    bv: &archetype_ir::EventVariantModel,
    hv: &archetype_ir::EventVariantModel,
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
        format!("~ variant {vn} payload changed")
    } else {
        format!("~ variant {vn}: {}", parts.join(", "))
    }
}
