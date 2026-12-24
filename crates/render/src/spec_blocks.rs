use std::collections::BTreeSet;

use archetype_ir::{
    DiffSourceMap, DomainAtlas, EntityMethodModel, EntityModel, SourceLoc, SourceMap,
    SqlTableModel, ValueMethodModel, ValueObjectModel,
};
use serde::Serialize;

use crate::{
    format_emitted_event, format_field_changes, format_idem_rule, guard_verb, returns_unit_result,
};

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
    dmap: &DiffSourceMap,
) -> Vec<SpecDiffBlock> {
    let mut blocks = Vec::new();
    let loc_of = |id: &str| -> (Option<SourceLoc>, Option<SourceLoc>) {
        dmap.entries
            .get(id)
            .map(|e| (e.base.clone(), e.head.clone()))
            .unwrap_or((None, None))
    };

    let all_crates: BTreeSet<&String> = base.crates.keys().chain(head.crates.keys()).collect();
    for cname in all_crates {
        let b_ents = base.crates.get(cname).map(|c| &c.entities);
        let h_ents = head.crates.get(cname).map(|c| &c.entities);
        let ent_names: BTreeSet<&String> = b_ents
            .into_iter()
            .flat_map(|m| m.keys())
            .chain(h_ents.into_iter().flat_map(|m| m.keys()))
            .collect();

        for ename in ent_names {
            let be = b_ents.and_then(|m| m.get(ename));
            let he = h_ents.and_then(|m| m.get(ename));
            if be == he {
                continue;
            }
            let id = format!("entity:{cname}::{ename}");
            let (base_loc, head_loc) = loc_of(&id);
            let change = match (be, he) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => "modified",
            };
            blocks.push(SpecDiffBlock {
                id,
                category: "entities".to_string(),
                crate_name: cname.clone(),
                title: format!("entity {ename}"),
                change: change.to_string(),
                before: be.map(format_entity_spec).unwrap_or_default(),
                after: he.map(format_entity_spec).unwrap_or_default(),
                base_loc,
                head_loc,
            });
        }

        let b_vals = base.crates.get(cname).map(|c| &c.values);
        let h_vals = head.crates.get(cname).map(|c| &c.values);
        let val_names: BTreeSet<&String> = b_vals
            .into_iter()
            .flat_map(|m| m.keys())
            .chain(h_vals.into_iter().flat_map(|m| m.keys()))
            .collect();

        for vname in val_names {
            let bv = b_vals.and_then(|m| m.get(vname));
            let hv = h_vals.and_then(|m| m.get(vname));
            if bv == hv {
                continue;
            }
            let id = format!("value:{cname}::{vname}");
            let (base_loc, head_loc) = loc_of(&id);
            let change = match (bv, hv) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => "modified",
            };
            blocks.push(SpecDiffBlock {
                id,
                category: "values".to_string(),
                crate_name: cname.clone(),
                title: format!("value {vname}"),
                change: change.to_string(),
                before: bv.map(format_value_spec).unwrap_or_default(),
                after: hv.map(format_value_spec).unwrap_or_default(),
                base_loc,
                head_loc,
            });
        }
    }

    // Migration table diff blocks
    let tbl_names: BTreeSet<&String> = base
        .migrations
        .tables
        .keys()
        .chain(head.migrations.tables.keys())
        .collect();
    for tname in tbl_names {
        let bt = base.migrations.tables.get(tname);
        let ht = head.migrations.tables.get(tname);
        if bt == ht {
            continue;
        }
        let id = format!("table::{tname}");
        let (base_loc, head_loc) = loc_of(&id);
        let change = match (bt, ht) {
            (None, Some(_)) => "added",
            (Some(_), None) => "removed",
            _ => "modified",
        };
        let cname = ht
            .or(bt)
            .map(|t| t.crate_name.clone())
            .unwrap_or_else(|| "migrations".to_string());
        blocks.push(SpecDiffBlock {
            id,
            category: "migrations".to_string(),
            crate_name: cname,
            title: format!("table {tname}"),
            change: change.to_string(),
            before: bt.map(format_sql_table_spec).unwrap_or_default(),
            after: ht.map(format_sql_table_spec).unwrap_or_default(),
            base_loc,
            head_loc,
        });
    }

    blocks
}

pub fn build_atlas_spec_blocks(atlas: &DomainAtlas, sm: &SourceMap) -> Vec<SpecDiffBlock> {
    let mut blocks = Vec::new();
    for (cname, cm) in &atlas.crates {
        for (ename, ent) in &cm.entities {
            let id = format!("entity:{cname}::{ename}");
            let loc = sm.entries.get(&id).map(|e| SourceLoc {
                file: e.file.clone(),
                start_line: e.start_line,
                end_line: e.end_line,
            });
            blocks.push(SpecDiffBlock {
                id,
                category: cm.layer.as_str().to_string(),
                crate_name: cname.clone(),
                title: format!("entity {ename}"),
                change: "unchanged".to_string(),
                before: String::new(),
                after: format_entity_spec(ent),
                base_loc: None,
                head_loc: loc,
            });
        }
        for (vname, vo) in &cm.values {
            let id = format!("value:{cname}::{vname}");
            let loc = sm.entries.get(&id).map(|e| SourceLoc {
                file: e.file.clone(),
                start_line: e.start_line,
                end_line: e.end_line,
            });
            blocks.push(SpecDiffBlock {
                id,
                category: cm.layer.as_str().to_string(),
                crate_name: cname.clone(),
                title: format!("value {vname}"),
                change: "unchanged".to_string(),
                before: String::new(),
                after: format_value_spec(vo),
                base_loc: None,
                head_loc: loc,
            });
        }
    }
    blocks
}

pub fn format_entity_spec(e: &EntityModel) -> String {
    let mut s = format!("entity {} {}", e.vis.as_str(), e.name);
    if let Some(id_ty) = &e.id_type {
        s.push_str(&format!(" (id: {id_ty})"));
    }
    if let Some(ev) = &e.event_enum {
        s.push_str(&format!(" events:{ev}"));
    }
    if let Some(snap) = &e.snapshot_type {
        s.push_str(&format!(" snapshot:{snap}"));
    }
    s.push('\n');

    // 1. Fields & Nested
    if !e.fields.is_empty() {
        s.push_str("  fields:\n");
        for f in &e.fields {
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
            s.push_str(&format!("    {} {}: {}{fstr}\n", f.vis.as_str(), f.name, f.ty));
        }
    }
    for n in &e.nested {
        let sd = if n.soft_delete { " [soft_delete]" } else { "" };
        s.push_str(&format!("  nested {}: {}{sd}\n", n.field, n.child_type));
    }

    // 2. Events
    if !e.events.is_empty() {
        s.push_str("  events:\n");
        for v in &e.events {
            if v.fields.is_empty() {
                s.push_str(&format!("    {}\n", v.name));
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
                if v.fields.iter().all(|f| f.name.starts_with('_')) {
                    s.push_str(&format!("    {}({})\n", v.name, fs.join(", ")));
                } else {
                    s.push_str(&format!("    {} {{ {} }}\n", v.name, fs.join(", ")));
                }
            }
        }
    }

    // 3. Creation
    if let Some(cr) = &e.created_by {
        s.push_str(&format!("  create {}:\n", cr.builder_struct));
        if !cr.fields.is_empty() {
            let fs: Vec<String> = cr
                .fields
                .iter()
                .map(|f| {
                    let mut tags = Vec::new();
                    if f.is_start_fn {
                        tags.push("start_fn");
                    }
                    if f.is_optional {
                        tags.push("optional");
                    }
                    if f.has_default {
                        tags.push("default");
                    }
                    let tstr = if tags.is_empty() {
                        String::new()
                    } else {
                        format!(" [{}]", tags.join(", "))
                    };
                    format!("{}: {}{tstr}", f.name, f.ty)
                })
                .collect();
            s.push_str(&format!("    needs: {}\n", fs.join(", ")));
        }
        for g in &cr.guards {
            let via = g
                .via_helper
                .as_deref()
                .map(|h| format!(" (via {h})"))
                .unwrap_or_default();
            let verb = guard_verb(g);
            s.push_str(&format!(
                "    {verb} {} when {}{via}\n",
                g.rejection, g.condition
            ));
        }
        for ev in &cr.initial_events {
            s.push_str(&format!("    emit {}\n", format_emitted_event(ev)));
        }
    }

    // 6. Order of events
    if !e.event_order.is_empty() {
        if e.event_order_incomplete {
            s.push_str("  order (incomplete):\n");
        } else {
            s.push_str("  order:\n");
        }
        for tr in &e.event_order {
            let cond = tr
                .condition
                .as_deref()
                .map(|c| format!(" [{c}]"))
                .unwrap_or_default();
            s.push_str(&format!(
                "    {} -> {} (via {}){cond}\n",
                tr.from, tr.to, tr.via
            ));
        }
    }

    // 7. What each event changes
    if !e.hydration.is_empty() {
        s.push_str("  apply:\n");
        for (ev, changes) in &e.hydration {
            s.push_str(&format!("    {ev}: {}\n", format_field_changes(changes)));
        }
    }

    // 4 & 5. Methods (`fn` with `[likely ...]` role tags)
    for (mname, m) in &e.commands {
        append_method_spec(&mut s, Some("likely cmd"), mname, m);
    }
    for (mname, m) in &e.guards {
        let tag = if returns_unit_result(&m.return_type) {
            Some("likely assert")
        } else {
            None
        };
        append_method_spec(&mut s, tag, mname, m);
    }
    for (mname, m) in &e.factories {
        append_method_spec(&mut s, Some("likely create"), mname, m);
    }

    // 8. Pure domain queries (`fn ... [likely query]`)
    for (mname, q) in &e.queries {
        let params: Vec<String> = q
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, p.ty))
            .collect();
        s.push_str(&format!(
            "  fn {} {}({}) -> {} [likely query] = {}\n",
            q.vis.as_str(),
            mname,
            params.join(", "),
            q.return_type,
            q.rule
        ));
    }

    // 8b. Entity ordering (`impl Ord`)
    if let Some(ord) = &e.ordering {
        s.push_str(&format!("  ord: {ord}\n"));
    }

    // 9. Who uses it
    if !e.used_by.is_empty() {
        s.push_str("  used_by:\n");
        for c in &e.used_by {
            s.push_str(&format!(
                "    [{}] {} {} -> {}()\n",
                c.caller_crate, c.caller_kind, c.caller_name, c.method
            ));
        }
    }

    // 10a. Public events
    if !e.public_events.is_empty() {
        s.push_str("  publishes:\n");
        for pe in &e.public_events {
            let g = pe
                .guard
                .as_deref()
                .map(|g| format!(" [if {g}]"))
                .unwrap_or_default();
            s.push_str(&format!(
                "    {}{g} => {} [{}]\n",
                pe.source_event, pe.target_event, pe.channel
            ));
        }
    }

    // 10b. Database columns
    if let Some(p) = &e.persistence {
        let mut flags = Vec::new();
        if let Some(pref) = &p.tbl_prefix {
            flags.push(format!("tbl_prefix={pref}"));
        }
        if let Some(tbl) = &p.tbl {
            flags.push(format!("tbl={tbl}"));
        }
        if let Some(etbl) = &p.events_tbl {
            flags.push(format!("events_tbl={etbl}"));
        }
        if p.in_op_only {
            flags.push("in_op_only".to_string());
        }
        if p.forgettable {
            flags.push("forgettable".to_string());
        }
        if p.soft_delete {
            flags.push("soft_delete".to_string());
        }
        if p.snapshot {
            flags.push("snapshot".to_string());
        }
        if let Some(h) = &p.post_persist_hook {
            flags.push(format!("post_persist={h}"));
        }
        let fstr = if flags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", flags.join(", "))
        };
        s.push_str(&format!("  columns ({}{fstr}):\n", p.repo_name));
        for c in &p.columns {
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
            s.push_str(&format!("    {}: {}{cflags}\n", c.name, ty));
        }
        for (fname, f) in &p.custom_fns {
            let params: Vec<String> = f
                .params
                .iter()
                .map(|pm| format!("{}: {}", pm.name, pm.ty))
                .collect();
            let tail = if !f.sql_queries.is_empty() {
                let sqls: Vec<String> = f
                    .sql_queries
                    .iter()
                    .map(|q| {
                        if q.args.is_empty() {
                            format!("sql: {}", q.sql)
                        } else {
                            let binds: Vec<String> = q
                                .args
                                .iter()
                                .enumerate()
                                .map(|(i, a)| format!("${}={a}", i + 1))
                                .collect();
                            format!("sql: {} [{}]", q.sql, binds.join(", "))
                        }
                    })
                    .collect();
                format!(" = {}", sqls.join(" ; "))
            } else if let Some(b) = &f.body {
                format!(" = {b}")
            } else {
                String::new()
            };
            s.push_str(&format!(
                "    fn {} {}({}) -> {}{tail}\n",
                f.vis.as_str(),
                fname,
                params.join(", "),
                f.return_type
            ));
        }
    }

    s.trim_end().to_string()
}

pub fn format_sql_table_spec(t: &SqlTableModel) -> String {
    let mut s = format!("table {} ({})\n", t.name, t.file);
    for c in &t.columns {
        s.push_str(&format!("  col {}: {}\n", c.name, c.definition));
    }
    for con in &t.constraints {
        s.push_str(&format!("  constraint {con}\n"));
    }
    if let Some(pb) = &t.partition_by {
        s.push_str(&format!("  partition_by: {pb}\n"));
    }
    for idx in &t.indexes {
        let prefix = if idx.unique { "unique index" } else { "index" };
        s.push_str(&format!("  {prefix} {} ({})", idx.name, idx.columns));
        if let Some(inc) = &idx.include {
            s.push_str(&format!(" INCLUDE ({inc})"));
        }
        if let Some(wh) = &idx.where_clause {
            s.push_str(&format!(" WHERE {wh}"));
        }
        s.push('\n');
    }
    s.trim_end().to_string()
}

fn append_method_spec(s: &mut String, role_tag: Option<&str>, mname: &str, m: &EntityMethodModel) {
    let params: Vec<String> = m
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty))
        .collect();
    let tag_str = role_tag.map(|t| format!(" [{t}]")).unwrap_or_default();
    s.push_str(&format!(
        "  fn {} {}({}) -> {}{tag_str}\n",
        m.vis.as_str(),
        mname,
        params.join(", "),
        m.return_type
    ));
    for c in &m.contracts {
        s.push_str(&format!("    creusot {}: {}\n", c.kind, c.expr));
    }
    for idem in &m.idempotent_if {
        s.push_str(&format!("    idempotent_if: {}\n", format_idem_rule(idem)));
    }
    for g in &m.guards {
        let via = g
            .via_helper
            .as_deref()
            .map(|h| format!(" (via {h})"))
            .unwrap_or_default();
        let verb = guard_verb(g);
        s.push_str(&format!(
            "    {verb} {} when {}{via}\n",
            g.rejection, g.condition
        ));
    }
    for ev in &m.emitted_events {
        s.push_str(&format!("    emit {}\n", format_emitted_event(ev)));
    }
    if !m.mutated_fields.is_empty() {
        s.push_str(&format!(
            "    mut: {}\n",
            format_field_changes(&m.mutated_fields)
        ));
    }
}

pub fn format_value_spec(vo: &ValueObjectModel) -> String {
    let mut s = format!("value {} {}\n", vo.vis.as_str(), vo.name);

    if !vo.fields.is_empty() {
        s.push_str("  fields:\n");
        for f in &vo.fields {
            let opt = if f.is_optional { " [optional]" } else { "" };
            s.push_str(&format!("    {} {}: {}{opt}\n", f.vis.as_str(), f.name, f.ty));
        }
    }
    if !vo.variants.is_empty() {
        s.push_str("  variants:\n");
        for v in &vo.variants {
            if v.fields.is_empty() {
                s.push_str(&format!("    {}\n", v.name));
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
                if v.fields.iter().all(|f| f.name.starts_with('_')) {
                    s.push_str(&format!("    {}({})\n", v.name, fs.join(", ")));
                } else {
                    s.push_str(&format!("    {} {{ {} }}\n", v.name, fs.join(", ")));
                }
            }
        }
    }
    for (mname, m) in &vo.constructors {
        append_value_method_spec(&mut s, Some("likely create"), false, mname, m);
    }
    for (mname, m) in &vo.commands {
        append_value_method_spec(&mut s, Some("likely cmd"), false, mname, m);
    }
    for (mname, m) in &vo.assertions {
        append_value_method_spec(&mut s, Some("likely assert"), false, mname, m);
    }
    for (mname, m) in &vo.functions {
        let is_result = m.return_type.starts_with("Result<") || m.return_type.contains("::Result<");
        let tag = if is_result { None } else { Some("likely query") };
        append_value_method_spec(&mut s, tag, true, mname, m);
    }
    if let Some(ord) = &vo.ordering {
        s.push_str(&format!("  ord: {ord}\n"));
    }
    if !vo.used_by.is_empty() {
        s.push_str(&format!("  used_by: {}\n", vo.used_by.join(", ")));
    }

    s.trim_end().to_string()
}

fn append_value_method_spec(
    s: &mut String,
    role_tag: Option<&str>,
    always_show_body: bool,
    mname: &str,
    m: &ValueMethodModel,
) {
    let params: Vec<String> = m
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty))
        .collect();
    let tag_str = role_tag.map(|t| format!(" [{t}]")).unwrap_or_default();
    let tail = match &m.body {
        Some(b)
            if always_show_body
                || (m.guards.is_empty()
                    && m.idempotent_if.is_empty()
                    && m.mutated_fields.is_empty()) =>
        {
            format!(" = {b}")
        }
        _ => String::new(),
    };
    s.push_str(&format!(
        "  fn {} {}({}) -> {}{tag_str}{tail}\n",
        m.vis.as_str(),
        mname,
        params.join(", "),
        m.return_type
    ));
    for idem in &m.idempotent_if {
        s.push_str(&format!("    idempotent_if: {}\n", format_idem_rule(idem)));
    }
    for g in &m.guards {
        let via = g
            .via_helper
            .as_deref()
            .map(|h| format!(" (via {h})"))
            .unwrap_or_default();
        let verb = guard_verb(g);
        s.push_str(&format!(
            "    {verb} {} when {}{via}\n",
            g.rejection, g.condition
        ));
    }
    if !m.mutated_fields.is_empty() {
        s.push_str(&format!(
            "    mut: {}\n",
            format_field_changes(&m.mutated_fields)
        ));
    }
}
