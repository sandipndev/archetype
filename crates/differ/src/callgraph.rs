use std::collections::{BTreeMap, BTreeSet, VecDeque};

use archetype_ir::{
    CallEdge, CallEdgeKind, CallGraph, CallNode, CallNodeKind, CallPathDiffGraph, CallPathReroute,
    ChangeKind, CrateDepChange, DiffGraphEdge, DiffGraphNode, DiffSourceMap, DiffSourceMapEntry,
    DomainAtlas, DomainDiff, InternalLogicChange, SourceLoc, SourceMap, UseCaseImpact,
    UseCaseImpactKind,
};

pub fn compose_call_path_diff(
    base: &DomainAtlas,
    base_map: &SourceMap,
    head: &DomainAtlas,
    head_map: &SourceMap,
    out: &mut DomainDiff,
    dmap: &mut DiffSourceMap,
) {
    // 1. Workspace crate-to-crate dependency changes
    let workspace_crates: BTreeSet<&String> =
        base.crates.keys().chain(head.crates.keys()).collect();
    for cname in &workspace_crates {
        let b_deps: BTreeSet<&String> = base
            .crates
            .get(*cname)
            .map(|c| {
                c.deps
                    .iter()
                    .filter(|d| workspace_crates.contains(d))
                    .collect()
            })
            .unwrap_or_default();
        let h_deps: BTreeSet<&String> = head
            .crates
            .get(*cname)
            .map(|c| {
                c.deps
                    .iter()
                    .filter(|d| workspace_crates.contains(d))
                    .collect()
            })
            .unwrap_or_default();
        for added in h_deps.difference(&b_deps) {
            out.crate_deps.push(CrateDepChange {
                kind: ChangeKind::Added,
                from_crate: (*cname).clone(),
                to_crate: (*added).clone(),
            });
        }
        for removed in b_deps.difference(&h_deps) {
            out.crate_deps.push(CrateDepChange {
                kind: ChangeKind::Removed,
                from_crate: (*cname).clone(),
                to_crate: (*removed).clone(),
            });
        }
    }

    // 2. Build forward & reverse adjacency maps for base & head call graphs
    let base_fwd = build_fwd(&base.call_graph);
    let head_fwd = build_fwd(&head.call_graph);
    let head_rev = build_rev(&head.call_graph);

    // 3. Detect Call-Path Reroutes on nodes present in both base & head
    let mut rerouted_nodes: BTreeMap<String, (Vec<CallEdge>, Vec<CallEdge>)> = BTreeMap::new();
    for (nid, hnode) in &head.call_graph.nodes {
        if !base.call_graph.nodes.contains_key(nid)
            || hnode.display.ends_with("::new")
            || hnode.display.ends_with("::init")
        {
            continue;
        }
        let b_edges: BTreeSet<&CallEdge> = base_fwd
            .get(nid.as_str())
            .map(|v| v.iter().copied().collect())
            .unwrap_or_default();
        let h_edges: BTreeSet<&CallEdge> = head_fwd
            .get(nid.as_str())
            .map(|v| v.iter().copied().collect())
            .unwrap_or_default();

        let removed: Vec<CallEdge> = b_edges
            .difference(&h_edges)
            .copied()
            .filter(|e| is_significant_edge(e, &base.call_graph, hnode))
            .cloned()
            .collect();
        let added: Vec<CallEdge> = h_edges
            .difference(&b_edges)
            .copied()
            .filter(|e| is_significant_edge(e, &head.call_graph, hnode))
            .cloned()
            .collect();

        if !removed.is_empty() || !added.is_empty() {
            let mut rem_strs: Vec<String> = removed
                .iter()
                .map(|e| format_edge_target(e, &base.call_graph, &hnode.crate_name))
                .collect();
            let mut add_strs: Vec<String> = added
                .iter()
                .map(|e| format_edge_target(e, &head.call_graph, &hnode.crate_name))
                .collect();
            rem_strs.sort();
            rem_strs.dedup();
            add_strs.sort();
            add_strs.dedup();

            out.reroutes.push(CallPathReroute {
                node_id: nid.clone(),
                crate_name: hnode.crate_name.clone(),
                display: hnode.display.clone(),
                removed_edges: rem_strs,
                added_edges: add_strs,
            });
            record_diff_loc(nid, base_map, head_map, dmap);
            rerouted_nodes.insert(nid.clone(), (removed, added));
        }
    }

    // 4. Identify ALL directly changed call-graph nodes:
    //    (a) structurally changed nodes mapped to their CallGraph node IDs
    //    (b) rerouted nodes
    //    (c) added/removed nodes
    //    (d) body_hash-changed nodes (internal logic changes!)
    let mut structural_changed_cg: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for item in out
        .invariants
        .iter()
        .chain(out.ledger.iter())
        .chain(out.events_and_effects.iter())
        .chain(out.boundaries_and_authz.iter())
    {
        let cg_id = map_diff_node_to_cg_id(&item.node_id, &head.call_graph, &base.call_graph);
        let tag = summarize_item_tag(item);
        structural_changed_cg.entry(cg_id).or_default().push(tag);
    }

    let mut body_changed_only: BTreeSet<String> = BTreeSet::new();
    let mut all_head_seeds: BTreeSet<String> = BTreeSet::new();
    let mut all_base_seeds: BTreeSet<String> = BTreeSet::new();

    for nid in structural_changed_cg.keys() {
        if head.call_graph.nodes.contains_key(nid) {
            all_head_seeds.insert(nid.clone());
        }
        if base.call_graph.nodes.contains_key(nid) {
            all_base_seeds.insert(nid.clone());
        }
    }
    for nid in rerouted_nodes.keys() {
        all_head_seeds.insert(nid.clone());
        all_base_seeds.insert(nid.clone());
    }

    // Check body_hash differences & added/removed helper functions
    for (nid, hnode) in &head.call_graph.nodes {
        match base.call_graph.nodes.get(nid) {
            Some(bnode) => {
                if bnode.body_hash.is_some()
                    && hnode.body_hash.is_some()
                    && bnode.body_hash != hnode.body_hash
                {
                    all_head_seeds.insert(nid.clone());
                    if !structural_changed_cg.contains_key(nid) && !rerouted_nodes.contains_key(nid)
                    {
                        body_changed_only.insert(nid.clone());
                    }
                }
            }
            None => {
                if !hnode.is_entry_point {
                    all_head_seeds.insert(nid.clone());
                    if !structural_changed_cg.contains_key(nid)
                        && hnode.kind == CallNodeKind::HelperFn
                    {
                        body_changed_only.insert(nid.clone());
                    }
                } else {
                    all_head_seeds.insert(nid.clone());
                }
            }
        }
    }
    for (nid, bnode) in &base.call_graph.nodes {
        if !head.call_graph.nodes.contains_key(nid) {
            all_base_seeds.insert(nid.clone());
            if bnode.is_entry_point {
                // Removed entry point handled below
            }
        }
    }

    // 5. Reverse-trace from every seed node to reaching Entry Points (Use Cases!)
    struct EntryAcc {
        impact: UseCaseImpactKind,
        entry_kind: String,
        crate_name: String,
        display: String,
        tags: BTreeSet<String>,
        witness_paths: Vec<Vec<String>>,
        touched_configs: BTreeSet<String>,
        touched_entities: BTreeSet<String>,
    }

    let mut entries: BTreeMap<String, EntryAcc> = BTreeMap::new();

    // Helper: record an entry point + witness path
    let mut record_entry = |entry_node: &CallNode,
                            impact: UseCaseImpactKind,
                            witness: Vec<String>,
                            tags: &[String],
                            configs: &[String],
                            entities: &[String]| {
        let acc = entries
            .entry(entry_node.id.clone())
            .or_insert_with(|| EntryAcc {
                impact,
                entry_kind: entry_node.kind.as_str().to_string(),
                crate_name: entry_node.crate_name.clone(),
                display: entry_node.display.clone(),
                tags: BTreeSet::new(),
                witness_paths: Vec::new(),
                touched_configs: BTreeSet::new(),
                touched_entities: BTreeSet::new(),
            });
        // Escalate impact severity: Added/Removed > Rerouted > Direct > Transitive
        if impact < acc.impact {
            acc.impact = impact;
        }
        for t in tags {
            acc.tags.insert(t.clone());
        }
        for c in configs {
            acc.touched_configs.insert(c.clone());
        }
        for e in entities {
            acc.touched_entities.insert(e.clone());
        }
        if !witness.is_empty() && !acc.witness_paths.contains(&witness) {
            acc.witness_paths.push(witness);
        }
    };

    // Added entry points in head
    for (nid, hnode) in &head.call_graph.nodes {
        if hnode.is_entry_point && !base.call_graph.nodes.contains_key(nid) {
            let mut tags = vec!["new entry point".to_string()];
            if let Some(t) = structural_changed_cg.get(nid) {
                tags.extend(t.iter().cloned());
            }
            let (configs, entities) =
                collect_downstream_artifacts(nid, &head_fwd, &head.call_graph);
            let witness = build_forward_summary_path(nid, &head_fwd, &head.call_graph);
            record_entry(
                hnode,
                UseCaseImpactKind::Added,
                witness,
                &tags,
                &configs,
                &entities,
            );
            record_diff_loc(nid, base_map, head_map, dmap);
        }
    }

    // Removed entry points from base
    for (nid, bnode) in &base.call_graph.nodes {
        if bnode.is_entry_point && !head.call_graph.nodes.contains_key(nid) {
            let (configs, entities) =
                collect_downstream_artifacts(nid, &base_fwd, &base.call_graph);
            record_entry(
                bnode,
                UseCaseImpactKind::Removed,
                vec![bnode.display.clone()],
                &["removed entry point".to_string()],
                &configs,
                &entities,
            );
            record_diff_loc(nid, base_map, head_map, dmap);
        }
    }

    // Trace head seeds backwards to reaching head entry points
    let mut reached_by_internal: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for seed in &all_head_seeds {
        let Some(seed_node) = head.call_graph.nodes.get(seed) else {
            continue;
        };
        let is_rerouted = rerouted_nodes.contains_key(seed);
        let is_structural = structural_changed_cg.contains_key(seed);
        let is_body_only = body_changed_only.contains(seed);

        let mut tags = Vec::new();
        let mut configs = Vec::new();
        let mut entities = Vec::new();

        if seed_node.kind == CallNodeKind::Config {
            configs.push(seed_node.display.clone());
        } else if seed_node.kind == CallNodeKind::EntityFn
            && let Some(ent) = seed_node.display.split("::").next()
        {
            entities.push(ent.to_string());
        }
        if let Some(stags) = structural_changed_cg.get(seed) {
            tags.extend(stags.iter().cloned());
        }
        if let Some((_, added_edges)) = rerouted_nodes.get(seed) {
            for e in added_edges {
                if let Some(tn) = head.call_graph.nodes.get(&e.to) {
                    if tn.kind == CallNodeKind::Config {
                        configs.push(tn.display.clone());
                        tags.push(format!("+ {}", tn.display));
                    } else if tn.crate_name != seed_node.crate_name {
                        tags.push(format!("rerouted -> {}", tn.crate_name));
                    }
                }
            }
        }
        if is_body_only {
            tags.push(format!("logic changed: {}", seed_node.display));
        }

        let reaching = reverse_bfs_to_entries(seed, &head_rev, &head.call_graph, 10);
        for (entry_id, mut path_ids) in reaching {
            let Some(entry_node) = head.call_graph.nodes.get(&entry_id) else {
                continue;
            };
            if is_body_only {
                reached_by_internal
                    .entry(seed.clone())
                    .or_default()
                    .insert(format!(
                        "[{}] {}",
                        entry_node.crate_name, entry_node.display
                    ));
            }
            // Format witness path from entry -> ... -> seed (+ up to 2 hops forward to config if rerouted!)
            let mut display_path: Vec<String> = Vec::new();
            let mut prev_crate = String::new();
            for id in path_ids.drain(..) {
                if let Some(n) = head.call_graph.nodes.get(&id) {
                    display_path.push(format_path_step_with_crate(n, &prev_crate));
                    prev_crate = n.crate_name.clone();
                }
            }

            // If seed was rerouted, append the first added edge target (+ follow up to 2 hops to a Config!)
            if let Some((_, added_edges)) = rerouted_nodes.get(seed)
                && let Some(first_add) = added_edges.first()
                && let Some(tn) = head.call_graph.nodes.get(&first_add.to)
            {
                display_path.push(format!(
                    "[+NEW {}] {}",
                    first_add.kind.verb(),
                    format_path_step_with_crate(tn, &prev_crate)
                ));
                if let Some((cfg_path, cfg_disp)) =
                    find_nearest_config(&tn.id, &head_fwd, &head.call_graph, 3)
                {
                    let mut cprev = tn.crate_name.clone();
                    for step_id in cfg_path {
                        if let Some(sn) = head.call_graph.nodes.get(&step_id) {
                            display_path.push(format_path_step_with_crate(sn, &cprev));
                            cprev = sn.crate_name.clone();
                        }
                    }
                    configs.push(cfg_disp);
                }
            }

            let impact = if !base.call_graph.nodes.contains_key(&entry_id) {
                UseCaseImpactKind::Added
            } else if is_rerouted {
                if entry_node.crate_name != seed_node.crate_name {
                    UseCaseImpactKind::Transitive
                } else {
                    UseCaseImpactKind::Rerouted
                }
            } else if entry_id == *seed
                || (is_structural && entry_node.crate_name == seed_node.crate_name)
            {
                UseCaseImpactKind::Direct
            } else {
                UseCaseImpactKind::Transitive
            };

            record_entry(entry_node, impact, display_path, &tags, &configs, &entities);
            record_diff_loc(&entry_id, base_map, head_map, dmap);
        }
    }

    // 6. Populate InternalLogicChange items (body changed with no structural diff item)
    for nid in &body_changed_only {
        let Some(node) = head.call_graph.nodes.get(nid) else {
            continue;
        };
        let reached: Vec<String> = reached_by_internal
            .get(nid)
            .map(|s| s.iter().take(6).cloned().collect())
            .unwrap_or_default();
        out.internal_changes.push(InternalLogicChange {
            node_id: nid.clone(),
            crate_name: node.crate_name.clone(),
            display: node.display.clone(),
            reached_by: reached,
        });
        record_diff_loc(nid, base_map, head_map, dmap);
    }

    // Finalize composed UseCaseImpact list (prune strict prefix paths so output is crisp)
    for (entry_id, acc) in entries {
        let pruned_paths = prune_witness_paths(acc.witness_paths);
        out.use_cases.push(UseCaseImpact {
            impact: acc.impact,
            entry_id,
            entry_kind: acc.entry_kind,
            crate_name: acc.crate_name,
            display: acc.display,
            summary_tags: acc.tags.into_iter().take(5).collect(),
            witness_paths: pruned_paths,
            touched_configs: acc.touched_configs.into_iter().collect(),
            touched_entities: acc.touched_entities.into_iter().collect(),
        });
    }

    // 7. Build the focused PR-scoped CallPathDiffGraph for the interactive UI
    out.call_path_graph = build_call_path_diff_graph(
        base,
        head,
        &base_fwd,
        &head_fwd,
        &head_rev,
        &rerouted_nodes,
        &structural_changed_cg,
        &body_changed_only,
        &out.crate_deps,
    );

    out.crate_deps.sort();
    out.crate_deps.dedup();
    out.reroutes.sort();
    out.use_cases.sort();
    out.internal_changes.sort();
}

#[allow(clippy::too_many_arguments)]
fn build_call_path_diff_graph(
    base: &DomainAtlas,
    head: &DomainAtlas,
    base_fwd: &BTreeMap<&str, Vec<&CallEdge>>,
    head_fwd: &BTreeMap<&str, Vec<&CallEdge>>,
    head_rev: &BTreeMap<&str, Vec<&CallEdge>>,
    rerouted_nodes: &BTreeMap<String, (Vec<CallEdge>, Vec<CallEdge>)>,
    structural_changed_cg: &BTreeMap<String, Vec<String>>,
    body_changed_only: &BTreeSet<String>,
    crate_deps: &[CrateDepChange],
) -> CallPathDiffGraph {
    let new_crate_deps: BTreeSet<(&str, &str)> = crate_deps
        .iter()
        .filter(|d| d.kind == ChangeKind::Added)
        .map(|d| (d.from_crate.as_str(), d.to_crate.as_str()))
        .collect();

    let mut nodes: BTreeMap<String, DiffGraphNode> = BTreeMap::new();
    let mut edges: BTreeSet<DiffGraphEdge> = BTreeSet::new();

    let add_node =
        |nodes: &mut BTreeMap<String, DiffGraphNode>, cg: &CallGraph, id: &str, state: &str| {
            if let Some(n) = cg.nodes.get(id) {
                let component = component_for_node(n);
                nodes
                    .entry(id.to_string())
                    .and_modify(|existing| {
                        if state_priority(state) < state_priority(&existing.state) {
                            existing.state = state.to_string();
                        }
                    })
                    .or_insert_with(|| DiffGraphNode {
                        id: n.id.clone(),
                        label: n.display.clone(),
                        component,
                        crate_name: n.crate_name.clone(),
                        kind: n.kind,
                        state: state.to_string(),
                    });
            }
        };

    // 1. Add all rerouted nodes + their added/removed edges + forward path to configs/ledger
    for (nid, (removed, added)) in rerouted_nodes {
        add_node(&mut nodes, &head.call_graph, nid, "rerouted");
        let from_crate = head
            .call_graph
            .nodes
            .get(nid)
            .map(|n| n.crate_name.as_str())
            .unwrap_or("");

        for e in removed {
            let to_state = if !head.call_graph.nodes.contains_key(&e.to) {
                "removed"
            } else {
                "unchanged"
            };
            add_node(&mut nodes, &base.call_graph, &e.to, to_state);
            edges.insert(DiffGraphEdge {
                from: e.from.clone(),
                to: e.to.clone(),
                label: e.kind.verb().to_string(),
                state: "removed".to_string(),
                is_new_crate_dep: false,
            });
            // Follow 1 hop forward in base to any Config/LedgerTemplate
            if let Some(next_es) = base_fwd.get(e.to.as_str()) {
                for ne in next_es {
                    if matches!(
                        ne.kind,
                        CallEdgeKind::ConfigRead
                            | CallEdgeKind::ConfigWrite
                            | CallEdgeKind::LedgerPost
                    ) {
                        add_node(&mut nodes, &base.call_graph, &ne.to, "unchanged");
                        edges.insert(DiffGraphEdge {
                            from: ne.from.clone(),
                            to: ne.to.clone(),
                            label: ne.kind.verb().to_string(),
                            state: "unchanged".to_string(),
                            is_new_crate_dep: false,
                        });
                    }
                }
            }
        }

        for e in added {
            let to_state = if !base.call_graph.nodes.contains_key(&e.to) {
                "added"
            } else {
                "unchanged"
            };
            add_node(&mut nodes, &head.call_graph, &e.to, to_state);
            let to_crate = head
                .call_graph
                .nodes
                .get(&e.to)
                .map(|n| n.crate_name.as_str())
                .unwrap_or("");
            let is_new_dep = new_crate_deps.contains(&(from_crate, to_crate));
            edges.insert(DiffGraphEdge {
                from: e.from.clone(),
                to: e.to.clone(),
                label: e.kind.verb().to_string(),
                state: "added".to_string(),
                is_new_crate_dep: is_new_dep,
            });
            // Follow up to 3 hops forward to nearest Config / LedgerTemplate
            if let Some((cfg_path, _)) = find_nearest_config(&e.to, head_fwd, &head.call_graph, 3) {
                let mut prev = e.to.clone();
                for step_id in cfg_path {
                    add_node(&mut nodes, &head.call_graph, &step_id, "unchanged");
                    let lbl = head_fwd
                        .get(prev.as_str())
                        .and_then(|es| es.iter().find(|x| x.to == step_id))
                        .map(|x| x.kind.verb())
                        .unwrap_or("calls");
                    edges.insert(DiffGraphEdge {
                        from: prev,
                        to: step_id.clone(),
                        label: lbl.to_string(),
                        state: "unchanged".to_string(),
                        is_new_crate_dep: false,
                    });
                    prev = step_id;
                }
            }
        }

        // Also include kept Config/Ledger edges of this rerouted node for full context
        if let Some(h_es) = head_fwd.get(nid.as_str()) {
            for e in h_es {
                if matches!(
                    e.kind,
                    CallEdgeKind::ConfigRead | CallEdgeKind::ConfigWrite | CallEdgeKind::LedgerPost
                ) && !added.contains(e)
                {
                    add_node(&mut nodes, &head.call_graph, &e.to, "unchanged");
                    edges.insert(DiffGraphEdge {
                        from: e.from.clone(),
                        to: e.to.clone(),
                        label: e.kind.verb().to_string(),
                        state: "unchanged".to_string(),
                        is_new_crate_dep: false,
                    });
                }
            }
        }
    }

    // 2. Include structurally changed configs, added/removed entry points, and body-only seeds (if graph is still small)
    let mut seed_ids: Vec<String> = rerouted_nodes.keys().cloned().collect();
    for nid in structural_changed_cg.keys() {
        if let Some(hn) = head.call_graph.nodes.get(nid) {
            if hn.is_entry_point || hn.kind == CallNodeKind::Config {
                let st = if !base.call_graph.nodes.contains_key(nid) {
                    "added"
                } else {
                    "modified"
                };
                add_node(&mut nodes, &head.call_graph, nid, st);
                seed_ids.push(nid.clone());
                // Include direct outgoing edges of newly added entry points
                if st == "added"
                    && let Some(es) = head_fwd.get(nid.as_str())
                {
                    for e in es.iter().take(6) {
                        add_node(&mut nodes, &head.call_graph, &e.to, "added");
                        edges.insert(DiffGraphEdge {
                            from: e.from.clone(),
                            to: e.to.clone(),
                            label: e.kind.verb().to_string(),
                            state: "added".to_string(),
                            is_new_crate_dep: false,
                        });
                    }
                }
            }
        } else if base.call_graph.nodes.contains_key(nid) {
            add_node(&mut nodes, &base.call_graph, nid, "removed");
        }
    }

    if seed_ids.is_empty() || nodes.len() < 12 {
        for nid in body_changed_only {
            add_node(&mut nodes, &head.call_graph, nid, "modified");
            seed_ids.push(nid.clone());
        }
    }

    // 3. Walk up to 2 hops UPWARD from seeds to capture direct callers & reaching entry points (capped so graph stays crisp!)
    let mut visited_up: BTreeSet<String> = seed_ids.iter().cloned().collect();
    let mut q: VecDeque<(String, usize)> = seed_ids.into_iter().map(|s| (s, 0)).collect();
    let max_nodes = 140usize;

    while let Some((cur, depth)) = q.pop_front() {
        if depth >= 3 || nodes.len() >= max_nodes {
            continue;
        }
        let Some(incoming) = head_rev.get(cur.as_str()) else {
            continue;
        };
        for e in incoming.iter().take(12) {
            if nodes.len() >= max_nodes {
                break;
            }
            let caller_state = if !base.call_graph.nodes.contains_key(&e.from) {
                "added"
            } else if rerouted_nodes.contains_key(&e.from) {
                "rerouted"
            } else if structural_changed_cg.contains_key(&e.from)
                || body_changed_only.contains(&e.from)
            {
                "modified"
            } else {
                "transitive"
            };
            add_node(&mut nodes, &head.call_graph, &e.from, caller_state);
            let from_crate = head
                .call_graph
                .nodes
                .get(&e.from)
                .map(|n| n.crate_name.as_str())
                .unwrap_or("");
            let to_crate = head
                .call_graph
                .nodes
                .get(&e.to)
                .map(|n| n.crate_name.as_str())
                .unwrap_or("");
            edges.insert(DiffGraphEdge {
                from: e.from.clone(),
                to: e.to.clone(),
                label: e.kind.verb().to_string(),
                state: if base.call_graph.edges.binary_search(e).is_ok() {
                    "unchanged".to_string()
                } else {
                    "added".to_string()
                },
                is_new_crate_dep: new_crate_deps.contains(&(from_crate, to_crate)),
            });
            if visited_up.insert(e.from.clone()) {
                q.push_back((e.from.clone(), depth + 1));
            }
        }
    }

    CallPathDiffGraph {
        nodes: nodes.into_values().collect(),
        edges: edges.into_iter().collect(),
    }
}

fn component_for_node(n: &CallNode) -> String {
    match n.kind {
        CallNodeKind::Config | CallNodeKind::LedgerTemplate => n.display.clone(),
        CallNodeKind::Route | CallNodeKind::Effect | CallNodeKind::Trigger => {
            format!("[{}] {}", n.crate_name, n.display)
        }
        _ => {
            let ty = n.display.split("::").next().unwrap_or(&n.display);
            format!("[{}] {ty}", n.crate_name)
        }
    }
}

fn state_priority(s: &str) -> u8 {
    match s {
        "added" => 0,
        "removed" => 1,
        "rerouted" => 2,
        "modified" => 3,
        "transitive" => 4,
        _ => 5,
    }
}

fn prune_witness_paths(mut paths: Vec<Vec<String>>) -> Vec<Vec<String>> {
    // Prefer longer paths and paths containing `[+NEW` annotations, then drop strict prefixes
    paths.sort_by(|a, b| {
        let a_new = a.iter().any(|s| s.contains("[+NEW"));
        let b_new = b.iter().any(|s| s.contains("[+NEW"));
        b_new
            .cmp(&a_new)
            .then_with(|| b.len().cmp(&a.len()))
            .then_with(|| a.cmp(b))
    });
    let mut kept: Vec<Vec<String>> = Vec::new();
    for p in paths {
        let norm_p: Vec<String> = p.iter().map(|s| normalize_path_step(s)).collect();
        let is_prefix_of_kept = kept.iter().any(|k| {
            let norm_k: Vec<String> = k.iter().map(|s| normalize_path_step(s)).collect();
            norm_p.len() <= norm_k.len() && norm_k[..norm_p.len()] == norm_p[..]
        });
        if !is_prefix_of_kept {
            kept.push(p);
            if kept.len() >= 3 {
                break;
            }
        }
    }
    kept
}

fn normalize_path_step(s: &str) -> String {
    if let Some(idx) = s.find("] ")
        && s.starts_with("[+NEW ")
    {
        return s[idx + 2..].to_string();
    }
    s.to_string()
}

fn build_fwd(cg: &CallGraph) -> BTreeMap<&str, Vec<&CallEdge>> {
    let mut map: BTreeMap<&str, Vec<&CallEdge>> = BTreeMap::new();
    for e in &cg.edges {
        map.entry(e.from.as_str()).or_default().push(e);
    }
    map
}

fn build_rev(cg: &CallGraph) -> BTreeMap<&str, Vec<&CallEdge>> {
    let mut map: BTreeMap<&str, Vec<&CallEdge>> = BTreeMap::new();
    for e in &cg.edges {
        map.entry(e.to.as_str()).or_default().push(e);
    }
    map
}

fn is_significant_edge(e: &CallEdge, cg: &CallGraph, from_node: &CallNode) -> bool {
    if !matches!(e.kind, CallEdgeKind::Calls) {
        return true;
    }
    let Some(to_node) = cg.nodes.get(&e.to) else {
        return false;
    };
    // Cross-crate calls, calls into services/entities/configs/effects/ledger, or calls across distinct types
    if to_node.crate_name != from_node.crate_name {
        return true;
    }
    matches!(
        to_node.kind,
        CallNodeKind::Config
            | CallNodeKind::LedgerTemplate
            | CallNodeKind::Effect
            | CallNodeKind::Trigger
            | CallNodeKind::ServiceFn
            | CallNodeKind::EntityFn
    )
}

fn format_edge_target(e: &CallEdge, cg: &CallGraph, from_crate: &str) -> String {
    if let Some(tn) = cg.nodes.get(&e.to) {
        if tn.crate_name != from_crate
            && !matches!(tn.kind, CallNodeKind::Config | CallNodeKind::LedgerTemplate)
        {
            format!("{} [{}] {}", e.kind.verb(), tn.crate_name, tn.display)
        } else {
            format!("{} {}", e.kind.verb(), tn.display)
        }
    } else {
        format!("{} {}", e.kind.verb(), e.to)
    }
}

fn format_path_step(n: &CallNode) -> String {
    match n.kind {
        CallNodeKind::Config
        | CallNodeKind::LedgerTemplate
        | CallNodeKind::Effect
        | CallNodeKind::Trigger => n.display.clone(),
        CallNodeKind::Route => format!("[{}] {}", n.crate_name, n.display),
        _ => n.display.clone(),
    }
}

fn format_path_step_with_crate(n: &CallNode, prev_crate: &str) -> String {
    match n.kind {
        CallNodeKind::Config
        | CallNodeKind::LedgerTemplate
        | CallNodeKind::Effect
        | CallNodeKind::Trigger => n.display.clone(),
        CallNodeKind::Route => format!("[{}] {}", n.crate_name, n.display),
        _ if !prev_crate.is_empty() && n.crate_name != prev_crate => {
            format!("[{}] {}", n.crate_name, n.display)
        }
        _ => n.display.clone(),
    }
}

fn find_nearest_config(
    start: &str,
    fwd: &BTreeMap<&str, Vec<&CallEdge>>,
    cg: &CallGraph,
    max_depth: usize,
) -> Option<(Vec<String>, String)> {
    let mut visited = BTreeSet::new();
    let mut queue: VecDeque<(String, Vec<String>)> = VecDeque::new();
    visited.insert(start.to_string());
    queue.push_back((start.to_string(), Vec::new()));

    while let Some((cur, path)) = queue.pop_front() {
        if !path.is_empty()
            && let Some(n) = cg.nodes.get(&cur)
            && n.kind == CallNodeKind::Config
        {
            return Some((path, n.display.clone()));
        }
        if path.len() >= max_depth {
            continue;
        }
        if let Some(edges) = fwd.get(cur.as_str()) {
            for e in edges {
                if visited.insert(e.to.clone()) {
                    let mut next = path.clone();
                    next.push(e.to.clone());
                    queue.push_back((e.to.clone(), next));
                }
            }
        }
    }
    None
}

fn map_diff_node_to_cg_id(node_id: &str, head: &CallGraph, base: &CallGraph) -> String {
    if head.nodes.contains_key(node_id) || base.nodes.contains_key(node_id) {
        return node_id.to_string();
    }
    // Map `cmd:crate::Entity::method` / `factory:...` / `guard:...` / `query:...` / `service_fn:...` -> `fn:crate::Type::method`
    for prefix in [
        "cmd:",
        "factory:",
        "guard:",
        "query:",
        "service_fn:",
        "surface:",
    ] {
        if let Some(rest) = node_id.strip_prefix(prefix) {
            let candidate = format!("fn:{rest}");
            if head.nodes.contains_key(&candidate) || base.nodes.contains_key(&candidate) {
                return candidate;
            }
        }
    }
    node_id.to_string()
}

fn summarize_item_tag(item: &archetype_ir::DiffItem) -> String {
    if item.summary.starts_with("config ") {
        return item.summary.clone();
    }
    if item.details.iter().any(|d| d.contains("reject ")) {
        return "guards changed".to_string();
    }
    if item.details.iter().any(|d| d.contains("idempotent_if")) {
        return "idempotency changed".to_string();
    }
    if item.summary.starts_with("visibility ") {
        return item.summary.clone();
    }
    if item.summary.starts_with("template ") {
        return format!("ledger {}", item.summary);
    }
    format!(
        "{} {}",
        item.kind.prefix(),
        item.summary.split(" -> ").next().unwrap_or(&item.summary)
    )
}

fn reverse_bfs_to_entries(
    seed: &str,
    rev: &BTreeMap<&str, Vec<&CallEdge>>,
    cg: &CallGraph,
    max_depth: usize,
) -> Vec<(String, Vec<String>)> {
    let mut results: Vec<(String, Vec<String>)> = Vec::new();
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut queue: VecDeque<(String, Vec<String>)> = VecDeque::new();

    visited.insert(seed.to_string());
    queue.push_back((seed.to_string(), vec![seed.to_string()]));

    while let Some((cur, path_rev)) = queue.pop_front() {
        if let Some(node) = cg.nodes.get(&cur)
            && node.is_entry_point
        {
            let mut forward = path_rev.clone();
            forward.reverse();
            results.push((cur.clone(), forward));
            // Keep exploring upward if e.g. a Trigger calls an Effect, or Route calls an Effect
            if node.kind == CallNodeKind::Route || results.len() >= 25 {
                continue;
            }
        }
        if path_rev.len() > max_depth {
            continue;
        }
        let Some(incoming) = rev.get(cur.as_str()) else {
            continue;
        };
        for edge in incoming {
            if visited.insert(edge.from.clone()) {
                let mut next_path = path_rev.clone();
                next_path.push(edge.from.clone());
                queue.push_back((edge.from.clone(), next_path));
            }
        }
    }

    results
}

fn collect_downstream_artifacts(
    start: &str,
    fwd: &BTreeMap<&str, Vec<&CallEdge>>,
    cg: &CallGraph,
) -> (Vec<String>, Vec<String>) {
    let mut configs = BTreeSet::new();
    let mut entities = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited.insert(start.to_string());
    queue.push_back((start.to_string(), 0usize));

    while let Some((cur, depth)) = queue.pop_front() {
        if let Some(n) = cg.nodes.get(&cur) {
            if n.kind == CallNodeKind::Config {
                configs.insert(n.display.clone());
            } else if n.kind == CallNodeKind::EntityFn
                && let Some(ent) = n.display.split("::").next()
            {
                entities.insert(ent.to_string());
            }
        }
        if depth >= 5 {
            continue;
        }
        if let Some(edges) = fwd.get(cur.as_str()) {
            for e in edges {
                if visited.insert(e.to.clone()) {
                    queue.push_back((e.to.clone(), depth + 1));
                }
            }
        }
    }
    (
        configs.into_iter().collect(),
        entities.into_iter().collect(),
    )
}

fn build_forward_summary_path(
    start: &str,
    fwd: &BTreeMap<&str, Vec<&CallEdge>>,
    cg: &CallGraph,
) -> Vec<String> {
    let mut path = Vec::new();
    let mut cur = start.to_string();
    let mut visited = BTreeSet::new();
    for _ in 0..5 {
        if !visited.insert(cur.clone()) {
            break;
        }
        let Some(n) = cg.nodes.get(&cur) else {
            break;
        };
        path.push(format_path_step(n));
        let Some(next) = fwd.get(cur.as_str()).and_then(|es| es.first()) else {
            break;
        };
        cur = next.to.clone();
    }
    path
}

fn record_diff_loc(
    node_id: &str,
    base_map: &SourceMap,
    head_map: &SourceMap,
    dmap: &mut DiffSourceMap,
) {
    if dmap.entries.contains_key(node_id) {
        return;
    }
    let b_loc = base_map.entries.get(node_id).map(|e| SourceLoc {
        file: e.file.clone(),
        start_line: e.start_line,
        end_line: e.end_line,
    });
    let h_loc = head_map.entries.get(node_id).map(|e| SourceLoc {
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
            node_id.to_string(),
            DiffSourceMapEntry {
                output_line: None,
                base: b_loc,
                head: h_loc,
            },
        );
    }
}
