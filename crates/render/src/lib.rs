use std::collections::BTreeMap;

use archetype_ir::{
    DiffItem, DiffSourceMap, DomainAtlas, DomainDiff, EffectAuthz, EffectModel, EffectPause,
    EmittedEvent, EntityMethodModel, EntrypointModel, FieldChange, IdempotencyRule,
    LedgerTemplateModel, ServiceMethodModel, ServiceModel, SourceMap, ValueMethodModel,
    ValueObjectModel, VelocityLimitModel,
};

pub mod domain_dir;
pub mod review_spec;
pub use domain_dir::{DomainDirStats, DomainProjection, render_domain_files, write_domain_dir};
pub use review_spec::{
    PrReviewBundle, RadarAlert, ResolvedStacks, ReviewContext, ReviewSourceMap, ReviewSummary,
    SpecFileDiff, build_review_bundle, format_review_spec, render_review_spec, write_review_dir,
};

struct Writer {
    buf: String,
    line: usize,
}

impl Writer {
    fn new() -> Self {
        Self {
            buf: String::new(),
            line: 1,
        }
    }

    fn writeln(&mut self, s: &str) -> usize {
        let ln = self.line;
        self.buf.push_str(s);
        self.buf.push('\n');
        self.line += 1;
        ln
    }

    fn blank(&mut self) {
        self.buf.push('\n');
        self.line += 1;
    }

    fn finish(self) -> String {
        self.buf
    }
}

fn set_prefix_output_line(sourcemap: &mut SourceMap, prefix: &str, ln: usize) {
    let key = sourcemap
        .entries
        .keys()
        .find(|k| k.starts_with(prefix))
        .cloned();
    if let Some(k) = key {
        sourcemap.set_output_line(&k, ln);
    }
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

pub fn render_atlas(atlas: &DomainAtlas, sourcemap: &mut SourceMap) -> String {
    let mut w = Writer::new();

    let total_entities: usize = atlas.crates.values().map(|c| c.entities.len()).sum();
    let total_values: usize = atlas.crates.values().map(|c| c.values.len()).sum();
    let total_events: usize = atlas
        .crates
        .values()
        .flat_map(|c| c.entities.values())
        .map(|e| e.events.len())
        .sum();
    let total_cmds: usize = atlas
        .crates
        .values()
        .flat_map(|c| c.entities.values())
        .map(|e| e.commands.len())
        .sum();
    let total_cols: usize = atlas
        .crates
        .values()
        .flat_map(|c| c.entities.values())
        .filter_map(|e| e.persistence.as_ref())
        .map(|p| p.columns.len())
        .sum();

    w.writeln(&format!(
        "# archetype atlas — repo: {} @ {}",
        atlas.repo_name, atlas.git_ref
    ));
    w.writeln(&format!(
        "# summary: crates={} entities={} values={} events={} commands={} columns={}",
        atlas.crates.len(),
        total_entities,
        total_values,
        total_events,
        total_cmds,
        total_cols
    ));
    w.blank();

    for (crate_name, cm) in &atlas.crates {
        w.writeln(&format!(
            "crate {} [layer: {}, path: {}]",
            crate_name,
            cm.layer.as_str(),
            cm.path
        ));

        for (ename, ent) in &cm.entities {
            let id = format!("entity:{crate_name}::{ename}");
            let mut header = format!("  entity {} {}", ent.vis.as_str(), ename);
            if let Some(id_ty) = &ent.id_type {
                header.push_str(&format!(" (id: {id_ty})"));
            }
            if let Some(ev) = &ent.event_enum {
                header.push_str(&format!(" events:{ev}"));
            }
            if let Some(snap) = &ent.snapshot_type {
                header.push_str(&format!(" snapshot:{snap}"));
            }
            let ln = w.writeln(&header);
            sourcemap.set_output_line(&id, ln);

            // 1. Fields & Nested
            if !ent.fields.is_empty() {
                w.writeln("    fields:");
                for f in &ent.fields {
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
                    let fln = w.writeln(&format!(
                        "      {} {}: {}{fstr}",
                        f.vis.as_str(),
                        f.name,
                        f.ty
                    ));
                    sourcemap.set_output_line(
                        &format!("field:{crate_name}::{ename}::{}", f.name),
                        fln,
                    );
                }
            }
            for n in &ent.nested {
                let sd = if n.soft_delete { " [soft_delete]" } else { "" };
                let nln = w.writeln(&format!("    nested {}: {}{sd}", n.field, n.child_type));
                sourcemap.set_output_line(
                    &format!("nested:{crate_name}::{ename}::{}", n.field),
                    nln,
                );
            }

            // 2. Events
            if !ent.events.is_empty() {
                w.writeln("    events:");
                for v in &ent.events {
                    let vln = if v.fields.is_empty() {
                        w.writeln(&format!("      {}", v.name))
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
                            w.writeln(&format!("      {}({})", v.name, fs.join(", ")))
                        } else {
                            w.writeln(&format!("      {} {{ {} }}", v.name, fs.join(", ")))
                        }
                    };
                    sourcemap.set_output_line(
                        &format!("event:{crate_name}::{ename}::{}", v.name),
                        vln,
                    );
                }
            }

            // 3. Creation
            if let Some(cr) = &ent.created_by {
                let cln = w.writeln(&format!("    create {}:", cr.builder_struct));
                sourcemap.set_output_line(
                    &format!("create:{crate_name}::{ename}::{}", cr.builder_struct),
                    cln,
                );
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
                    let nln = w.writeln(&format!("      needs: {}", fs.join(", ")));
                    if let Some(first_f) = cr.fields.first() {
                        sourcemap.set_output_line(
                            &format!("create_needs:{crate_name}::{ename}::{}", first_f.name),
                            nln,
                        );
                    }
                }
                for (idx, g) in cr.guards.iter().enumerate() {
                    let via = g
                        .via_helper
                        .as_deref()
                        .map(|h| format!(" (via {h})"))
                        .unwrap_or_default();
                    let verb = guard_verb(g);
                    let gln = w.writeln(&format!(
                        "      {verb} {} when {}{via}",
                        g.rejection, g.condition
                    ));
                    let anchor = rejection_anchor(&g.rejection);
                    sourcemap.set_output_line(
                        &format!("create_reject:{crate_name}::{ename}::{idx}::{anchor}"),
                        gln,
                    );
                }
                for (idx, ev) in cr.initial_events.iter().enumerate() {
                    let eln = w.writeln(&format!("      emit {}", format_emitted_event(ev)));
                    sourcemap.set_output_line(
                        &format!("create_emit:{crate_name}::{ename}::{idx}::{}", ev.variant),
                        eln,
                    );
                }
            }

            // 6. Order of events
            if !ent.event_order.is_empty() {
                if ent.event_order_incomplete {
                    w.writeln("    order (incomplete):");
                } else {
                    w.writeln("    order:");
                }
                for (idx, tr) in ent.event_order.iter().enumerate() {
                    let cond = tr
                        .condition
                        .as_deref()
                        .map(|c| format!(" [{c}]"))
                        .unwrap_or_default();
                    let oln = w.writeln(&format!(
                        "      {} -> {} (via {}){cond}",
                        tr.from, tr.to, tr.via
                    ));
                    let first_ev = tr
                        .to
                        .strip_prefix('[')
                        .and_then(|s| s.strip_suffix(']'))
                        .and_then(|s| s.split(',').next())
                        .map(str::trim)
                        .unwrap_or(tr.to.as_str());
                    sourcemap.set_output_line(
                        &format!("order:{crate_name}::{ename}::{idx}::{first_ev}"),
                        oln,
                    );
                }
            }

            // 7. What each event changes (TryFromEvents + derived state)
            if !ent.hydration.is_empty() {
                w.writeln("    apply:");
                for (ev, changes) in &ent.hydration {
                    let aln = w.writeln(&format!("      {}: {}", ev, format_field_changes(changes)));
                    sourcemap.set_output_line(&format!("apply:{crate_name}::{ename}::{ev}"), aln);
                }
            }

            // 4 & 5. All methods rendered uniformly as `fn` with `[likely ...]` role tags
            for (mname, m) in &ent.commands {
                render_entity_method(
                    &mut w,
                    sourcemap,
                    crate_name,
                    ename,
                    "cmd",
                    Some("likely cmd"),
                    mname,
                    m,
                );
            }
            for (mname, m) in &ent.guards {
                let tag = if returns_unit_result(&m.return_type) {
                    Some("likely assert")
                } else {
                    None
                };
                render_entity_method(&mut w, sourcemap, crate_name, ename, "guard", tag, mname, m);
            }
            for (mname, m) in &ent.factories {
                render_entity_method(
                    &mut w,
                    sourcemap,
                    crate_name,
                    ename,
                    "factory",
                    Some("likely create"),
                    mname,
                    m,
                );
            }

            // 8. Pure domain queries (`fn ... [likely query]`, plain getters excluded)
            for (qname, q) in &ent.queries {
                let qid = format!("query:{crate_name}::{ename}::{qname}");
                let params: Vec<String> = q
                    .params
                    .iter()
                    .map(|p| format!("{}: {}", p.name, p.ty))
                    .collect();
                let qln = w.writeln(&format!(
                    "    fn {} {}({}) -> {} [likely query] = {}",
                    q.vis.as_str(),
                    qname,
                    params.join(", "),
                    q.return_type,
                    q.rule
                ));
                sourcemap.set_output_line(&qid, qln);
            }

            // 8b. Entity ordering (`impl Ord`)
            if let Some(ord) = &ent.ordering {
                let oln = w.writeln(&format!("    ord: {ord}"));
                sourcemap.set_output_line(&format!("ord:{crate_name}::{ename}::cmp"), oln);
            }

            // 9. Who uses it
            if !ent.used_by.is_empty() {
                w.writeln("    used_by:");
                for (idx, c) in ent.used_by.iter().enumerate() {
                    let uln = w.writeln(&format!(
                        "      [{}] {} {} -> {}()",
                        c.caller_crate, c.caller_kind, c.caller_name, c.method
                    ));
                    set_prefix_output_line(
                        sourcemap,
                        &format!("used_by:{crate_name}::{ename}::{idx}::"),
                        uln,
                    );
                }
            }

            // 10a. Public events leaving the entity
            if !ent.public_events.is_empty() {
                w.writeln("    publishes:");
                for (idx, pe) in ent.public_events.iter().enumerate() {
                    let g = pe
                        .guard
                        .as_deref()
                        .map(|g| format!(" [if {g}]"))
                        .unwrap_or_default();
                    let pln = w.writeln(&format!(
                        "      {}{g} => {} [{}]",
                        pe.source_event, pe.target_event, pe.channel
                    ));
                    let anchor = pe
                        .target_event
                        .rsplit("::")
                        .next()
                        .unwrap_or(&pe.source_event);
                    sourcemap.set_output_line(
                        &format!("publishes:{crate_name}::{ename}::{idx}::{anchor}"),
                        pln,
                    );
                }
            }

            // 10b. Database columns & repo persistence
            if let Some(p) = &ent.persistence {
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
                let rln = w.writeln(&format!("    columns ({}{fstr}):", p.repo_name));
                sourcemap.set_output_line(
                    &format!("repo:{crate_name}::{ename}::{}", p.repo_name),
                    rln,
                );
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
                    let cln = w.writeln(&format!("      {}: {}{cflags}", c.name, ty));
                    sourcemap.set_output_line(
                        &format!("col:{crate_name}::{ename}::{}", c.name),
                        cln,
                    );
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
                    let fln = w.writeln(&format!(
                        "      fn {} {}({}) -> {}{tail}",
                        f.vis.as_str(),
                        fname,
                        params.join(", "),
                        f.return_type
                    ));
                    sourcemap.set_output_line(
                        &format!("repo_fn:{crate_name}::{ename}::{fname}"),
                        fln,
                    );
                }
            }
        }

        for (vname, vo) in &cm.values {
            render_value_object(&mut w, sourcemap, crate_name, vname, vo);
        }

        for (sname, svc) in &cm.services {
            render_service(&mut w, sourcemap, crate_name, sname, svc);
        }

        for (ename, eff) in &cm.effects {
            render_effect(&mut w, sourcemap, crate_name, ename, eff);
        }

        for (epname, ep) in &cm.entrypoints {
            render_entrypoint(&mut w, sourcemap, crate_name, epname, ep);
        }

        for (tcode, tpl) in &cm.ledger_templates {
            render_ledger_template(&mut w, sourcemap, crate_name, tcode, tpl);
        }

        for (vname, vel) in &cm.velocity_limits {
            render_velocity_limit(&mut w, sourcemap, crate_name, vname, vel);
        }

        w.blank();
    }

    if !atlas.plans.is_empty() {
        w.writeln("plans:");
        for (pname, plan) in &atlas.plans {
            let orch = match (&plan.orchestrator_crate, &plan.orchestrator_effect) {
                (Some(c), Some(e)) => format!(" (orchestrator: {c}::{e})"),
                (None, Some(e)) => format!(" (orchestrator: {e})"),
                _ => String::new(),
            };
            let pln = w.writeln(&format!("  plan {pname}{orch}"));
            sourcemap.set_output_line(&format!("plan::{pname}"), pln);
            for ph in &plan.phases {
                let mode = if ph.blocking { "blocking" } else { "non_blocking" };
                let eff = match (&ph.effect_crate, &ph.effect) {
                    (Some(c), Some(e)) => format!(" -> {c}::{e}"),
                    (None, Some(e)) => format!(" -> {e}"),
                    _ => String::new(),
                };
                let after = if ph.after.is_empty() {
                    String::new()
                } else {
                    format!(" after [{}]", ph.after.join(", "))
                };
                w.writeln(&format!("    phase {} [{mode}]{eff}{after}", ph.name));
            }
        }
        w.blank();
    }

    if !atlas.migrations.is_empty() {
        w.writeln("migrations:");
        for (tname, t) in &atlas.migrations.tables {
            let tln = w.writeln(&format!("  table {} ({})", tname, t.file));
            sourcemap.set_output_line(&format!("table::{tname}"), tln);
            for c in &t.columns {
                w.writeln(&format!("    col {}: {}", c.name, c.definition));
            }
            for con in &t.constraints {
                w.writeln(&format!("    constraint {con}"));
            }
            if let Some(pb) = &t.partition_by {
                w.writeln(&format!("    partition_by: {pb}"));
            }
            for idx in &t.indexes {
                let prefix = if idx.unique { "unique index" } else { "index" };
                let mut line = format!("    {prefix} {} ({})", idx.name, idx.columns);
                if let Some(inc) = &idx.include {
                    line.push_str(&format!(" INCLUDE ({inc})"));
                }
                if let Some(wh) = &idx.where_clause {
                    line.push_str(&format!(" WHERE {wh}"));
                }
                let iln = w.writeln(&line);
                sourcemap.set_output_line(&format!("index:{tname}::{}", idx.name), iln);
            }
        }
        for (ename, e) in &atlas.migrations.enums {
            let eln = w.writeln(&format!(
                "  enum {} ({}) ({})",
                ename,
                e.variants.join(", "),
                e.file
            ));
            sourcemap.set_output_line(&format!("sql_enum::{ename}"), eln);
        }
        for o in atlas.migrations.objects.values() {
            let oln = w.writeln(&format!("  {} {} = {}", o.kind, o.name, o.definition));
            sourcemap.set_output_line(&format!("sql_obj:{}::{}", o.kind, o.name), oln);
        }
        w.blank();
    }

    if !atlas.warnings.is_empty() {
        w.writeln("parser_warnings:");
        for warn in &atlas.warnings {
            let loc = warn
                .file
                .as_deref()
                .map(|f| format!(" ({f})"))
                .unwrap_or_default();
            w.writeln(&format!(
                "  [{}] {}: {}{}",
                warn.hook, warn.crate_name, warn.message, loc
            ));
        }
    }

    w.finish()
}

pub(crate) fn guard_verb(g: &archetype_ir::GuardRule) -> &'static str {
    if g.is_fault { "fault" } else { "reject" }
}

pub(crate) fn returns_unit_result(ret: &str) -> bool {
    ret.starts_with("Result<()")
        || ret.contains("::Result<()")
        || ret.starts_with("Result<Idempotent<()>")
        || ret.contains("::Result<Idempotent<()>")
}

fn render_entity_method(
    w: &mut Writer,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    entity_name: &str,
    node_kind: &str,
    role_tag: Option<&str>,
    mname: &str,
    m: &EntityMethodModel,
) {
    let id = format!("{node_kind}:{crate_name}::{entity_name}::{mname}");
    let params: Vec<String> = m
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty))
        .collect();
    let tag_str = role_tag.map(|t| format!(" [{t}]")).unwrap_or_default();
    let ln = w.writeln(&format!(
        "    fn {} {}({}) -> {}{tag_str}",
        m.vis.as_str(),
        mname,
        params.join(", "),
        m.return_type
    ));
    sourcemap.set_output_line(&id, ln);

    for c in &m.contracts {
        w.writeln(&format!("      creusot {}: {}", c.kind, c.expr));
    }
    for (idx, idem) in m.idempotent_if.iter().enumerate() {
        let iln = w.writeln(&format!("      idempotent_if: {}", format_idem_rule(idem)));
        set_prefix_output_line(
            sourcemap,
            &format!("idem:{node_kind}:{crate_name}::{entity_name}::{mname}::{idx}::"),
            iln,
        );
    }
    for (idx, g) in m.guards.iter().enumerate() {
        let via = g
            .via_helper
            .as_deref()
            .map(|h| format!(" (via {h})"))
            .unwrap_or_default();
        let verb = guard_verb(g);
        let gln = w.writeln(&format!(
            "      {verb} {} when {}{via}",
            g.rejection, g.condition
        ));
        let anchor = rejection_anchor(&g.rejection);
        sourcemap.set_output_line(
            &format!("reject:{node_kind}:{crate_name}::{entity_name}::{mname}::{idx}::{anchor}"),
            gln,
        );
    }
    for (idx, ev) in m.emitted_events.iter().enumerate() {
        let eln = w.writeln(&format!("      emit {}", format_emitted_event(ev)));
        sourcemap.set_output_line(
            &format!(
                "emit:{node_kind}:{crate_name}::{entity_name}::{mname}::{idx}::{}",
                ev.variant
            ),
            eln,
        );
    }
    if !m.mutated_fields.is_empty() {
        let mln = w.writeln(&format!(
            "      mut: {}",
            format_field_changes(&m.mutated_fields)
        ));
        if let Some(first_f) = m.mutated_fields.first() {
            sourcemap.set_output_line(
                &format!(
                    "mut:{node_kind}:{crate_name}::{entity_name}::{mname}::{}",
                    first_f.field
                ),
                mln,
            );
        }
    }
}

fn render_value_object(
    w: &mut Writer,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    vname: &str,
    vo: &ValueObjectModel,
) {
    let vid = format!("value:{crate_name}::{vname}");
    let ln = w.writeln(&format!("  value {} {}", vo.vis.as_str(), vname));
    sourcemap.set_output_line(&vid, ln);

    if !vo.fields.is_empty() {
        w.writeln("    fields:");
        for f in &vo.fields {
            let opt = if f.is_optional { " [optional]" } else { "" };
            let fln = w.writeln(&format!("      {} {}: {}{opt}", f.vis.as_str(), f.name, f.ty));
            if !f.name.starts_with('_') {
                sourcemap.set_output_line(&format!("vfield:{crate_name}::{vname}::{}", f.name), fln);
            }
        }
    }
    if !vo.variants.is_empty() {
        w.writeln("    variants:");
        for v in &vo.variants {
            let vln = if v.fields.is_empty() {
                w.writeln(&format!("      {}", v.name))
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
                    w.writeln(&format!("      {}({})", v.name, fs.join(", ")))
                } else {
                    w.writeln(&format!("      {} {{ {} }}", v.name, fs.join(", ")))
                }
            };
            sourcemap.set_output_line(
                &format!("vvariant:{crate_name}::{vname}::{}", v.name),
                vln,
            );
        }
    }
    for (mname, m) in &vo.constructors {
        render_value_method(
            w,
            sourcemap,
            crate_name,
            vname,
            "vcreate",
            Some("likely create"),
            false,
            mname,
            m,
        );
    }
    for (mname, m) in &vo.commands {
        render_value_method(
            w,
            sourcemap,
            crate_name,
            vname,
            "vcmd",
            Some("likely cmd"),
            false,
            mname,
            m,
        );
    }
    for (mname, m) in &vo.assertions {
        render_value_method(
            w,
            sourcemap,
            crate_name,
            vname,
            "vassert",
            Some("likely assert"),
            false,
            mname,
            m,
        );
    }
    for (mname, m) in &vo.functions {
        let is_result = m.return_type.starts_with("Result<") || m.return_type.contains("::Result<");
        let tag = if is_result { None } else { Some("likely query") };
        render_value_method(w, sourcemap, crate_name, vname, "vfn", tag, true, mname, m);
    }
    if let Some(ord) = &vo.ordering {
        let oln = w.writeln(&format!("    ord: {ord}"));
        sourcemap.set_output_line(&format!("vord:{crate_name}::{vname}::cmp"), oln);
    }
    if !vo.used_by.is_empty() {
        w.writeln(&format!("    used_by: {}", vo.used_by.join(", ")));
    }
}

#[allow(clippy::too_many_arguments)]
fn render_value_method(
    w: &mut Writer,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    vname: &str,
    node_kind: &str,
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
    let ln = w.writeln(&format!(
        "    fn {} {}({}) -> {}{tag_str}{tail}",
        m.vis.as_str(),
        mname,
        params.join(", "),
        m.return_type
    ));
    sourcemap.set_output_line(&format!("{node_kind}:{crate_name}::{vname}::{mname}"), ln);

    for (idx, idem) in m.idempotent_if.iter().enumerate() {
        let iln = w.writeln(&format!("      idempotent_if: {}", format_idem_rule(idem)));
        set_prefix_output_line(
            sourcemap,
            &format!("videm:{node_kind}:{crate_name}::{vname}::{mname}::{idx}::"),
            iln,
        );
    }
    for (idx, g) in m.guards.iter().enumerate() {
        let via = g
            .via_helper
            .as_deref()
            .map(|h| format!(" (via {h})"))
            .unwrap_or_default();
        let verb = guard_verb(g);
        let gln = w.writeln(&format!(
            "      {verb} {} when {}{via}",
            g.rejection, g.condition
        ));
        let anchor = rejection_anchor(&g.rejection);
        sourcemap.set_output_line(
            &format!("vreject:{node_kind}:{crate_name}::{vname}::{mname}::{idx}::{anchor}"),
            gln,
        );
    }
    if !m.mutated_fields.is_empty() {
        let mln = w.writeln(&format!(
            "      mut: {}",
            format_field_changes(&m.mutated_fields)
        ));
        if let Some(first_f) = m.mutated_fields.first() {
            sourcemap.set_output_line(
                &format!(
                    "vmut:{node_kind}:{crate_name}::{vname}::{mname}::{}",
                    first_f.field
                ),
                mln,
            );
        }
    }
}

pub fn format_idem_rule(rule: &IdempotencyRule) -> String {
    let mut s = rule.already_applied.clone();
    if let Some(r) = &rule.resets_on {
        s.push_str(&format!(" resets_on: {r}"));
    }
    if let Some(snap) = &rule.snapshot {
        s.push_str(&format!(" snapshot: {snap}"));
    }
    s
}

pub fn format_emitted_event(ev: &EmittedEvent) -> String {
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

pub fn format_field_changes(changes: &[FieldChange]) -> String {
    changes
        .iter()
        .map(|ch| {
            if matches!(ch.op.as_str(), "=" | "+=" | "-=" | "*=" | "/=" | "%=") {
                format!("{} {} {}", ch.field, ch.op, ch.value)
            } else if ch.value.is_empty() {
                format!("{}.{}()", ch.field, ch.op)
            } else {
                format!("{}.{}({})", ch.field, ch.op, ch.value)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn render_diff(diff: &DomainDiff, dmap: &mut DiffSourceMap) -> String {
    let mut w = Writer::new();
    w.writeln(&format!(
        "# archetype diff — repo: {} ({} .. {})",
        diff.repo_name, diff.base_ref, diff.head_ref
    ));
    w.writeln(&format!(
        "# summary: entity_changes={} value_changes={} service_changes={} effect_changes={} entrypoint_changes={} plan_changes={} ledger_changes={} migration_changes={}",
        diff.entities.len(),
        diff.values.len(),
        diff.services.len(),
        diff.effects.len(),
        diff.entrypoints.len(),
        diff.plans.len(),
        diff.ledger.len(),
        diff.migrations.len()
    ));
    w.blank();

    if diff.is_empty() {
        w.writeln("no domain or migration changes detected.");
        return w.finish();
    }

    render_diff_bucket(&mut w, dmap, "entities", &diff.entities);
    render_diff_bucket(&mut w, dmap, "values", &diff.values);
    render_diff_bucket(&mut w, dmap, "services", &diff.services);
    render_diff_bucket(&mut w, dmap, "effects", &diff.effects);
    render_diff_bucket(&mut w, dmap, "entrypoints", &diff.entrypoints);
    render_diff_bucket(&mut w, dmap, "plans", &diff.plans);
    render_diff_bucket(&mut w, dmap, "ledger", &diff.ledger);
    render_diff_bucket(&mut w, dmap, "migrations", &diff.migrations);

    if !diff.warnings.is_empty() {
        w.writeln("parser_warnings:");
        for warn in &diff.warnings {
            w.writeln(&format!("  {warn}"));
        }
    }

    w.finish()
}

fn render_diff_bucket(w: &mut Writer, dmap: &mut DiffSourceMap, title: &str, items: &[DiffItem]) {
    if items.is_empty() {
        return;
    }
    w.writeln(&format!("{title}:"));
    for item in items {
        let loc = fmt_diff_loc(dmap, &item.node_id);
        let ln = w.writeln(&format!(
            "  {} [{}] {}{loc}",
            item.kind.prefix(),
            item.crate_name,
            item.summary
        ));
        if let Some(entry) = dmap.entries.get_mut(&item.node_id) {
            entry.output_line = Some(ln);
        }
        for d in &item.details {
            w.writeln(&format!("      {d}"));
        }
    }
    w.blank();
}

fn fmt_diff_loc(dmap: &DiffSourceMap, node_id: &str) -> String {
    dmap.entries
        .get(node_id)
        .and_then(|e| e.head.as_ref().or(e.base.as_ref()))
        .map(|l| format!(" @ {}:{}-{}", l.file, l.start_line, l.end_line))
        .unwrap_or_default()
}

fn render_service(
    w: &mut Writer,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    sname: &str,
    svc: &ServiceModel,
) {
    let sln = w.writeln(&format!(
        "  service {} {} [{}]",
        svc.vis.as_str(),
        sname,
        svc.kind.as_str()
    ));
    sourcemap.set_output_line(&format!("service:{crate_name}::{sname}"), sln);

    if !svc.dependencies.is_empty() {
        let deps: Vec<String> = svc
            .dependencies
            .iter()
            .map(|d| format!("{}: {} [{}]", d.field, d.ty, d.kind.as_str()))
            .collect();
        w.writeln(&format!("    deps: {}", deps.join(", ")));
    }

    for (mname, m) in &svc.operations {
        render_service_method(w, sourcemap, crate_name, sname, "svc_op", mname, m);
    }
    for (mname, m) in &svc.queries {
        render_service_method(w, sourcemap, crate_name, sname, "svc_query", mname, m);
    }
}

fn render_service_method(
    w: &mut Writer,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    sname: &str,
    prefix: &str,
    mname: &str,
    m: &ServiceMethodModel,
) {
    let params: Vec<String> = m
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty))
        .collect();
    let ln = w.writeln(&format!(
        "    fn {} {}({}) -> {} [{}]",
        m.vis.as_str(),
        mname,
        params.join(", "),
        m.return_type,
        m.ctx_kind.as_str()
    ));
    sourcemap.set_output_line(&format!("{prefix}:{crate_name}::{sname}::{mname}"), ln);

    if !m.scope_bounds.is_empty() {
        w.writeln(&format!("      scope: {}", m.scope_bounds.join(" + ")));
    }
    if !m.grants.is_empty() {
        w.writeln(&format!("      grant: {}", m.grants.join(", ")));
    }
    if let Some(rej) = &m.rejection {
        w.writeln(&format!("      reject: {rej}"));
    }
    for st in &m.steps {
        let tgt = match &st.target_crate {
            Some(c) => format!("{c}::{}", st.target),
            None => st.target.clone(),
        };
        w.writeln(&format!(
            "      -> [{}] {tgt}::{}",
            st.kind.as_str(),
            st.method
        ));
    }
    if !m.called_by.is_empty() {
        let callers: Vec<String> = m
            .called_by
            .iter()
            .map(|c| format!("[{}] {}::{}", c.caller_kind, c.caller_crate, c.caller_name))
            .collect();
        w.writeln(&format!("      called_by: {}", callers.join(", ")));
    }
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

fn render_effect(
    w: &mut Writer,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    ename: &str,
    eff: &EffectModel,
) {
    let mut tags = vec![eff.host.as_str().to_string(), eff.io.as_str().to_string()];
    if eff.pause == EffectPause::MayPause {
        tags.push("may_pause".to_string());
    }
    if let Some(inh) = &eff.inherits {
        tags.push(format!("inherits:{inh}"));
    }
    let name_lit = eff
        .effect_name
        .as_deref()
        .map(|n| format!(" \"{n}\""))
        .unwrap_or_default();
    let eln = w.writeln(&format!(
        "  effect {} {}{name_lit} [{}]",
        eff.vis.as_str(),
        ename,
        tags.join(", ")
    ));
    sourcemap.set_output_line(&format!("effect:{crate_name}::{ename}"), eln);

    if let Some(meta) = &eff.host_meta {
        let mut parts = Vec::new();
        if let Some(q) = &meta.queue {
            parts.push(format!("queue={q}"));
        }
        if let Some(k) = &meta.key {
            parts.push(format!("key={k}"));
        }
        if let Some(d) = &meta.dedup_key {
            parts.push(format!("dedup_key={d}"));
        }
        if let Some(mc) = &meta.max_concurrent {
            parts.push(format!("max_concurrent={mc}"));
        }
        if let Some(sw) = &meta.sweep_struct {
            parts.push(format!("sweep={sw}"));
        }
        if let Some(it) = &meta.sweep_item {
            parts.push(format!("item={it}"));
        }
        if let Some(sh) = &meta.sweep_shard {
            parts.push(format!("shard={sh}"));
        }
        if !parts.is_empty() {
            w.writeln(&format!("    host: {}", parts.join(", ")));
        }
    }

    if eff.args.is_some() || eff.done.is_some() {
        w.writeln(&format!(
            "    sig: {} -> {}",
            eff.args.as_deref().unwrap_or("()"),
            eff.done.as_deref().unwrap_or("()")
        ));
    }
    if let Some(rej) = &eff.rejection {
        w.writeln(&format!("    reject: {rej}"));
    }
    if !eff.scope_bounds.is_empty() {
        w.writeln(&format!("    scope: {}", eff.scope_bounds.join(" + ")));
    }
    for tr in &eff.triggered_by {
        let evs = if tr.events.is_empty() {
            "*".to_string()
        } else {
            tr.events.join(", ")
        };
        let sub = tr
            .subscriber
            .as_deref()
            .map(|s| format!(" \"{s}\""))
            .unwrap_or_default();
        let tln = w.writeln(&format!(
            "    on: {evs} (via {}{sub})",
            tr.trigger_struct
        ));
        sourcemap.set_output_line(
            &format!("trigger:{crate_name}::{ename}::{}", tr.trigger_struct),
            tln,
        );
    }
    for stage in &eff.stages {
        let authz_str = if stage.authz.is_empty() {
            String::new()
        } else {
            let items: Vec<String> = stage.authz.iter().map(format_effect_authz).collect();
            format!(" authz: {}", items.join(", "))
        };
        w.writeln(&format!("    stage [{}]{authz_str}", stage.kind.as_str()));
        for st in &stage.steps {
            let tgt = match &st.target_crate {
                Some(c) => format!("{c}::{}", st.target),
                None => st.target.clone(),
            };
            w.writeln(&format!(
                "      -> [{}] {tgt}::{}",
                st.kind.as_str(),
                st.method
            ));
        }
    }
    if !eff.called_by.is_empty() {
        let callers: Vec<String> = eff
            .called_by
            .iter()
            .map(|c| format!("[{}] {}::{}", c.caller_kind, c.caller_crate, c.caller_name))
            .collect();
        w.writeln(&format!("    called_by: {}", callers.join(", ")));
    }
}

fn render_entrypoint(
    w: &mut Writer,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    epname: &str,
    ep: &EntrypointModel,
) {
    let params: Vec<String> = ep
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty))
        .collect();
    let ln = w.writeln(&format!(
        "  entrypoint {} {}({}) -> {}",
        ep.kind.as_str(),
        epname,
        params.join(", "),
        ep.return_type
    ));
    sourcemap.set_output_line(&format!("entrypoint:{crate_name}::{epname}"), ln);
    if !ep.events.is_empty() {
        w.writeln(&format!("    on: {}", ep.events.join(", ")));
    }
    for st in &ep.steps {
        let tgt = match &st.target_crate {
            Some(c) => format!("{c}::{}", st.target),
            None => st.target.clone(),
        };
        w.writeln(&format!(
            "    -> [{}] {tgt}::{}",
            st.kind.as_str(),
            st.method
        ));
    }
}

fn render_ledger_template(
    w: &mut Writer,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    tcode: &str,
    tpl: &LedgerTemplateModel,
) {
    let mut tags = Vec::new();
    if let Some(side) = &tpl.side {
        tags.push(side.clone());
    }
    if let Some(et) = &tpl.entity_type {
        tags.push(format!("entity:{et}"));
    }
    let tag_str = if tags.is_empty() {
        String::new()
    } else {
        format!(" [{}]", tags.join(", "))
    };
    let ln = w.writeln(&format!("  tx_template {tcode}{tag_str}"));
    sourcemap.set_output_line(&format!("ledger_tpl:{crate_name}::{tcode}"), ln);

    if tpl.journal.is_some() || tpl.effective.is_some() {
        let mut meta = Vec::new();
        if let Some(j) = &tpl.journal {
            meta.push(format!("journal={j}"));
        }
        if let Some(eff) = &tpl.effective {
            meta.push(format!("effective={eff}"));
        }
        w.writeln(&format!("    tx: {}", meta.join(", ")));
    }
    for e in &tpl.entries {
        let dir = match e.direction.as_str() {
            "DEBIT" => "DR",
            "CREDIT" => "CR",
            other => other,
        };
        let mut line = format!("    {dir} [{}] {}", e.layer, e.account);
        if let Some(u) = &e.units {
            line.push_str(&format!(" ({u})"));
        }
        if let Some(c) = &e.currency {
            line.push_str(&format!(" [{c}]"));
        }
        if let Some(et) = &e.entry_type {
            line.push_str(&format!(" #{et}"));
        }
        w.writeln(&line);
    }
    if !tpl.posted_by.is_empty() {
        let callers: Vec<String> = tpl
            .posted_by
            .iter()
            .map(|c| format!("[{}] {}::{}", c.caller_kind, c.caller_crate, c.caller_name))
            .collect();
        w.writeln(&format!("    posted_by: {}", callers.join(", ")));
    }
}

fn render_velocity_limit(
    w: &mut Writer,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    vname: &str,
    vel: &VelocityLimitModel,
) {
    let cond = vel
        .condition
        .as_deref()
        .map(|c| format!(" [{c}]"))
        .unwrap_or_default();
    let ln = w.writeln(&format!(
        "  velocity_limit \"{vname}\": {} [{}] <= {}{cond}",
        vel.direction, vel.layer, vel.amount
    ));
    sourcemap.set_output_line(&format!("velocity:{crate_name}::{vname}"), ln);
}
