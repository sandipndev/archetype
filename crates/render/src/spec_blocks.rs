use std::collections::{BTreeMap, BTreeSet};

use archetype_ir::{
    CrateModel, DiffSourceMap, DomainAtlas, DomainConfigModel, DomainDiff, EffectModel,
    EntityMethodModel, EntityModel, EventEnumModel, LedgerTemplateModel, PublicEventModule,
    PublisherModel, RejectionModel, SourceLoc, SourceMap, TriggerModel,
};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct SpecDiffBlock {
    pub id: String,
    pub category: String,
    pub crate_name: String,
    pub title: String,
    pub change: String,
    pub before: String,
    pub after: String,
    pub base_loc: Option<SourceLoc>,
    pub head_loc: Option<SourceLoc>,
}

pub fn build_diff_spec_blocks(
    base: &DomainAtlas,
    head: &DomainAtlas,
    diff: &DomainDiff,
    dmap: &DiffSourceMap,
) -> Vec<SpecDiffBlock> {
    let mut blocks = Vec::new();
    let loc_of = |id: &str| -> (Option<SourceLoc>, Option<SourceLoc>) {
        dmap.entries
            .get(id)
            .map(|e| (e.base.clone(), e.head.clone()))
            .unwrap_or((None, None))
    };

    // 1. Workspace crate dependencies
    if !diff.crate_deps.is_empty() {
        let mut by_crate: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();
        let ws: BTreeSet<&String> = base.crates.keys().chain(head.crates.keys()).collect();
        for d in &diff.crate_deps {
            let entry = by_crate.entry(d.from_crate.clone()).or_insert_with(|| {
                let b = base
                    .crates
                    .get(&d.from_crate)
                    .map(|c| c.deps.iter().filter(|x| ws.contains(x)).cloned().collect())
                    .unwrap_or_default();
                let h = head
                    .crates
                    .get(&d.from_crate)
                    .map(|c| c.deps.iter().filter(|x| ws.contains(x)).cloned().collect())
                    .unwrap_or_default();
                (b, h)
            });
            let _ = entry;
        }
        let mut before = String::new();
        let mut after = String::new();
        for (cname, (bdeps, hdeps)) in &by_crate {
            before.push_str(&format!("crate {cname} deps:\n"));
            for d in bdeps {
                before.push_str(&format!("  -> {d}\n"));
            }
            after.push_str(&format!("crate {cname} deps:\n"));
            for d in hdeps {
                after.push_str(&format!("  -> {d}\n"));
            }
        }
        blocks.push(SpecDiffBlock {
            id: "crate_deps".to_string(),
            category: "deps".to_string(),
            crate_name: "workspace".to_string(),
            title: format!("workspace dependencies ({} crates)", by_crate.len()),
            change: "modified".to_string(),
            before: before.trim_end().to_string(),
            after: after.trim_end().to_string(),
            base_loc: None,
            head_loc: None,
        });
    }

    // 2. Rerouted call paths (exact outgoing edges before vs after, grouped per crate)
    if !diff.reroutes.is_empty() {
        let mut by_crate: BTreeMap<&str, Vec<&archetype_ir::CallPathReroute>> = BTreeMap::new();
        for r in &diff.reroutes {
            by_crate.entry(&r.crate_name).or_default().push(r);
        }
        for (cname, items) in by_crate {
            let mut before = String::new();
            let mut after = String::new();
            let first_id = items[0].node_id.clone();
            for r in items {
                before.push_str(&format!("fn {}:\n", r.display));
                after.push_str(&format!("fn {}:\n", r.display));
                for rem in &r.removed_edges {
                    before.push_str(&format!("  {rem}\n"));
                }
                for add in &r.added_edges {
                    after.push_str(&format!("  {add}\n"));
                }
                before.push('\n');
                after.push('\n');
            }
            let (base_loc, head_loc) = loc_of(&first_id);
            blocks.push(SpecDiffBlock {
                id: format!("reroutes:{cname}"),
                category: "call_paths".to_string(),
                crate_name: cname.to_string(),
                title: format!("{cname} :: call_paths"),
                change: "modified".to_string(),
                before: before.trim_end().to_string(),
                after: after.trim_end().to_string(),
                base_loc,
                head_loc,
            });
        }
    }

    // 3. Per-crate domain objects (Configs, Entities + Events, Ledger, Effects/Triggers, Rejections, Services)
    let all_crates: BTreeSet<&String> = base.crates.keys().chain(head.crates.keys()).collect();
    for cname in all_crates {
        let bcm = base.crates.get(cname);
        let hcm = head.crates.get(cname);

        // 3a. Stored configs
        let b_cfgs = bcm.map(|c| &c.configs);
        let h_cfgs = hcm.map(|c| &c.configs);
        let cfg_keys: BTreeSet<&String> = b_cfgs
            .into_iter()
            .flat_map(|m| m.keys())
            .chain(h_cfgs.into_iter().flat_map(|m| m.keys()))
            .collect();
        for key in cfg_keys {
            let bc = b_cfgs.and_then(|m| m.get(key));
            let hc = h_cfgs.and_then(|m| m.get(key));
            if bc == hc {
                continue;
            }
            let id = format!("config:{cname}::{key}");
            let (base_loc, head_loc) = loc_of(&id);
            let change = match (bc, hc) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => "modified",
            };
            blocks.push(SpecDiffBlock {
                id,
                category: "configs".to_string(),
                crate_name: cname.clone(),
                title: format!("config \"{key}\""),
                change: change.to_string(),
                before: bc.map(format_config_spec).unwrap_or_default(),
                after: hc.map(format_config_spec).unwrap_or_default(),
                base_loc,
                head_loc,
            });
        }

        // 3b. Entities (with companion event enum if present!)
        let b_ents = bcm.map(|c| &c.entities);
        let h_ents = hcm.map(|c| &c.entities);
        let ent_names: BTreeSet<&String> = b_ents
            .into_iter()
            .flat_map(|m| m.keys())
            .chain(h_ents.into_iter().flat_map(|m| m.keys()))
            .collect();
        let mut rendered_events: BTreeSet<String> = BTreeSet::new();
        for ename in ent_names {
            let be = b_ents.and_then(|m| m.get(ename));
            let he = h_ents.and_then(|m| m.get(ename));
            let ev_name = he
                .and_then(|e| e.event_enum.as_ref())
                .or_else(|| be.and_then(|e| e.event_enum.as_ref()));
            let bev = ev_name.and_then(|n| bcm.and_then(|c| c.events.get(n)));
            let hev = ev_name.and_then(|n| hcm.and_then(|c| c.events.get(n)));
            if be == he && bev == hev {
                continue;
            }
            if let Some(en) = ev_name {
                rendered_events.insert(en.clone());
            }
            let id = format!("entity:{cname}::{ename}");
            let (base_loc, head_loc) = loc_of(&id);
            let change = match (be, he) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => "modified",
            };
            let mut b_txt = be.map(format_entity_spec).unwrap_or_default();
            if let Some(ev) = bev {
                if !b_txt.is_empty() {
                    b_txt.push_str("\n\n");
                }
                b_txt.push_str(&format_event_enum_spec(ev));
            }
            let mut h_txt = he.map(format_entity_spec).unwrap_or_default();
            if let Some(ev) = hev {
                if !h_txt.is_empty() {
                    h_txt.push_str("\n\n");
                }
                h_txt.push_str(&format_event_enum_spec(ev));
            }
            blocks.push(SpecDiffBlock {
                id,
                category: "entities".to_string(),
                crate_name: cname.clone(),
                title: format!("entity {ename}"),
                change: change.to_string(),
                before: b_txt,
                after: h_txt,
                base_loc,
                head_loc,
            });
        }

        // Standalone changed event enums (not attached to an entity above)
        let b_evs = bcm.map(|c| &c.events);
        let h_evs = hcm.map(|c| &c.events);
        let ev_names: BTreeSet<&String> = b_evs
            .into_iter()
            .flat_map(|m| m.keys())
            .chain(h_evs.into_iter().flat_map(|m| m.keys()))
            .collect();
        for evn in ev_names {
            if rendered_events.contains(evn) {
                continue;
            }
            let bev = b_evs.and_then(|m| m.get(evn));
            let hev = h_evs.and_then(|m| m.get(evn));
            if bev == hev {
                continue;
            }
            let id = format!("event_enum:{cname}::{evn}");
            let (base_loc, head_loc) = loc_of(&id);
            let change = match (bev, hev) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => "modified",
            };
            blocks.push(SpecDiffBlock {
                id,
                category: "entities".to_string(),
                crate_name: cname.clone(),
                title: format!("events {evn}"),
                change: change.to_string(),
                before: bev.map(format_event_enum_spec).unwrap_or_default(),
                after: hev.map(format_event_enum_spec).unwrap_or_default(),
                base_loc,
                head_loc,
            });
        }

        // 3c. Ledger templates & purposes
        let b_lt = bcm.map(|c| &c.ledger_templates);
        let h_lt = hcm.map(|c| &c.ledger_templates);
        let lt_codes: BTreeSet<&String> = b_lt
            .into_iter()
            .flat_map(|m| m.keys())
            .chain(h_lt.into_iter().flat_map(|m| m.keys()))
            .collect();
        for code in lt_codes {
            let bl = b_lt.and_then(|m| m.get(code));
            let hl = h_lt.and_then(|m| m.get(code));
            if bl == hl {
                continue;
            }
            let id = format!("ledger_template:{cname}::{code}");
            let (base_loc, head_loc) = loc_of(&id);
            let change = match (bl, hl) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => "modified",
            };
            blocks.push(SpecDiffBlock {
                id,
                category: "ledger".to_string(),
                crate_name: cname.clone(),
                title: format!("ledger_template {code}"),
                change: change.to_string(),
                before: bl.map(format_ledger_template_spec).unwrap_or_default(),
                after: hl.map(format_ledger_template_spec).unwrap_or_default(),
                base_loc,
                head_loc,
            });
        }

        // 3d. Effects & Triggers
        let b_effs = bcm.map(|c| &c.effects);
        let h_effs = hcm.map(|c| &c.effects);
        let eff_names: BTreeSet<&String> = b_effs
            .into_iter()
            .flat_map(|m| m.keys())
            .chain(h_effs.into_iter().flat_map(|m| m.keys()))
            .collect();
        for sname in eff_names {
            let be = b_effs.and_then(|m| m.get(sname));
            let he = h_effs.and_then(|m| m.get(sname));
            if be == he {
                continue;
            }
            let id = format!("effect:{cname}::{sname}");
            let (base_loc, head_loc) = loc_of(&id);
            let change = match (be, he) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => "modified",
            };
            let title = he
                .or(be)
                .map(|e| format!("effect \"{}\" ({sname})", e.name))
                .unwrap_or_else(|| format!("effect {sname}"));
            blocks.push(SpecDiffBlock {
                id,
                category: "effects".to_string(),
                crate_name: cname.clone(),
                title,
                change: change.to_string(),
                before: be.map(format_effect_spec).unwrap_or_default(),
                after: he.map(format_effect_spec).unwrap_or_default(),
                base_loc,
                head_loc,
            });
        }

        let b_trigs = bcm.map(|c| &c.triggers);
        let h_trigs = hcm.map(|c| &c.triggers);
        let trig_names: BTreeSet<&String> = b_trigs
            .into_iter()
            .flat_map(|m| m.keys())
            .chain(h_trigs.into_iter().flat_map(|m| m.keys()))
            .collect();
        for tname in trig_names {
            let bt = b_trigs.and_then(|m| m.get(tname));
            let ht = h_trigs.and_then(|m| m.get(tname));
            if bt == ht {
                continue;
            }
            let id = format!("trigger:{cname}::{tname}");
            let (base_loc, head_loc) = loc_of(&id);
            let change = match (bt, ht) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => "modified",
            };
            let title = ht
                .or(bt)
                .map(|t| format!("trigger \"{}\" ({tname})", t.subscriber))
                .unwrap_or_else(|| format!("trigger {tname}"));
            blocks.push(SpecDiffBlock {
                id,
                category: "effects".to_string(),
                crate_name: cname.clone(),
                title,
                change: change.to_string(),
                before: bt.map(format_trigger_spec).unwrap_or_default(),
                after: ht.map(format_trigger_spec).unwrap_or_default(),
                base_loc,
                head_loc,
            });
        }

        // Publishers
        let b_pubs = bcm.map(|c| &c.publishers);
        let h_pubs = hcm.map(|c| &c.publishers);
        let pub_names: BTreeSet<&String> = b_pubs
            .into_iter()
            .flat_map(|m| m.keys())
            .chain(h_pubs.into_iter().flat_map(|m| m.keys()))
            .collect();
        for pname in pub_names {
            let bp = b_pubs.and_then(|m| m.get(pname));
            let hp = h_pubs.and_then(|m| m.get(pname));
            if bp == hp {
                continue;
            }
            let id = format!("publisher:{cname}::{pname}");
            let (base_loc, head_loc) = loc_of(&id);
            let change = match (bp, hp) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => "modified",
            };
            blocks.push(SpecDiffBlock {
                id,
                category: "effects".to_string(),
                crate_name: cname.clone(),
                title: format!("publisher {pname}"),
                change: change.to_string(),
                before: bp.map(format_publisher_spec).unwrap_or_default(),
                after: hp.map(format_publisher_spec).unwrap_or_default(),
                base_loc,
                head_loc,
            });
        }

        // 3e. Rejections
        let b_rejs = bcm.map(|c| &c.rejections);
        let h_rejs = hcm.map(|c| &c.rejections);
        let rej_names: BTreeSet<&String> = b_rejs
            .into_iter()
            .flat_map(|m| m.keys())
            .chain(h_rejs.into_iter().flat_map(|m| m.keys()))
            .collect();
        for rname in rej_names {
            let br = b_rejs.and_then(|m| m.get(rname));
            let hr = h_rejs.and_then(|m| m.get(rname));
            if br == hr {
                continue;
            }
            let id = format!("rejection:{cname}::{rname}");
            let (base_loc, head_loc) = loc_of(&id);
            let change = match (br, hr) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => "modified",
            };
            blocks.push(SpecDiffBlock {
                id,
                category: "rejections".to_string(),
                crate_name: cname.clone(),
                title: format!("rejection {rname}"),
                change: change.to_string(),
                before: br.map(format_rejection_spec).unwrap_or_default(),
                after: hr.map(format_rejection_spec).unwrap_or_default(),
                base_loc,
                head_loc,
            });
        }
    }

    // 3f. Public Event Modules (OBIX contracts)
    let pub_mod_keys: BTreeSet<&String> = base
        .public_events
        .keys()
        .chain(head.public_events.keys())
        .collect();
    for mkey in pub_mod_keys {
        let bp = base.public_events.get(mkey);
        let hp = head.public_events.get(mkey);
        if bp == hp {
            continue;
        }
        let id = format!("public_event_module:{mkey}");
        let (base_loc, head_loc) = loc_of(&id);
        let change = match (bp, hp) {
            (None, Some(_)) => "added",
            (Some(_), None) => "removed",
            _ => "modified",
        };
        let ev_name = hp
            .or(bp)
            .map(|m| m.event_enum.as_str())
            .unwrap_or(mkey.as_str());
        blocks.push(SpecDiffBlock {
            id,
            category: "effects".to_string(),
            crate_name: mkey.clone(),
            title: format!("public_events {ev_name}"),
            change: change.to_string(),
            before: bp.map(format_public_events_spec).unwrap_or_default(),
            after: hp.map(format_public_events_spec).unwrap_or_default(),
            base_loc,
            head_loc,
        });
    }

    // 4. Affected Use Cases (compact witness table block)
    if !diff.use_cases.is_empty() {
        let mut after = String::new();
        for uc in &diff.use_cases {
            after.push_str(&format!(
                "[{}] [{}] {}\n",
                uc.impact.label(),
                uc.crate_name,
                uc.display
            ));
            if !uc.reached_via.is_empty() {
                after.push_str(&format!("  via: {}\n", uc.reached_via.join(", ")));
            }
            for p in &uc.witness_paths {
                after.push_str(&format!("  path: {}\n", p.join(" -> ")));
            }
            if !uc.touched_configs.is_empty() {
                after.push_str(&format!("  configs: {}\n", uc.touched_configs.join(", ")));
            }
        }
        blocks.push(SpecDiffBlock {
            id: "affected_use_cases".to_string(),
            category: "use_cases".to_string(),
            crate_name: "workspace".to_string(),
            title: format!("affected_use_cases ({})", diff.use_cases.len()),
            change: "modified".to_string(),
            before: String::new(),
            after: after.trim_end().to_string(),
            base_loc: None,
            head_loc: None,
        });
    }

    // 5. Internal Logic Changes (body_hash changed, spec unchanged)
    if !diff.internal_changes.is_empty() {
        let mut after = String::new();
        for ic in &diff.internal_changes {
            let loc = dmap
                .entries
                .get(&ic.node_id)
                .and_then(|e| e.head.as_ref().or(e.base.as_ref()))
                .map(|l| format!(" [{}:{}-{}]", l.file, l.start_line, l.end_line))
                .unwrap_or_default();
            after.push_str(&format!("~ [{}] {}{loc}\n", ic.crate_name, ic.display));
            if !ic.reached_by.is_empty() {
                after.push_str(&format!("    reached_by: {}\n", ic.reached_by.join(", ")));
            }
        }
        blocks.push(SpecDiffBlock {
            id: "internal_logic".to_string(),
            category: "internal".to_string(),
            crate_name: "workspace".to_string(),
            title: format!("internal_logic_changes ({})", diff.internal_changes.len()),
            change: "modified".to_string(),
            before: String::new(),
            after: after.trim_end().to_string(),
            base_loc: None,
            head_loc: None,
        });
    }

    blocks
}

pub fn build_atlas_spec_blocks(atlas: &DomainAtlas, sm: &SourceMap) -> Vec<SpecDiffBlock> {
    let mut blocks = Vec::new();
    for (cname, cm) in &atlas.crates {
        let spec = format_crate_spec(cm);
        if spec.trim().is_empty() {
            continue;
        }
        let first_loc = sm
            .entries
            .iter()
            .find(|(k, _)| k.contains(&format!(":{cname}::")))
            .map(|(_, e)| SourceLoc {
                file: e.file.clone(),
                start_line: e.start_line,
                end_line: e.end_line,
            });
        blocks.push(SpecDiffBlock {
            id: format!("crate:{cname}"),
            category: cm.layer.as_str().to_string(),
            crate_name: cname.clone(),
            title: format!("crate {cname} [{}]", cm.layer.as_str()),
            change: "unchanged".to_string(),
            before: String::new(),
            after: spec,
            base_loc: None,
            head_loc: first_loc,
        });
    }
    blocks
}

pub fn format_config_spec(c: &DomainConfigModel) -> String {
    let mut s = format!("config \"{}\" [{}]\n", c.key, c.visibility);
    if let Some(sn) = &c.struct_name {
        s.push_str(&format!("  struct: {sn}\n"));
    }
    for f in &c.fields {
        s.push_str(&format!("  {} {}: {}\n", f.vis.as_str(), f.name, f.ty));
    }
    if c.fields.is_empty() && c.struct_name.is_none() {
        s.push_str(&format!("  type: {}\n", c.ty));
    }
    s.trim_end().to_string()
}

pub fn format_entity_spec(e: &EntityModel) -> String {
    let mut s = format!("entity {} {}", e.vis.as_str(), e.name);
    if let Some(id_ty) = &e.id_type {
        s.push_str(&format!(" (id: {id_ty})"));
    }
    if let Some(ev) = &e.event_enum {
        s.push_str(&format!(" events:{ev}"));
    }
    s.push('\n');
    if !e.fields.is_empty() {
        s.push_str("  state:\n");
        for f in &e.fields {
            s.push_str(&format!("    {} {}: {}\n", f.vis.as_str(), f.name, f.ty));
        }
    }
    for n in &e.nested {
        let sd = if n.soft_delete { " [soft_delete]" } else { "" };
        s.push_str(&format!("  nested {}: {}{sd}\n", n.field, n.child_type));
    }
    for (mname, m) in &e.commands {
        append_method_spec(&mut s, "cmd", mname, m);
    }
    for (mname, m) in &e.factories {
        append_method_spec(&mut s, "factory", mname, m);
    }
    for (mname, m) in &e.guards {
        append_method_spec(&mut s, "guard", mname, m);
    }
    for (mname, q) in &e.queries {
        s.push_str(&format!(
            "  query {} {}() -> {}\n",
            q.vis.as_str(),
            mname,
            q.return_type
        ));
    }
    s.trim_end().to_string()
}

fn append_method_spec(s: &mut String, kind: &str, mname: &str, m: &EntityMethodModel) {
    let params: Vec<&str> = m.params.iter().map(|p| p.name.as_str()).collect();
    s.push_str(&format!(
        "  {kind} {} {}({}) -> {}\n",
        m.vis.as_str(),
        mname,
        params.join(", "),
        m.return_type
    ));
    for c in &m.contracts {
        s.push_str(&format!("    creusot {}: {}\n", c.kind, c.expr));
    }
    for idem in &m.idempotent_if {
        s.push_str(&format!("    idempotent_if: {idem}\n"));
    }
    for g in &m.guards {
        s.push_str(&format!(
            "    reject {} when {}\n",
            g.rejection, g.condition
        ));
    }
    for ev in &m.emitted_events {
        match &ev.condition {
            Some(c) => s.push_str(&format!("    emit {} when {c}\n", ev.variant)),
            None => s.push_str(&format!("    emit {}\n", ev.variant)),
        }
    }
}

pub fn format_event_enum_spec(ev: &EventEnumModel) -> String {
    let mut s = format!("events {} {}:\n", ev.vis.as_str(), ev.name);
    for v in &ev.variants {
        if v.fields.is_empty() {
            s.push_str(&format!("  {}\n", v.name));
        } else {
            let fs: Vec<String> = v
                .fields
                .iter()
                .map(|f| format!("{}: {}", f.name, f.ty))
                .collect();
            s.push_str(&format!("  {} {{ {} }}\n", v.name, fs.join(", ")));
        }
    }
    s.trim_end().to_string()
}

pub fn format_ledger_template_spec(lt: &LedgerTemplateModel) -> String {
    let mut s = format!("ledger_template {} [{}]\n", lt.code, lt.kind);
    for leg in &lt.legs {
        let amt = leg
            .amount
            .as_deref()
            .map(|a| format!(" amt={a}"))
            .unwrap_or_default();
        s.push_str(&format!(
            "  {} {} [{}]{amt}\n",
            leg.direction, leg.account, leg.layer
        ));
    }
    s.trim_end().to_string()
}

pub fn format_effect_spec(eff: &EffectModel) -> String {
    let hosts = if eff.hosts.is_empty() {
        "unregistered".to_string()
    } else {
        eff.hosts.iter().cloned().collect::<Vec<_>>().join("+")
    };
    let mut s = format!(
        "effect {} \"{}\" ({})\n  host: {hosts}\n  caps: {}, {}, {}\n  sig: ({}) -> Result<{}, {}>\n",
        eff.vis.as_str(),
        eff.name,
        eff.struct_name,
        eff.io_cap,
        eff.pause_cap,
        eff.authority_cap,
        eff.args_type,
        eff.done_type,
        eff.error_type
    );
    if !eff.phases.is_empty() {
        s.push_str(&format!("  phases: {}\n", eff.phases.join(" -> ")));
    }
    if let Some(q) = &eff.queue_expr {
        s.push_str(&format!("  queue: {q}\n"));
    }
    if let Some(d) = &eff.dedup_key_expr {
        s.push_str(&format!("  dedup: {d}\n"));
    }
    if !eff.called_services.is_empty() {
        s.push_str(&format!(
            "  calls: {}\n",
            eff.called_services
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !eff.spawned_effects.is_empty() {
        s.push_str(&format!(
            "  spawns: {}\n",
            eff.spawned_effects
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    s.trim_end().to_string()
}

pub fn format_trigger_spec(tr: &TriggerModel) -> String {
    let target = tr.target_effect.as_deref().unwrap_or("unresolved");
    let mut s = format!(
        "trigger \"{}\" ({}) [{}] -> effect \"{target}\"\n",
        tr.subscriber, tr.struct_name, tr.channel
    );
    for m in &tr.matched_events {
        let ev = match &m.event_enum {
            Some(e) => format!("{e}::{}", m.variant),
            None => m.variant.clone(),
        };
        let f = m
            .filter
            .as_deref()
            .map(|x| format!(" if {x}"))
            .unwrap_or_default();
        s.push_str(&format!("  on {ev}{f}\n"));
    }
    if let Some(ck) = &tr.collapse_key {
        s.push_str(&format!("  collapse_key: {ck}\n"));
    }
    s.trim_end().to_string()
}

pub fn format_publisher_spec(p: &PublisherModel) -> String {
    let target = p.target_event_enum.as_deref().unwrap_or("?");
    let mut s = format!("publisher {} -> {target} [{}]\n", p.name, p.channel);
    for m in &p.mappings {
        let g = m
            .guard
            .as_deref()
            .map(|g| format!(" [if {g}]"))
            .unwrap_or_default();
        s.push_str(&format!("  {}{g} => {}\n", m.source_event, m.target_event));
    }
    s.trim_end().to_string()
}

pub fn format_public_events_spec(pm: &PublicEventModule) -> String {
    let mut s = format!("public_events {} ({}):\n", pm.event_enum, pm.module_tag);
    for v in &pm.variants {
        if v.fields.is_empty() {
            s.push_str(&format!("  {}\n", v.name));
        } else {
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
            s.push_str(&format!("  {}({})\n", v.name, fs.join(", ")));
        }
    }
    s.trim_end().to_string()
}

pub fn format_rejection_spec(r: &RejectionModel) -> String {
    let mut s = format!("rejection {} {}\n", r.vis.as_str(), r.name);
    for c in &r.codes {
        s.push_str(&format!("  code {}\n", c.code));
    }
    for c in &r.composes {
        s.push_str(&format!("  compose {c}\n"));
    }
    for d in &r.delegates {
        s.push_str(&format!("  delegate {d}\n"));
    }
    for l in &r.lifts {
        let f = if l.unhandled_fatal {
            " (unhandled=fatal)"
        } else {
            ""
        };
        s.push_str(&format!("  lift {}{f}\n", l.source));
    }
    s.trim_end().to_string()
}

fn format_crate_spec(cm: &CrateModel) -> String {
    let mut parts = Vec::new();
    for c in cm.configs.values() {
        parts.push(format_config_spec(c));
    }
    for e in cm.entities.values() {
        parts.push(format_entity_spec(e));
    }
    for ev in cm.events.values() {
        parts.push(format_event_enum_spec(ev));
    }
    for lt in cm.ledger_templates.values() {
        parts.push(format_ledger_template_spec(lt));
    }
    for eff in cm.effects.values() {
        parts.push(format_effect_spec(eff));
    }
    for tr in cm.triggers.values() {
        parts.push(format_trigger_spec(tr));
    }
    for r in cm.rejections.values() {
        parts.push(format_rejection_spec(r));
    }
    parts.join("\n\n")
}
