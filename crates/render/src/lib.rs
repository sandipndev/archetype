use archetype_ir::{
    DiffItem, DiffSourceMap, DomainAtlas, DomainDiff, EntityMethodModel, SourceMap,
};
use serde::Serialize;

mod spec_blocks;
use spec_blocks::{SpecDiffBlock, build_atlas_spec_blocks, build_diff_spec_blocks};

const UI_TEMPLATE_HTML: &str = include_str!("../../../ui/dist/index.html");
const PAYLOAD_SCRIPT_TAG: &str =
    r#"<script id="archetype-data" type="application/json">__ARCHETYPE_PAYLOAD__</script>"#;

#[derive(Debug, Clone, Default)]
pub struct HtmlContext {
    pub repo_root: Option<String>,
    pub github_url: Option<String>,
    pub head_sha: Option<String>,
}

#[derive(Serialize)]
struct UiPayload<'a> {
    mode: &'static str,
    repo_name: &'a str,
    base_ref: Option<&'a str>,
    head_ref: &'a str,
    repo_root: Option<&'a str>,
    github_url: Option<&'a str>,
    head_sha: Option<&'a str>,
    raw_text: String,
    blocks: Vec<SpecDiffBlock>,
}

pub fn render_atlas_html(
    atlas: &DomainAtlas,
    sourcemap: &SourceMap,
    ctx: &HtmlContext,
) -> Result<String, serde_json::Error> {
    let mut sm_copy = sourcemap.clone();
    let raw_text = render_atlas(atlas, &mut sm_copy);
    let blocks = build_atlas_spec_blocks(atlas, &sm_copy);
    let payload = UiPayload {
        mode: "atlas",
        repo_name: &atlas.repo_name,
        base_ref: None,
        head_ref: &atlas.git_ref,
        repo_root: ctx.repo_root.as_deref(),
        github_url: ctx.github_url.as_deref(),
        head_sha: ctx.head_sha.as_deref(),
        raw_text,
        blocks,
    };
    inject_payload_into_html(&payload)
}

pub fn render_diff_html(
    base_atlas: &DomainAtlas,
    head_atlas: &DomainAtlas,
    diff: &DomainDiff,
    _head_sourcemap: &SourceMap,
    diff_sourcemap: &DiffSourceMap,
    ctx: &HtmlContext,
) -> Result<String, serde_json::Error> {
    let mut dmap_copy = diff_sourcemap.clone();
    let raw_text = render_diff(diff, &mut dmap_copy);
    let blocks = build_diff_spec_blocks(base_atlas, head_atlas, diff, &dmap_copy);
    let payload = UiPayload {
        mode: "diff",
        repo_name: &diff.repo_name,
        base_ref: Some(&diff.base_ref),
        head_ref: &diff.head_ref,
        repo_root: ctx.repo_root.as_deref(),
        github_url: ctx.github_url.as_deref(),
        head_sha: ctx.head_sha.as_deref(),
        raw_text,
        blocks,
    };
    inject_payload_into_html(&payload)
}

fn inject_payload_into_html(payload: &UiPayload<'_>) -> Result<String, serde_json::Error> {
    let json = serde_json::to_string(payload)?;
    let safe_json = json
        .replace("</", "<\\/")
        .replace("<!--", "<\\!--")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    let replacement =
        format!(r#"<script id="archetype-data" type="application/json">{safe_json}</script>"#);
    Ok(UI_TEMPLATE_HTML.replacen(PAYLOAD_SCRIPT_TAG, &replacement, 1))
}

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

pub fn render_atlas(atlas: &DomainAtlas, sourcemap: &mut SourceMap) -> String {
    let mut w = Writer::new();

    w.writeln(&format!(
        "# archetype atlas — repo: {} @ {}",
        atlas.repo_name, atlas.git_ref
    ));
    w.writeln(&format!(
        "# hooks: {}",
        atlas
            .active_hooks
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    ));
    w.writeln(&format!(
        "# summary: crates={} entities={} events={} repos={} effects={} triggers={} sweeps={} ledger_templates={} rejections={} routes={}",
        atlas.crates.len(),
        atlas.crates.values().map(|c| c.entities.len()).sum::<usize>(),
        atlas.crates.values().map(|c| c.events.len()).sum::<usize>(),
        atlas.crates.values().map(|c| c.repos.len()).sum::<usize>(),
        atlas.crates.values().map(|c| c.effects.len()).sum::<usize>(),
        atlas.crates.values().map(|c| c.triggers.len()).sum::<usize>(),
        atlas.crates.values().map(|c| c.sweeps.len()).sum::<usize>(),
        atlas.crates.values().map(|c| c.ledger_templates.len()).sum::<usize>(),
        atlas.crates.values().map(|c| c.rejections.len()).sum::<usize>(),
        atlas.routes.len(),
    ));
    w.blank();

    for (crate_name, cm) in &atlas.crates {
        w.writeln(&format!(
            "crate {} [layer: {}, path: {}]",
            crate_name,
            cm.layer.as_str(),
            cm.path
        ));
        if !cm.outbox_markers.is_empty() {
            w.writeln(&format!(
                "  outbox_markers: {}",
                cm.outbox_markers
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }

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

            if !ent.fields.is_empty() {
                let fs: Vec<String> = ent
                    .fields
                    .iter()
                    .map(|f| {
                        let d = if f.is_default { "=default" } else { "" };
                        format!("{} {}:{}{}", f.vis.as_str(), f.name, f.ty, d)
                    })
                    .collect();
                w.writeln(&format!("    state: {}", fs.join(", ")));
            }
            for n in &ent.nested {
                let sd = if n.soft_delete { " [soft_delete]" } else { "" };
                w.writeln(&format!("    nested {}: {}{}", n.field, n.child_type, sd));
            }
            if let Some(cr) = &ent.created_by {
                let sf = if cr.start_fn_fields.is_empty() {
                    String::new()
                } else {
                    format!(" [start_fn: {}]", cr.start_fn_fields.join(", "))
                };
                w.writeln(&format!(
                    "    create {} -> [{}]{}",
                    cr.builder_struct,
                    cr.initial_events.join(", "),
                    sf
                ));
            }
            if !ent.hydration.is_empty() {
                w.writeln("    hydrate:");
                for (ev, fields) in &ent.hydration {
                    w.writeln(&format!(
                        "      {} -> {}",
                        ev,
                        fields.iter().cloned().collect::<Vec<_>>().join(", ")
                    ));
                }
            }
            for (mname, m) in &ent.commands {
                render_entity_method(&mut w, sourcemap, crate_name, ename, "cmd", mname, m);
            }
            for (mname, m) in &ent.factories {
                render_entity_method(&mut w, sourcemap, crate_name, ename, "factory", mname, m);
            }
            for (mname, m) in &ent.guards {
                render_entity_method(&mut w, sourcemap, crate_name, ename, "guard", mname, m);
            }
            if !ent.queries.is_empty() {
                let qs: Vec<String> = ent
                    .queries
                    .values()
                    .map(|q| format!("{} {}() -> {}", q.vis.as_str(), q.name, q.return_type))
                    .collect();
                w.writeln(&format!("    queries: {}", qs.join(" | ")));
            }
        }

        for (evname, ev) in &cm.events {
            let id = format!("event_enum:{crate_name}::{evname}");
            let id_part = ev
                .id_type
                .as_deref()
                .map(|i| format!(" (id: {i})"))
                .unwrap_or_default();
            let ln = w.writeln(&format!(
                "  events {} {}{}:",
                ev.vis.as_str(),
                evname,
                id_part
            ));
            sourcemap.set_output_line(&id, ln);
            for v in &ev.variants {
                if v.fields.is_empty() {
                    w.writeln(&format!("    {}", v.name));
                } else {
                    let fs: Vec<String> = v
                        .fields
                        .iter()
                        .map(|f| format!("{}: {}", f.name, f.ty))
                        .collect();
                    w.writeln(&format!("    {} {{ {} }}", v.name, fs.join(", ")));
                }
            }
        }

        for (rname, repo) in &cm.repos {
            let id = format!("repo:{crate_name}::{rname}");
            let mut flags = Vec::new();
            if let Some(p) = &repo.tbl_prefix {
                flags.push(format!("tbl_prefix={p}"));
            }
            if repo.in_op_only {
                flags.push("in_op_only".to_string());
            }
            if repo.forgettable {
                flags.push("forgettable".to_string());
            }
            if let Some(h) = &repo.post_persist_hook {
                flags.push(format!("post_persist={h}"));
            }
            let ln = w.writeln(&format!(
                "  repo {} {} -> {} [{}]",
                repo.vis.as_str(),
                rname,
                repo.entity,
                flags.join(", ")
            ));
            sourcemap.set_output_line(&id, ln);
            for c in &repo.columns {
                let mut cf = Vec::new();
                if let Some(sc) = &c.scope {
                    cf.push(format!("scope:{sc}"));
                }
                if c.find_by {
                    cf.push("find_by".to_string());
                }
                if c.immutable {
                    cf.push("immutable".to_string());
                }
                let ty = c.ty.as_deref().unwrap_or("?");
                let fstr = if cf.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", cf.join(", "))
                };
                w.writeln(&format!("    col {}: {}{}", c.name, ty, fstr));
            }
        }

        for (pname, p) in &cm.publishers {
            let id = format!("publisher:{crate_name}::{pname}");
            let target = p.target_event_enum.as_deref().unwrap_or("?");
            let ln = w.writeln(&format!(
                "  publisher {} -> {} [{}]",
                pname, target, p.channel
            ));
            sourcemap.set_output_line(&id, ln);
            for m in &p.mappings {
                let g = m
                    .guard
                    .as_deref()
                    .map(|g| format!(" [{g}]"))
                    .unwrap_or_default();
                w.writeln(&format!(
                    "    {}{} => {}",
                    m.source_event, g, m.target_event
                ));
            }
        }

        for (sname, eff) in &cm.effects {
            let id = format!("effect:{crate_name}::{sname}");
            let hosts = if eff.hosts.is_empty() {
                "unregistered".to_string()
            } else {
                eff.hosts.iter().cloned().collect::<Vec<_>>().join("+")
            };
            let ln = w.writeln(&format!(
                "  effect {} \"{}\" ({}) [host: {}, caps: {}, {}, {}]",
                eff.vis.as_str(),
                eff.name,
                sname,
                hosts,
                eff.io_cap,
                eff.pause_cap,
                eff.authority_cap
            ));
            sourcemap.set_output_line(&id, ln);
            w.writeln(&format!(
                "    sig: ({}) -> Result<{}, {}>",
                eff.args_type, eff.done_type, eff.error_type
            ));
            if !eff.phases.is_empty() {
                w.writeln(&format!("    phases: {}", eff.phases.join(" -> ")));
            }
            if let Some(q) = &eff.queue_expr {
                w.writeln(&format!("    queue: {q}"));
            }
            if let Some(d) = &eff.dedup_key_expr {
                w.writeln(&format!("    dedup: {d}"));
            }
            for a in &eff.authz_mints {
                w.writeln(&format!("    authz: {}", format_authz(a)));
            }
            if !eff.called_services.is_empty() {
                w.writeln(&format!(
                    "    calls: {}",
                    eff.called_services
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            if !eff.inline_calls.is_empty() {
                w.writeln(&format!(
                    "    inline: {}",
                    eff.inline_calls
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            if !eff.spawned_effects.is_empty() {
                w.writeln(&format!(
                    "    spawns: {}",
                    eff.spawned_effects
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            if eff.uses_io_permit {
                w.writeln("    outbound_io: IoPermit");
            }
        }

        for (tname, tr) in &cm.triggers {
            let id = format!("trigger:{crate_name}::{tname}");
            let target = tr.target_effect.as_deref().unwrap_or("unresolved");
            let ln = w.writeln(&format!(
                "  trigger \"{}\" ({}) [{}] -> effect \"{}\"",
                tr.subscriber, tname, tr.channel, target
            ));
            sourcemap.set_output_line(&id, ln);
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
                w.writeln(&format!("    on {}{}", ev, f));
            }
            if let Some(ck) = &tr.collapse_key {
                w.writeln(&format!("    collapse_key: {ck}"));
            }
        }

        for (swname, sw) in &cm.sweeps {
            let id = format!("sweep:{crate_name}::{swname}");
            let ln = w.writeln(&format!(
                "  sweep \"{}\" ({}) args={} item={} shard={}",
                sw.name, swname, sw.args_type, sw.item_type, sw.shard_type
            ));
            sourcemap.set_output_line(&id, ln);
        }

        if !cm.ledger_purposes.is_empty() {
            w.writeln("  ledger_purposes:");
            for (pname, p) in &cm.ledger_purposes {
                let id = format!("ledger_purpose:{crate_name}::{pname}");
                let ent = if p.entity_account { ", entity" } else { "" };
                let ln = w.writeln(&format!(
                    "    {} {}: {}, {}{}",
                    p.vis.as_str(),
                    pname,
                    p.normal_balance,
                    p.balance_sheet_side,
                    ent
                ));
                sourcemap.set_output_line(&id, ln);
            }
        }

        for (code, lt) in &cm.ledger_templates {
            let id = format!("ledger_template:{crate_name}::{code}");
            let et = lt
                .entity_type
                .as_deref()
                .map(|e| format!(", entity_type={e}"))
                .unwrap_or_default();
            let ln = w.writeln(&format!("  ledger_template {code} [{}{}]", lt.kind, et));
            sourcemap.set_output_line(&id, ln);
            for leg in &lt.legs {
                let amt = leg
                    .amount
                    .as_deref()
                    .map(|a| format!(" amt={a}"))
                    .unwrap_or_default();
                w.writeln(&format!(
                    "    {} {} [{}]{}",
                    leg.direction, leg.account, leg.layer, amt
                ));
            }
        }

        for (pname, pol) in &cm.policies {
            let id = format!("policy:{crate_name}::{pname}");
            let ln = w.writeln(&format!(
                "  decision_policy \"{}\" (cases={})",
                pname, pol.opens_case
            ));
            sourcemap.set_output_line(&id, ln);
            if !pol.variables.is_empty() {
                w.writeln(&format!("    vars: {}", pol.variables.join(", ")));
            }
            if !pol.signals.is_empty() {
                w.writeln(&format!("    signals: {}", pol.signals.join(", ")));
            }
            if !pol.precedence.is_empty() {
                w.writeln(&format!("    precedence: {}", pol.precedence.join(" > ")));
            }
            if !pol.reason_rules.is_empty() {
                w.writeln(&format!("    reasons: {}", pol.reason_rules.join(", ")));
            }
        }

        if !cm.rejections.is_empty() {
            w.writeln("  rejections:");
            for (rname, r) in &cm.rejections {
                let id = format!("rejection:{crate_name}::{rname}");
                let mut parts = Vec::new();
                if !r.codes.is_empty() {
                    let cs: Vec<&str> = r.codes.iter().map(|c| c.code.as_str()).collect();
                    parts.push(format!("codes=[{}]", cs.join(", ")));
                }
                if !r.composes.is_empty() {
                    parts.push(format!(
                        "composes=[{}]",
                        r.composes.iter().cloned().collect::<Vec<_>>().join(", ")
                    ));
                }
                if !r.delegates.is_empty() {
                    parts.push(format!(
                        "delegates=[{}]",
                        r.delegates.iter().cloned().collect::<Vec<_>>().join(", ")
                    ));
                }
                if !r.lifts.is_empty() {
                    let ls: Vec<String> = r
                        .lifts
                        .iter()
                        .map(|l| {
                            if l.unhandled_fatal {
                                format!("{}(unhandled=fatal)", l.source)
                            } else {
                                l.source.clone()
                            }
                        })
                        .collect();
                    parts.push(format!("lifts=[{}]", ls.join(", ")));
                }
                let ln = w.writeln(&format!(
                    "    {} {} {}",
                    r.vis.as_str(),
                    rname,
                    parts.join(" ")
                ));
                sourcemap.set_output_line(&id, ln);
            }
        }

        for (sname, svc) in &cm.services {
            let id = format!("service:{crate_name}::{sname}");
            let ln = w.writeln(&format!("  service {} {}", svc.vis.as_str(), sname));
            sourcemap.set_output_line(&id, ln);
            for (mname, m) in &svc.methods {
                let mid = format!("service_fn:{crate_name}::{sname}::{mname}");
                let ctx = m.ctx_kind.as_deref().unwrap_or("-");
                let io = if m.uses_io_permit { " [IoPermit]" } else { "" };
                let mln = w.writeln(&format!(
                    "    fn {} {} [ctx: {}] -> {}{}",
                    m.vis.as_str(),
                    mname,
                    ctx,
                    m.return_type,
                    io
                ));
                sourcemap.set_output_line(&mid, mln);
                if !m.scopes.is_empty() {
                    w.writeln(&format!(
                        "      scopes: {}",
                        m.scopes.iter().cloned().collect::<Vec<_>>().join(", ")
                    ));
                }
                if !m.steps.is_empty() {
                    w.writeln(&format!("      steps: {}", m.steps.join(" -> ")));
                }
            }
        }

        for (sname, surf) in &cm.surfaces {
            w.writeln(&format!("  surface {} {}", surf.vis.as_str(), sname));
            for (mname, m) in &surf.methods {
                let sid = format!("surface:{crate_name}::{sname}::{mname}");
                let del = if m.delegates_to.is_empty() {
                    String::new()
                } else {
                    format!(" -> [{}]", m.delegates_to.join(", "))
                };
                let ln = w.writeln(&format!("    {} {}{}", m.vis.as_str(), mname, del));
                sourcemap.set_output_line(&sid, ln);
            }
        }

        if !cm.value_invariants.is_empty() {
            w.writeln("  value_invariants:");
            for (vname, vi) in &cm.value_invariants {
                let id = format!("value_invariant:{crate_name}::{vname}");
                let ln = w.writeln(&format!("    {} [{}]: {}", vname, vi.kind, vi.rule));
                sourcemap.set_output_line(&id, ln);
            }
        }

        if !cm.configs.is_empty() {
            w.writeln("  domain_configs:");
            for (ckey, cfg) in &cm.configs {
                let id = format!("config:{crate_name}::{ckey}");
                let ln = w.writeln(&format!(
                    "    \"{}\" [{}]: {}",
                    ckey, cfg.visibility, cfg.ty
                ));
                sourcemap.set_output_line(&id, ln);
            }
        }

        if !cm.escape_hatches.is_empty() {
            w.writeln("  escape_hatches:");
            for h in &cm.escape_hatches {
                w.writeln(&format!("    [{}] {} :: {}", h.kind, h.symbol, h.detail));
            }
        }

        w.blank();
    }

    if !atlas.routes.is_empty() {
        w.writeln("ingress_routes:");
        for r in &atlas.routes {
            let id = format!("route:{}::{}::{}", r.server_crate, r.op_kind, r.op_name);
            let rej = r
                .rejection_family
                .as_deref()
                .map(|f| format!(" rejects={f}"))
                .unwrap_or_default();
            let ln = w.writeln(&format!(
                "  [{}] {} {} -> [{}]{}",
                r.server_crate,
                r.op_kind,
                r.op_name,
                r.target_calls.join(", "),
                rej
            ));
            sourcemap.set_output_line(&id, ln);
        }
        w.blank();
    }

    if !atlas.causal_edges.is_empty() {
        w.writeln("causal_wiring:");
        for e in &atlas.causal_edges {
            let cond = e
                .condition
                .as_deref()
                .map(|c| format!(" [if {c}]"))
                .unwrap_or_default();
            w.writeln(&format!(
                "  {} --{}--> {}{}",
                e.from, e.relation, e.to, cond
            ));
        }
        w.blank();
    }

    if !atlas.plans.eod_phases.is_empty() || !atlas.plans.pii_erasure_phases.is_empty() {
        w.writeln("plans:");
        if !atlas.plans.eod_phases.is_empty() {
            w.writeln("  eod:");
            for p in &atlas.plans.eod_phases {
                let id = format!("plan:eod::{}", p.name);
                let after = if p.after.is_empty() {
                    "(root)".to_string()
                } else {
                    format!("after [{}]", p.after.join(", "))
                };
                let ln = w.writeln(&format!("    {} {}", p.name, after));
                sourcemap.set_output_line(&id, ln);
            }
        }
        if !atlas.plans.pii_erasure_phases.is_empty() {
            w.writeln("  pii_erasure:");
            for p in &atlas.plans.pii_erasure_phases {
                let id = format!("plan:pii::{}", p.name);
                let after = if p.after.is_empty() {
                    "(root)".to_string()
                } else {
                    format!("after [{}]", p.after.join(", "))
                };
                let ln = w.writeln(&format!("    {} {}", p.name, after));
                sourcemap.set_output_line(&id, ln);
            }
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

fn render_entity_method(
    w: &mut Writer,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    entity_name: &str,
    kind: &str,
    mname: &str,
    m: &EntityMethodModel,
) {
    let id = format!("{kind}:{crate_name}::{entity_name}::{mname}");
    let params: Vec<String> = m.params.iter().map(|p| p.name.clone()).collect();
    let ln = w.writeln(&format!(
        "    {} {} {}({}) -> {}",
        kind,
        m.vis.as_str(),
        mname,
        params.join(", "),
        m.return_type
    ));
    sourcemap.set_output_line(&id, ln);

    for c in &m.contracts {
        w.writeln(&format!("      creusot {}: {}", c.kind, c.expr));
    }
    for idem in &m.idempotent_if {
        w.writeln(&format!("      idempotent_if: {idem}"));
    }
    for g in &m.guards {
        w.writeln(&format!(
            "      reject {} when {}",
            g.rejection, g.condition
        ));
    }
    for ev in &m.emitted_events {
        match &ev.condition {
            Some(c) => w.writeln(&format!("      emit {} when {}", ev.variant, c)),
            None => w.writeln(&format!("      emit {}", ev.variant)),
        };
    }
    if !m.mutated_fields.is_empty() {
        w.writeln(&format!(
            "      mut: {}",
            m.mutated_fields
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
}

fn format_authz(a: &archetype_ir::AuthzCheck) -> String {
    let mut parts = vec![a.kind.clone()];
    if let Some(o) = &a.object {
        parts.push(format!("obj={o}"));
    }
    if let Some(act) = &a.action {
        parts.push(format!("act={act}"));
    }
    if let Some(actor) = &a.actor {
        parts.push(format!("actor={actor}"));
    }
    parts.join(" ")
}

pub fn render_diff(diff: &DomainDiff, dmap: &mut DiffSourceMap) -> String {
    let mut w = Writer::new();
    w.writeln(&format!(
        "# archetype diff — repo: {} ({} .. {})",
        diff.repo_name, diff.base_ref, diff.head_ref
    ));
    w.writeln(&format!(
        "# summary: use_cases={} reroutes={} crate_deps={} internal_logic={} | invariants={} ledger={} events_and_effects={} boundaries_and_authz={} escape_hatches={} plans={} blast_radius={}",
        diff.use_cases.len(),
        diff.reroutes.len(),
        diff.crate_deps.len(),
        diff.internal_changes.len(),
        diff.invariants.len(),
        diff.ledger.len(),
        diff.events_and_effects.len(),
        diff.boundaries_and_authz.len(),
        diff.escape_hatches.len(),
        diff.plans.len(),
        diff.blast_radius.len(),
    ));
    w.blank();

    if diff.is_empty() {
        w.writeln("no domain model changes detected.");
        return w.finish();
    }

    if !diff.crate_deps.is_empty() {
        w.writeln("crate_dependencies:");
        for d in &diff.crate_deps {
            w.writeln(&format!(
                "  {} {} -> {}",
                d.kind.prefix(),
                d.from_crate,
                d.to_crate
            ));
        }
        w.blank();
    }

    if !diff.reroutes.is_empty() {
        w.writeln("rerouted_call_paths:");
        for r in &diff.reroutes {
            let loc = fmt_diff_loc(dmap, &r.node_id);
            let ln = w.writeln(&format!("  ~ [{}] {}{loc}", r.crate_name, r.display));
            if let Some(entry) = dmap.entries.get_mut(&r.node_id) {
                entry.output_line = Some(ln);
            }
            for rem in &r.removed_edges {
                w.writeln(&format!("      - {rem}"));
            }
            for add in &r.added_edges {
                w.writeln(&format!("      + {add}"));
            }
        }
        w.blank();
    }

    if !diff.use_cases.is_empty() {
        w.writeln("affected_use_cases:");
        for uc in &diff.use_cases {
            let tags = if uc.summary_tags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", uc.summary_tags.join("; "))
            };
            let ln = w.writeln(&format!(
                "  [{}] [{}] {}{}",
                uc.impact.label(),
                uc.crate_name,
                uc.display,
                tags
            ));
            if let Some(entry) = dmap.entries.get_mut(&uc.entry_id) {
                entry.output_line = Some(ln);
            }
            if !uc.reached_via.is_empty() {
                w.writeln(&format!("      via: {}", uc.reached_via.join(", ")));
            }
            for path in &uc.witness_paths {
                w.writeln(&format!("      path: {}", path.join(" -> ")));
            }
            if !uc.touched_configs.is_empty() {
                w.writeln(&format!("      configs: {}", uc.touched_configs.join(", ")));
            }
        }
        w.blank();
    }

    if !diff.internal_changes.is_empty() {
        w.writeln("internal_logic_changes (verify in Rust):");
        for ic in &diff.internal_changes {
            let loc = fmt_diff_loc(dmap, &ic.node_id);
            let ln = w.writeln(&format!("  ~ [{}] {}{loc}", ic.crate_name, ic.display));
            if let Some(entry) = dmap.entries.get_mut(&ic.node_id) {
                entry.output_line = Some(ln);
            }
            if !ic.reached_by.is_empty() {
                w.writeln(&format!("      reached_by: {}", ic.reached_by.join(", ")));
            }
        }
        w.blank();
    }

    render_diff_bucket(&mut w, dmap, "invariants", &diff.invariants);
    render_diff_bucket(&mut w, dmap, "ledger", &diff.ledger);
    render_diff_bucket(&mut w, dmap, "events_and_effects", &diff.events_and_effects);
    render_diff_bucket(
        &mut w,
        dmap,
        "boundaries_and_authz",
        &diff.boundaries_and_authz,
    );
    render_diff_bucket(&mut w, dmap, "plans", &diff.plans);
    render_diff_bucket(&mut w, dmap, "escape_hatches", &diff.escape_hatches);

    if !diff.blast_radius.is_empty() {
        w.writeln("blast_radius:");
        for b in &diff.blast_radius {
            w.writeln(&format!(
                "  ! {} --{}--> {} ({})",
                b.touched_node, b.relation, b.impacted_node, b.note
            ));
        }
        w.blank();
    }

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
