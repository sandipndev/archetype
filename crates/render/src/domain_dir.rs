use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use archetype_ir::{
    DomainAtlas, EffectHostKind, EffectModel, EffectPause, EntityMethodModel, EntityModel,
    EntrypointModel, FlowStmt, GqlSchemaKind, ServiceMethodModel, ServiceModel, SourceLoc,
    SourceMap, ValueMethodModel, ValueObjectModel,
};
use serde::Serialize;

use crate::{
    format_emitted_event, format_field_changes, format_idem_rule, guard_verb, returns_unit_result,
};

#[derive(Debug, Default, Clone, Serialize)]
pub struct DomainDirStats {
    pub entity_files: usize,
    pub value_files: usize,
    pub db_files: usize,
    pub accounting_files: usize,
    pub event_files: usize,
    pub job_files: usize,
    pub effect_files: usize,
    pub service_files: usize,
    pub graphql_files: usize,
    pub total_files: usize,
    pub total_bytes: usize,
}

#[derive(Serialize)]
struct DomainIndex {
    repo: String,
    git_ref: String,
    stats: DomainDirStats,
    crates: BTreeMap<String, archetype_ir::CrateGraphNode>,
    files: BTreeMap<String, Vec<String>>,
    reverse_edges: ReverseEdges,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct ReverseEdges {
    pub entity_used_by: BTreeMap<String, Vec<String>>,
    pub service_called_by: BTreeMap<String, Vec<String>>,
    pub effect_called_by: BTreeMap<String, Vec<String>>,
    pub template_posted_by: BTreeMap<String, Vec<String>>,
    pub job_spawned_by: BTreeMap<String, Vec<String>>,
}

/// Complete in-memory projection of the normalized `.domain/` Atlas tree.
/// Reused verbatim by both `write_domain_dir` (Atlas) and `render_review_spec` (PR Diff).
#[derive(Debug, Default, Clone)]
pub struct DomainProjection {
    pub files: BTreeMap<String, String>,
    pub files_by_pillar: BTreeMap<String, Vec<String>>,
    pub spec_anchors: BTreeMap<String, String>,
    pub stats: DomainDirStats,
    pub reverse_edges: ReverseEdges,
}

#[derive(Serialize)]
struct DomainSourceMapOut {
    git_ref: String,
    nodes: BTreeMap<String, DomainSourceNode>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DomainSourceNode {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spec: Option<String>,
    pub src: SourceLoc,
}

struct SpecWriter {
    buf: String,
    line: usize,
}

impl SpecWriter {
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

/// Render the complete, normalized `.domain/` Atlas projection in memory (zero duplication).
/// Both `write_domain_dir` (Atlas) and `render_review_spec` (PR Diff) use this exact projector.
pub fn render_domain_files(atlas: &DomainAtlas) -> DomainProjection {
    let mut stats = DomainDirStats::default();
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let mut files_by_pillar: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut spec_anchors: BTreeMap<String, String> = BTreeMap::new();
    let mut rev = ReverseEdges::default();

    let mut emit_file = |pillar: &str, rel_path: String, content: String| {
        stats.total_bytes += content.len();
        stats.total_files += 1;
        files.insert(rel_path.clone(), content);
        files_by_pillar
            .entry(pillar.to_string())
            .or_default()
            .push(rel_path);
    };

    // Pre-index every entity's command names so parent entities can emit first-class `mutates_child:` links
    let mut entity_cmd_map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for cm in atlas.crates.values() {
        for (ename, ent) in &cm.entities {
            entity_cmd_map
                .entry(ename.clone())
                .or_default()
                .extend(ent.commands.keys().cloned());
        }
    }

    // 1. Entities (`entities/<crate>/<Entity>.spec`) & Values (`entities/<crate>/_values.spec`)
    for (cname, cm) in &atlas.crates {
        for (ename, ent) in &cm.entities {
            let rel = format!("entities/{cname}/{ename}.spec");
            let content =
                render_entity_spec_file(cname, ent, &entity_cmd_map, &rel, &mut spec_anchors);
            emit_file("entities", rel, content);
            stats.entity_files += 1;

            if !ent.used_by.is_empty() {
                let callers: Vec<String> = ent
                    .used_by
                    .iter()
                    .map(|c| {
                        format!(
                            "[{}] {}::{} -> {}()",
                            c.caller_kind, c.caller_crate, c.caller_name, c.method
                        )
                    })
                    .collect();
                rev.entity_used_by
                    .insert(format!("{cname}::{ename}"), callers);
            }
        }

        if !cm.entities.is_empty() && (!cm.values.is_empty() || !cm.rejections.is_empty()) {
            let rel = format!("entities/{cname}/_values.spec");
            let content = render_values_spec_file(cname, cm, &rel, &mut spec_anchors);
            if !content.trim().is_empty() {
                emit_file("entities", rel, content);
                stats.value_files += 1;
            }
        }
    }

    // 2. DB (`db/<crate>.spec`) — DDL + EsRepo columns + custom SQL queries
    let mut db_crates: BTreeSet<String> = BTreeSet::new();
    for (cname, cm) in &atlas.crates {
        if cm.entities.values().any(|e| e.persistence.is_some()) {
            db_crates.insert(cname.clone());
        }
    }
    for t in atlas.migrations.tables.values() {
        db_crates.insert(t.crate_name.clone());
    }
    for e in atlas.migrations.enums.values() {
        db_crates.insert(e.crate_name.clone());
    }
    for o in atlas.migrations.objects.values() {
        db_crates.insert(o.crate_name.clone());
    }
    for cname in db_crates {
        let rel = format!("db/{cname}.spec");
        let content = render_db_spec_file(&cname, atlas, &rel, &mut spec_anchors);
        if !content.trim().is_empty() {
            emit_file("db", rel, content);
            stats.db_files += 1;
        }
    }

    // 3. Accounting (`accounting/<crate>.spec`)
    for (cname, cm) in &atlas.crates {
        if cm.ledger_accounts.is_empty()
            && cm.ledger_templates.is_empty()
            && cm.velocity_limits.is_empty()
        {
            continue;
        }
        let rel = format!("accounting/{cname}.spec");
        let content = render_accounting_spec_file(cname, cm, &rel, &mut spec_anchors);
        emit_file("accounting", rel, content);
        stats.accounting_files += 1;

        for (tcode, tpl) in &cm.ledger_templates {
            if !tpl.posted_by.is_empty() {
                let callers: Vec<String> = tpl
                    .posted_by
                    .iter()
                    .map(|c| format!("[{}] {}::{}", c.caller_kind, c.caller_crate, c.caller_name))
                    .collect();
                rev.template_posted_by
                    .insert(format!("{cname}::{tcode}"), callers);
            }
        }
    }

    // 4. Public Events (`events/<enum_or_crate>.spec`) — joined emitter + consumer registry
    let event_files = build_public_event_files(atlas);
    for (fname, content) in event_files {
        let rel = format!("events/{fname}.spec");
        emit_file("events", rel, content);
        stats.event_files += 1;
    }

    // 5. Jobs (`jobs/<crate>/<Job>.spec`) + `jobs/_plans.spec`, Sync Effects (`effects/<crate>/<Effect>.spec`), & Services (`services/<crate>/<Service>.spec`)
    for (cname, cm) in &atlas.crates {
        for (ename, eff) in &cm.effects {
            let is_async_job = is_async_effect(eff);
            if is_async_job {
                let rel = format!("jobs/{cname}/{ename}.spec");
                let content = render_job_spec_file(cname, eff, &rel, &mut spec_anchors);
                emit_file("jobs", rel, content);
                stats.job_files += 1;
            } else {
                let rel = format!("effects/{cname}/{ename}.spec");
                let content = render_sync_effect_spec_file(cname, eff, &rel, &mut spec_anchors);
                emit_file("effects", rel, content);
                stats.effect_files += 1;
            }

            if !eff.called_by.is_empty() {
                let callers: Vec<String> = eff
                    .called_by
                    .iter()
                    .map(|c| format!("[{}] {}::{}", c.caller_kind, c.caller_crate, c.caller_name))
                    .collect();
                if is_async_job {
                    rev.job_spawned_by
                        .insert(format!("{cname}::{ename}"), callers);
                } else {
                    rev.effect_called_by
                        .insert(format!("{cname}::{ename}"), callers);
                }
            }
        }

        for (sname, svc) in &cm.services {
            let rel = format!("services/{cname}/{sname}.spec");
            let content = render_service_spec_file(cname, svc, &rel, &mut spec_anchors);
            emit_file("services", rel, content);
            stats.service_files += 1;

            for (mname, m) in svc.operations.iter().chain(svc.queries.iter()) {
                if !m.called_by.is_empty() {
                    let callers: Vec<String> = m
                        .called_by
                        .iter()
                        .map(|c| {
                            format!("[{}] {}::{}", c.caller_kind, c.caller_crate, c.caller_name)
                        })
                        .collect();
                    rev.service_called_by
                        .insert(format!("{cname}::{sname}::{mname}"), callers);
                }
            }
        }
    }

    if !atlas.plans.is_empty() {
        let rel = "jobs/_plans.spec".to_string();
        let content = render_plans_spec_file(atlas, &rel, &mut spec_anchors);
        emit_file("jobs", rel, content);
        stats.job_files += 1;
    }

    // 6. GraphQL & HTTP Ingress (`graphql/<server>/<domain>.spec` + `_schema.spec`)
    for (cname, cm) in &atlas.crates {
        if !cm.entrypoints.is_empty() {
            let mut by_domain: BTreeMap<String, Vec<(&String, &EntrypointModel)>> = BTreeMap::new();
            for (epname, ep) in &cm.entrypoints {
                let domain = classify_entrypoint_domain(ep);
                by_domain.entry(domain).or_default().push((epname, ep));
            }
            for (domain, eps) in by_domain {
                let rel = format!("graphql/{cname}/{domain}.spec");
                let content =
                    render_graphql_domain_file(cname, &domain, &eps, &rel, &mut spec_anchors);
                emit_file("graphql", rel, content);
                stats.graphql_files += 1;
            }
        }
        if !cm.gql_schema.is_empty() {
            let rel = format!("graphql/{cname}/_schema.spec");
            let content = render_graphql_schema_file(cname, cm, &rel, &mut spec_anchors);
            emit_file("graphql", rel, content);
            stats.graphql_files += 1;
        }
    }

    // 6b. Workspace Crate Dependency Graph (`crates.spec`)
    if !atlas.crate_graph.is_empty() {
        let content = render_crates_spec_file(atlas);
        emit_file("crates", "crates.spec".to_string(), content);
    }

    DomainProjection {
        files,
        files_by_pillar,
        spec_anchors,
        stats,
        reverse_edges: rev,
    }
}

/// Emit the complete, normalized `.domain/` Atlas directory tree (zero duplication).
///
/// Layout:
/// - `index.json`                       (manifest + derived reverse edges)
/// - `sourcemap.json`                   (out-of-band NodeId -> spec line + Rust src loc)
/// - `entities/<crate>/<Entity>.spec`   (Data, Events, Snapshot, Apply, Grouped Transitions, Create, Commands, Assertions, Functions)
/// - `entities/<crate>/_values.spec`    (Invariant-bearing values, rejections, enums, compact DTOs)
/// - `db/<crate>.spec`                  (DDL tables/indexes + EsRepo columns + custom SQL queries)
/// - `accounting/<crate>.spec`          (Accounts, Tx Templates DR/CR, Velocity Limits)
/// - `events/<crate>.spec`              (Joined Public Events: wildcard consumers + emitters & consumers)
/// - `jobs/<crate>/<Job>.spec`          (Async hosts: host config + trigger + on_spawn + run Flow IR)
/// - `jobs/_plans.spec`                 (ProcessPlan DAGs)
/// - `effects/<crate>/<Effect>.spec`    (Sync effects: authz + stages + ordered Flow IR)
/// - `services/<crate>/<Service>.spec`  (Domain & orchestrator services: ordered Flow IR)
/// - `graphql/<server>/<domain>.spec`   (Direct GraphQL/HTTP bindings grouped by target domain)
/// - `graphql/<server>/_schema.spec`    (Scalars, Types, Inputs, Enums)
pub fn write_domain_dir(
    atlas: &DomainAtlas,
    sourcemap: &SourceMap,
    out_dir: &Path,
) -> std::io::Result<DomainDirStats> {
    if out_dir.exists() {
        std::fs::remove_dir_all(out_dir)?;
    }
    std::fs::create_dir_all(out_dir)?;

    let proj = render_domain_files(atlas);

    for (rel_path, content) in &proj.files {
        let full = out_dir.join(rel_path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&full, content)?;
    }

    // 7. Write out-of-band `sourcemap.json`
    let mut nodes = BTreeMap::new();
    for (node_id, entry) in &sourcemap.entries {
        nodes.insert(
            node_id.clone(),
            DomainSourceNode {
                spec: proj.spec_anchors.get(node_id).cloned(),
                src: SourceLoc {
                    file: entry.file.clone(),
                    start_line: entry.start_line,
                    end_line: entry.end_line,
                },
            },
        );
    }
    let sm_out = DomainSourceMapOut {
        git_ref: atlas.git_ref.clone(),
        nodes,
    };
    let sm_json = serde_json::to_string_pretty(&sm_out).unwrap_or_default();
    std::fs::write(out_dir.join("sourcemap.json"), sm_json)?;

    // 8. Write `index.json`
    let index = DomainIndex {
        repo: atlas.repo_name.clone(),
        git_ref: atlas.git_ref.clone(),
        stats: proj.stats.clone(),
        crates: atlas.crate_graph.clone(),
        files: proj.files_by_pillar,
        reverse_edges: proj.reverse_edges,
    };
    let idx_json = serde_json::to_string_pretty(&index).unwrap_or_default();
    std::fs::write(out_dir.join("index.json"), idx_json)?;

    Ok(proj.stats)
}

pub(crate) fn is_async_effect(eff: &EffectModel) -> bool {
    matches!(
        eff.host,
        EffectHostKind::Job
            | EffectHostKind::Sweep
            | EffectHostKind::Subscription
            | EffectHostKind::KeyedSubscription
            | EffectHostKind::Inbox
            | EffectHostKind::Resident
            | EffectHostKind::Batch
    ) || !eff.triggered_by.is_empty()
}

fn classify_entrypoint_domain(ep: &EntrypointModel) -> String {
    if ep.kind == archetype_ir::EntrypointKind::HttpRoute {
        return "_http".to_string();
    }
    for st in &ep.steps {
        if let Some(tc) = &st.target_crate {
            return tc.clone();
        }
    }
    if let Some(ev) = ep.events.first()
        && let Some(enum_name) = ev.split("::").next()
    {
        return to_kebab(enum_name.trim_end_matches("Event"));
    }
    "_misc".to_string()
}

fn to_kebab(s: &str) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn render_entity_spec_file(
    cname: &str,
    ent: &EntityModel,
    entity_cmd_map: &BTreeMap<String, BTreeSet<String>>,
    rel_path: &str,
    anchors: &mut BTreeMap<String, String>,
) -> String {
    let mut w = SpecWriter::new();
    let mut header = format!("entity {}", ent.name);
    if let Some(id_ty) = &ent.id_type {
        header.push_str(&format!(" (id: {id_ty})"));
    }
    header.push_str(&format!(" [crate: {cname}]"));
    if let Some(snap) = &ent.snapshot_type {
        header.push_str(&format!(" [snapshot: {snap}]"));
    }
    let ln = w.writeln(&header);
    anchors.insert(format!("entity:{cname}::{}", ent.name), format!("{rel_path}:{ln}"));

    // Derive mutable field set from non-Initialized hydration + command mutations
    let mut mutable_fields: BTreeSet<&str> = BTreeSet::new();
    for (ev, changes) in &ent.hydration {
        if ev != "Initialized" {
            for ch in changes {
                mutable_fields.insert(ch.field.as_str());
            }
        }
    }
    for m in ent.commands.values() {
        for ch in &m.mutated_fields {
            mutable_fields.insert(ch.field.as_str());
        }
    }

    // 1. data:
    if !ent.fields.is_empty() || !ent.nested.is_empty() {
        w.blank();
        w.writeln("data:");
        for f in &ent.fields {
            let mut tags = Vec::new();
            if mutable_fields.contains(f.name.as_str()) {
                tags.push("mutable");
            } else {
                tags.push("immutable");
            }
            if f.is_optional {
                tags.push("optional");
            }
            if f.is_default {
                tags.push("default");
            }
            let fln = w.writeln(&format!("  {}: {} [{}]", f.name, f.ty, tags.join(", ")));
            anchors.insert(
                format!("field:{cname}::{}::{}", ent.name, f.name),
                format!("{rel_path}:{fln}"),
            );
        }
        for n in &ent.nested {
            let sd = if n.soft_delete { " [soft_delete]" } else { "" };
            let nln = w.writeln(&format!("  nested {}: {}{sd}", n.field, n.child_type));
            anchors.insert(
                format!("nested:{cname}::{}::{}", ent.name, n.field),
                format!("{rel_path}:{nln}"),
            );
        }
    }

    // 1b. snapshot:
    if !ent.snapshot_fields.is_empty() {
        w.blank();
        let st = ent.snapshot_type.as_deref().unwrap_or("Snapshot");
        w.writeln(&format!("snapshot {st}:"));
        for f in &ent.snapshot_fields {
            let tag = if f.is_default {
                " [serde: default]"
            } else {
                " [serde: required]"
            };
            w.writeln(&format!("  {}: {}{tag}", f.name, f.ty));
        }
    }

    // 2. events:
    if !ent.events.is_empty() {
        w.blank();
        w.writeln("events:");
        for v in &ent.events {
            let vln = if v.fields.is_empty() {
                w.writeln(&format!("  {}", v.name))
            } else {
                let has_any_serde = !v.field_serde.is_empty();
                let fs: Vec<String> = v
                    .fields
                    .iter()
                    .map(|f| {
                        if f.name.starts_with('_') {
                            f.ty.clone()
                        } else if let Some(sa) = v.field_serde.get(&f.name) {
                            format!("{}: {} [serde: {sa}]", f.name, f.ty)
                        } else if has_any_serde {
                            format!("{}: {} [serde: required]", f.name, f.ty)
                        } else {
                            format!("{}: {}", f.name, f.ty)
                        }
                    })
                    .collect();
                if v.fields.iter().all(|f| f.name.starts_with('_')) {
                    w.writeln(&format!("  {}({})", v.name, fs.join(", ")))
                } else {
                    w.writeln(&format!("  {} {{ {} }}", v.name, fs.join(", ")))
                }
            };
            anchors.insert(
                format!("event:{cname}::{}::{}", ent.name, v.name),
                format!("{rel_path}:{vln}"),
            );
        }
    }

    // 3. apply: (TryFromEvents hydration)
    if !ent.hydration.is_empty() {
        w.blank();
        w.writeln("apply:");
        for (ev, changes) in &ent.hydration {
            let aln = w.writeln(&format!("  {ev}: {}", format_field_changes(changes)));
            anchors.insert(
                format!("apply:{cname}::{}::{ev}", ent.name),
                format!("{rel_path}:{aln}"),
            );
        }
    }

    // 4. transitions: (grouped by (via, to, condition), suppressing false-positive outgoing edges from terminal states!)
    if !ent.event_order.is_empty() {
        w.blank();
        if ent.event_order_incomplete {
            w.writeln("transitions (partial):");
        } else {
            w.writeln("transitions:");
        }
        // Deterministically identify known terminal lifecycle events (unless a reopen/reactivate/reset command exists)
        let has_reopen_cmd = ent.commands.keys().any(|k| {
            k.contains("reopen")
                || k.contains("reactivate")
                || k.contains("reinstate")
                || k.contains("resume")
                || k.contains("unfreeze")
                || k.contains("reset")
                || k.contains("draft")
        });
        let terminal_events: BTreeSet<String> = ent
            .events
            .iter()
            .map(|e| e.name.clone())
            .filter(|name| !has_reopen_cmd && is_terminal_event_name(name))
            .collect();

        // Group pairwise edges by (via, to, condition) -> sorted unique `from` states
        let mut grouped: BTreeMap<(String, String, Option<String>), BTreeSet<String>> =
            BTreeMap::new();
        let mut has_outgoing: BTreeSet<String> = BTreeSet::new();
        let mut all_states: BTreeSet<String> = BTreeSet::new();
        for tr in &ent.event_order {
            // Suppress spurious outgoing edges from known terminal events when symbolic exploration is partial or imprecise
            if terminal_events.contains(&tr.from) && tr.from != tr.to {
                all_states.insert(tr.from.clone());
                continue;
            }
            if tr.from != tr.to {
                has_outgoing.insert(tr.from.clone());
            }
            all_states.insert(tr.from.clone());
            for t in tr
                .to
                .trim_matches(|c| c == '[' || c == ']')
                .split(',')
                .map(str::trim)
            {
                if !t.is_empty() {
                    all_states.insert(t.to_string());
                }
            }
            grouped
                .entry((tr.via.clone(), tr.to.clone(), tr.condition.clone()))
                .or_default()
                .insert(tr.from.clone());
        }
        for ((via, to, cond), froms) in grouped {
            let from_str = froms.into_iter().collect::<Vec<_>>().join(" | ");
            let cstr = cond.as_deref().map(|c| format!(" [{c}]")).unwrap_or_default();
            w.writeln(&format!("  {from_str} --({via})--> {to}{cstr}"));
        }
        let terminals: Vec<String> = all_states
            .into_iter()
            .filter(|s| (terminal_events.contains(s) || !has_outgoing.contains(s)) && s != "[new]")
            .collect();
        if !terminals.is_empty() {
            w.writeln(&format!("  terminal: {}", terminals.join(", ")));
        }
    }

    // 5. create:
    if let Some(cr) = &ent.created_by {
        w.blank();
        let cln = w.writeln(&format!("create {}:", cr.builder_struct));
        anchors.insert(
            format!("create:{cname}::{}::{}", ent.name, cr.builder_struct),
            format!("{rel_path}:{cln}"),
        );
        if !cr.fields.is_empty() {
            let fs: Vec<String> = cr
                .fields
                .iter()
                .map(|f| {
                    let mut tags = Vec::new();
                    if f.is_optional {
                        tags.push("optional");
                    }
                    if f.has_default {
                        tags.push("default");
                    }
                    if tags.is_empty() {
                        format!("{}: {}", f.name, f.ty)
                    } else {
                        format!("{}: {} [{}]", f.name, f.ty, tags.join(", "))
                    }
                })
                .collect();
            w.writeln(&format!("  needs: {}", fs.join(", ")));
        }
        for g in &cr.guards {
            let via = g
                .via_helper
                .as_deref()
                .map(|h| format!(" (via {h})"))
                .unwrap_or_default();
            w.writeln(&format!(
                "  {} {} when {}{via}",
                guard_verb(g),
                g.rejection,
                g.condition
            ));
        }
        for ev in &cr.initial_events {
            w.writeln(&format!("  emit {}", format_emitted_event(ev)));
        }
    }

    // Detect single-caller private helpers in `ent.guards` that can be inlined into commands
    let mut helper_callers: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (mname, m) in &ent.commands {
        for (hname, hm) in &ent.guards {
            if hm.vis == archetype_ir::Visibility::Private
                && !returns_unit_result(&hm.return_type)
                && flow_references_method(&m.flow, hname)
            {
                helper_callers
                    .entry(hname.clone())
                    .or_default()
                    .push(mname.clone());
            }
        }
    }
    let inlined_helpers: BTreeSet<String> = helper_callers
        .iter()
        .filter(|(_, cs)| cs.len() == 1)
        .map(|(h, _)| h.clone())
        .collect();

    // 6. commands:
    if !ent.commands.is_empty() {
        w.blank();
        w.writeln("commands:");
        for (mname, m) in &ent.commands {
            render_entity_command(
                &mut w,
                cname,
                ent,
                entity_cmd_map,
                "cmd",
                mname,
                m,
                &ent.guards,
                &inlined_helpers,
                rel_path,
                anchors,
            );
        }
    }

    // 7. assertions: (`&self` methods returning `Result<(), Err>`)
    let assertions: Vec<(&String, &EntityMethodModel)> = ent
        .guards
        .iter()
        .filter(|(n, m)| !inlined_helpers.contains(*n) && returns_unit_result(&m.return_type))
        .collect();
    if !assertions.is_empty() {
        w.blank();
        w.writeln("assertions:");
        for (mname, m) in assertions {
            render_entity_command(
                &mut w,
                cname,
                ent,
                entity_cmd_map,
                "guard",
                mname,
                m,
                &BTreeMap::new(),
                &BTreeSet::new(),
                rel_path,
                anchors,
            );
        }
    }

    // 8. functions: (non-assertion helpers + factories + queries + ord)
    let remaining_helpers: Vec<(&String, &EntityMethodModel)> = ent
        .guards
        .iter()
        .filter(|(n, m)| !inlined_helpers.contains(*n) && !returns_unit_result(&m.return_type))
        .collect();
    if !remaining_helpers.is_empty()
        || !ent.factories.is_empty()
        || !ent.queries.is_empty()
        || ent.ordering.is_some()
    {
        w.blank();
        w.writeln("functions:");
        for (mname, m) in &ent.factories {
            let params = fmt_params(&m.params);
            let fln = w.writeln(&format!("  factory {mname}({params}) -> {}:", clean_ret(&m.return_type)));
            anchors.insert(format!("factory:{cname}::{}::{mname}", ent.name), format!("{rel_path}:{fln}"));
            render_flow_block(&mut w, &m.flow, 4);
        }
        for (mname, m) in remaining_helpers {
            let params = fmt_params(&m.params);
            let fln = w.writeln(&format!("  {mname}({params}) -> {}:", clean_ret(&m.return_type)));
            anchors.insert(format!("guard:{cname}::{}::{mname}", ent.name), format!("{rel_path}:{fln}"));
            if !m.flow.is_empty() {
                render_flow_block(&mut w, &m.flow, 4);
            } else {
                for g in &m.guards {
                    w.writeln(&format!("    {} {} when {}", guard_verb(g), g.rejection, g.condition));
                }
            }
        }
        for (qname, q) in &ent.queries {
            let params = fmt_params(&q.params);
            let qln = w.writeln(&format!("  {qname}({params}) -> {} = {}", clean_ret(&q.return_type), q.rule));
            anchors.insert(format!("query:{cname}::{}::{qname}", ent.name), format!("{rel_path}:{qln}"));
        }
        if let Some(ord) = &ent.ordering {
            let oln = w.writeln(&format!("  ord: {ord}"));
            anchors.insert(format!("ord:{cname}::{}::cmp", ent.name), format!("{rel_path}:{oln}"));
        }
    }

    w.finish()
}

fn is_terminal_event_name(name: &str) -> bool {
    matches!(
        name,
        "Completed"
            | "Closed"
            | "Cancelled"
            | "Canceled"
            | "Declined"
            | "Denied"
            | "Withdrawn"
            | "Expired"
            | "Forgotten"
            | "Rejected"
            | "Failed"
            | "Terminated"
            | "Revoked"
            | "Settled"
            | "Voided"
            | "Deleted"
    )
}

#[allow(clippy::too_many_arguments)]
fn render_entity_command(
    w: &mut SpecWriter,
    cname: &str,
    ent: &EntityModel,
    entity_cmd_map: &BTreeMap<String, BTreeSet<String>>,
    node_kind: &str,
    mname: &str,
    m: &EntityMethodModel,
    guards_map: &BTreeMap<String, EntityMethodModel>,
    inlined_helpers: &BTreeSet<String>,
    rel_path: &str,
    anchors: &mut BTreeMap<String, String>,
) {
    let ename = &ent.name;
    let params = fmt_params(&m.params);
    let ret = clean_ret(&m.return_type);
    let sig = if ret == "()" {
        format!("  {mname}({params}):")
    } else {
        format!("  {mname}({params}) -> {ret}:")
    };
    let ln = w.writeln(&sig);
    anchors.insert(
        format!("{node_kind}:{cname}::{ename}::{mname}"),
        format!("{rel_path}:{ln}"),
    );

    for c in &m.contracts {
        w.writeln(&format!("    creusot {}: {}", c.kind, c.expr));
    }
    for idem in &m.idempotent_if {
        w.writeln(&format!("    idempotent_on: {}", format_idem_rule(idem)));
    }
    for g in &m.guards {
        let via = g
            .via_helper
            .as_deref()
            .map(|h| format!(" (via {h})"))
            .unwrap_or_default();
        w.writeln(&format!(
            "    {} {} when {}{via}",
            guard_verb(g),
            g.rejection,
            g.condition
        ));
    }

    // First-class nested child aggregate mutations (`mutates_child: ChildEntity::cmd`)
    if !ent.nested.is_empty() {
        let child_muts = detect_nested_child_mutations(ent, m, entity_cmd_map);
        for cm in child_muts {
            w.writeln(&format!("    mutates_child: {cm}"));
        }
    }

    // Inline single-caller private helpers called by this command (e.g. `build_activation`)
    for hname in inlined_helpers {
        if flow_references_method(&m.flow, hname)
            && let Some(hm) = guards_map.get(hname)
        {
            let binding =
                find_binding_for_call(&m.flow, hname).unwrap_or_else(|| "result".to_string());
            let hparams = fmt_params(&hm.params);
            w.writeln(&format!("    computes {binding} via {hname}({hparams}):"));
            render_flow_block(w, &hm.flow, 6);
        }
    }

    // For multi-branch / looped commands (multiple return outcomes or looped/branched emits),
    // preserve the full structured Flow IR so no alternative outcome or loop semantics are lost.
    if node_kind == "cmd" && is_complex_command_flow(&m.flow) {
        w.writeln("    flow:");
        render_flow_block(w, &m.flow, 6);
        return;
    }

    // Simple linear commands: compact flat emit / mut / return view
    for ev in &m.emitted_events {
        w.writeln(&format!("    emit {}", format_emitted_event(ev)));
    }
    if !m.mutated_fields.is_empty() {
        w.writeln(&format!("    mut: {}", format_field_changes(&m.mutated_fields)));
    }
    if ret != "()" {
        for st in &m.flow {
            if let FlowStmt::Return { expr } = st {
                w.writeln(&format!("    return {expr}"));
            }
        }
    }
}

fn detect_nested_child_mutations(
    ent: &EntityModel,
    m: &EntityMethodModel,
    entity_cmd_map: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<String> {
    let mut found = BTreeSet::new();
    for nested in &ent.nested {
        let child_ty = nested
            .child_type
            .rsplit("::")
            .next()
            .unwrap_or(&nested.child_type);
        let child_ty_base = child_ty.split('<').next().unwrap_or(child_ty).trim();
        let Some(cmds) = entity_cmd_map.get(child_ty_base) else {
            continue;
        };
        for cmd in cmds {
            let needle = format!(".{cmd}(");
            let in_flow = flow_references_method(&m.flow, cmd);
            let in_idem = m
                .idempotent_if
                .iter()
                .any(|i| i.already_applied.contains(&needle));
            if in_flow || in_idem {
                found.insert(format!("{child_ty_base}::{cmd}"));
            }
        }
        // Also detect adding new nested children (`self.<nested>.add_new(...)`)
        let add_needle = format!("{}.add_new(", nested.field);
        if flow_contains_substr(&m.flow, &add_needle) {
            found.insert(format!("{child_ty_base}::create (add_new)"));
        }
    }
    found.into_iter().collect()
}

fn flow_contains_substr(flow: &[FlowStmt], needle: &str) -> bool {
    for st in flow {
        match st {
            FlowStmt::Computes { expr, .. }
            | FlowStmt::Call { expr }
            | FlowStmt::Return { expr }
            | FlowStmt::Pause { expr } => {
                if expr.contains(needle) {
                    return true;
                }
            }
            FlowStmt::If {
                cond,
                then_branch,
                else_branch,
            } => {
                if cond.contains(needle)
                    || flow_contains_substr(then_branch, needle)
                    || flow_contains_substr(else_branch, needle)
                {
                    return true;
                }
            }
            FlowStmt::Match { expr, arms } => {
                if expr.contains(needle)
                    || arms.iter().any(|a| flow_contains_substr(&a.body, needle))
                {
                    return true;
                }
            }
            FlowStmt::For { iter, body, .. } => {
                if iter.contains(needle) || flow_contains_substr(body, needle) {
                    return true;
                }
            }
            FlowStmt::Loop { cond, body } => {
                if cond.as_deref().is_some_and(|c| c.contains(needle))
                    || flow_contains_substr(body, needle)
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn is_complex_command_flow(flow: &[FlowStmt]) -> bool {
    let mut returns = 0usize;
    let mut branched_or_looped_emit = false;
    count_flow_complexity(flow, false, &mut returns, &mut branched_or_looped_emit);
    returns >= 2 || branched_or_looped_emit
}

fn count_flow_complexity(
    flow: &[FlowStmt],
    in_branch_or_loop: bool,
    returns: &mut usize,
    branched_or_looped_emit: &mut bool,
) {
    for st in flow {
        match st {
            FlowStmt::Return { expr } => {
                // Don't count `AlreadyApplied` early no-op returns as distinct business outcomes
                if !expr.contains("AlreadyApplied") {
                    *returns += 1;
                }
            }
            FlowStmt::Emit { .. } => {
                if in_branch_or_loop {
                    *branched_or_looped_emit = true;
                }
            }
            FlowStmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                count_flow_complexity(then_branch, true, returns, branched_or_looped_emit);
                count_flow_complexity(else_branch, true, returns, branched_or_looped_emit);
            }
            FlowStmt::Match { arms, .. } => {
                for arm in arms {
                    count_flow_complexity(&arm.body, true, returns, branched_or_looped_emit);
                }
            }
            FlowStmt::For { body, .. } | FlowStmt::Loop { body, .. } => {
                count_flow_complexity(body, true, returns, branched_or_looped_emit);
            }
            _ => {}
        }
    }
}

fn flow_references_method(flow: &[FlowStmt], method: &str) -> bool {
    let needle = format!(".{method}(");
    for st in flow {
        match st {
            FlowStmt::Computes { expr, .. }
            | FlowStmt::Call { expr }
            | FlowStmt::Return { expr }
            | FlowStmt::Pause { expr } => {
                if expr.contains(&needle) {
                    return true;
                }
            }
            FlowStmt::If {
                cond,
                then_branch,
                else_branch,
            } => {
                if cond.contains(&needle)
                    || flow_references_method(then_branch, method)
                    || flow_references_method(else_branch, method)
                {
                    return true;
                }
            }
            FlowStmt::Match { expr, arms } => {
                if expr.contains(&needle)
                    || arms.iter().any(|a| {
                        a.guard.as_deref().is_some_and(|g| g.contains(&needle))
                            || flow_references_method(&a.body, method)
                    })
                {
                    return true;
                }
            }
            FlowStmt::For { iter, body, .. } => {
                if iter.contains(&needle) || flow_references_method(body, method) {
                    return true;
                }
            }
            FlowStmt::Loop { cond, body } => {
                if cond.as_deref().is_some_and(|c| c.contains(&needle))
                    || flow_references_method(body, method)
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn find_binding_for_call(flow: &[FlowStmt], method: &str) -> Option<String> {
    let needle = format!(".{method}(");
    for st in flow {
        if let FlowStmt::Computes { binding, expr } = st
            && expr.contains(&needle)
        {
            return Some(binding.clone());
        }
    }
    None
}

fn render_values_spec_file(
    cname: &str,
    cm: &archetype_ir::CrateModel,
    rel_path: &str,
    anchors: &mut BTreeMap<String, String>,
) -> String {
    let mut w = SpecWriter::new();
    w.writeln(&format!("# domain values & rejections [crate: {cname}]"));

    if !cm.rejections.is_empty() {
        w.blank();
        w.writeln("rejections:");
        for (rname, rej) in &cm.rejections {
            let cls = rej
                .classify
                .as_deref()
                .map(|c| format!(" [{c}]"))
                .unwrap_or_default();
            let rln = w.writeln(&format!("  rejection {rname}{cls}"));
            anchors.insert(format!("rejection:{cname}::{rname}"), format!("{rel_path}:{rln}"));
            for (v, vc) in &rej.variants {
                if let Some(c) = vc {
                    w.writeln(&format!("    {v} => {c}"));
                } else {
                    w.writeln(&format!("    {v}"));
                }
            }
        }
    }

    let mut dtos: Vec<(&String, &ValueObjectModel)> = Vec::new();
    for (vname, vo) in &cm.values {
        let has_invariants = !vo.constructors.is_empty()
            || !vo.commands.is_empty()
            || !vo.assertions.is_empty()
            || !vo.functions.is_empty()
            || !vo.variants.is_empty()
            || vo.unit_def.is_some()
            || vo.serde_attr.is_some()
            || vo.ordering.is_some();
        if !has_invariants {
            dtos.push((vname, vo));
            continue;
        }
        w.blank();
        let mut hdr = format!("value {vname}");
        if let Some(sa) = &vo.serde_attr {
            hdr.push_str(&format!(" [serde: {sa}]"));
        }
        let vln = w.writeln(&hdr);
        anchors.insert(format!("value:{cname}::{vname}"), format!("{rel_path}:{vln}"));

        if let Some(u) = &vo.unit_def {
            w.writeln(&format!("  unit: {u}"));
        }
        if !vo.consts.is_empty() {
            let cs: Vec<String> = vo.consts.iter().map(|(k, v)| format!("{k} = {v}")).collect();
            w.writeln(&format!("  consts: {}", cs.join(", ")));
        }
        if !vo.fields.is_empty() {
            let fs: Vec<String> = vo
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
            w.writeln(&format!("  fields: {}", fs.join(", ")));
        }
        if !vo.variants.is_empty() {
            let vs: Vec<String> = vo
                .variants
                .iter()
                .map(|v| {
                    if v.fields.is_empty() {
                        v.name.clone()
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
                        format!("{} {{ {} }}", v.name, fs.join(", "))
                    }
                })
                .collect();
            w.writeln(&format!("  variants: {}", vs.join(" | ")));
        }
        for (mname, m) in &vo.constructors {
            render_value_method(&mut w, "ctor", mname, m);
        }
        for (mname, m) in &vo.commands {
            render_value_method(&mut w, "cmd", mname, m);
        }
        for (mname, m) in &vo.assertions {
            render_value_method(&mut w, "assert", mname, m);
        }
        for (mname, m) in &vo.functions {
            render_value_method(&mut w, "fn", mname, m);
        }
        if let Some(ord) = &vo.ordering {
            w.writeln(&format!("  ord: {ord}"));
        }
    }

    if !dtos.is_empty() {
        w.blank();
        w.writeln("dtos:");
        for (vname, vo) in dtos {
            let fs: Vec<String> = vo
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
            let dln = w.writeln(&format!("  {vname} {{ {} }}", fs.join(", ")));
            anchors.insert(format!("value:{cname}::{vname}"), format!("{rel_path}:{dln}"));
        }
    }

    w.finish()
}

fn render_value_method(w: &mut SpecWriter, kind: &str, mname: &str, m: &ValueMethodModel) {
    let params = fmt_params(&m.params);
    let ret = clean_ret(&m.return_type);
    if !m.guards.is_empty() || !m.idempotent_if.is_empty() || !m.mutated_fields.is_empty() {
        w.writeln(&format!("  {kind} {mname}({params}) -> {ret}:"));
        for idem in &m.idempotent_if {
            w.writeln(&format!("    idempotent_on: {}", format_idem_rule(idem)));
        }
        for g in &m.guards {
            w.writeln(&format!("    {} {} when {}", guard_verb(g), g.rejection, g.condition));
        }
        if !m.mutated_fields.is_empty() {
            w.writeln(&format!("    mut: {}", format_field_changes(&m.mutated_fields)));
        }
    } else if let Some(b) = &m.body {
        w.writeln(&format!("  {kind} {mname}({params}) -> {ret} = {b}"));
    } else if !m.flow.is_empty() {
        w.writeln(&format!("  {kind} {mname}({params}) -> {ret}:"));
        render_flow_block(w, &m.flow, 4);
    }
}

fn render_db_spec_file(
    cname: &str,
    atlas: &DomainAtlas,
    rel_path: &str,
    anchors: &mut BTreeMap<String, String>,
) -> String {
    let mut w = SpecWriter::new();
    let mut wrote_any = false;
    w.writeln(&format!("# db schema & repo queries [crate: {cname}]"));

    // 1. EsRepo persistence configs & custom SQL queries
    if let Some(cm) = atlas.crates.get(cname) {
        for (ename, ent) in &cm.entities {
            let Some(p) = &ent.persistence else {
                continue;
            };
            wrote_any = true;
            w.blank();
            let mut flags = Vec::new();
            if let Some(tbl) = &p.tbl {
                flags.push(format!("tbl={tbl}"));
            } else if let Some(pref) = &p.tbl_prefix {
                flags.push(format!("tbl_prefix={pref}"));
            }
            if let Some(etbl) = &p.events_tbl {
                flags.push(format!("events_tbl={etbl}"));
            }
            if p.soft_delete {
                flags.push("soft_delete".to_string());
            }
            if p.snapshot {
                flags.push("snapshot".to_string());
            }
            if p.forgettable {
                flags.push("forgettable".to_string());
            }
            if p.in_op_only {
                flags.push("in_op_only".to_string());
            }
            if let Some(h) = &p.post_persist_hook {
                flags.push(format!("post_persist={h}"));
            }
            let fstr = if flags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", flags.join(", "))
            };
            let rln = w.writeln(&format!("repo {} for {ename}{fstr}:", p.repo_name));
            anchors.insert(
                format!("repo:{cname}::{ename}::{}", p.repo_name),
                format!("{rel_path}:{rln}"),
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
                w.writeln(&format!("  col {}: {ty}{cflags}", c.name));
            }
            for (fname, f) in &p.custom_fns {
                let params = fmt_params(&f.params);
                let fln = w.writeln(&format!(
                    "  query {fname}({params}) -> {}:",
                    clean_ret(&f.return_type)
                ));
                anchors.insert(
                    format!("repo_fn:{cname}::{ename}::{fname}"),
                    format!("{rel_path}:{fln}"),
                );
                for q in &f.sql_queries {
                    w.writeln(&format!("    sql: {}", q.sql));
                    if !q.args.is_empty() {
                        let binds: Vec<String> = q
                            .args
                            .iter()
                            .enumerate()
                            .map(|(i, a)| format!("${}={a}", i + 1))
                            .collect();
                        w.writeln(&format!("    args: [{}]", binds.join(", ")));
                    }
                }
                if f.sql_queries.is_empty()
                    && let Some(b) = &f.body
                {
                    w.writeln(&format!("    body: {b}"));
                }
            }
        }
    }

    // 2. SQL Migrations DDL for this crate
    for (tname, t) in &atlas.migrations.tables {
        if t.crate_name != cname {
            continue;
        }
        wrote_any = true;
        w.blank();
        let tln = w.writeln(&format!("table {tname}:"));
        anchors.insert(format!("table::{tname}"), format!("{rel_path}:{tln}"));
        for c in &t.columns {
            w.writeln(&format!("  col {}: {}", c.name, c.definition));
        }
        for con in &t.constraints {
            w.writeln(&format!("  constraint {con}"));
        }
        if let Some(pb) = &t.partition_by {
            w.writeln(&format!("  partition_by: {pb}"));
        }
        for idx in &t.indexes {
            let pref = if idx.unique { "unique index" } else { "index" };
            let mut line = format!("  {pref} {} ({})", idx.name, idx.columns);
            if let Some(inc) = &idx.include {
                line.push_str(&format!(" INCLUDE ({inc})"));
            }
            if let Some(wh) = &idx.where_clause {
                line.push_str(&format!(" WHERE {wh}"));
            }
            let iln = w.writeln(&line);
            anchors.insert(format!("index:{tname}::{}", idx.name), format!("{rel_path}:{iln}"));
        }
    }
    for (ename, e) in &atlas.migrations.enums {
        if e.crate_name != cname {
            continue;
        }
        wrote_any = true;
        w.blank();
        let eln = w.writeln(&format!("sql_enum {ename}: {}", e.variants.join(" | ")));
        anchors.insert(format!("sql_enum::{ename}"), format!("{rel_path}:{eln}"));
    }
    for o in atlas.migrations.objects.values() {
        if o.crate_name != cname {
            continue;
        }
        wrote_any = true;
        w.blank();
        let oln = w.writeln(&format!("sql_{} {} = {}", o.kind, o.name, o.definition));
        anchors.insert(format!("sql_obj:{}::{}", o.kind, o.name), format!("{rel_path}:{oln}"));
    }

    if wrote_any { w.finish() } else { String::new() }
}

fn render_accounting_spec_file(
    cname: &str,
    cm: &archetype_ir::CrateModel,
    rel_path: &str,
    anchors: &mut BTreeMap<String, String>,
) -> String {
    let mut w = SpecWriter::new();
    w.writeln(&format!("# accounting [crate: {cname}]"));

    for (aname, acc) in &cm.ledger_accounts {
        w.blank();
        let gens = if acc.generic_params.is_empty() {
            String::new()
        } else {
            format!("<{}>", acc.generic_params.join(", "))
        };
        let aln = w.writeln(&format!("accounts {aname}{gens}:"));
        anchors.insert(format!("ledger_acc:{cname}::{aname}"), format!("{rel_path}:{aln}"));
        for (field, purpose) in &acc.fields {
            w.writeln(&format!("  {field}: {purpose}"));
        }
        for (gname, members) in &acc.groups {
            w.writeln(&format!("  group {gname}: [{}]", members.join(", ")));
        }
    }

    for (tcode, tpl) in &cm.ledger_templates {
        w.blank();
        let mut tags = Vec::new();
        if let Some(side) = &tpl.side {
            tags.push(side.clone());
        }
        if let Some(et) = &tpl.entity_type {
            tags.push(format!("entity:{et}"));
        }
        let tstr = if tags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", tags.join(", "))
        };
        let ln = w.writeln(&format!("tx_template {tcode}{tstr}:"));
        anchors.insert(format!("ledger_tpl:{cname}::{tcode}"), format!("{rel_path}:{ln}"));
        if tpl.journal.is_some() || tpl.effective.is_some() {
            let mut meta = Vec::new();
            if let Some(j) = &tpl.journal {
                meta.push(format!("journal={j}"));
            }
            if let Some(eff) = &tpl.effective {
                meta.push(format!("effective={eff}"));
            }
            w.writeln(&format!("  tx: {}", meta.join(", ")));
        }
        for e in &tpl.entries {
            let dir = match e.direction.as_str() {
                "DEBIT" => "DR",
                "CREDIT" => "CR",
                other => other,
            };
            let mut line = format!("  {dir} [{}] {}", e.layer, e.account);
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
    }

    for (vname, vel) in &cm.velocity_limits {
        w.blank();
        let cond = vel
            .condition
            .as_deref()
            .map(|c| format!(" [{c}]"))
            .unwrap_or_default();
        let vln = w.writeln(&format!(
            "velocity_limit \"{vname}\": {} [{}] <= {}{cond}",
            vel.direction, vel.layer, vel.amount
        ));
        anchors.insert(format!("velocity:{cname}::{vname}"), format!("{rel_path}:{vln}"));
    }

    w.finish()
}

fn build_public_event_files(atlas: &DomainAtlas) -> BTreeMap<String, String> {
    // Group by public event enum prefix (e.g. `CoreAltCreditEvent`, `CorePaymentsEvent`)
    #[derive(Default)]
    struct EnumBucket {
        wildcards: BTreeSet<String>,
        emitters: BTreeMap<String, BTreeSet<String>>,
        consumers: BTreeMap<String, BTreeSet<String>>,
    }
    let mut buckets: BTreeMap<String, EnumBucket> = BTreeMap::new();

    for (cname, cm) in &atlas.crates {
        for (ename, ent) in &cm.entities {
            for pe in &ent.public_events {
                let (enum_name, variant) = split_event_name(&pe.target_event);
                let guard = pe
                    .guard
                    .as_deref()
                    .map(|g| format!(" [if {g}]"))
                    .unwrap_or_default();
                let line = format!(
                    "entity {cname}::{ename} on {}{guard} [{}]",
                    pe.source_event, pe.channel
                );
                buckets
                    .entry(enum_name)
                    .or_default()
                    .emitters
                    .entry(variant)
                    .or_default()
                    .insert(line);
            }
        }
        for (efname, eff) in &cm.effects {
            for tr in &eff.triggered_by {
                let sub = tr
                    .subscriber
                    .as_deref()
                    .map(|s| format!(", sub: \"{s}\""))
                    .unwrap_or_default();
                let consumer_line = format!(
                    "{} {cname}::{efname} (via {}{sub})",
                    eff.host.as_str(),
                    tr.trigger_struct
                );
                for ev in &tr.events {
                    let (enum_name, variant) = split_event_name(ev);
                    let b = buckets.entry(enum_name).or_default();
                    if variant == "*" {
                        b.wildcards.insert(consumer_line.clone());
                    } else {
                        b.consumers
                            .entry(variant)
                            .or_default()
                            .insert(consumer_line.clone());
                    }
                }
            }
        }
        for (epname, ep) in &cm.entrypoints {
            for ev in &ep.events {
                let (enum_name, variant) = split_event_name(ev);
                let consumer_line = format!("{} {cname}::{epname}", ep.kind.as_str());
                let b = buckets.entry(enum_name).or_default();
                if variant == "*" {
                    b.wildcards.insert(consumer_line);
                } else {
                    b.consumers
                        .entry(variant)
                        .or_default()
                        .insert(consumer_line);
                }
            }
        }
    }

    let mut out = BTreeMap::new();
    for (enum_name, b) in buckets {
        let mut w = SpecWriter::new();
        w.writeln(&format!("public_events {enum_name}"));
        if !b.wildcards.is_empty() {
            w.blank();
            w.writeln("wildcard_consumers:");
            for c in &b.wildcards {
                w.writeln(&format!("  - {c}"));
            }
        }
        let all_variants: BTreeSet<&String> = b
            .emitters
            .keys()
            .chain(b.consumers.keys())
            .collect();
        for var in all_variants {
            w.blank();
            w.writeln(&format!("event {var}:"));
            if let Some(ems) = b.emitters.get(var) {
                w.writeln("  emitted_by:");
                for e in ems {
                    w.writeln(&format!("    - {e}"));
                }
            }
            if let Some(cons) = b.consumers.get(var) {
                w.writeln("  consumed_by:");
                for c in cons {
                    w.writeln(&format!("    - {c}"));
                }
            }
        }
        out.insert(enum_name, w.finish());
    }
    out
}

fn split_event_name(raw: &str) -> (String, String) {
    if let Some((a, b)) = raw.rsplit_once("::") {
        (a.trim().to_string(), b.trim().to_string())
    } else {
        ("MiscEvents".to_string(), raw.trim().to_string())
    }
}

fn render_job_spec_file(
    cname: &str,
    eff: &EffectModel,
    rel_path: &str,
    anchors: &mut BTreeMap<String, String>,
) -> String {
    let mut w = SpecWriter::new();
    let mut tags = vec![eff.io.as_str().to_string()];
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
    let ln = w.writeln(&format!(
        "{} {}{name_lit} [{}] [crate: {cname}]",
        eff.host.as_str(),
        eff.name,
        tags.join(", ")
    ));
    anchors.insert(format!("effect:{cname}::{}", eff.name), format!("{rel_path}:{ln}"));

    if let Some(meta) = &eff.host_meta {
        let mut parts = Vec::new();
        if let Some(q) = &meta.queue {
            parts.push(format!("queue = {q}"));
        }
        if let Some(k) = &meta.key {
            parts.push(format!("key = {k}"));
        }
        if let Some(d) = &meta.dedup_key {
            parts.push(format!("dedup_key = {d}"));
        }
        if let Some(mc) = &meta.max_concurrent {
            parts.push(format!("max_concurrent = {mc}"));
        }
        if let Some(sw) = &meta.sweep_struct {
            parts.push(format!("sweep = {sw}"));
        }
        if let Some(it) = &meta.sweep_item {
            parts.push(format!("item = {it}"));
        }
        if let Some(sh) = &meta.sweep_shard {
            parts.push(format!("shard = {sh}"));
        }
        if !parts.is_empty() {
            w.writeln(&format!("host: {}", parts.join(", ")));
        }
    }
    if eff.args.is_some() || eff.done.is_some() {
        w.writeln(&format!(
            "sig: {} -> {}",
            eff.args.as_deref().unwrap_or("()"),
            eff.done.as_deref().unwrap_or("()")
        ));
    }
    if let Some(rej) = &eff.rejection {
        w.writeln(&format!("rejects: {rej}"));
    }
    if !eff.scope_bounds.is_empty() {
        w.writeln(&format!("scope: {}", eff.scope_bounds.join(" + ")));
    }
    if !eff.consts.is_empty() {
        let cs: Vec<String> = eff.consts.iter().map(|(k, v)| format!("{k} = {v}")).collect();
        w.writeln(&format!("consts: {}", cs.join(", ")));
    }

    // Hook 1: Triggers (`from_event` / `wake_keys_for_event` Flow IR!)
    for tr in &eff.triggered_by {
        w.blank();
        let sub = tr
            .subscriber
            .as_deref()
            .map(|s| format!(" (subscriber: \"{s}\")"))
            .unwrap_or_default();
        let tln = w.writeln(&format!("trigger {}{sub}:", tr.trigger_struct));
        anchors.insert(
            format!("trigger:{cname}::{}::{}", eff.name, tr.trigger_struct),
            format!("{rel_path}:{tln}"),
        );
        if !tr.events.is_empty() {
            w.writeln(&format!("  on: {}", tr.events.join(", ")));
        }
        if !tr.flow.is_empty() {
            render_flow_block(&mut w, &tr.flow, 2);
        }
    }

    // Hook 2: Custom `impl EffectSpawner` (`on_spawn` Flow IR!)
    if !eff.on_spawn.is_empty() {
        w.blank();
        let sp = eff.spawner_struct.as_deref().unwrap_or("Spawner");
        let sln = w.writeln(&format!("on_spawn via {sp}:"));
        anchors.insert(
            format!("spawner:{cname}::{}::{sp}", eff.name),
            format!("{rel_path}:{sln}"),
        );
        render_flow_block(&mut w, &eff.on_spawn, 2);
    }

    // Hook 3: Stages & `run` Flow IR
    if !eff.stages.is_empty() {
        w.blank();
        w.writeln("stages:");
        for stage in &eff.stages {
            let authz = if stage.authz.is_empty() {
                String::new()
            } else {
                let items: Vec<String> = stage.authz.iter().map(fmt_authz).collect();
                format!(" authz: {}", items.join(", "))
            };
            w.writeln(&format!("  stage [{}]{authz}", stage.kind.as_str()));
            for st in &stage.steps {
                let tgt = match &st.target_crate {
                    Some(c) => format!("{c}::{}", st.target),
                    None => st.target.clone(),
                };
                w.writeln(&format!("    -> [{}] {tgt}::{}", st.kind.as_str(), st.method));
            }
        }
    }
    if !eff.run_flow.is_empty() {
        w.blank();
        w.writeln("run:");
        render_flow_block(&mut w, &eff.run_flow, 2);
    }

    w.finish()
}

fn render_sync_effect_spec_file(
    cname: &str,
    eff: &EffectModel,
    rel_path: &str,
    anchors: &mut BTreeMap<String, String>,
) -> String {
    render_job_spec_file(cname, eff, rel_path, anchors)
}

fn render_service_spec_file(
    cname: &str,
    svc: &ServiceModel,
    rel_path: &str,
    anchors: &mut BTreeMap<String, String>,
) -> String {
    let mut w = SpecWriter::new();
    let sln = w.writeln(&format!(
        "service {} [{}] [crate: {cname}]",
        svc.name,
        svc.kind.as_str()
    ));
    anchors.insert(format!("service:{cname}::{}", svc.name), format!("{rel_path}:{sln}"));

    if !svc.dependencies.is_empty() {
        let deps: Vec<String> = svc
            .dependencies
            .iter()
            .map(|d| format!("{}: {} [{}]", d.field, d.ty, d.kind.as_str()))
            .collect();
        w.writeln(&format!("deps: {}", deps.join(", ")));
    }

    for (mname, m) in &svc.operations {
        w.blank();
        render_service_method_spec(&mut w, cname, &svc.name, "svc_op", "op", mname, m, rel_path, anchors);
    }
    for (mname, m) in &svc.queries {
        w.blank();
        render_service_method_spec(&mut w, cname, &svc.name, "svc_query", "query", mname, m, rel_path, anchors);
    }

    w.finish()
}

#[allow(clippy::too_many_arguments)]
fn render_service_method_spec(
    w: &mut SpecWriter,
    cname: &str,
    sname: &str,
    prefix: &str,
    label: &str,
    mname: &str,
    m: &ServiceMethodModel,
    rel_path: &str,
    anchors: &mut BTreeMap<String, String>,
) {
    let params = fmt_params(&m.params);
    let ret = clean_ret(&m.return_type);
    let ln = w.writeln(&format!(
        "{label} {mname}({params}) -> {ret} [{}]:",
        m.ctx_kind.as_str()
    ));
    anchors.insert(
        format!("{prefix}:{cname}::{sname}::{mname}"),
        format!("{rel_path}:{ln}"),
    );
    if !m.scope_bounds.is_empty() {
        w.writeln(&format!("  scope: {}", m.scope_bounds.join(" + ")));
    }
    if !m.grants.is_empty() {
        w.writeln(&format!("  grant: {}", m.grants.join(", ")));
    }
    if let Some(rej) = &m.rejection {
        w.writeln(&format!("  rejects: {rej}"));
    }
    if !m.flow.is_empty() {
        render_flow_block(w, &m.flow, 2);
    } else {
        for st in &m.steps {
            let tgt = match &st.target_crate {
                Some(c) => format!("{c}::{}", st.target),
                None => st.target.clone(),
            };
            w.writeln(&format!("  -> [{}] {tgt}::{}", st.kind.as_str(), st.method));
        }
    }
}

fn render_plans_spec_file(
    atlas: &DomainAtlas,
    rel_path: &str,
    anchors: &mut BTreeMap<String, String>,
) -> String {
    let mut w = SpecWriter::new();
    w.writeln("# process plans");
    for (pname, plan) in &atlas.plans {
        w.blank();
        let orch = match (&plan.orchestrator_crate, &plan.orchestrator_effect) {
            (Some(c), Some(e)) => format!(", orchestrator: {c}::{e}"),
            (None, Some(e)) => format!(", orchestrator: {e}"),
            _ => String::new(),
        };
        let pln = w.writeln(&format!("plan {pname} [crate: {}{orch}]:", plan.crate_name));
        anchors.insert(format!("plan::{pname}"), format!("{rel_path}:{pln}"));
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
            w.writeln(&format!("  phase {} [{mode}]{eff}{after}", ph.name));
        }
    }
    w.finish()
}

fn render_graphql_domain_file(
    server: &str,
    domain: &str,
    eps: &[(&String, &EntrypointModel)],
    rel_path: &str,
    anchors: &mut BTreeMap<String, String>,
) -> String {
    let mut w = SpecWriter::new();
    w.writeln(&format!("# ingress [{server} -> {domain}]"));
    for (epname, ep) in eps {
        w.blank();
        let params = fmt_params(&ep.params);
        let ln = w.writeln(&format!(
            "{} {epname}({params}) -> {}:",
            ep.kind.as_str(),
            ep.return_type
        ));
        anchors.insert(format!("entrypoint:{server}::{epname}"), format!("{rel_path}:{ln}"));
        if !ep.events.is_empty() {
            w.writeln(&format!("  on: {}", ep.events.join(", ")));
        }
        for st in &ep.steps {
            let tgt = match &st.target_crate {
                Some(c) => format!("{c}::{}", st.target),
                None => st.target.clone(),
            };
            w.writeln(&format!("  -> [{}] {tgt}::{}", st.kind.as_str(), st.method));
        }
    }
    w.finish()
}

fn render_graphql_schema_file(
    server: &str,
    cm: &archetype_ir::CrateModel,
    rel_path: &str,
    anchors: &mut BTreeMap<String, String>,
) -> String {
    let mut w = SpecWriter::new();
    w.writeln(&format!("# graphql schema [{server}]"));
    for (name, item) in &cm.gql_schema {
        w.blank();
        let ln = match item.kind {
            GqlSchemaKind::Scalar => {
                let dom = item
                    .domain_type
                    .as_deref()
                    .map(|d| format!(" = {d}"))
                    .unwrap_or_default();
                w.writeln(&format!("scalar {name}{dom}"))
            }
            GqlSchemaKind::Enum => {
                w.writeln(&format!("enum {name}: {}", item.variants.join(" | ")))
            }
            GqlSchemaKind::Type | GqlSchemaKind::Input => {
                let ln = w.writeln(&format!("{} {name}:", item.kind.as_str()));
                for f in &item.fields {
                    w.writeln(&format!("  {}: {}", f.name, f.ty));
                }
                ln
            }
        };
        anchors.insert(format!("gql_schema:{server}::{name}"), format!("{rel_path}:{ln}"));
    }
    w.finish()
}

fn render_flow_block(w: &mut SpecWriter, stmts: &[FlowStmt], indent: usize) {
    let pad = " ".repeat(indent);
    for st in stmts {
        match st {
            FlowStmt::IdempotentOn { rule } => w.writeln(&format!("{pad}idempotent_on: {rule}")),
            FlowStmt::Computes { binding, expr } => {
                w.writeln(&format!("{pad}computes {binding} = {expr}"))
            }
            FlowStmt::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let ln = w.writeln(&format!("{pad}if {cond}:"));
                if !then_branch.is_empty() {
                    render_flow_block(w, then_branch, indent + 2);
                }
                if !else_branch.is_empty() {
                    w.writeln(&format!("{pad}else:"));
                    render_flow_block(w, else_branch, indent + 2);
                }
                ln
            }
            FlowStmt::Match { expr, arms } => {
                let ln = w.writeln(&format!("{pad}match {expr}:"));
                for arm in arms {
                    let g = arm
                        .guard
                        .as_deref()
                        .map(|x| format!(" if {x}"))
                        .unwrap_or_default();
                    if arm.body.len() == 1 {
                        let inline = format_single_stmt(&arm.body[0]);
                        if let Some(one) = inline {
                            w.writeln(&format!("{pad}  {}{g} => {one}", arm.pat));
                            continue;
                        }
                    }
                    w.writeln(&format!("{pad}  {}{g} =>", arm.pat));
                    render_flow_block(w, &arm.body, indent + 4);
                }
                ln
            }
            FlowStmt::For { pat, iter, body } => {
                let ln = w.writeln(&format!("{pad}for {pat} in {iter}:"));
                render_flow_block(w, body, indent + 2);
                ln
            }
            FlowStmt::Loop { cond, body } => {
                let ln = match cond {
                    Some(c) => w.writeln(&format!("{pad}while {c}:")),
                    None => w.writeln(&format!("{pad}loop:")),
                };
                render_flow_block(w, body, indent + 2);
                ln
            }
            FlowStmt::Reject { err, when } => match when {
                Some(c) => w.writeln(&format!("{pad}reject {err} when {c}")),
                None => w.writeln(&format!("{pad}reject {err}")),
            },
            FlowStmt::Fault { err, when } => match when {
                Some(c) => w.writeln(&format!("{pad}fault {err} when {c}")),
                None => w.writeln(&format!("{pad}fault {err}")),
            },
            FlowStmt::Emit { event } => w.writeln(&format!("{pad}emit {event}")),
            FlowStmt::Call { expr } => w.writeln(&format!("{pad}call {expr}")),
            FlowStmt::Pause { expr } => w.writeln(&format!("{pad}pause {expr}")),
            FlowStmt::Return { expr } => w.writeln(&format!("{pad}return {expr}")),
        };
    }
}

fn format_single_stmt(st: &FlowStmt) -> Option<String> {
    match st {
        FlowStmt::Return { expr } => Some(format!("return {expr}")),
        FlowStmt::Reject { err, when: None } => Some(format!("reject {err}")),
        FlowStmt::Fault { err, when: None } => Some(format!("fault {err}")),
        FlowStmt::Emit { event } => Some(format!("emit {event}")),
        FlowStmt::Call { expr } => Some(format!("call {expr}")),
        FlowStmt::Pause { expr } => Some(format!("pause {expr}")),
        _ => None,
    }
}

fn fmt_params(params: &[archetype_ir::ParamModel]) -> String {
    params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty))
        .collect::<Vec<_>>()
        .join(", ")
}

fn clean_ret(raw: &str) -> String {
    // Strip outer `Result<Idempotent<T>, ...>` / `Result<T, ...>` boilerplate for readability
    if let Some(rest) = raw
        .strip_prefix("Result<")
        .or_else(|| raw.split("::Result<").nth(1))
    {
        let mut depth = 0usize;
        for (idx, ch) in rest.char_indices() {
            match ch {
                '<' | '(' | '[' => depth += 1,
                '>' | ')' | ']' => {
                    if depth == 0 {
                        let ok = rest[..idx].trim();
                        return unwrap_idempotent(ok);
                    }
                    depth -= 1;
                }
                ',' if depth == 0 => {
                    let ok = rest[..idx].trim();
                    return unwrap_idempotent(ok);
                }
                _ => {}
            }
        }
    }
    raw.to_string()
}

fn unwrap_idempotent(s: &str) -> String {
    if let Some(inner) = s.strip_prefix("Idempotent<").and_then(|x| x.strip_suffix('>')) {
        inner.trim().to_string()
    } else {
        s.to_string()
    }
}

fn render_crates_spec_file(atlas: &DomainAtlas) -> String {
    let mut w = SpecWriter::new();
    w.writeln(&format!(
        "# workspace crate dependency graph — {} ({} crates)",
        atlas.repo_name,
        atlas.crate_graph.len()
    ));

    let layer_order = [
        archetype_ir::Layer::Ingress,
        archetype_ir::Layer::App,
        archetype_ir::Layer::Domain,
        archetype_ir::Layer::Adapter,
        archetype_ir::Layer::Lib,
        archetype_ir::Layer::Unknown,
    ];

    for layer in layer_order {
        let members: Vec<&archetype_ir::CrateGraphNode> = atlas
            .crate_graph
            .values()
            .filter(|c| c.layer == layer)
            .collect();
        if members.is_empty() {
            continue;
        }
        w.blank();
        w.writeln(&format!("layer {} ({}):", layer.as_str(), members.len()));
        for c in members {
            let path = if c.path.is_empty() { "." } else { c.path.as_str() };
            w.writeln(&format!("  crate {} ({path}):", c.name));
            if !c.workspace_deps.is_empty() {
                w.writeln(&format!("    deps: {}", c.workspace_deps.join(", ")));
            }
            if !c.external_deps.is_empty() {
                let ext: Vec<String> = c
                    .external_deps
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect();
                w.writeln(&format!("    framework: {}", ext.join(", ")));
            }
        }
    }

    w.finish()
}

fn fmt_authz(a: &archetype_ir::EffectAuthz) -> String {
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
