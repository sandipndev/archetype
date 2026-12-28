use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::flows::{
    FlowDiffStatus, FlowDiffSummary, FlowEdge, FlowEdgeKind, FlowGraph, FlowNode, FlowNodeKind,
    PlanPhase, ProcessPlan, SpecOverlay, build_flow_graph, build_flow_graph_with_overlay,
};

#[derive(Debug, Deserialize)]
struct ReviewBundleSlim {
    #[serde(default)]
    spec_diffs: Vec<SpecDiffEntry>,
}

#[derive(Debug, Deserialize)]
struct SpecDiffEntry {
    rel_path: String,
    pillar: String,
    change: String, // "new" | "changed" | "removed"
    #[serde(default)]
    diff_body: String,
}

/// Build a unified base-vs-head FlowGraph diff for a PR / Commit review.
/// Works on all cached reviews without recompiling by applying `review.json`'s `spec_diffs`
/// onto `base/`, extracting both base and head flow graphs, and annotating every node, edge,
/// and plan phase with `Added` / `Removed` / `Modified`.
pub fn build_review_flow_diff(base_dir: &Path, review_dir: &Path) -> Result<FlowGraph> {
    let rev_raw = std::fs::read_to_string(review_dir.join("review.json"))
        .with_context(|| format!("missing review.json in {}", review_dir.display()))?;
    let review: ReviewBundleSlim = serde_json::from_str(&rev_raw)?;

    let base_graph = build_flow_graph(base_dir)?;

    if review.spec_diffs.is_empty() {
        return Ok(FlowGraph {
            nodes: base_graph.nodes,
            edges: base_graph.edges,
            plans: base_graph.plans,
            diff_summary: Some(FlowDiffSummary::default()),
        });
    }

    let mut overlay = SpecOverlay::default();
    let mut modified_node_ids: HashSet<String> = HashSet::new();

    for d in &review.spec_diffs {
        let rel = d.rel_path.clone();
        track_changed_service_or_effect(&rel, &mut overlay);

        match d.change.as_str() {
            "removed" => {
                if rel.starts_with("services/")
                    && let Ok(base_text) = std::fs::read_to_string(base_dir.join(&rel))
                {
                    collect_all_service_ops(&rel, &base_text, &mut overlay.changed_service_ops);
                    collect_all_service_ops(&rel, &base_text, &mut overlay.removed_service_ops);
                }
                overlay.files.insert(rel, None);
            }
            "new" => {
                let head_text = extract_new_file_from_diff(&d.diff_body);
                if rel.starts_with("services/") {
                    collect_all_service_ops(&rel, &head_text, &mut overlay.changed_service_ops);
                }
                overlay.files.insert(rel.clone(), Some(head_text));
                overlay
                    .added_by_pillar
                    .entry(d.pillar.clone())
                    .or_default()
                    .push(rel);
            }
            _ => {
                let base_text =
                    std::fs::read_to_string(base_dir.join(&rel)).unwrap_or_default();
                let patched = apply_unified_diff(&base_text, &d.diff_body);
                collect_modified_symbol_ids(
                    &rel,
                    &base_text,
                    &patched,
                    &d.diff_body,
                    &mut modified_node_ids,
                    &mut overlay.changed_service_ops,
                    &mut overlay.removed_service_ops,
                );
                overlay.files.insert(rel, Some(patched));
            }
        }
    }

    let head_graph = build_flow_graph_with_overlay(base_dir, Some(&overlay))?;

    Ok(diff_flow_graphs(base_graph, head_graph, &modified_node_ids))
}

fn track_changed_service_or_effect(rel_path: &str, overlay: &mut SpecOverlay) {
    let parts: Vec<&str> = rel_path.split('/').collect();
    if parts.len() < 3 {
        return;
    }
    let Some(stem) = parts[2].strip_suffix(".spec") else {
        return;
    };
    if stem.starts_with('_') {
        return;
    }
    match parts[0] {
        "services" => {
            overlay
                .changed_services
                .insert(format!("{}::{stem}", parts[1]));
        }
        "effects" => {
            overlay
                .changed_effects
                .insert(format!("{}::{stem}", parts[1]));
        }
        _ => {}
    }
}

fn diff_flow_graphs(
    base: FlowGraph,
    head: FlowGraph,
    explicitly_modified_nodes: &HashSet<String>,
) -> FlowGraph {
    let base_nodes: BTreeMap<String, FlowNode> =
        base.nodes.into_iter().map(|n| (n.id.clone(), n)).collect();
    let head_nodes: BTreeMap<String, FlowNode> =
        head.nodes.into_iter().map(|n| (n.id.clone(), n)).collect();

    // 1. Diff edges first so we know which nodes had outgoing/incident edges added or removed
    let base_edges: BTreeMap<EdgeKey, FlowEdge> = base
        .edges
        .into_iter()
        .map(|e| (edge_key(&e), e))
        .collect();
    let head_edges: BTreeMap<EdgeKey, FlowEdge> = head
        .edges
        .into_iter()
        .map(|e| (edge_key(&e), e))
        .collect();

    let mut merged_edges: Vec<FlowEdge> = Vec::new();
    let mut nodes_with_edge_changes: HashSet<String> = HashSet::new();
    let mut added_edges = 0usize;
    let mut removed_edges = 0usize;

    for (k, mut he) in head_edges.clone() {
        if !base_edges.contains_key(&k) {
            he.diff = Some(FlowDiffStatus::Added);
            added_edges += 1;
            nodes_with_edge_changes.insert(he.from.clone());
        }
        merged_edges.push(he);
    }
    for (k, mut be) in base_edges {
        if !head_edges.contains_key(&k) {
            be.diff = Some(FlowDiffStatus::Removed);
            removed_edges += 1;
            nodes_with_edge_changes.insert(be.from.clone());
            merged_edges.push(be);
        }
    }

    // 2. Diff nodes
    let mut merged_nodes: BTreeMap<String, FlowNode> = BTreeMap::new();
    let mut changed_node_ids: BTreeSet<String> = BTreeSet::new();
    let mut added_nodes = 0usize;
    let mut removed_nodes = 0usize;
    let mut modified_nodes = 0usize;

    for (id, mut hn) in head_nodes.clone() {
        match base_nodes.get(&id) {
            None => {
                hn.diff = Some(FlowDiffStatus::Added);
                added_nodes += 1;
                changed_node_ids.insert(id.clone());
            }
            Some(bn) => {
                if explicitly_modified_nodes.contains(&id) || bn.detail != hn.detail {
                    hn.diff = Some(FlowDiffStatus::Modified);
                    modified_nodes += 1;
                    changed_node_ids.insert(id.clone());
                }
            }
        }
        merged_nodes.insert(id, hn);
    }

    for (id, mut bn) in base_nodes {
        if !head_nodes.contains_key(&id) {
            bn.diff = Some(FlowDiffStatus::Removed);
            removed_nodes += 1;
            changed_node_ids.insert(id.clone());
            merged_nodes.insert(id, bn);
        }
    }

    // 3. Diff ProcessPlans
    let base_plans: HashMap<String, ProcessPlan> =
        base.plans.into_iter().map(|p| (p.id.clone(), p)).collect();
    let head_plans: HashMap<String, ProcessPlan> =
        head.plans.into_iter().map(|p| (p.id.clone(), p)).collect();
    let mut merged_plans: Vec<ProcessPlan> = Vec::new();

    for (pid, mut hp) in head_plans.clone() {
        let mut plan_changed = false;
        if let Some(bp) = base_plans.get(&pid) {
            let base_phase_map: HashMap<&str, &PlanPhase> =
                bp.phases.iter().map(|ph| (ph.name.as_str(), ph)).collect();
            let head_phase_names: HashSet<String> =
                hp.phases.iter().map(|ph| ph.name.clone()).collect();
            for ph in &mut hp.phases {
                match base_phase_map.get(ph.name.as_str()) {
                    None => {
                        ph.diff = Some(FlowDiffStatus::Added);
                        plan_changed = true;
                    }
                    Some(bph) => {
                        if bph.blocking != ph.blocking
                            || bph.after != ph.after
                            || bph.target_job_id != ph.target_job_id
                        {
                            ph.diff = Some(FlowDiffStatus::Modified);
                            plan_changed = true;
                        }
                    }
                }
            }
            for bph in &bp.phases {
                if !head_phase_names.contains(&bph.name) {
                    let mut rem = bph.clone();
                    rem.diff = Some(FlowDiffStatus::Removed);
                    hp.phases.push(rem);
                    plan_changed = true;
                }
            }
        } else {
            for ph in &mut hp.phases {
                ph.diff = Some(FlowDiffStatus::Added);
            }
            plan_changed = true;
        }
        if plan_changed {
            changed_node_ids.insert(pid.clone());
            if let Some(pn) = merged_nodes.get_mut(&pid)
                && pn.diff.is_none()
            {
                pn.diff = Some(FlowDiffStatus::Modified);
                modified_nodes += 1;
            }
        }
        merged_plans.push(hp);
    }
    for (pid, mut bp) in base_plans {
        if !head_plans.contains_key(&pid) {
            for ph in &mut bp.phases {
                ph.diff = Some(FlowDiffStatus::Removed);
            }
            changed_node_ids.insert(pid);
            merged_plans.push(bp);
        }
    }
    merged_plans.sort_by(|a, b| a.name.cmp(&b.name));

    // 4. Compute affected_root_ids: walk upstream & downstream from all changed nodes/edges
    let mut adj_in: HashMap<&str, Vec<&FlowEdge>> = HashMap::new();
    let mut adj_out: HashMap<&str, Vec<&FlowEdge>> = HashMap::new();
    for e in &merged_edges {
        adj_in.entry(e.to.as_str()).or_default().push(e);
        adj_out.entry(e.from.as_str()).or_default().push(e);
    }

    let mut seeds: BTreeSet<String> = changed_node_ids.clone();
    seeds.extend(nodes_with_edge_changes);

    let mut affected_roots: BTreeSet<String> = BTreeSet::new();
    // Upstream BFS (up to 5 hops so Entity -> Service -> Effect -> GraphQL Mutation / Job / Plan is reached)
    let mut visited_up: HashMap<String, usize> = HashMap::new();
    let mut q_up: VecDeque<(String, usize)> = VecDeque::new();
    for s in &seeds {
        visited_up.insert(s.clone(), 0);
        q_up.push_back((s.clone(), 0));
    }
    while let Some((cur, depth)) = q_up.pop_front() {
        if let Some(node) = merged_nodes.get(&cur)
            && is_flow_root_kind(node.kind)
        {
            affected_roots.insert(cur.clone());
        }
        if depth >= 5 {
            continue;
        }
        if let Some(incs) = adj_in.get(cur.as_str()) {
            for e in incs {
                // Skip traversing through read-only queries unless the query edge itself changed
                if e.kind == FlowEdgeKind::Queries && e.diff.is_none() && depth > 0 {
                    continue;
                }
                if !visited_up.contains_key(&e.from) {
                    visited_up.insert(e.from.clone(), depth + 1);
                    q_up.push_back((e.from.clone(), depth + 1));
                }
            }
        }
    }

    // Downstream BFS (up to 2 hops across async boundaries so emitted PublicEvents & consuming Jobs/Subs are included)
    let mut visited_dn: HashMap<String, usize> = HashMap::new();
    let mut q_dn: VecDeque<(String, usize)> = VecDeque::new();
    for s in &seeds {
        visited_dn.insert(s.clone(), 0);
        q_dn.push_back((s.clone(), 0));
    }
    while let Some((cur, depth)) = q_dn.pop_front() {
        if let Some(node) = merged_nodes.get(&cur)
            && is_flow_root_kind(node.kind)
        {
            affected_roots.insert(cur.clone());
        }
        if depth >= 2 {
            continue;
        }
        if let Some(outs) = adj_out.get(cur.as_str()) {
            for e in outs {
                if !matches!(
                    e.kind,
                    FlowEdgeKind::Emits | FlowEdgeKind::Consumes | FlowEdgeKind::Spawns
                ) && e.diff.is_none()
                {
                    continue;
                }
                if !visited_dn.contains_key(&e.to) {
                    visited_dn.insert(e.to.clone(), depth + 1);
                    q_dn.push_back((e.to.clone(), depth + 1));
                }
            }
        }
    }

    // Also include directly changed Effects/Entities/Services if no ingress/job/event wraps them
    for cid in &changed_node_ids {
        if let Some(n) = merged_nodes.get(cid)
            && matches!(
                n.kind,
                FlowNodeKind::Effect | FlowNodeKind::Entity | FlowNodeKind::ServiceOp
            )
        {
            affected_roots.insert(cid.clone());
        }
    }

    let summary = FlowDiffSummary {
        changed_node_ids: changed_node_ids.into_iter().collect(),
        affected_root_ids: affected_roots.into_iter().collect(),
        added_nodes,
        removed_nodes,
        modified_nodes,
        added_edges,
        removed_edges,
    };

    FlowGraph {
        nodes: merged_nodes.into_values().collect(),
        edges: merged_edges,
        plans: merged_plans,
        diff_summary: Some(summary),
    }
}

fn is_flow_root_kind(k: FlowNodeKind) -> bool {
    matches!(
        k,
        FlowNodeKind::GqlMutation
            | FlowNodeKind::GqlQuery
            | FlowNodeKind::GqlSubscription
            | FlowNodeKind::HttpRoute
            | FlowNodeKind::Job
            | FlowNodeKind::PublicEvent
            | FlowNodeKind::Plan
    )
}

type EdgeKey = (String, String, &'static str, String);

fn edge_key(e: &FlowEdge) -> EdgeKey {
    let k = match e.kind {
        FlowEdgeKind::Calls => "calls",
        FlowEdgeKind::Mutates => "mutates",
        FlowEdgeKind::Queries => "queries",
        FlowEdgeKind::PostsLedger => "posts_ledger",
        FlowEdgeKind::Spawns => "spawns",
        FlowEdgeKind::Emits => "emits",
        FlowEdgeKind::Consumes => "consumes",
        FlowEdgeKind::ExternalIo => "external_io",
        FlowEdgeKind::PlanPhase => "plan_phase",
    };
    (
        e.from.clone(),
        e.to.clone(),
        k,
        e.label.clone().unwrap_or_default(),
    )
}

fn extract_new_file_from_diff(diff_body: &str) -> String {
    let mut out = Vec::new();
    for line in diff_body.lines() {
        if line.starts_with("+++ ") || line.starts_with("--- ") || line.starts_with("@@ ") {
            continue;
        }
        if let Some(rest) = line.strip_prefix('+') {
            out.push(rest);
        } else if let Some(rest) = line.strip_prefix(' ') {
            out.push(rest);
        }
    }
    out.join("\n")
}

/// Apply standard unified diff hunks (`@@ -old_start,old_len +new_start,new_len @@`) to `base`.
pub(crate) fn apply_unified_diff(base: &str, diff_body: &str) -> String {
    let base_lines: Vec<&str> = base.lines().collect();
    let mut out: Vec<String> = Vec::with_capacity(base_lines.len() + 16);
    let mut cursor: usize = 0; // 0-based index into base_lines

    let diff_lines: Vec<&str> = diff_body.lines().collect();
    let mut i = 0;
    while i < diff_lines.len() {
        let line = diff_lines[i];
        if let Some((old_start_1, _old_count)) = parse_hunk_header(line) {
            let target_idx = old_start_1.saturating_sub(1).min(base_lines.len());
            while cursor < target_idx {
                out.push(base_lines[cursor].to_string());
                cursor += 1;
            }
            i += 1;
            while i < diff_lines.len() && !diff_lines[i].starts_with("@@ ") {
                let dl = diff_lines[i];
                if dl.starts_with("\\ No newline") {
                    i += 1;
                    continue;
                }
                if let Some(rest) = dl.strip_prefix('+') {
                    out.push(rest.to_string());
                } else if dl.starts_with('-') {
                    if cursor < base_lines.len() {
                        cursor += 1;
                    }
                } else if let Some(rest) = dl.strip_prefix(' ') {
                    if cursor < base_lines.len() {
                        out.push(base_lines[cursor].to_string());
                        cursor += 1;
                    } else {
                        out.push(rest.to_string());
                    }
                }
                i += 1;
            }
        } else {
            i += 1;
        }
    }

    while cursor < base_lines.len() {
        out.push(base_lines[cursor].to_string());
        cursor += 1;
    }

    out.join("\n")
}

fn parse_hunk_header(line: &str) -> Option<(usize, usize)> {
    // Format: @@ -14,7 +14,7 @@
    let rest = line.strip_prefix("@@ -")?;
    let old_part = rest.split_whitespace().next()?;
    if let Some((s, c)) = old_part.split_once(',') {
        Some((s.parse().ok()?, c.parse().ok()?))
    } else {
        Some((old_part.parse().ok()?, 1))
    }
}

fn collect_all_service_ops(rel_path: &str, text: &str, out: &mut HashSet<String>) {
    let parts: Vec<&str> = rel_path.split('/').collect();
    if parts.len() < 3 {
        return;
    }
    let Some(svc_name) = parts[2].strip_suffix(".spec") else {
        return;
    };
    let crate_name = parts[1];
    for line in text.lines() {
        if line.starts_with(' ') {
            continue;
        }
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("op ").or_else(|| t.strip_prefix("query "))
            && let Some(op_name) = rest.split('(').next().map(str::trim)
            && !op_name.is_empty()
        {
            out.insert(format!("{crate_name}::{svc_name}::{op_name}"));
        }
    }
}

/// Identify exact FlowNode IDs whose spec blocks were modified by diff hunks in a `changed` file.
fn collect_modified_symbol_ids(
    rel_path: &str,
    base_text: &str,
    head_text: &str,
    diff_body: &str,
    out: &mut HashSet<String>,
    changed_service_ops: &mut HashSet<String>,
    removed_service_ops: &mut HashSet<String>,
) {
    let parts: Vec<&str> = rel_path.split('/').collect();
    if parts.is_empty() {
        return;
    }

    // Whole-file single-symbol specs
    if parts.len() >= 3
        && let Some(stem) = parts[2].strip_suffix(".spec")
        && !stem.starts_with('_')
    {
        match parts[0] {
            "entities" => {
                out.insert(format!("entity:{}::{stem}", parts[1]));
                return;
            }
            "effects" => {
                out.insert(format!("effect:{}::{stem}", parts[1]));
                return;
            }
            "jobs" => {
                out.insert(format!("job:{}::{stem}", parts[1]));
                return;
            }
            _ => {}
        }
    }

    // Collect 1-based head line numbers for additions vs deletions so a block deleted right above
    // an untouched sibling never falsely flags the sibling as modified.
    let (added_lines, deleted_at_lines) = collect_changed_head_line_numbers(diff_body);
    if added_lines.is_empty() && deleted_at_lines.is_empty() {
        return;
    }
    let line_modifies_block = |line_no: usize, block_start: usize| -> bool {
        added_lines.contains(&line_no)
            || (line_no > block_start && deleted_at_lines.contains(&line_no))
    };

    // Multi-symbol files: services/*.spec, graphql/*/*.spec, events/*.spec
    if parts[0] == "services"
        && parts.len() >= 3
        && let Some(svc_name) = parts[2].strip_suffix(".spec")
    {
        let crate_name = parts[1];
        let mut base_ops = HashSet::new();
        collect_all_service_ops(rel_path, base_text, &mut base_ops);
        let mut head_ops = HashSet::new();
        collect_all_service_ops(rel_path, head_text, &mut head_ops);
        // Any op added or removed in this service is a changed_service_op
        for op_key in base_ops.difference(&head_ops) {
            changed_service_ops.insert(op_key.clone());
            removed_service_ops.insert(op_key.clone());
        }
        for op_key in head_ops.difference(&base_ops) {
            changed_service_ops.insert(op_key.clone());
        }

        let mut current_op: Option<(String, usize)> = None;
        for (idx0, line) in head_text.lines().enumerate() {
            let line_no = idx0 + 1;
            let indent = line.len() - line.trim_start().len();
            let t = line.trim();
            if indent == 0 {
                if let Some(rest) = t.strip_prefix("op ").or_else(|| t.strip_prefix("query ")) {
                    current_op = rest
                        .split('(')
                        .next()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|s| (s.to_string(), line_no));
                } else if !t.is_empty() {
                    current_op = None;
                }
            }
            if let Some((ref op, start)) = current_op
                && line_modifies_block(line_no, start)
            {
                out.insert(format!("service_op:{crate_name}::{svc_name}::{op}"));
                changed_service_ops.insert(format!("{crate_name}::{svc_name}::{op}"));
            }
        }
    } else if parts[0] == "graphql" && parts.len() >= 3 {
        let server_name = parts[1];
        let mut current_id: Option<(String, usize)> = None;
        for (idx0, line) in head_text.lines().enumerate() {
            let line_no = idx0 + 1;
            let t = line.trim();
            if !line.starts_with(' ') && !t.is_empty() && !t.starts_with('#') {
                current_id = None;
                for kw in ["gql_mutation", "gql_query", "gql_subscription", "http_route"] {
                    if let Some(rest) = t.strip_prefix(&format!("{kw} ")) {
                        let name = rest
                            .trim_end_matches(':')
                            .split('(')
                            .next()
                            .unwrap_or("")
                            .trim();
                        if !name.is_empty() {
                            current_id = Some((format!("{kw}:{server_name}::{name}"), line_no));
                        }
                        break;
                    }
                }
            }
            if let Some((ref id, start)) = current_id
                && line_modifies_block(line_no, start)
            {
                out.insert(id.clone());
            }
        }
    } else if parts[0] == "events" {
        let mut family = String::new();
        let mut current_event: Option<(String, usize)> = None;
        for (idx0, line) in head_text.lines().enumerate() {
            let line_no = idx0 + 1;
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("public_events ") {
                family = rest.trim().to_string();
            } else if !line.starts_with(' ')
                && let Some(rest) = t.strip_prefix("event ")
            {
                current_event = Some((rest.trim().trim_end_matches(':').to_string(), line_no));
            }
            if !family.is_empty()
                && let Some((ref ev, start)) = current_event
                && line_modifies_block(line_no, start)
            {
                out.insert(format!("event:{family}::{ev}"));
            }
        }
    }
}

fn collect_changed_head_line_numbers(diff_body: &str) -> (HashSet<usize>, HashSet<usize>) {
    let mut added = HashSet::new();
    let mut deleted_at = HashSet::new();
    let mut head_line: usize = 0;

    for raw in diff_body.lines() {
        if raw.starts_with("@@ ") {
            if let Some(plus_part) = raw.split('+').nth(1)
                && let Some(num_str) = plus_part.split([',', ' ']).next()
                && let Ok(n) = num_str.parse::<usize>()
            {
                head_line = n;
            }
            continue;
        }
        if raw.starts_with('+') {
            added.insert(head_line);
            head_line += 1;
        } else if raw.starts_with('-') {
            deleted_at.insert(head_line);
        } else if raw.starts_with(' ') {
            head_line += 1;
        }
    }
    (added, deleted_at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diffs_real_cached_pr_review_if_present() {
        let rev_dir = Path::new("../../data/reviews/GaloyMoney__lana-bank@45e2a211b1..9185f83311");
        let base_dir = rev_dir.join("base");
        if !base_dir.join("index.json").exists() || !rev_dir.join("review.json").exists() {
            return;
        }

        let g = build_review_flow_diff(&base_dir, rev_dir).expect("build_review_flow_diff");
        let by_id: HashMap<&str, &FlowNode> = g.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

        // Added PublicEvent
        assert_eq!(
            by_id
                .get("event:CoreAltCreditEvent::FacilityProposalActivated")
                .and_then(|n| n.diff),
            Some(FlowDiffStatus::Added)
        );
        // Removed ServiceOp
        assert_eq!(
            by_id
                .get("service_op:core-alt-credit::AltCreditFacilityProposalService::accept")
                .and_then(|n| n.diff),
            Some(FlowDiffStatus::Removed)
        );
        // Added ServiceOp
        assert_eq!(
            by_id
                .get("service_op:core-alt-credit::AltCreditFacilityProposalService::update")
                .and_then(|n| n.diff),
            Some(FlowDiffStatus::Added)
        );
        // Modified ServiceOp
        assert_eq!(
            by_id
                .get("service_op:core-alt-credit::CreditService::accept_proposal")
                .and_then(|n| n.diff),
            Some(FlowDiffStatus::Modified)
        );
        // Modified Effect
        assert_eq!(
            by_id
                .get("effect:lana-app::CloseCustomer")
                .and_then(|n| n.diff),
            Some(FlowDiffStatus::Modified)
        );

        // Check added/removed edges on CloseCustomer
        let close_edges: Vec<&FlowEdge> = g
            .edges
            .iter()
            .filter(|e| e.from == "effect:lana-app::CloseCustomer")
            .collect();
        assert!(
            close_edges
                .iter()
                .any(|e| e.label.as_deref() == Some("is_terminal()") && e.diff == Some(FlowDiffStatus::Added)),
            "expected added is_terminal() edge on CloseCustomer"
        );
        assert!(
            close_edges
                .iter()
                .any(|e| e.label.as_deref() == Some("status()") && e.diff == Some(FlowDiffStatus::Removed)),
            "expected removed status() edge on CloseCustomer"
        );

        let summary = g.diff_summary.expect("diff_summary");
        assert!(summary.added_nodes > 0);
        assert!(summary.removed_nodes > 0);
        assert!(summary.modified_nodes > 0);
        assert!(summary.added_edges > 0);
        assert!(summary.removed_edges > 0);
        assert!(
            summary
                .affected_root_ids
                .iter()
                .any(|id| id == "event:CoreAltCreditEvent::FacilityProposalActivated"),
            "affected_root_ids should contain new FacilityProposalActivated event"
        );
    }
}
