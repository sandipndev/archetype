use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use archetype_ir::{
    DomainAtlas, EffectModel, EffectStageKind, EntityMethodModel, EntityModel, FlowStmt,
    GqlSchemaKind, PlanPhaseModel, ProcessPlanModel, ServiceCallStep, ServiceMethodModel,
    ServiceStepKind, SourceLoc, SourceMap,
};
use serde::Serialize;

use crate::domain_dir::{DomainProjection, DomainSourceNode, render_domain_files};
use crate::{format_idem_rule, guard_verb};

#[derive(Debug, Clone, Default)]
pub struct ReviewContext {
    /// All git-changed relative file paths between base and head (including tests, UI, docs, SQL, GraphQL, etc.).
    pub changed_repo_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReviewSourceMap {
    pub repo: String,
    pub base_ref: String,
    pub head_ref: String,
    pub changed_spec_files: Vec<String>,
    pub base_nodes: BTreeMap<String, DomainSourceNode>,
    pub head_nodes: BTreeMap<String, DomainSourceNode>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PrReviewBundle {
    pub repo: String,
    pub base_ref: String,
    pub head_ref: String,
    pub summary: ReviewSummary,
    pub spec_diffs: Vec<SpecFileDiff>,
    pub stacks: ResolvedStacks,
    pub radar: Vec<RadarAlert>,
    pub sourcemap: ReviewSourceMap,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReviewSummary {
    pub repo_files_total: usize,
    pub repo_files_prod: usize,
    pub repo_files_excluded: usize,
    pub migrations_changed: usize,
    pub spec_files_total: usize,
    pub spec_files_added: usize,
    pub spec_files_removed: usize,
    pub spec_files_modified: usize,
    pub unchanged_pillars: Vec<String>,
    pub high_alerts: usize,
    pub warn_alerts: usize,
    pub info_alerts: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpecFileDiff {
    pub rel_path: String,
    pub pillar: String,
    pub change: ChangeTag,
    pub added_lines: usize,
    pub removed_lines: usize,
    pub diff_body: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ResolvedStacks {
    pub api_stacks: Vec<(String, Vec<String>)>,
    pub trigger_stacks: Vec<String>,
    pub plan_chains: Vec<String>,
    pub unchanged_contracts: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeTag {
    New,
    Changed,
    Removed,
}

impl ChangeTag {
    fn badge(self) -> &'static str {
        match self {
            Self::New => "[NEW]",
            Self::Changed => "[CHANGED]",
            Self::Removed => "[REMOVED]",
        }
    }

    fn prefix_char(self) -> char {
        match self {
            Self::New => '+',
            Self::Changed => '~',
            Self::Removed => '-',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    High,
    Warn,
    Info,
}

impl Severity {
    fn tag(self) -> &'static str {
        match self {
            Self::High => "HIGH",
            Self::Warn => "WARN",
            Self::Info => "INFO",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct RadarAlert {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Default)]
struct ChangedSymbols {
    entities: BTreeMap<(String, String), ChangeTag>,
    entity_created_changed: BTreeSet<(String, String)>,
    entity_methods: BTreeMap<(String, String, String), ChangeTag>,
    entity_behavior_changed: BTreeSet<(String, String)>,
    values: BTreeMap<(String, String), ChangeTag>,
    services: BTreeMap<(String, String), ChangeTag>,
    service_methods: BTreeMap<(String, String, String), ChangeTag>,
    effects: BTreeMap<(String, String), ChangeTag>,
    trigger_changed_effects: BTreeSet<(String, String)>,
    entrypoints: BTreeMap<(String, String), ChangeTag>,
    templates: BTreeMap<(String, String), ChangeTag>,
    gql_schema: BTreeMap<(String, String), ChangeTag>,
    plans: BTreeMap<String, ChangeTag>,
}

const PILLAR_ORDER: &[&str] = &[
    "entities",
    "db",
    "accounting",
    "events",
    "jobs",
    "effects",
    "services",
    "graphql",
    "crates",
];

/// Layer 4 (Diff/Slice): Build the structured, serializable `PrReviewBundle` from base/head atlases
/// using the exact same Layer 3 canonical `.domain/` spec projector (`render_domain_files`).
pub fn build_review_bundle(
    base_atlas: &DomainAtlas,
    base_sm: &SourceMap,
    head_atlas: &DomainAtlas,
    head_sm: &SourceMap,
    ctx: &ReviewContext,
) -> PrReviewBundle {
    let base_proj = render_domain_files(base_atlas);
    let head_proj = render_domain_files(head_atlas);

    let spec_diffs = diff_projected_files(&base_proj, &head_proj);
    let changed_syms = detect_changed_symbols(base_atlas, head_atlas);
    let radar = compute_omission_radar(
        base_atlas,
        base_sm,
        head_atlas,
        head_sm,
        &changed_syms,
        ctx,
    );
    let stacks = build_resolved_stacks(base_atlas, head_atlas, &changed_syms);

    let (prod_count, excl_count) = classify_repo_files(&ctx.changed_repo_files);
    let n_added = spec_diffs
        .iter()
        .filter(|f| f.change == ChangeTag::New)
        .count();
    let n_removed = spec_diffs
        .iter()
        .filter(|f| f.change == ChangeTag::Removed)
        .count();
    let n_modified = spec_diffs
        .iter()
        .filter(|f| f.change == ChangeTag::Changed)
        .count();

    let unchanged_pillars: Vec<String> = PILLAR_ORDER
        .iter()
        .filter(|&&p| !spec_diffs.iter().any(|f| f.pillar == p))
        .map(|&p| p.to_string())
        .collect();

    let migrations_changed = {
        let sql_migs = ctx
            .changed_repo_files
            .iter()
            .filter(|p| p.ends_with(".sql") && p.contains("migration"))
            .count();
        if sql_migs > 0 {
            sql_migs
        } else if base_atlas.migrations != head_atlas.migrations {
            1
        } else {
            0
        }
    };

    let summary = ReviewSummary {
        repo_files_total: ctx.changed_repo_files.len(),
        repo_files_prod: prod_count,
        repo_files_excluded: excl_count,
        migrations_changed,
        spec_files_total: spec_diffs.len(),
        spec_files_added: n_added,
        spec_files_removed: n_removed,
        spec_files_modified: n_modified,
        unchanged_pillars,
        high_alerts: radar.iter().filter(|a| a.severity == Severity::High).count(),
        warn_alerts: radar.iter().filter(|a| a.severity == Severity::Warn).count(),
        info_alerts: radar.iter().filter(|a| a.severity == Severity::Info).count(),
    };

    let changed_rel_set: BTreeSet<String> =
        spec_diffs.iter().map(|f| f.rel_path.clone()).collect();
    let base_nodes = filter_sourcemap_nodes(base_sm, &base_proj.spec_anchors, &changed_rel_set);
    let head_nodes = filter_sourcemap_nodes(head_sm, &head_proj.spec_anchors, &changed_rel_set);

    let sourcemap = ReviewSourceMap {
        repo: head_atlas.repo_name.clone(),
        base_ref: base_atlas.git_ref.clone(),
        head_ref: head_atlas.git_ref.clone(),
        changed_spec_files: spec_diffs.iter().map(|f| f.rel_path.clone()).collect(),
        base_nodes,
        head_nodes,
    };

    PrReviewBundle {
        repo: head_atlas.repo_name.clone(),
        base_ref: base_atlas.git_ref.clone(),
        head_ref: head_atlas.git_ref.clone(),
        summary,
        spec_diffs,
        stacks,
        radar,
        sourcemap,
    }
}

/// Layer 5 (Emit — LLM text): Serialize a `PrReviewBundle` into the clean, self-contained `review.spec` text.
pub fn format_review_spec(bundle: &PrReviewBundle) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "# REVIEW SPEC: {} ({}..{})\n\n",
        bundle.repo, bundle.base_ref, bundle.head_ref
    ));

    // =========================================================================
    // 1. SUMMARY
    // =========================================================================
    out.push_str("## 1. SUMMARY\n");
    if bundle.summary.repo_files_total > 0 {
        out.push_str(&format!(
            "repo_files_changed: {} ({} prod domain/api/db, {} excluded: tests/ui/docs/config)\n",
            bundle.summary.repo_files_total,
            bundle.summary.repo_files_prod,
            bundle.summary.repo_files_excluded
        ));
    }
    out.push_str(&format!(
        "migrations_changed: {}\n",
        bundle.summary.migrations_changed
    ));
    out.push_str(&format!(
        "spec_files_changed: {} (+{} -{} ~{})\n",
        bundle.summary.spec_files_total,
        bundle.summary.spec_files_added,
        bundle.summary.spec_files_removed,
        bundle.summary.spec_files_modified
    ));

    for &pillar in PILLAR_ORDER {
        let pfiles: Vec<&SpecFileDiff> = bundle
            .spec_diffs
            .iter()
            .filter(|f| f.pillar == pillar)
            .collect();
        if !pfiles.is_empty() {
            let items: Vec<String> = pfiles
                .iter()
                .map(|f| {
                    format!(
                        "{}{} (+{}/-{})",
                        f.change.prefix_char(),
                        f.rel_path,
                        f.added_lines,
                        f.removed_lines
                    )
                })
                .collect();
            out.push_str(&format!("  {:11} {}\n", format!("{pillar}:"), items.join(", ")));
        }
    }
    if !bundle.summary.unchanged_pillars.is_empty() {
        out.push_str(&format!(
            "unchanged_pillars: {}\n",
            bundle.summary.unchanged_pillars.join(", ")
        ));
    }
    out.push_str(&format!(
        "radar_alerts: {} HIGH, {} WARN, {} INFO\n\n",
        bundle.summary.high_alerts, bundle.summary.warn_alerts, bundle.summary.info_alerts
    ));

    // =========================================================================
    // 2. UNIFIED SPEC DIFFS
    // =========================================================================
    out.push_str("## 2. UNIFIED SPEC DIFFS\n");
    if bundle.spec_diffs.is_empty() {
        out.push_str("(no domain spec changes detected)\n\n");
    } else {
        for f in &bundle.spec_diffs {
            match f.change {
                ChangeTag::New => {
                    out.push_str(&format!("### +++ {} (+{})\n", f.rel_path, f.added_lines));
                }
                ChangeTag::Removed => {
                    out.push_str(&format!(
                        "### --- {} (-{})\n",
                        f.rel_path, f.removed_lines
                    ));
                }
                ChangeTag::Changed => {
                    out.push_str(&format!(
                        "### ~~~ {} (+{}/-{})\n",
                        f.rel_path, f.added_lines, f.removed_lines
                    ));
                }
            }
            out.push_str(&f.diff_body);
            if !f.diff_body.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
        }
    }

    // =========================================================================
    // 3. TOUCHED RESOLVED STACKS (DAG-Normalized)
    // =========================================================================
    out.push_str("## 3. TOUCHED RESOLVED STACKS (DAG-Normalized)\n");
    let has_any_stack = !bundle.stacks.api_stacks.is_empty()
        || !bundle.stacks.trigger_stacks.is_empty()
        || !bundle.stacks.plan_chains.is_empty()
        || !bundle.stacks.unchanged_contracts.is_empty();
    if !has_any_stack {
        out.push_str("(no touched ingress, trigger, or process-plan execution chains)\n\n");
    } else {
        if !bundle.stacks.api_stacks.is_empty() {
            out.push_str("### API / Ingress Call Stacks\n");
            let max_detailed = 40usize;
            for (idx, (header, chains)) in bundle.stacks.api_stacks.iter().enumerate() {
                if idx == max_detailed {
                    out.push_str(&format!(
                        "  ... ({} additional touched entrypoints omitted for brevity)\n",
                        bundle.stacks.api_stacks.len() - max_detailed
                    ));
                    break;
                }
                if chains.is_empty() {
                    out.push_str(&format!("  {header}\n"));
                } else if chains.len() == 1 {
                    out.push_str(&format!("  {header} -> {}\n", chains[0]));
                } else {
                    out.push_str(&format!("  {header}\n"));
                    for c in chains.iter().take(6) {
                        out.push_str(&format!("    -> {c}\n"));
                    }
                    if chains.len() > 6 {
                        out.push_str(&format!("    ... (+{} more paths)\n", chains.len() - 6));
                    }
                }
            }
            out.push('\n');
        }
        if !bundle.stacks.trigger_stacks.is_empty() {
            out.push_str("### Trigger -> Job -> Downstream Stacks\n");
            for l in &bundle.stacks.trigger_stacks {
                out.push_str(l);
                out.push('\n');
            }
            out.push('\n');
        }
        if !bundle.stacks.plan_chains.is_empty() {
            out.push_str("### Process Plan Execution Chains\n");
            for l in &bundle.stacks.plan_chains {
                out.push_str(l);
                out.push('\n');
            }
            out.push('\n');
        }
        if !bundle.stacks.unchanged_contracts.is_empty() {
            out.push_str("### Unchanged Downstream Contracts (Reached by Changed Callers)\n");
            for (sym, summary) in &bundle.stacks.unchanged_contracts {
                out.push_str(&format!("  {sym}:\n"));
                for line in summary {
                    out.push_str(&format!("    {line}\n"));
                }
            }
            out.push('\n');
        }
    }

    // =========================================================================
    // 4. OMISSION RADAR
    // =========================================================================
    out.push_str("## 4. OMISSION RADAR\n");
    if bundle.radar.is_empty() {
        out.push_str("(no omission or breaking-change alerts)\n");
    } else {
        for alert in &bundle.radar {
            out.push_str(&format!(
                "[{}] {}: {}\n",
                alert.severity.tag(),
                alert.code,
                alert.message
            ));
        }
    }

    out
}

/// Compile a single self-contained `review.spec` + scoped `ReviewSourceMap` from base/head atlases.
pub fn render_review_spec(
    base_atlas: &DomainAtlas,
    base_sm: &SourceMap,
    head_atlas: &DomainAtlas,
    head_sm: &SourceMap,
    ctx: &ReviewContext,
) -> (String, ReviewSourceMap) {
    let bundle = build_review_bundle(base_atlas, base_sm, head_atlas, head_sm, ctx);
    let text = format_review_spec(&bundle);
    (text, bundle.sourcemap)
}

/// Write `review.spec`, `review.json` (`PrReviewBundle`), and companion `sourcemap.json` into `out_dir`.
pub fn write_review_dir(
    base_atlas: &DomainAtlas,
    base_sm: &SourceMap,
    head_atlas: &DomainAtlas,
    head_sm: &SourceMap,
    ctx: &ReviewContext,
    out_dir: &Path,
) -> std::io::Result<(usize, usize)> {
    std::fs::create_dir_all(out_dir)?;
    let bundle = build_review_bundle(base_atlas, base_sm, head_atlas, head_sm, ctx);
    let spec_text = format_review_spec(&bundle);
    let spec_bytes = spec_text.len();
    let changed_specs = bundle.spec_diffs.len();
    std::fs::write(out_dir.join("review.spec"), spec_text)?;
    let sm_json = serde_json::to_string_pretty(&bundle.sourcemap).unwrap_or_default();
    std::fs::write(out_dir.join("sourcemap.json"), sm_json)?;
    let bundle_json = serde_json::to_string_pretty(&bundle).unwrap_or_default();
    std::fs::write(out_dir.join("review.json"), bundle_json)?;
    Ok((changed_specs, spec_bytes))
}

fn filter_sourcemap_nodes(
    sm: &SourceMap,
    spec_anchors: &BTreeMap<String, String>,
    changed_rel_set: &BTreeSet<String>,
) -> BTreeMap<String, DomainSourceNode> {
    let mut out = BTreeMap::new();
    for (node_id, anchor) in spec_anchors {
        let rel = anchor.split(':').next().unwrap_or("");
        if !changed_rel_set.contains(rel) {
            continue;
        }
        if let Some(entry) = sm.entries.get(node_id) {
            out.insert(
                node_id.clone(),
                DomainSourceNode {
                    spec: Some(anchor.clone()),
                    src: SourceLoc {
                        file: entry.file.clone(),
                        start_line: entry.start_line,
                        end_line: entry.end_line,
                    },
                },
            );
        }
    }
    out
}

// =============================================================================
// Spec File Diffing & Unified Hunks
// =============================================================================

fn pillar_of(rel_path: &str) -> &'static str {
    if rel_path.starts_with("entities/") {
        "entities"
    } else if rel_path.starts_with("db/") {
        "db"
    } else if rel_path.starts_with("accounting/") {
        "accounting"
    } else if rel_path.starts_with("events/") {
        "events"
    } else if rel_path.starts_with("jobs/") {
        "jobs"
    } else if rel_path.starts_with("effects/") {
        "effects"
    } else if rel_path.starts_with("services/") {
        "services"
    } else if rel_path.starts_with("graphql/") {
        "graphql"
    } else {
        "crates"
    }
}

fn pillar_rank(pillar: &str) -> usize {
    PILLAR_ORDER
        .iter()
        .position(|&p| p == pillar)
        .unwrap_or(PILLAR_ORDER.len())
}

fn file_sort_key(rel_path: &str) -> (usize, String, u8, String) {
    let pillar = pillar_of(rel_path);
    let rank = pillar_rank(pillar);
    let (dir, fname) = rel_path.rsplit_once('/').unwrap_or(("", rel_path));
    // Within jobs/, put _plans.spec first; within graphql/<srv>/, put _schema.spec first;
    // within entities/<crate>/, put entities before _values.spec.
    let special = if rel_path == "jobs/_plans.spec" || fname == "_schema.spec" {
        0
    } else if fname == "_values.spec" {
        2
    } else {
        1
    };
    (rank, dir.to_string(), special, fname.to_string())
}

fn diff_projected_files(
    base_proj: &DomainProjection,
    head_proj: &DomainProjection,
) -> Vec<SpecFileDiff> {
    let all_paths: BTreeSet<&String> = base_proj
        .files
        .keys()
        .chain(head_proj.files.keys())
        .collect();

    let mut out: Vec<SpecFileDiff> = Vec::new();
    for rel in all_paths {
        let b = base_proj.files.get(rel);
        let h = head_proj.files.get(rel);
        match (b, h) {
            (None, Some(hc)) => {
                let mut body = String::new();
                let mut added = 0usize;
                for line in hc.lines() {
                    body.push('+');
                    body.push_str(line);
                    body.push('\n');
                    added += 1;
                }
                out.push(SpecFileDiff {
                    rel_path: rel.clone(),
                    pillar: pillar_of(rel).to_string(),
                    change: ChangeTag::New,
                    added_lines: added,
                    removed_lines: 0,
                    diff_body: body,
                });
            }
            (Some(bc), None) => {
                let mut body = String::new();
                let mut removed = 0usize;
                for line in bc.lines() {
                    body.push('-');
                    body.push_str(line);
                    body.push('\n');
                    removed += 1;
                }
                out.push(SpecFileDiff {
                    rel_path: rel.clone(),
                    pillar: pillar_of(rel).to_string(),
                    change: ChangeTag::Removed,
                    added_lines: 0,
                    removed_lines: removed,
                    diff_body: body,
                });
            }
            (Some(bc), Some(hc)) if bc != hc => {
                let (body, added, removed) = unified_diff(bc, hc, 3);
                if added > 0 || removed > 0 {
                    out.push(SpecFileDiff {
                        rel_path: rel.clone(),
                        pillar: pillar_of(rel).to_string(),
                        change: ChangeTag::Changed,
                        added_lines: added,
                        removed_lines: removed,
                        diff_body: body,
                    });
                }
            }
            _ => {}
        }
    }

    out.sort_by_key(|f| file_sort_key(&f.rel_path));
    out
}

#[derive(Debug, Clone, Copy)]
enum DiffOp<'a> {
    Equal(&'a str),
    Delete(&'a str),
    Insert(&'a str),
}

fn unified_diff(base: &str, head: &str, context: usize) -> (String, usize, usize) {
    let a: Vec<&str> = base.lines().collect();
    let b: Vec<&str> = head.lines().collect();

    let ops = compute_diff_ops(&a, &b);

    let mut added = 0usize;
    let mut removed = 0usize;
    for op in &ops {
        match op {
            DiffOp::Insert(_) => added += 1,
            DiffOp::Delete(_) => removed += 1,
            DiffOp::Equal(_) => {}
        }
    }

    // Track 1-based line numbers for each op
    let mut a_line = 1usize;
    let mut b_line = 1usize;
    let mut op_pos: Vec<(usize, usize, bool)> = Vec::with_capacity(ops.len());
    for op in &ops {
        let is_change = !matches!(op, DiffOp::Equal(_));
        op_pos.push((a_line, b_line, is_change));
        match op {
            DiffOp::Equal(_) => {
                a_line += 1;
                b_line += 1;
            }
            DiffOp::Delete(_) => a_line += 1,
            DiffOp::Insert(_) => b_line += 1,
        }
    }

    // Group changed indices into hunks separated by > 2 * context equal lines
    let mut hunks: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < ops.len() {
        if !op_pos[i].2 {
            i += 1;
            continue;
        }
        let start = i.saturating_sub(context);
        let mut end = (i + 1 + context).min(ops.len());
        let mut j = i + 1;
        while j < ops.len() {
            if op_pos[j].2 {
                if j <= end + context {
                    end = (j + 1 + context).min(ops.len());
                    j += 1;
                } else {
                    break;
                }
            } else {
                j += 1;
            }
        }
        hunks.push((start, end));
        i = end;
    }

    let mut out = String::new();
    for (start, end) in hunks {
        let a_start = op_pos[start].0;
        let b_start = op_pos[start].1;
        let mut a_cnt = 0usize;
        let mut b_cnt = 0usize;
        for op in &ops[start..end] {
            match op {
                DiffOp::Equal(_) => {
                    a_cnt += 1;
                    b_cnt += 1;
                }
                DiffOp::Delete(_) => a_cnt += 1,
                DiffOp::Insert(_) => b_cnt += 1,
            }
        }
        out.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            a_start, a_cnt, b_start, b_cnt
        ));
        for op in &ops[start..end] {
            match op {
                DiffOp::Equal(s) => {
                    out.push(' ');
                    out.push_str(s);
                    out.push('\n');
                }
                DiffOp::Delete(s) => {
                    out.push('-');
                    out.push_str(s);
                    out.push('\n');
                }
                DiffOp::Insert(s) => {
                    out.push('+');
                    out.push_str(s);
                    out.push('\n');
                }
            }
        }
    }

    (out, added, removed)
}

fn compute_diff_ops<'a>(a: &[&'a str], b: &[&'a str]) -> Vec<DiffOp<'a>> {
    // 1. Trim identical prefix & suffix
    let mut prefix = 0;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < (a.len() - prefix)
        && suffix < (b.len() - prefix)
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let mut ops = Vec::with_capacity(a.len() + b.len());
    for &line in &a[..prefix] {
        ops.push(DiffOp::Equal(line));
    }

    let am = &a[prefix..a.len() - suffix];
    let bm = &b[prefix..b.len() - suffix];
    if am.is_empty() {
        for &line in bm {
            ops.push(DiffOp::Insert(line));
        }
    } else if bm.is_empty() {
        for &line in am {
            ops.push(DiffOp::Delete(line));
        }
    } else if am.len().saturating_mul(bm.len()) <= 1_500_000 {
        ops.extend(lcs_diff_ops(am, bm));
    } else {
        ops.extend(patience_split_diff(am, bm));
    }

    for &line in &a[a.len() - suffix..] {
        ops.push(DiffOp::Equal(line));
    }
    ops
}

fn lcs_diff_ops<'a>(a: &[&'a str], b: &[&'a str]) -> Vec<DiffOp<'a>> {
    let m = a.len();
    let n = b.len();
    let stride = n + 1;
    let mut dp = vec![0u32; (m + 1) * stride];
    for i in (0..m).rev() {
        let row = i * stride;
        let next_row = (i + 1) * stride;
        for j in (0..n).rev() {
            dp[row + j] = if a[i] == b[j] {
                dp[next_row + j + 1] + 1
            } else {
                dp[next_row + j].max(dp[row + j + 1])
            };
        }
    }

    let mut ops = Vec::with_capacity(m + n);
    let mut i = 0;
    let mut j = 0;
    while i < m && j < n {
        if a[i] == b[j] {
            ops.push(DiffOp::Equal(a[i]));
            i += 1;
            j += 1;
        } else if dp[(i + 1) * stride + j] >= dp[i * stride + j + 1] {
            ops.push(DiffOp::Delete(a[i]));
            i += 1;
        } else {
            ops.push(DiffOp::Insert(b[j]));
            j += 1;
        }
    }
    while i < m {
        ops.push(DiffOp::Delete(a[i]));
        i += 1;
    }
    while j < n {
        ops.push(DiffOp::Insert(b[j]));
        j += 1;
    }
    ops
}

/// Fallback for very large modified files: anchor on unique lines that appear once in both slices.
fn patience_split_diff<'a>(a: &[&'a str], b: &[&'a str]) -> Vec<DiffOp<'a>> {
    let mut a_counts: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (idx, &line) in a.iter().enumerate() {
        a_counts
            .entry(line)
            .and_modify(|(c, _)| *c += 1)
            .or_insert((1, idx));
    }
    let mut b_counts: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (idx, &line) in b.iter().enumerate() {
        b_counts
            .entry(line)
            .and_modify(|(c, _)| *c += 1)
            .or_insert((1, idx));
    }

    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (line, (ac, ai)) in &a_counts {
        if *ac == 1
            && let Some((bc, bi)) = b_counts.get(line)
            && *bc == 1
        {
            pairs.push((*ai, *bi));
        }
    }
    pairs.sort_by_key(|&(ai, _)| ai);

    // Longest increasing subsequence on bi
    let anchors = lis_anchors(&pairs);
    if anchors.is_empty() {
        let mut ops = Vec::with_capacity(a.len() + b.len());
        for &l in a {
            ops.push(DiffOp::Delete(l));
        }
        for &l in b {
            ops.push(DiffOp::Insert(l));
        }
        return ops;
    }

    let mut ops = Vec::new();
    let mut prev_a = 0;
    let mut prev_b = 0;
    for (ai, bi) in anchors {
        ops.extend(compute_diff_ops(&a[prev_a..ai], &b[prev_b..bi]));
        ops.push(DiffOp::Equal(a[ai]));
        prev_a = ai + 1;
        prev_b = bi + 1;
    }
    ops.extend(compute_diff_ops(&a[prev_a..], &b[prev_b..]));
    ops
}

fn lis_anchors(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    if pairs.is_empty() {
        return Vec::new();
    }
    let mut tails: Vec<usize> = Vec::new(); // indices into `pairs`
    let mut prev: Vec<Option<usize>> = vec![None; pairs.len()];
    for (idx, &(_, bi)) in pairs.iter().enumerate() {
        let pos = tails.partition_point(|&ti| pairs[ti].1 < bi);
        if pos > 0 {
            prev[idx] = Some(tails[pos - 1]);
        }
        if pos == tails.len() {
            tails.push(idx);
        } else {
            tails[pos] = idx;
        }
    }
    let mut res = Vec::new();
    let mut cur = tails.last().copied();
    while let Some(idx) = cur {
        res.push(pairs[idx]);
        cur = prev[idx];
    }
    res.reverse();
    res
}

// =============================================================================
// Changed Symbol Detection
// =============================================================================

fn detect_changed_symbols(base: &DomainAtlas, head: &DomainAtlas) -> ChangedSymbols {
    let mut ch = ChangedSymbols::default();
    let all_crates: BTreeSet<&String> = base.crates.keys().chain(head.crates.keys()).collect();

    for cname in all_crates {
        let bc = base.crates.get(cname);
        let hc = head.crates.get(cname);

        // Entities
        let ent_names: BTreeSet<&String> = bc
            .into_iter()
            .flat_map(|c| c.entities.keys())
            .chain(hc.into_iter().flat_map(|c| c.entities.keys()))
            .collect();
        for ename in ent_names {
            let be = bc.and_then(|c| c.entities.get(ename));
            let he = hc.and_then(|c| c.entities.get(ename));
            match (be, he) {
                (None, Some(e)) => {
                    ch.entities
                        .insert((cname.clone(), ename.clone()), ChangeTag::New);
                    ch.entity_created_changed
                        .insert((cname.clone(), ename.clone()));
                    for m in e
                        .commands
                        .keys()
                        .chain(e.factories.keys())
                        .chain(e.guards.keys())
                        .chain(e.queries.keys())
                    {
                        ch.entity_methods
                            .insert((cname.clone(), ename.clone(), m.clone()), ChangeTag::New);
                    }
                }
                (Some(e), None) => {
                    ch.entities
                        .insert((cname.clone(), ename.clone()), ChangeTag::Removed);
                    ch.entity_created_changed
                        .insert((cname.clone(), ename.clone()));
                    for m in e
                        .commands
                        .keys()
                        .chain(e.factories.keys())
                        .chain(e.guards.keys())
                        .chain(e.queries.keys())
                    {
                        ch.entity_methods.insert(
                            (cname.clone(), ename.clone(), m.clone()),
                            ChangeTag::Removed,
                        );
                    }
                }
                (Some(b), Some(h)) => {
                    let core_changed = b.fields != h.fields
                        || b.nested != h.nested
                        || b.events != h.events
                        || b.snapshot_fields != h.snapshot_fields
                        || b.created_by != h.created_by
                        || b.commands != h.commands
                        || b.factories != h.factories
                        || b.guards != h.guards
                        || b.event_order != h.event_order
                        || b.hydration != h.hydration
                        || b.queries != h.queries
                        || b.public_events != h.public_events;
                    if core_changed {
                        ch.entities
                            .insert((cname.clone(), ename.clone()), ChangeTag::Changed);
                    }
                    if b.created_by != h.created_by {
                        ch.entity_created_changed
                            .insert((cname.clone(), ename.clone()));
                    }
                    let behavior_changed = b.fields != h.fields
                        || b.events != h.events
                        || b.created_by != h.created_by
                        || b.commands != h.commands
                        || b.event_order != h.event_order
                        || b.hydration != h.hydration;
                    if behavior_changed {
                        ch.entity_behavior_changed
                            .insert((cname.clone(), ename.clone()));
                    }
                    diff_entity_method_map(cname, ename, &b.commands, &h.commands, &mut ch);
                    diff_entity_method_map(cname, ename, &b.factories, &h.factories, &mut ch);
                    diff_entity_method_map(cname, ename, &b.guards, &h.guards, &mut ch);
                    let qnames: BTreeSet<&String> =
                        b.queries.keys().chain(h.queries.keys()).collect();
                    for qn in qnames {
                        match (b.queries.get(qn), h.queries.get(qn)) {
                            (None, Some(_)) => {
                                ch.entity_methods.insert(
                                    (cname.clone(), ename.clone(), qn.clone()),
                                    ChangeTag::New,
                                );
                            }
                            (Some(_), None) => {
                                ch.entity_methods.insert(
                                    (cname.clone(), ename.clone(), qn.clone()),
                                    ChangeTag::Removed,
                                );
                            }
                            (Some(bq), Some(hq)) if bq != hq => {
                                ch.entity_methods.insert(
                                    (cname.clone(), ename.clone(), qn.clone()),
                                    ChangeTag::Changed,
                                );
                            }
                            _ => {}
                        }
                    }
                }
                (None, None) => {}
            }
        }

        // Values
        let val_names: BTreeSet<&String> = bc
            .into_iter()
            .flat_map(|c| c.values.keys())
            .chain(hc.into_iter().flat_map(|c| c.values.keys()))
            .collect();
        for vname in val_names {
            match (
                bc.and_then(|c| c.values.get(vname)),
                hc.and_then(|c| c.values.get(vname)),
            ) {
                (None, Some(_)) => {
                    ch.values
                        .insert((cname.clone(), vname.clone()), ChangeTag::New);
                }
                (Some(_), None) => {
                    ch.values
                        .insert((cname.clone(), vname.clone()), ChangeTag::Removed);
                }
                (Some(b), Some(h)) if b != h => {
                    ch.values
                        .insert((cname.clone(), vname.clone()), ChangeTag::Changed);
                }
                _ => {}
            }
        }

        // Services & methods
        let svc_names: BTreeSet<&String> = bc
            .into_iter()
            .flat_map(|c| c.services.keys())
            .chain(hc.into_iter().flat_map(|c| c.services.keys()))
            .collect();
        for sname in svc_names {
            let bs = bc.and_then(|c| c.services.get(sname));
            let hs = hc.and_then(|c| c.services.get(sname));
            match (bs, hs) {
                (None, Some(s)) => {
                    ch.services
                        .insert((cname.clone(), sname.clone()), ChangeTag::New);
                    for m in s.operations.keys().chain(s.queries.keys()) {
                        ch.service_methods
                            .insert((cname.clone(), sname.clone(), m.clone()), ChangeTag::New);
                    }
                }
                (Some(s), None) => {
                    ch.services
                        .insert((cname.clone(), sname.clone()), ChangeTag::Removed);
                    for m in s.operations.keys().chain(s.queries.keys()) {
                        ch.service_methods.insert(
                            (cname.clone(), sname.clone(), m.clone()),
                            ChangeTag::Removed,
                        );
                    }
                }
                (Some(b), Some(h)) => {
                    let mut any_m = false;
                    for (bm, hm) in [(&b.operations, &h.operations), (&b.queries, &h.queries)] {
                        let mnames: BTreeSet<&String> = bm.keys().chain(hm.keys()).collect();
                        for mn in mnames {
                            match (bm.get(mn), hm.get(mn)) {
                                (None, Some(_)) => {
                                    ch.service_methods.insert(
                                        (cname.clone(), sname.clone(), mn.clone()),
                                        ChangeTag::New,
                                    );
                                    any_m = true;
                                }
                                (Some(_), None) => {
                                    ch.service_methods.insert(
                                        (cname.clone(), sname.clone(), mn.clone()),
                                        ChangeTag::Removed,
                                    );
                                    any_m = true;
                                }
                                (Some(bm_v), Some(hm_v)) if service_method_changed(bm_v, hm_v) => {
                                    ch.service_methods.insert(
                                        (cname.clone(), sname.clone(), mn.clone()),
                                        ChangeTag::Changed,
                                    );
                                    any_m = true;
                                }
                                _ => {}
                            }
                        }
                    }
                    if any_m || b.dependencies != h.dependencies {
                        ch.services
                            .insert((cname.clone(), sname.clone()), ChangeTag::Changed);
                    }
                }
                (None, None) => {}
            }
        }

        // Effects & Jobs
        let eff_names: BTreeSet<&String> = bc
            .into_iter()
            .flat_map(|c| c.effects.keys())
            .chain(hc.into_iter().flat_map(|c| c.effects.keys()))
            .collect();
        for ename in eff_names {
            let be = bc.and_then(|c| c.effects.get(ename));
            let he = hc.and_then(|c| c.effects.get(ename));
            match (be, he) {
                (None, Some(e)) => {
                    ch.effects
                        .insert((cname.clone(), ename.clone()), ChangeTag::New);
                    if !e.triggered_by.is_empty() {
                        ch.trigger_changed_effects
                            .insert((cname.clone(), ename.clone()));
                    }
                }
                (Some(e), None) => {
                    ch.effects
                        .insert((cname.clone(), ename.clone()), ChangeTag::Removed);
                    if !e.triggered_by.is_empty() {
                        ch.trigger_changed_effects
                            .insert((cname.clone(), ename.clone()));
                    }
                }
                (Some(b), Some(h)) => {
                    if effect_changed(b, h) {
                        ch.effects
                            .insert((cname.clone(), ename.clone()), ChangeTag::Changed);
                    }
                    if b.triggered_by != h.triggered_by {
                        ch.trigger_changed_effects
                            .insert((cname.clone(), ename.clone()));
                    }
                }
                (None, None) => {}
            }
        }

        // Entrypoints
        let ep_names: BTreeSet<&String> = bc
            .into_iter()
            .flat_map(|c| c.entrypoints.keys())
            .chain(hc.into_iter().flat_map(|c| c.entrypoints.keys()))
            .collect();
        for epname in ep_names {
            match (
                bc.and_then(|c| c.entrypoints.get(epname)),
                hc.and_then(|c| c.entrypoints.get(epname)),
            ) {
                (None, Some(_)) => {
                    ch.entrypoints
                        .insert((cname.clone(), epname.clone()), ChangeTag::New);
                }
                (Some(_), None) => {
                    ch.entrypoints
                        .insert((cname.clone(), epname.clone()), ChangeTag::Removed);
                }
                (Some(b), Some(h)) if b != h => {
                    ch.entrypoints
                        .insert((cname.clone(), epname.clone()), ChangeTag::Changed);
                }
                _ => {}
            }
        }

        // Ledger Templates
        let tpl_codes: BTreeSet<&String> = bc
            .into_iter()
            .flat_map(|c| c.ledger_templates.keys())
            .chain(hc.into_iter().flat_map(|c| c.ledger_templates.keys()))
            .collect();
        for tcode in tpl_codes {
            match (
                bc.and_then(|c| c.ledger_templates.get(tcode)),
                hc.and_then(|c| c.ledger_templates.get(tcode)),
            ) {
                (None, Some(_)) => {
                    ch.templates
                        .insert((cname.clone(), tcode.clone()), ChangeTag::New);
                }
                (Some(_), None) => {
                    ch.templates
                        .insert((cname.clone(), tcode.clone()), ChangeTag::Removed);
                }
                (Some(b), Some(h))
                    if b.side != h.side
                        || b.entity_type != h.entity_type
                        || b.journal != h.journal
                        || b.effective != h.effective
                        || b.entries != h.entries =>
                {
                    ch.templates
                        .insert((cname.clone(), tcode.clone()), ChangeTag::Changed);
                }
                _ => {}
            }
        }

        // GraphQL schema items
        let gql_names: BTreeSet<&String> = bc
            .into_iter()
            .flat_map(|c| c.gql_schema.keys())
            .chain(hc.into_iter().flat_map(|c| c.gql_schema.keys()))
            .collect();
        for gname in gql_names {
            match (
                bc.and_then(|c| c.gql_schema.get(gname)),
                hc.and_then(|c| c.gql_schema.get(gname)),
            ) {
                (None, Some(_)) => {
                    ch.gql_schema
                        .insert((cname.clone(), gname.clone()), ChangeTag::New);
                }
                (Some(_), None) => {
                    ch.gql_schema
                        .insert((cname.clone(), gname.clone()), ChangeTag::Removed);
                }
                (Some(b), Some(h)) if b != h => {
                    ch.gql_schema
                        .insert((cname.clone(), gname.clone()), ChangeTag::Changed);
                }
                _ => {}
            }
        }
    }

    // Process Plans
    let plan_names: BTreeSet<&String> = base.plans.keys().chain(head.plans.keys()).collect();
    for pname in plan_names {
        match (base.plans.get(pname), head.plans.get(pname)) {
            (None, Some(_)) => {
                ch.plans.insert(pname.clone(), ChangeTag::New);
            }
            (Some(_), None) => {
                ch.plans.insert(pname.clone(), ChangeTag::Removed);
            }
            (Some(b), Some(h)) if b != h => {
                ch.plans.insert(pname.clone(), ChangeTag::Changed);
            }
            _ => {}
        }
    }

    ch
}

fn diff_entity_method_map(
    cname: &str,
    ename: &str,
    bm: &BTreeMap<String, EntityMethodModel>,
    hm: &BTreeMap<String, EntityMethodModel>,
    ch: &mut ChangedSymbols,
) {
    let mnames: BTreeSet<&String> = bm.keys().chain(hm.keys()).collect();
    for mn in mnames {
        match (bm.get(mn), hm.get(mn)) {
            (None, Some(_)) => {
                ch.entity_methods
                    .insert((cname.to_string(), ename.to_string(), mn.clone()), ChangeTag::New);
            }
            (Some(_), None) => {
                ch.entity_methods.insert(
                    (cname.to_string(), ename.to_string(), mn.clone()),
                    ChangeTag::Removed,
                );
            }
            (Some(b), Some(h)) if b != h => {
                ch.entity_methods.insert(
                    (cname.to_string(), ename.to_string(), mn.clone()),
                    ChangeTag::Changed,
                );
            }
            _ => {}
        }
    }
}

fn service_method_changed(b: &ServiceMethodModel, h: &ServiceMethodModel) -> bool {
    b.ctx_kind != h.ctx_kind
        || b.params != h.params
        || b.return_type != h.return_type
        || b.rejection != h.rejection
        || b.scope_bounds != h.scope_bounds
        || b.grants != h.grants
        || b.steps != h.steps
        || b.flow != h.flow
}

fn effect_changed(b: &EffectModel, h: &EffectModel) -> bool {
    b.host != h.host
        || b.host_meta != h.host_meta
        || b.io != h.io
        || b.pause != h.pause
        || b.inherits != h.inherits
        || b.args != h.args
        || b.done != h.done
        || b.rejection != h.rejection
        || b.scope_bounds != h.scope_bounds
        || b.stages != h.stages
        || b.spawner_struct != h.spawner_struct
        || b.on_spawn != h.on_spawn
        || b.run_flow != h.run_flow
        || b.consts != h.consts
        || b.triggered_by != h.triggered_by
}

// =============================================================================
// Section 3: DAG-Normalized Touched Resolved Stacks
// =============================================================================

fn build_resolved_stacks(
    base: &DomainAtlas,
    head: &DomainAtlas,
    ch: &ChangedSymbols,
) -> ResolvedStacks {
    let mut unchanged_contracts: BTreeMap<String, Vec<String>> = BTreeMap::new();

    // 3a. API / Ingress Entrypoint Stacks
    let mut ep_entries: Vec<(String, Vec<String>)> = Vec::new();
    for (cname, cm) in &head.crates {
        for (epname, ep) in &cm.entrypoints {
            let ep_tag = ch.entrypoints.get(&(cname.clone(), epname.clone())).copied();
            let mut chains: Vec<String> = Vec::new();
            let mut visited: BTreeSet<String> = BTreeSet::new();
            let mut touched = ep_tag.is_some();

            for step in &ep.steps {
                let mut sub_chains = Vec::new();
                let sub_touched = walk_step_chains(
                    head,
                    ch,
                    cname,
                    step,
                    0,
                    &mut visited,
                    &mut sub_chains,
                    ep_tag.is_some(),
                    &mut unchanged_contracts,
                );
                if sub_touched {
                    touched = true;
                }
                if sub_touched || ep_tag.is_some() {
                    chains.extend(sub_chains);
                }
            }

            if touched {
                let mut header = format!("{} {}::{}", ep.kind.as_str(), cname, epname);
                if let Some(t) = ep_tag {
                    header.push(' ');
                    header.push_str(t.badge());
                }
                chains.sort();
                chains.dedup();
                ep_entries.push((header, chains));
            }
        }
    }
    // Also include removed entrypoints
    for (cname, cm) in &base.crates {
        for (epname, ep) in &cm.entrypoints {
            if ch.entrypoints.get(&(cname.clone(), epname.clone())) == Some(&ChangeTag::Removed) {
                ep_entries.push((
                    format!("{} {}::{} [REMOVED]", ep.kind.as_str(), cname, epname),
                    Vec::new(),
                ));
            }
        }
    }

    // 3b. Trigger -> Job -> Downstream Stacks
    let mut trigger_lines: Vec<String> = Vec::new();
    for (cname, cm) in &head.crates {
        for (ename, eff) in &cm.effects {
            let trig_changed = ch
                .trigger_changed_effects
                .contains(&(cname.clone(), ename.clone()));
            let eff_tag = ch.effects.get(&(cname.clone(), ename.clone())).copied();
            if eff.triggered_by.is_empty() || (!trig_changed && eff_tag.is_none()) {
                continue;
            }

            let base_eff = base
                .crates
                .get(cname)
                .and_then(|bc| bc.effects.get(ename));

            // Walk downstream callees of the job
            let mut downstream_chains: Vec<String> = Vec::new();
            let mut visited = BTreeSet::new();
            visited.insert(format!("effect:{cname}::{ename}"));
            for st in &eff.stages {
                for step in &st.steps {
                    walk_step_chains(
                        head,
                        ch,
                        cname,
                        step,
                        1,
                        &mut visited,
                        &mut downstream_chains,
                        true,
                        &mut unchanged_contracts,
                    );
                }
            }
            downstream_chains.sort();
            downstream_chains.dedup();

            // If trigger changed but job body did not, capture the job's own unchanged contract too
            if trig_changed
                && base_eff.is_some_and(|b| b.run_flow == eff.run_flow && b.stages == eff.stages)
            {
                let mut job_notes = Vec::new();
                if let Some(rej) = &eff.rejection {
                    job_notes.push(format!("rejection: {rej}"));
                }
                if !eff.stages.is_empty() {
                    let stages_str: Vec<&str> =
                        eff.stages.iter().map(|s| s.kind.as_str()).collect();
                    job_notes.push(format!("stages: [{}]", stages_str.join(" -> ")));
                }
                if !job_notes.is_empty() {
                    unchanged_contracts
                        .entry(format!("job {cname}::{ename}"))
                        .or_insert(job_notes);
                }
            }

            for trig in &eff.triggered_by {
                let t_changed = base_eff
                    .and_then(|b| {
                        b.triggered_by
                            .iter()
                            .find(|bt| bt.trigger_struct == trig.trigger_struct)
                    })
                    .map(|bt| bt != trig)
                    .unwrap_or(true);
                let t_badge = if t_changed {
                    if base_eff.is_some_and(|b| {
                        b.triggered_by
                            .iter()
                            .any(|bt| bt.trigger_struct == trig.trigger_struct)
                    }) {
                        " [CHANGED]"
                    } else {
                        " [NEW]"
                    }
                } else {
                    ""
                };
                let events_str = if trig.events.is_empty() {
                    trig.subscriber
                        .clone()
                        .unwrap_or_else(|| "*".to_string())
                } else {
                    trig.events.join(" | ")
                };
                let job_badge = eff_tag
                    .filter(|_| {
                        !trig_changed
                            || base_eff
                                .is_none_or(|b| b.run_flow != eff.run_flow || b.stages != eff.stages)
                    })
                    .map(|t| format!(" {}", t.badge()))
                    .unwrap_or_default();
                let head_line = format!(
                    "  {events_str} --[{}{t_badge}]--> {}::{} ({}){job_badge}",
                    trig.trigger_struct,
                    cname,
                    ename,
                    eff.host.as_str()
                );
                trigger_lines.push(head_line);
                for dc in downstream_chains.iter().take(6) {
                    trigger_lines.push(format!("    -> {dc}"));
                }
            }
        }
    }

    // 3c. Process Plan Execution Chains
    let mut plan_lines: Vec<String> = Vec::new();
    let all_plan_names: BTreeSet<&String> = base.plans.keys().chain(head.plans.keys()).collect();
    for pname in all_plan_names {
        let bp = base.plans.get(pname);
        let hp = head.plans.get(pname);
        let plan_changed = ch.plans.contains_key(pname);
        let phase_eff_changed = hp.is_some_and(|p| {
            p.phases.iter().any(|ph| {
                ph.effect.as_ref().is_some_and(|e| {
                    let ec = ph
                        .effect_crate
                        .as_deref()
                        .unwrap_or(p.crate_name.as_str());
                    ch.effects.contains_key(&(ec.to_string(), e.clone()))
                })
            })
        });
        if !plan_changed && !phase_eff_changed {
            continue;
        }

        if let Some(plan) = hp {
            let orch = match (&plan.orchestrator_crate, &plan.orchestrator_effect) {
                (Some(c), Some(e)) => format!(" (orchestrator: {c}::{e})"),
                _ => String::new(),
            };
            let badge = ch
                .plans
                .get(pname)
                .map(|t| format!(" {}", t.badge()))
                .unwrap_or_default();
            plan_lines.push(format!("  plan {pname}{orch}{badge}"));

            let base_phases: BTreeMap<&str, &PlanPhaseModel> = bp
                .map(|p| p.phases.iter().map(|ph| (ph.name.as_str(), ph)).collect())
                .unwrap_or_default();

            let mut downstream_map: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            for ph in &plan.phases {
                for dep in &ph.after {
                    downstream_map
                        .entry(dep.as_str())
                        .or_default()
                        .push(ph.name.as_str());
                }
            }

            for ph in &plan.phases {
                let ph_changed = base_phases.get(ph.name.as_str()) != Some(&ph);
                let eff_changed = ph.effect.as_ref().is_some_and(|e| {
                    let ec = ph
                        .effect_crate
                        .as_deref()
                        .unwrap_or(plan.crate_name.as_str());
                    ch.effects.contains_key(&(ec.to_string(), e.clone()))
                });
                if !ph_changed && !eff_changed {
                    continue;
                }
                let ph_tag = if !base_phases.contains_key(ph.name.as_str()) {
                    "[NEW]"
                } else if ph_changed {
                    "[CHANGED]"
                } else {
                    "[EFFECT CHANGED]"
                };
                let mode = if ph.blocking { "blocking" } else { "async" };
                let eff_ref = match (&ph.effect_crate, &ph.effect) {
                    (Some(c), Some(e)) => format!("{c}::{e}"),
                    (None, Some(e)) => e.clone(),
                    _ => "-".to_string(),
                };
                let up = if ph.after.is_empty() {
                    "(start)".to_string()
                } else {
                    ph.after.join(", ")
                };
                let down = downstream_map
                    .get(ph.name.as_str())
                    .map(|v| v.join(", "))
                    .unwrap_or_else(|| "(end)".to_string());
                plan_lines.push(format!(
                    "    upstream:[{up}] -> {ph_tag} {} ({mode}, {eff_ref}) -> downstream:[{down}]",
                    ph.name
                ));
            }
            if let Some(old_plan) = bp {
                let new_names: BTreeSet<&str> =
                    plan.phases.iter().map(|p| p.name.as_str()).collect();
                for old_ph in &old_plan.phases {
                    if !new_names.contains(old_ph.name.as_str()) {
                        plan_lines.push(format!(
                            "    [REMOVED] phase {} (was after: [{}])",
                            old_ph.name,
                            old_ph.after.join(", ")
                        ));
                    }
                }
            }
        } else {
            plan_lines.push(format!("  plan {pname} [REMOVED]"));
        }
    }

    ResolvedStacks {
        api_stacks: ep_entries,
        trigger_stacks: trigger_lines,
        plan_chains: plan_lines,
        unchanged_contracts,
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_step_chains(
    atlas: &DomainAtlas,
    ch: &ChangedSymbols,
    caller_crate: &str,
    step: &ServiceCallStep,
    depth: usize,
    visited: &mut BTreeSet<String>,
    out_chains: &mut Vec<String>,
    caller_is_changed: bool,
    unchanged_contracts: &mut BTreeMap<String, Vec<String>>,
) -> bool {
    if depth > 4 {
        return false;
    }

    match step.kind {
        ServiceStepKind::SubEffectCall | ServiceStepKind::JobSpawn => {
            let resolved = resolve_effect(atlas, step.target_crate.as_deref(), caller_crate, &step.target);
            let (ecrate, ename) = resolved
                .as_ref()
                .map(|(c, e)| (c.as_str(), e.name.as_str()))
                .unwrap_or((
                    step.target_crate.as_deref().unwrap_or(caller_crate),
                    step.target.as_str(),
                ));
            let key = format!("effect:{ecrate}::{ename}");
            let eff_tag = ch
                .effects
                .get(&(ecrate.to_string(), ename.to_string()))
                .copied();
            let mut label = if step.kind == ServiceStepKind::JobSpawn {
                format!("spawn {ecrate}::{ename}")
            } else {
                format!("{ecrate}::{ename}")
            };

            if let Some((_, eff)) = &resolved {
                let meta = format_effect_inline_meta(eff);
                if !meta.is_empty() {
                    label.push(' ');
                    label.push_str(&meta);
                }
            }
            if let Some(t) = eff_tag {
                label.push(' ');
                label.push_str(t.badge());
            }

            let mut any_touched = eff_tag.is_some();
            if step.kind == ServiceStepKind::JobSpawn {
                if any_touched || caller_is_changed {
                    out_chains.push(label);
                }
                return any_touched;
            }

            if !visited.insert(key.clone()) {
                if any_touched || caller_is_changed {
                    out_chains.push(label);
                }
                return any_touched;
            }

            let mut sub_chains = Vec::new();
            if let Some((_, eff)) = resolved {
                for st in &eff.stages {
                    for s in &st.steps {
                        let st_touched = walk_step_chains(
                            atlas,
                            ch,
                            ecrate,
                            s,
                            depth + 1,
                            visited,
                            &mut sub_chains,
                            caller_is_changed || eff_tag.is_some(),
                            unchanged_contracts,
                        );
                        if st_touched {
                            any_touched = true;
                        }
                    }
                }
            }
            visited.remove(&key);

            if any_touched || caller_is_changed {
                if sub_chains.is_empty() {
                    out_chains.push(label);
                } else {
                    for sc in sub_chains {
                        out_chains.push(format!("{label} -> {sc}"));
                    }
                }
            }
            any_touched
        }
        ServiceStepKind::ServiceCall => {
            let resolved = resolve_service(atlas, step.target_crate.as_deref(), caller_crate, &step.target);
            let (scrate, sname) = resolved
                .as_ref()
                .map(|(c, s)| (c.as_str(), s.name.as_str()))
                .unwrap_or((
                    step.target_crate.as_deref().unwrap_or(caller_crate),
                    step.target.as_str(),
                ));
            let mname = step.method.as_str();
            let key = format!("svc:{scrate}::{sname}::{mname}");
            let m_tag = ch
                .service_methods
                .get(&(scrate.to_string(), sname.to_string(), mname.to_string()))
                .copied();
            let mut label = format!("{scrate}::{sname}::{mname}");
            if let Some(t) = m_tag {
                label.push(' ');
                label.push_str(t.badge());
            }

            let mut any_touched = m_tag.is_some();
            if !visited.insert(key.clone()) {
                if any_touched || caller_is_changed {
                    out_chains.push(label);
                }
                return any_touched;
            }

            let mut sub_chains = Vec::new();
            if let Some((_, svc)) = resolved
                && let Some(m) = svc.operations.get(mname).or_else(|| svc.queries.get(mname))
            {
                if caller_is_changed && m_tag.is_none() {
                    record_service_contract(scrate, sname, m, unchanged_contracts);
                }
                for s in &m.steps {
                    let st_touched = walk_step_chains(
                        atlas,
                        ch,
                        scrate,
                        s,
                        depth + 1,
                        visited,
                        &mut sub_chains,
                        caller_is_changed || m_tag.is_some(),
                        unchanged_contracts,
                    );
                    if st_touched {
                        any_touched = true;
                    }
                }
            }
            visited.remove(&key);

            if any_touched || caller_is_changed {
                if sub_chains.is_empty() {
                    out_chains.push(label);
                } else {
                    for sc in sub_chains {
                        out_chains.push(format!("{label} -> {sc}"));
                    }
                }
            }
            any_touched
        }
        ServiceStepKind::EntityCreate
        | ServiceStepKind::EntityCommand
        | ServiceStepKind::EntityGuard
        | ServiceStepKind::EntityQuery => {
            let resolved = resolve_entity(atlas, step.target_crate.as_deref(), caller_crate, &step.target);
            let (ecrate, ename) = resolved
                .as_ref()
                .map(|(c, e)| (c.as_str(), e.name.as_str()))
                .unwrap_or((
                    step.target_crate.as_deref().unwrap_or(caller_crate),
                    step.target.as_str(),
                ));
            let mname = step.method.as_str();
            let m_tag = ch
                .entity_methods
                .get(&(ecrate.to_string(), ename.to_string(), mname.to_string()))
                .copied();
            let create_tag = if (step.kind == ServiceStepKind::EntityCreate
                || mname.starts_with("create"))
                && ch
                    .entity_created_changed
                    .contains(&(ecrate.to_string(), ename.to_string()))
            {
                ch.entities
                    .get(&(ecrate.to_string(), ename.to_string()))
                    .copied()
                    .or(Some(ChangeTag::Changed))
            } else {
                None
            };
            let tag = m_tag.or(create_tag);

            // If caller changed and this entity command is unchanged, capture its key invariant contract once!
            if caller_is_changed && tag.is_none()
                && let Some((_, ent)) = resolved
            {
                record_entity_method_contract(ecrate, ent, mname, unchanged_contracts);
            }

            if tag.is_some() || caller_is_changed {
                let mut label = format!("{ecrate}::{ename}::{mname}");
                if let Some(t) = tag {
                    label.push(' ');
                    label.push_str(t.badge());
                }
                out_chains.push(label);
            }
            tag.is_some()
        }
        ServiceStepKind::LedgerCall => {
            let tc = step.target_crate.as_deref().unwrap_or(caller_crate);
            let t_tag = ch
                .templates
                .get(&(tc.to_string(), step.method.clone()))
                .or_else(|| ch.templates.get(&(tc.to_string(), step.target.clone())))
                .copied();
            if t_tag.is_some() || caller_is_changed {
                let mut label = format!("ledger {tc}::{}::{}", step.target, step.method);
                if let Some(t) = t_tag {
                    label.push(' ');
                    label.push_str(t.badge());
                }
                out_chains.push(label);
            }
            t_tag.is_some()
        }
        _ => false,
    }
}

fn format_effect_inline_meta(eff: &EffectModel) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut authz_parts: Vec<String> = Vec::new();
    let mut stages: Vec<&str> = Vec::new();
    for st in &eff.stages {
        stages.push(st.kind.as_str());
        for a in &st.authz {
            let mut s = a.kind.clone();
            if let Some(act) = &a.action {
                s.push(':');
                s.push_str(act);
            }
            if !authz_parts.contains(&s) {
                authz_parts.push(s);
            }
        }
    }
    if !authz_parts.is_empty() {
        parts.push(format!("authz:{}", authz_parts.join("+")));
    }
    if !stages.is_empty() {
        parts.push(stages.join("->"));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("[{}]", parts.join(", "))
    }
}

fn record_service_contract(
    scrate: &str,
    sname: &str,
    m: &ServiceMethodModel,
    out: &mut BTreeMap<String, Vec<String>>,
) {
    let mut notes = Vec::new();
    if let Some(rej) = &m.rejection {
        notes.push(format!("rejection: {rej}"));
    }
    for f in &m.flow {
        collect_flow_rejections(f, &mut notes);
    }
    notes.dedup();
    if !notes.is_empty() {
        out.entry(format!("service {scrate}::{sname}::{}", m.name))
            .or_insert(notes);
    }
}

fn record_entity_method_contract(
    ecrate: &str,
    ent: &EntityModel,
    mname: &str,
    out: &mut BTreeMap<String, Vec<String>>,
) {
    let Some(m) = ent
        .commands
        .get(mname)
        .or_else(|| ent.guards.get(mname))
        .or_else(|| ent.factories.get(mname))
    else {
        return;
    };
    let mut notes = Vec::new();
    for idem in &m.idempotent_if {
        notes.push(format!("idempotent_on: {}", format_idem_rule(idem)));
    }
    for g in &m.guards {
        let verb = guard_verb(g);
        notes.push(format!("{verb} {} when {}", g.rejection, g.condition));
    }
    if !m.emitted_events.is_empty() {
        let evs: Vec<&str> = m
            .emitted_events
            .iter()
            .map(|e| e.variant.as_str())
            .collect();
        notes.push(format!("emits: {}", evs.join(", ")));
    }
    if !notes.is_empty() {
        out.entry(format!("entity {ecrate}::{}::{mname}", ent.name))
            .or_insert(notes);
    }
}

fn collect_flow_rejections(stmt: &FlowStmt, out: &mut Vec<String>) {
    match stmt {
        FlowStmt::Reject { err, when } => {
            if let Some(w) = when {
                out.push(format!("reject {err} when {w}"));
            } else {
                out.push(format!("reject {err}"));
            }
        }
        FlowStmt::Fault { err, when } => {
            if let Some(w) = when {
                out.push(format!("fault {err} when {w}"));
            } else {
                out.push(format!("fault {err}"));
            }
        }
        FlowStmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            for s in then_branch.iter().chain(else_branch.iter()) {
                collect_flow_rejections(s, out);
            }
        }
        FlowStmt::Match { arms, .. } => {
            for arm in arms {
                for s in &arm.body {
                    collect_flow_rejections(s, out);
                }
            }
        }
        FlowStmt::For { body, .. } | FlowStmt::Loop { body, .. } => {
            for s in body {
                collect_flow_rejections(s, out);
            }
        }
        _ => {}
    }
}

fn resolve_effect<'a>(
    atlas: &'a DomainAtlas,
    target_crate: Option<&str>,
    fallback_crate: &str,
    name: &str,
) -> Option<(String, &'a EffectModel)> {
    if let Some(tc) = target_crate
        && let Some(e) = atlas.crates.get(tc).and_then(|c| c.effects.get(name))
    {
        return Some((tc.to_string(), e));
    }
    if let Some(e) = atlas
        .crates
        .get(fallback_crate)
        .and_then(|c| c.effects.get(name))
    {
        return Some((fallback_crate.to_string(), e));
    }
    for (cname, cm) in &atlas.crates {
        if let Some(e) = cm.effects.get(name) {
            return Some((cname.clone(), e));
        }
    }
    None
}

fn resolve_service<'a>(
    atlas: &'a DomainAtlas,
    target_crate: Option<&str>,
    fallback_crate: &str,
    name: &str,
) -> Option<(String, &'a archetype_ir::ServiceModel)> {
    if let Some(tc) = target_crate
        && let Some(s) = atlas.crates.get(tc).and_then(|c| c.services.get(name))
    {
        return Some((tc.to_string(), s));
    }
    if let Some(s) = atlas
        .crates
        .get(fallback_crate)
        .and_then(|c| c.services.get(name))
    {
        return Some((fallback_crate.to_string(), s));
    }
    for (cname, cm) in &atlas.crates {
        if let Some(s) = cm.services.get(name) {
            return Some((cname.clone(), s));
        }
    }
    None
}

fn resolve_entity<'a>(
    atlas: &'a DomainAtlas,
    target_crate: Option<&str>,
    fallback_crate: &str,
    name: &str,
) -> Option<(String, &'a EntityModel)> {
    if let Some(tc) = target_crate
        && let Some(e) = atlas.crates.get(tc).and_then(|c| c.entities.get(name))
    {
        return Some((tc.to_string(), e));
    }
    if let Some(e) = atlas
        .crates
        .get(fallback_crate)
        .and_then(|c| c.entities.get(name))
    {
        return Some((fallback_crate.to_string(), e));
    }
    for (cname, cm) in &atlas.crates {
        if let Some(e) = cm.entities.get(name) {
            return Some((cname.clone(), e));
        }
    }
    None
}

// =============================================================================
// Section 4: Deterministic Omission Radar
// =============================================================================

fn compute_omission_radar(
    base: &DomainAtlas,
    base_sm: &SourceMap,
    head: &DomainAtlas,
    head_sm: &SourceMap,
    ch: &ChangedSymbols,
    ctx: &ReviewContext,
) -> Vec<RadarAlert> {
    let mut alerts: Vec<RadarAlert> = Vec::new();

    let has_migration_change = base.migrations != head.migrations
        || ctx
            .changed_repo_files
            .iter()
            .any(|p| p.ends_with(".sql") && p.contains("migration"));

    // 1. BREAKING_EVENT_SCHEMA_NO_MIGRATION (existing EsEvent variants & EsSnapshot structs)
    for (cname, hcm) in &head.crates {
        let Some(bcm) = base.crates.get(cname) else {
            continue;
        };
        for (ename, hent) in &hcm.entities {
            let Some(bent) = bcm.entities.get(ename) else {
                continue;
            };
            let ev_enum_name = hent
                .event_enum
                .as_deref()
                .unwrap_or(ename.as_str());

            for hv in &hent.events {
                let Some(bv) = bent.events.iter().find(|v| v.name == hv.name) else {
                    continue;
                };
                let old_fields: BTreeSet<&str> =
                    bv.fields.iter().map(|f| f.name.as_str()).collect();
                for hf in &hv.fields {
                    if old_fields.contains(hf.name.as_str()) {
                        continue;
                    }
                    let is_opt = is_optional_type(&hf.ty);
                    let has_default = hv
                        .field_serde
                        .get(&hf.name)
                        .is_some_and(|attr| attr.contains("default"));
                    if !is_opt && !has_default {
                        if !has_migration_change {
                            alerts.push(RadarAlert {
                                severity: Severity::High,
                                code: "BREAKING_EVENT_SCHEMA_NO_MIGRATION",
                                message: format!(
                                    "{cname}::{ev_enum_name}::{} added required field `{}: {}` without #[serde(default)] and 0 SQL migrations changed (historical event deserialization will fail)",
                                    hv.name, hf.name, hf.ty
                                ),
                            });
                        } else {
                            alerts.push(RadarAlert {
                                severity: Severity::Info,
                                code: "EVENT_SCHEMA_FIELD_ADDED_WITH_MIGRATION",
                                message: format!(
                                    "{cname}::{ev_enum_name}::{} added required field `{}: {}` without #[serde(default)] (SQL migration present — verify backfill covers existing rows)",
                                    hv.name, hf.name, hf.ty
                                ),
                            });
                        }
                    }
                }
            }

            // Also check EsSnapshot added required fields
            if !bent.snapshot_fields.is_empty() && !hent.snapshot_fields.is_empty() {
                let old_sfields: BTreeSet<&str> = bent
                    .snapshot_fields
                    .iter()
                    .map(|f| f.name.as_str())
                    .collect();
                let snap_name = hent
                    .snapshot_type
                    .as_deref()
                    .unwrap_or("Snapshot");
                for hf in &hent.snapshot_fields {
                    if old_sfields.contains(hf.name.as_str()) {
                        continue;
                    }
                    if !hf.is_optional && !hf.is_default && !is_optional_type(&hf.ty) {
                        alerts.push(RadarAlert {
                            severity: if has_migration_change {
                                Severity::Info
                            } else {
                                Severity::High
                            },
                            code: if has_migration_change {
                                "SNAPSHOT_SCHEMA_FIELD_ADDED_WITH_MIGRATION"
                            } else {
                                "BREAKING_EVENT_SCHEMA_NO_MIGRATION"
                            },
                            message: format!(
                                "{cname}::{snap_name} added required snapshot field `{}: {}` without default",
                                hf.name, hf.ty
                            ),
                        });
                    }
                }
            }
        }
    }

    // 2. BREAKING_GRAPHQL_REQUIRED_INPUT
    for (cname, hcm) in &head.crates {
        let Some(bcm) = base.crates.get(cname) else {
            continue;
        };
        for (gname, hitem) in &hcm.gql_schema {
            if hitem.kind != GqlSchemaKind::Input {
                continue;
            }
            let Some(bitem) = bcm.gql_schema.get(gname) else {
                continue;
            };
            let old_fields: BTreeMap<&str, &str> = bitem
                .fields
                .iter()
                .map(|f| (f.name.as_str(), f.ty.as_str()))
                .collect();
            for hf in &hitem.fields {
                let h_opt = is_optional_type(&hf.ty);
                match old_fields.get(hf.name.as_str()) {
                    None if !h_opt => {
                        alerts.push(RadarAlert {
                            severity: Severity::High,
                            code: "BREAKING_GRAPHQL_REQUIRED_INPUT",
                            message: format!(
                                "{cname}::{gname} added non-optional input field `{}: {}` (breaking for existing API callers)",
                                hf.name, hf.ty
                            ),
                        });
                    }
                    Some(&old_ty) if is_optional_type(old_ty) && !h_opt => {
                        alerts.push(RadarAlert {
                            severity: Severity::High,
                            code: "BREAKING_GRAPHQL_REQUIRED_INPUT",
                            message: format!(
                                "{cname}::{gname}.{} tightened from `{old_ty}` to required `{}`",
                                hf.name, hf.ty
                            ),
                        });
                    }
                    _ => {}
                }
            }
        }
    }

    // 3. TX_IO_OVERLAP (external IO / Cala RPC inside EffectSpawner::on_spawn / AtomicOperation or tx stage)
    for ((cname, ename), tag) in &ch.effects {
        if *tag == ChangeTag::Removed {
            continue;
        }
        let Some(eff) = head.crates.get(cname).and_then(|c| c.effects.get(ename)) else {
            continue;
        };
        let mut io_calls = Vec::new();
        find_io_calls_in_flow(&eff.on_spawn, &mut io_calls);
        if !io_calls.is_empty() {
            alerts.push(RadarAlert {
                severity: Severity::Warn,
                code: "TX_IO_OVERLAP",
                message: format!(
                    "{cname}::{ename} executes external/ledger call inside on_spawn (AtomicOperation tx): {}",
                    io_calls.join(", ")
                ),
            });
        }
        for st in &eff.stages {
            if st.kind == EffectStageKind::Tx {
                for step in &st.steps {
                    if step.kind == ServiceStepKind::ExternalIo {
                        alerts.push(RadarAlert {
                            severity: Severity::Warn,
                            code: "TX_IO_OVERLAP",
                            message: format!(
                                "{cname}::{ename} executes external_io `{}::{}` inside a tx stage",
                                step.target, step.method
                            ),
                        });
                    }
                }
            }
        }
    }

    // 4. TRIGGER_SILENT_DROP_ADDED (changed trigger now drops events with None before reaching job)
    for (cname, ename) in &ch.trigger_changed_effects {
        let Some(heff) = head.crates.get(cname).and_then(|c| c.effects.get(ename)) else {
            continue;
        };
        let beff = base.crates.get(cname).and_then(|c| c.effects.get(ename));
        for htrig in &heff.triggered_by {
            let old_drops = beff
                .and_then(|b| {
                    b.triggered_by
                        .iter()
                        .find(|t| t.trigger_struct == htrig.trigger_struct)
                })
                .map(|b| count_none_returns(&b.flow))
                .unwrap_or(0);
            let new_drops = count_none_returns(&htrig.flow);
            if new_drops > old_drops && beff.is_some() {
                alerts.push(RadarAlert {
                    severity: Severity::Info,
                    code: "TRIGGER_SILENT_DROP_ADDED",
                    message: format!(
                        "{cname}::{} now drops events with `return None` ({} -> {} drop branches) before spawning `{cname}::{ename}` — verify whether bypassed downstream faults/rejections are intentional",
                        htrig.trigger_struct, old_drops, new_drops
                    ),
                });
            }
        }
    }

    // 5. UNCAPTURED_PRODUCTION_FILES
    if !ctx.changed_repo_files.is_empty() {
        let mut covered_files: BTreeSet<&str> = BTreeSet::new();
        for entry in base_sm.entries.values() {
            covered_files.insert(entry.file.as_str());
        }
        for entry in head_sm.entries.values() {
            covered_files.insert(entry.file.as_str());
        }

        let mut uncaptured_logic: Vec<String> = Vec::new();
        let mut uncaptured_wiring = 0usize;
        for path in &ctx.changed_repo_files {
            if !is_production_code_file(path) {
                continue;
            }
            if covered_files.contains(path.as_str()) {
                continue;
            }
            let fname = path.rsplit('/').next().unwrap_or(path.as_str());
            if matches!(
                fname,
                "mod.rs" | "lib.rs" | "main.rs" | "error.rs" | "errors.rs" | "primitives.rs"
            ) {
                uncaptured_wiring += 1;
            } else {
                uncaptured_logic.push(path.clone());
            }
        }
        if !uncaptured_logic.is_empty() {
            let preview: Vec<&str> = uncaptured_logic.iter().take(15).map(|s| s.as_str()).collect();
            let suffix = if uncaptured_logic.len() > 15 {
                format!(" (+{} more)", uncaptured_logic.len() - 15)
            } else {
                String::new()
            };
            let wiring_note = if uncaptured_wiring > 0 {
                format!("; plus {uncaptured_wiring} mod/lib/error wiring files")
            } else {
                String::new()
            };
            alerts.push(RadarAlert {
                severity: Severity::Warn,
                code: "UNCAPTURED_PRODUCTION_FILES",
                message: format!(
                    "{} changed production file(s) outside modeled domain pillars: {}{suffix}{wiring_note}",
                    uncaptured_logic.len(),
                    preview.join(", ")
                ),
            });
        }
    }

    // 6. UNCHANGED_CALLERS_OF_CHANGED_ENTITIES
    for (cname, ename) in &ch.entity_behavior_changed {
        let Some(ent) = head.crates.get(cname).and_then(|c| c.entities.get(ename)) else {
            continue;
        };
        let mut unchanged_callers: BTreeSet<String> = BTreeSet::new();
        for c in &ent.used_by {
            let is_changed = match c.caller_kind.as_str() {
                "service" => {
                    if let Some((svc, method)) = c.caller_name.split_once("::") {
                        ch.service_methods.contains_key(&(
                            c.caller_crate.clone(),
                            svc.to_string(),
                            method.to_string(),
                        ))
                    } else {
                        ch.services
                            .contains_key(&(c.caller_crate.clone(), c.caller_name.clone()))
                    }
                }
                "effect" | "job" => {
                    let eff_name = c
                        .caller_name
                        .split("::")
                        .next()
                        .unwrap_or(c.caller_name.as_str());
                    ch.effects
                        .contains_key(&(c.caller_crate.clone(), eff_name.to_string()))
                }
                "fn" => {
                    if let Some((owner, method)) = c.caller_name.split_once("::") {
                        ch.entity_methods.contains_key(&(
                            c.caller_crate.clone(),
                            owner.to_string(),
                            method.to_string(),
                        ))
                    } else {
                        false
                    }
                }
                _ => false,
            };
            if !is_changed {
                unchanged_callers.insert(format!(
                    "[{}] {}::{}",
                    c.caller_kind, c.caller_crate, c.caller_name
                ));
            }
        }
        if !unchanged_callers.is_empty() {
            let list: Vec<&str> = unchanged_callers.iter().take(10).map(|s| s.as_str()).collect();
            let more = if unchanged_callers.len() > 10 {
                format!(" (+{} more)", unchanged_callers.len() - 10)
            } else {
                String::new()
            };
            alerts.push(RadarAlert {
                severity: Severity::Info,
                code: "UNCHANGED_CALLERS_OF_CHANGED_ENTITIES",
                message: format!(
                    "{cname}::{ename} changed; unchanged callers: {}{more}",
                    list.join(", ")
                ),
            });
        }
    }

    // 7. SIBLING_GRAPHQL_PROJECTIONS
    // Group changed GQL schema items by domain_type or item name, then check other servers for unchanged siblings
    let mut changed_gql_by_key: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for ((cname, gname), tag) in &ch.gql_schema {
        if *tag == ChangeTag::Removed {
            continue;
        }
        let key = head
            .crates
            .get(cname)
            .and_then(|c| c.gql_schema.get(gname))
            .and_then(|i| i.domain_type.clone())
            .unwrap_or_else(|| gname.clone());
        changed_gql_by_key
            .entry(key)
            .or_default()
            .insert(cname.clone());
    }
    for (type_key, changed_servers) in changed_gql_by_key {
        let mut unchanged_servers: BTreeSet<String> = BTreeSet::new();
        for (cname, cm) in &head.crates {
            if changed_servers.contains(cname) || cm.gql_schema.is_empty() {
                continue;
            }
            let has_sibling = cm.gql_schema.values().any(|item| {
                item.name == type_key
                    || item.domain_type.as_deref() == Some(type_key.as_str())
            });
            if has_sibling {
                unchanged_servers.insert(cname.clone());
            }
        }
        if !unchanged_servers.is_empty() {
            alerts.push(RadarAlert {
                severity: Severity::Info,
                code: "SIBLING_GRAPHQL_PROJECTIONS",
                message: format!(
                    "`{type_key}` changed in [{}], unchanged in sibling server(s): [{}]",
                    changed_servers.into_iter().collect::<Vec<_>>().join(", "),
                    unchanged_servers.into_iter().collect::<Vec<_>>().join(", ")
                ),
            });
        }
    }

    // 8. DAG_PEERS_UNGATED
    for (pname, hplan) in &head.plans {
        let Some(bplan) = base.plans.get(pname) else {
            continue;
        };
        let old_phase_names: BTreeSet<&str> =
            bplan.phases.iter().map(|p| p.name.as_str()).collect();
        for ph in &hplan.phases {
            if !ph.blocking || old_phase_names.contains(ph.name.as_str()) {
                continue;
            }
            // Newly added blocking gate phase `ph`!
            let gated_direct: Vec<&PlanPhaseModel> = hplan
                .phases
                .iter()
                .filter(|other| other.after.contains(&ph.name))
                .collect();
            if gated_direct.is_empty() {
                continue;
            }
            let reachable_from_gate = transitive_downstream(hplan, &ph.name);
            let gate_upstreams: BTreeSet<&str> = ph.after.iter().map(|s| s.as_str()).collect();

            // Peer phases: not the gate itself, not transitively gated by it, and not an upstream ancestor of it
            let gate_ancestors = transitive_upstream(hplan, &ph.name);
            let ungated_peers: Vec<&str> = hplan
                .phases
                .iter()
                .filter(|other| {
                    other.name != ph.name
                        && !reachable_from_gate.contains(other.name.as_str())
                        && !gate_ancestors.contains(other.name.as_str())
                        && (gate_upstreams.is_empty()
                            || other.after.is_empty()
                            || other
                                .after
                                .iter()
                                .any(|a| gate_upstreams.contains(a.as_str())))
                })
                .map(|p| p.name.as_str())
                .collect();

            if !ungated_peers.is_empty() {
                let gated_names: Vec<&str> =
                    gated_direct.iter().map(|p| p.name.as_str()).collect();
                alerts.push(RadarAlert {
                    severity: Severity::Info,
                    code: "DAG_PEERS_UNGATED",
                    message: format!(
                        "plan `{pname}` added blocking gate `{}` gating [{}]; parallel peer phase(s) remain ungated: [{}]",
                        ph.name,
                        gated_names.join(", "),
                        ungated_peers.join(", ")
                    ),
                });
            }
        }
    }

    // 9. SIBLING_EVENT_CONSUMERS (unchanged subscribers/triggers on public events whose trigger changed)
    if !ch.trigger_changed_effects.is_empty() {
        let mut changed_by_event: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (cname, ename) in &ch.trigger_changed_effects {
            let Some(eff) = head.crates.get(cname).and_then(|c| c.effects.get(ename)) else {
                continue;
            };
            for trig in &eff.triggered_by {
                for ev in &trig.events {
                    changed_by_event
                        .entry(ev.clone())
                        .or_default()
                        .insert(format!("{cname}::{ename}"));
                }
            }
        }
        for (ev, changed_jobs) in changed_by_event {
            let ev_enum = ev.split("::").next().unwrap_or("");
            let mut unchanged_consumers: BTreeSet<String> = BTreeSet::new();
            for (cname, cm) in &head.crates {
                for (ename, eff) in &cm.effects {
                    if ch
                        .trigger_changed_effects
                        .contains(&(cname.clone(), ename.clone()))
                        || ch.effects.contains_key(&(cname.clone(), ename.clone()))
                    {
                        continue;
                    }
                    let listens = eff.triggered_by.iter().any(|t| {
                        t.events.iter().any(|e| e == &ev)
                            || (t.events.is_empty()
                                && t.subscriber
                                    .as_deref()
                                    .is_some_and(|s| s.contains(ev_enum)))
                    });
                    if listens {
                        unchanged_consumers.insert(format!("[job] {cname}::{ename}"));
                    }
                }
                for (epname, ep) in &cm.entrypoints {
                    if ch.entrypoints.contains_key(&(cname.clone(), epname.clone())) {
                        continue;
                    }
                    if ep.events.iter().any(|e| e == &ev) {
                        unchanged_consumers
                            .insert(format!("[{}] {cname}::{epname}", ep.kind.as_str()));
                    }
                }
            }
            if !unchanged_consumers.is_empty() {
                let list: Vec<&str> = unchanged_consumers
                    .iter()
                    .take(10)
                    .map(|s| s.as_str())
                    .collect();
                let more = if unchanged_consumers.len() > 10 {
                    format!(" (+{} more)", unchanged_consumers.len() - 10)
                } else {
                    String::new()
                };
                alerts.push(RadarAlert {
                    severity: Severity::Info,
                    code: "SIBLING_EVENT_CONSUMERS",
                    message: format!(
                        "`{ev}` trigger(s) changed in [{}]; unchanged sibling consumer(s): {}{more}",
                        changed_jobs.into_iter().collect::<Vec<_>>().join(", "),
                        list.join(", ")
                    ),
                });
            }
        }
    }

    alerts.sort();
    alerts.dedup();
    alerts
}

fn transitive_downstream<'a>(plan: &'a ProcessPlanModel, start: &str) -> BTreeSet<&'a str> {
    let mut visited = BTreeSet::new();
    let mut stack = vec![start];
    while let Some(cur) = stack.pop() {
        for ph in &plan.phases {
            if ph.after.iter().any(|d| d == cur) && visited.insert(ph.name.as_str()) {
                stack.push(ph.name.as_str());
            }
        }
    }
    visited
}

fn transitive_upstream<'a>(plan: &'a ProcessPlanModel, start: &str) -> BTreeSet<&'a str> {
    let by_name: BTreeMap<&str, &PlanPhaseModel> = plan
        .phases
        .iter()
        .map(|p| (p.name.as_str(), p))
        .collect();
    let mut visited = BTreeSet::new();
    let mut stack = vec![start];
    while let Some(cur) = stack.pop() {
        if let Some(ph) = by_name.get(cur) {
            for dep in &ph.after {
                if let Some(dep_ph) = by_name.get(dep.as_str())
                    && visited.insert(dep_ph.name.as_str())
                {
                    stack.push(dep_ph.name.as_str());
                }
            }
        }
    }
    visited
}

fn is_optional_type(ty: &str) -> bool {
    let t = ty.trim();
    t.starts_with("Option<") || t.starts_with("Option <") || t.starts_with("MaybeUndefined<")
}

fn find_io_calls_in_flow(stmts: &[FlowStmt], out: &mut Vec<String>) {
    for stmt in stmts {
        match stmt {
            FlowStmt::Call { expr } | FlowStmt::Computes { expr, .. } => {
                if looks_like_tx_io_call(expr) && !out.contains(expr) {
                    out.push(expr.clone());
                }
            }
            FlowStmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                find_io_calls_in_flow(then_branch, out);
                find_io_calls_in_flow(else_branch, out);
            }
            FlowStmt::Match { arms, .. } => {
                for arm in arms {
                    find_io_calls_in_flow(&arm.body, out);
                }
            }
            FlowStmt::For { body, .. } | FlowStmt::Loop { body, .. } => {
                find_io_calls_in_flow(body, out);
            }
            _ => {}
        }
    }
}

fn looks_like_tx_io_call(expr: &str) -> bool {
    let lower = expr.to_ascii_lowercase();
    // Skip pure job-spawner calls (spawn_in_op / spawn_with_key / spawn_job)
    if lower.contains("spawn_in_op")
        || lower.contains("spawn_job")
        || lower.contains("spawn_with")
        || lower.contains("op.tx")
    {
        return false;
    }
    lower.contains("cala.")
        || lower.contains("self.cala")
        || lower.contains("ledger.")
        || lower.contains("http_client")
        || lower.contains("client.")
        || lower.contains("rpc.")
        || lower.contains("external_io")
        || lower.contains("post_transaction")
        || lower.contains("get_balance")
        || lower.contains("balances().")
        || lower.contains("effective_balances")
}

fn count_none_returns(stmts: &[FlowStmt]) -> usize {
    let mut n = 0;
    for stmt in stmts {
        match stmt {
            FlowStmt::Return { expr } => {
                let t = expr.trim();
                if t == "None" || t == "Ok(None)" || t == "Ok (None)" {
                    n += 1;
                }
            }
            FlowStmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                n += count_none_returns(then_branch);
                n += count_none_returns(else_branch);
            }
            FlowStmt::Match { arms, .. } => {
                for arm in arms {
                    n += count_none_returns(&arm.body);
                }
            }
            FlowStmt::For { body, .. } | FlowStmt::Loop { body, .. } => {
                n += count_none_returns(body);
            }
            _ => {}
        }
    }
    n
}

fn classify_repo_files(files: &[String]) -> (usize, usize) {
    let mut prod = 0;
    let mut excl = 0;
    for f in files {
        if is_production_code_file(f) {
            prod += 1;
        } else {
            excl += 1;
        }
    }
    (prod, excl)
}

fn is_production_code_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    // Exclude tests, benches, examples, fixtures, snapshots, CI, docs, UI
    if lower.contains("/tests/")
        || lower.starts_with("tests/")
        || lower.contains("/benches/")
        || lower.contains("/examples/")
        || lower.contains("/fixtures/")
        || lower.contains("/snapshots/")
        || lower.contains("/test_")
        || lower.ends_with("_test.rs")
        || lower.ends_with("_tests.rs")
        || lower.ends_with("tests.rs")
        || lower.contains(".sqlx/")
        || lower.starts_with("bats/")
        || lower.starts_with("docs/")
        || lower.starts_with("ui/")
        || lower.starts_with("web/")
        || lower.starts_with(".github/")
        || lower.starts_with("infra/")
        || lower.starts_with("scripts/")
        || lower.starts_with("e2e/")
        || lower.contains("/e2e/")
        || lower.contains("/testing/")
        || lower.contains("test-utils")
        || lower.contains("test_utils")
        || lower.contains("test-helpers")
    {
        return false;
    }
    lower.ends_with(".rs")
        || lower.ends_with(".sql")
        || lower.ends_with(".graphql")
        || lower.ends_with(".gql")
}
