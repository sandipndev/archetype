use std::collections::BTreeMap;

use archetype_ir::{
    DiffItem, DiffSourceMap, DomainAtlas, DomainDiff, EffectAuthz, EffectModel, EffectPause,
    EmittedEvent, EntityMethodModel, EntrypointModel, FieldChange, IdempotencyRule,
    LedgerTemplateModel, ServiceMethodModel, ServiceModel, SourceLoc, SourceMap, ValueMethodModel,
    ValueObjectModel, VelocityLimitModel,
};
use serde::Serialize;

pub mod domain_dir;
pub mod review_spec;
pub mod spec_blocks;
pub use domain_dir::{DomainDirStats, DomainProjection, render_domain_files, write_domain_dir};
pub use review_spec::{
    PrReviewBundle, RadarAlert, ResolvedStacks, ReviewContext, ReviewSourceMap, ReviewSummary,
    SpecFileDiff, build_review_bundle, format_review_spec, render_review_spec, write_review_dir,
};
use spec_blocks::SpecDiffBlock;

const UI_TEMPLATE_HTML: &str = include_str!("../../../ui/dist/index.html");
const PAYLOAD_SCRIPT_TAG: &str =
    r#"<script id="archetype-data" type="application/json">__ARCHETYPE_PAYLOAD__</script>"#;

#[derive(Debug, Clone, Default)]
pub struct HtmlContext {
    pub repo_root: Option<String>,
    pub github_url: Option<String>,
    pub base_sha: Option<String>,
    pub head_sha: Option<String>,
    /// Deterministic map of relative file path -> file contents (used to slice exact source snippets by SourceMap line ranges)
    pub head_files: BTreeMap<String, String>,
    /// Deterministic map of relative file path -> base file contents (for diff mode source diffs)
    pub base_files: BTreeMap<String, String>,
}

#[derive(Serialize)]
struct UiPayload<'a> {
    mode: &'static str,
    repo_name: &'a str,
    base_ref: Option<&'a str>,
    head_ref: &'a str,
    repo_root: Option<&'a str>,
    github_url: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base_sha: Option<&'a str>,
    head_sha: Option<&'a str>,
    raw_text: String,
    blocks: Vec<SpecDiffBlock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    atlas: Option<&'a DomainAtlas>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base_atlas: Option<DomainAtlas>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diff: Option<&'a DomainDiff>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sourcemap: Option<BTreeMap<String, SourceLoc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base_sourcemap: Option<BTreeMap<String, SourceLoc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sources: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base_sources: Option<BTreeMap<String, String>>,
}

fn slice_source(files: &BTreeMap<String, String>, loc: &SourceLoc) -> Option<String> {
    let content = files.get(&loc.file)?;
    let lines: Vec<&str> = content.lines().collect();
    if loc.start_line == 0 || loc.start_line > lines.len() {
        return None;
    }
    let start = loc.start_line - 1;
    let end = loc.end_line.min(lines.len()).max(loc.start_line);
    Some(lines[start..end].join("\n"))
}

fn should_embed_source_key(key: &str) -> bool {
    key.starts_with("cmd:")
        || key.starts_with("guard:")
        || key.starts_with("factory:")
        || key.starts_with("query:")
        || key.starts_with("create:")
        || key.starts_with("repo_fn:")
        || key.starts_with("ord:")
        || key.starts_with("vcreate:")
        || key.starts_with("vcmd:")
        || key.starts_with("vassert:")
        || key.starts_with("vfn:")
        || key.starts_with("vord:")
        || key.starts_with("entity:")
        || key.starts_with("value:")
        || key.starts_with("service:")
        || key.starts_with("svc_op:")
        || key.starts_with("svc_query:")
        || key.starts_with("effect:")
        || key.starts_with("entrypoint:")
        || key.starts_with("ledger_tpl:")
        || key.starts_with("velocity:")
        || key.starts_with("trigger:")
        || key.starts_with("plan::")
}

fn extract_source_snippets(
    sm: &BTreeMap<String, SourceLoc>,
    files: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if files.is_empty() {
        return out;
    }
    for (k, loc) in sm {
        if should_embed_source_key(k)
            && let Some(snippet) = slice_source(files, loc)
        {
            out.insert(k.clone(), snippet);
        }
    }
    out
}

fn sourcemap_locs(sm: &SourceMap) -> BTreeMap<String, SourceLoc> {
    sm.entries
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                SourceLoc {
                    file: v.file.clone(),
                    start_line: v.start_line,
                    end_line: v.end_line,
                },
            )
        })
        .collect()
}

/// Prune `target` to only entities, values, and migration items that differ
/// from `other` (used for both `base_atlas` and `head_atlas` in Diff HTML so
/// the PR diff page stays focused and compact).
fn prune_atlas_against(target: &DomainAtlas, other: &DomainAtlas) -> DomainAtlas {
    let mut out = DomainAtlas::new(target.repo_name.clone(), target.git_ref.clone());
    for (cname, t_crate) in &target.crates {
        let o_crate = other.crates.get(cname);
        let mut pruned_crate =
            archetype_ir::CrateModel::new(t_crate.name.clone(), t_crate.path.clone(), t_crate.layer);
        for (ename, t_ent) in &t_crate.entities {
            let o_ent = o_crate.and_then(|c| c.entities.get(ename));
            if o_ent != Some(t_ent) {
                pruned_crate.entities.insert(ename.clone(), t_ent.clone());
            }
        }
        for (vname, t_val) in &t_crate.values {
            let o_val = o_crate.and_then(|c| c.values.get(vname));
            if o_val != Some(t_val) {
                pruned_crate.values.insert(vname.clone(), t_val.clone());
            }
        }
        for (sname, t_svc) in &t_crate.services {
            let o_svc = o_crate.and_then(|c| c.services.get(sname));
            if o_svc != Some(t_svc) {
                pruned_crate.services.insert(sname.clone(), t_svc.clone());
            }
        }
        for (ename, t_eff) in &t_crate.effects {
            let o_eff = o_crate.and_then(|c| c.effects.get(ename));
            if o_eff != Some(t_eff) {
                pruned_crate.effects.insert(ename.clone(), t_eff.clone());
            }
        }
        for (epname, t_ep) in &t_crate.entrypoints {
            let o_ep = o_crate.and_then(|c| c.entrypoints.get(epname));
            if o_ep != Some(t_ep) {
                pruned_crate
                    .entrypoints
                    .insert(epname.clone(), t_ep.clone());
            }
        }
        for (tcode, t_tpl) in &t_crate.ledger_templates {
            let o_tpl = o_crate.and_then(|c| c.ledger_templates.get(tcode));
            if o_tpl != Some(t_tpl) {
                pruned_crate
                    .ledger_templates
                    .insert(tcode.clone(), t_tpl.clone());
            }
        }
        for (vname, t_vel) in &t_crate.velocity_limits {
            let o_vel = o_crate.and_then(|c| c.velocity_limits.get(vname));
            if o_vel != Some(t_vel) {
                pruned_crate
                    .velocity_limits
                    .insert(vname.clone(), t_vel.clone());
            }
        }
        if !pruned_crate.is_empty() {
            out.crates.insert(cname.clone(), pruned_crate);
        }
    }
    for (tname, t_tbl) in &target.migrations.tables {
        if other.migrations.tables.get(tname) != Some(t_tbl) {
            out.migrations.tables.insert(tname.clone(), t_tbl.clone());
        }
    }
    for (ename, t_en) in &target.migrations.enums {
        if other.migrations.enums.get(ename) != Some(t_en) {
            out.migrations.enums.insert(ename.clone(), t_en.clone());
        }
    }
    for (oname, t_obj) in &target.migrations.objects {
        if other.migrations.objects.get(oname) != Some(t_obj) {
            out.migrations.objects.insert(oname.clone(), t_obj.clone());
        }
    }
    for (pname, t_plan) in &target.plans {
        if other.plans.get(pname) != Some(t_plan) {
            out.plans.insert(pname.clone(), t_plan.clone());
        }
    }
    out
}

fn collect_pruned_sourcemap(
    pruned: &DomainAtlas,
    full_sm: &SourceMap,
    dmap: &DiffSourceMap,
    is_base: bool,
) -> BTreeMap<String, SourceLoc> {
    let mut out = BTreeMap::new();
    for (k, entry) in &dmap.entries {
        let loc = if is_base { &entry.base } else { &entry.head };
        if let Some(l) = loc {
            out.insert(k.clone(), l.clone());
        }
    }
    for (cname, cm) in &pruned.crates {
        for ename in cm.entities.keys() {
            let needle = format!(":{cname}::{ename}");
            for (k, v) in &full_sm.entries {
                if k.contains(&needle) {
                    out.entry(k.clone()).or_insert_with(|| SourceLoc {
                        file: v.file.clone(),
                        start_line: v.start_line,
                        end_line: v.end_line,
                    });
                }
            }
        }
        for vname in cm.values.keys() {
            let needle = format!(":{cname}::{vname}");
            for (k, v) in &full_sm.entries {
                if k.contains(&needle) {
                    out.entry(k.clone()).or_insert_with(|| SourceLoc {
                        file: v.file.clone(),
                        start_line: v.start_line,
                        end_line: v.end_line,
                    });
                }
            }
        }
        for sname in cm.services.keys() {
            let needle = format!(":{cname}::{sname}");
            for (k, v) in &full_sm.entries {
                if k.contains(&needle) {
                    out.entry(k.clone()).or_insert_with(|| SourceLoc {
                        file: v.file.clone(),
                        start_line: v.start_line,
                        end_line: v.end_line,
                    });
                }
            }
        }
        for ename in cm.effects.keys() {
            let needle = format!(":{cname}::{ename}");
            for (k, v) in &full_sm.entries {
                if k.contains(&needle) {
                    out.entry(k.clone()).or_insert_with(|| SourceLoc {
                        file: v.file.clone(),
                        start_line: v.start_line,
                        end_line: v.end_line,
                    });
                }
            }
        }
        for epname in cm.entrypoints.keys() {
            let exact = format!("entrypoint:{cname}::{epname}");
            if let Some(v) = full_sm.entries.get(&exact) {
                out.entry(exact).or_insert_with(|| SourceLoc {
                    file: v.file.clone(),
                    start_line: v.start_line,
                    end_line: v.end_line,
                });
            }
        }
        for tcode in cm.ledger_templates.keys() {
            let exact = format!("ledger_tpl:{cname}::{tcode}");
            if let Some(v) = full_sm.entries.get(&exact) {
                out.entry(exact).or_insert_with(|| SourceLoc {
                    file: v.file.clone(),
                    start_line: v.start_line,
                    end_line: v.end_line,
                });
            }
        }
        for vname in cm.velocity_limits.keys() {
            let exact = format!("velocity:{cname}::{vname}");
            if let Some(v) = full_sm.entries.get(&exact) {
                out.entry(exact).or_insert_with(|| SourceLoc {
                    file: v.file.clone(),
                    start_line: v.start_line,
                    end_line: v.end_line,
                });
            }
        }
    }
    for tname in pruned.migrations.tables.keys() {
        let exact = format!("table::{tname}");
        let idx_pref = format!("index:{tname}::");
        for (k, v) in &full_sm.entries {
            if k == &exact || k.starts_with(&idx_pref) {
                out.entry(k.clone()).or_insert_with(|| SourceLoc {
                    file: v.file.clone(),
                    start_line: v.start_line,
                    end_line: v.end_line,
                });
            }
        }
    }
    for pname in pruned.plans.keys() {
        let exact = format!("plan::{pname}");
        if let Some(v) = full_sm.entries.get(&exact) {
            out.entry(exact).or_insert_with(|| SourceLoc {
                file: v.file.clone(),
                start_line: v.start_line,
                end_line: v.end_line,
            });
        }
    }
    out
}

pub fn render_atlas_html(
    atlas: &DomainAtlas,
    sourcemap: &SourceMap,
    ctx: &HtmlContext,
) -> Result<String, serde_json::Error> {
    let mut sm_copy = sourcemap.clone();
    let raw_text = render_atlas(atlas, &mut sm_copy);
    let sm_locs = sourcemap_locs(&sm_copy);
    let sources = extract_source_snippets(&sm_locs, &ctx.head_files);
    let payload = UiPayload {
        mode: "atlas",
        repo_name: &atlas.repo_name,
        base_ref: None,
        head_ref: &atlas.git_ref,
        repo_root: ctx.repo_root.as_deref(),
        github_url: ctx.github_url.as_deref(),
        base_sha: None,
        head_sha: ctx.head_sha.as_deref(),
        raw_text,
        blocks: Vec::new(),
        atlas: Some(atlas),
        base_atlas: None,
        diff: None,
        sourcemap: Some(sm_locs),
        base_sourcemap: None,
        sources: if sources.is_empty() { None } else { Some(sources) },
        base_sources: None,
    };
    inject_payload_into_html(&payload)
}

pub fn render_diff_html(
    base_atlas: &DomainAtlas,
    head_atlas: &DomainAtlas,
    diff: &DomainDiff,
    base_sourcemap: &SourceMap,
    head_sourcemap: &SourceMap,
    diff_sourcemap: &DiffSourceMap,
    ctx: &HtmlContext,
) -> Result<String, serde_json::Error> {
    let mut dmap_copy = diff_sourcemap.clone();
    let raw_text = render_diff(diff, &mut dmap_copy);
    let pruned_base = prune_atlas_against(base_atlas, head_atlas);
    let pruned_head = prune_atlas_against(head_atlas, base_atlas);

    let base_sm_locs = collect_pruned_sourcemap(&pruned_base, base_sourcemap, &dmap_copy, true);
    let head_sm_locs = collect_pruned_sourcemap(&pruned_head, head_sourcemap, &dmap_copy, false);
    let head_sources = extract_source_snippets(&head_sm_locs, &ctx.head_files);
    let base_sources = extract_source_snippets(&base_sm_locs, &ctx.base_files);
    let payload = UiPayload {
        mode: "diff",
        repo_name: &diff.repo_name,
        base_ref: Some(&diff.base_ref),
        head_ref: &diff.head_ref,
        repo_root: ctx.repo_root.as_deref(),
        github_url: ctx.github_url.as_deref(),
        base_sha: ctx.base_sha.as_deref(),
        head_sha: ctx.head_sha.as_deref(),
        raw_text,
        blocks: Vec::new(),
        atlas: Some(&pruned_head),
        base_atlas: Some(pruned_base),
        diff: Some(diff),
        sourcemap: Some(head_sm_locs),
        base_sourcemap: Some(base_sm_locs),
        sources: if head_sources.is_empty() { None } else { Some(head_sources) },
        base_sources: if base_sources.is_empty() { None } else { Some(base_sources) },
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
