use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowDiffStatus {
    Added,
    Removed,
    Modified,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FlowDiffSummary {
    pub changed_node_ids: Vec<String>,
    pub affected_root_ids: Vec<String>,
    pub added_nodes: usize,
    pub removed_nodes: usize,
    pub modified_nodes: usize,
    pub added_edges: usize,
    pub removed_edges: usize,
}

#[derive(Default)]
pub(crate) struct SpecOverlay {
    /// rel_path -> Some(patched_content) for new/changed files, or None for removed files.
    pub files: HashMap<String, Option<String>>,
    /// pillar -> newly added rel_paths not present in base index.json.
    pub added_by_pillar: HashMap<String, Vec<String>>,
    /// `crate::Service` keys whose `.spec` file was added, changed, or removed.
    pub changed_services: HashSet<String>,
    /// Exact `crate::Service::op` keys added, removed, or touched by diff hunks.
    pub changed_service_ops: HashSet<String>,
    /// Exact `crate::Service::op` keys present in base `.spec` and deleted in head `.spec`.
    pub removed_service_ops: HashSet<String>,
    /// `crate::Effect` keys whose `.spec` file was added, changed, or removed.
    pub changed_effects: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowNodeKind {
    GqlMutation,
    GqlQuery,
    GqlSubscription,
    HttpRoute,
    Effect,
    ServiceOp,
    Entity,
    PublicEvent,
    Job,
    Ledger,
    Io,
    Plan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowEdgeKind {
    Calls,
    Mutates,
    Queries,
    PostsLedger,
    Spawns,
    Emits,
    Consumes,
    ExternalIo,
    PlanPhase,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowNode {
    pub id: String,
    pub kind: FlowNodeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subkind: Option<String>,
    pub label: String,
    pub crate_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spec_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spec_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spec_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<FlowDiffStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowEdge {
    pub from: String,
    pub to: String,
    pub kind: FlowEdgeKind,
    pub async_edge: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// For `Mutates` edges (caller -> Entity), lists the exact entity event variants emitted by
    /// the invoked command/create so downstream PublicEvent traversal stays surgically precise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emits_events: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<FlowDiffStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanPhase {
    pub name: String,
    pub blocking: bool,
    pub after: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_job_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<FlowDiffStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessPlan {
    pub id: String,
    pub name: String,
    pub crate_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orchestrator: Option<String>,
    pub spec_path: String,
    pub phases: Vec<PlanPhase>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowGraph {
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
    pub plans: Vec<ProcessPlan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_summary: Option<FlowDiffSummary>,
}

#[derive(Default)]
struct EntityMethodInfo {
    is_mutation: bool,
    emitted_events: Vec<String>,
}

/// Build the normalized end-to-end runtime FlowGraph for a compiled repo/base directory.
pub fn build_flow_graph(atlas_dir: &Path) -> Result<FlowGraph> {
    build_flow_graph_with_overlay(atlas_dir, None)
}

pub(crate) fn build_flow_graph_with_overlay(
    atlas_dir: &Path,
    overlay: Option<&SpecOverlay>,
) -> Result<FlowGraph> {
    let idx_raw = std::fs::read_to_string(atlas_dir.join("index.json"))
        .with_context(|| format!("missing index.json in {}", atlas_dir.display()))?;
    let index: serde_json::Value = serde_json::from_str(&idx_raw)?;

    let sm_nodes: HashMap<String, (String, Option<usize>)> =
        load_sourcemap_specs(&atlas_dir.join("sourcemap.json"));

    let crate_layers: HashMap<String, String> = index
        .get("crates")
        .and_then(|v| v.as_object())
        .map(|obj| {
            obj.iter()
                .filter_map(|(k, v)| {
                    let layer = v.get("layer")?.as_str()?.to_string();
                    Some((k.clone(), layer))
                })
                .collect()
        })
        .unwrap_or_default();

    let read_spec = |rel_path: &str| -> Option<String> {
        if let Some(ov) = overlay
            && let Some(entry) = ov.files.get(rel_path)
        {
            return entry.clone();
        }
        std::fs::read_to_string(atlas_dir.join(rel_path)).ok()
    };

    let pillar_files = |pillar: &str| -> Vec<String> {
        let mut out: Vec<String> = list_files_for_pillar(&index, pillar)
            .into_iter()
            .filter(|p| {
                overlay
                    .and_then(|ov| ov.files.get(p))
                    .map(|v| v.is_some())
                    .unwrap_or(true)
            })
            .collect();
        if let Some(ov) = overlay
            && let Some(added) = ov.added_by_pillar.get(pillar)
        {
            for p in added {
                if !out.contains(p) {
                    out.push(p.clone());
                }
            }
        }
        out.sort();
        out
    };

    let mut nodes: BTreeMap<String, FlowNode> = BTreeMap::new();
    let mut edges_map: BTreeMap<(String, String, &'static str, String), FlowEdge> = BTreeMap::new();
    let mut plans: Vec<ProcessPlan> = Vec::new();

    // Lookup indexes for resolving unqualified references inside a crate
    let mut entity_by_crate_name: HashMap<(String, String), String> = HashMap::new(); // (crate, Entity) -> node_id
    let mut entity_by_short_name: HashMap<String, Vec<String>> = HashMap::new();
    let mut entity_methods: HashMap<String, HashMap<String, EntityMethodInfo>> = HashMap::new(); // entity_id -> method -> info

    let mut service_spec_by_key: HashMap<(String, String), String> = HashMap::new(); // (crate, Service) -> rel_path
    let mut service_by_short: HashMap<String, Vec<(String, String)>> = HashMap::new(); // Service -> [(crate, rel_path)]

    let mut effect_by_crate_name: HashMap<(String, String), String> = HashMap::new(); // (crate, Effect) -> node_id
    let mut effect_by_short: HashMap<String, Vec<String>> = HashMap::new();

    let mut job_by_crate_name: HashMap<(String, String), String> = HashMap::new(); // (crate, Job) -> node_id
    let mut job_by_short: HashMap<String, Vec<String>> = HashMap::new();

    // ── 1. Entities: scan entities/*.spec to know exact commands -> emitted events ────────────
    for rel_path in pillar_files("entities") {
        let Some((crate_name, file_stem)) = parse_pillar_rel_path(&rel_path) else {
            continue;
        };
        if file_stem.starts_with('_') {
            continue;
        }
        let id = format!("entity:{crate_name}::{file_stem}");
        let sm_key = format!("entity:{crate_name}::{file_stem}");
        let (sp, sl) = sm_nodes
            .get(&sm_key)
            .cloned()
            .unwrap_or_else(|| (rel_path.clone(), Some(1)));

        if let Some(content) = read_spec(&rel_path) {
            let methods = parse_entity_methods(&content);
            entity_methods.insert(id.clone(), methods);
        }

        nodes.insert(
            id.clone(),
            FlowNode {
                id: id.clone(),
                kind: FlowNodeKind::Entity,
                subkind: None,
                label: file_stem.clone(),
                crate_name: crate_name.clone(),
                layer: None,
                detail: None,
                spec_path: Some(sp),
                spec_line: sl,
                spec_hash: Some(file_stem.clone()),
                diff: None,
            },
        );
        entity_by_crate_name.insert((crate_name, file_stem.clone()), id.clone());
        entity_by_short_name.entry(file_stem).or_default().push(id);
    }

    // ── 2. Services: index spec paths & op lines for all services/*.spec ────────────────────
    let mut service_op_lines: HashMap<String, (String, usize)> = HashMap::new();
    let mut changed_service_contents: Vec<(String, String, String, String)> = Vec::new();
    for rel_path in pillar_files("services") {
        let Some((crate_name, file_stem)) = parse_pillar_rel_path(&rel_path) else {
            continue;
        };
        if file_stem.starts_with('_') {
            continue;
        }
        service_spec_by_key.insert((crate_name.clone(), file_stem.clone()), rel_path.clone());
        service_by_short
            .entry(file_stem.clone())
            .or_default()
            .push((crate_name.clone(), rel_path.clone()));

        if let Some(content) = read_spec(&rel_path) {
            for (idx0, line) in content.lines().enumerate() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("op ").or_else(|| t.strip_prefix("query ")) {
                    if let Some(op_name) = rest.split('(').next().map(str::trim)
                        && !op_name.is_empty()
                    {
                        let key = format!("{crate_name}::{file_stem}::{op_name}");
                        service_op_lines.insert(key, (rel_path.clone(), idx0 + 1));
                    }
                }
            }
            let svc_key = format!("{crate_name}::{file_stem}");
            if overlay.is_some_and(|ov| ov.changed_services.contains(&svc_key)) {
                changed_service_contents.push((crate_name, file_stem, rel_path, content));
            }
        }
    }

    // ── 3. Effects: scan effects/*.spec ─────────────────────────────────────────────────────
    let mut parsed_effects: Vec<(String, String, String, Vec<RawArrowTarget>)> = Vec::new();
    for rel_path in pillar_files("effects") {
        let Some((crate_name, file_stem)) = parse_pillar_rel_path(&rel_path) else {
            continue;
        };
        if file_stem.starts_with('_') {
            continue;
        }
        let id = format!("effect:{crate_name}::{file_stem}");
        let Some(content) = read_spec(&rel_path) else {
            continue;
        };
        let (detail, targets) = parse_staged_spec(&content);
        let sm_key = format!("effect:{crate_name}::{file_stem}");
        let (sp, sl) = sm_nodes
            .get(&sm_key)
            .cloned()
            .unwrap_or_else(|| (rel_path.clone(), Some(1)));

        nodes.insert(
            id.clone(),
            FlowNode {
                id: id.clone(),
                kind: FlowNodeKind::Effect,
                subkind: Some("effect".to_string()),
                label: file_stem.clone(),
                crate_name: crate_name.clone(),
                layer: None,
                detail,
                spec_path: Some(sp),
                spec_line: sl,
                spec_hash: None,
                diff: None,
            },
        );
        effect_by_crate_name.insert((crate_name.clone(), file_stem.clone()), id.clone());
        effect_by_short
            .entry(file_stem)
            .or_default()
            .push(id.clone());
        parsed_effects.push((id, crate_name, rel_path, targets));
    }

    // ── 4. Jobs / Sweeps / Subscriptions / Batches / Residents / Inboxes / Plans ────────────
    let mut parsed_jobs: Vec<(String, String, String, Vec<RawArrowTarget>)> = Vec::new();
    let mut raw_plans: Vec<RawPlan> = Vec::new();

    for rel_path in pillar_files("jobs") {
        let Some(content) = read_spec(&rel_path) else {
            continue;
        };
        if rel_path.ends_with("/_plans.spec") || rel_path == "jobs/_plans.spec" {
            raw_plans.extend(parse_plans_spec(&content, &rel_path));
            continue;
        }
        let Some((crate_name, file_stem)) = parse_pillar_rel_path(&rel_path) else {
            continue;
        };
        if file_stem.starts_with('_') {
            continue;
        }
        let subkind = detect_job_subkind(&content);
        let id = format!("job:{crate_name}::{file_stem}");
        let (detail, targets) = parse_staged_spec(&content);
        let sm_key = format!("job:{crate_name}::{file_stem}");
        let (sp, sl) = sm_nodes
            .get(&sm_key)
            .or_else(|| sm_nodes.get(&format!("sweep:{crate_name}::{file_stem}")))
            .or_else(|| sm_nodes.get(&format!("subscription:{crate_name}::{file_stem}")))
            .cloned()
            .unwrap_or_else(|| (rel_path.clone(), Some(1)));

        nodes.insert(
            id.clone(),
            FlowNode {
                id: id.clone(),
                kind: FlowNodeKind::Job,
                subkind: Some(subkind),
                label: file_stem.clone(),
                crate_name: crate_name.clone(),
                layer: None,
                detail,
                spec_path: Some(sp),
                spec_line: sl,
                spec_hash: None,
                diff: None,
            },
        );
        job_by_crate_name.insert((crate_name.clone(), file_stem.clone()), id.clone());
        job_by_short.entry(file_stem).or_default().push(id.clone());
        parsed_jobs.push((id, crate_name, rel_path, targets));
    }

    // Resolve ProcessPlans & add Plan nodes + PlanPhase edges to target jobs
    for rp in raw_plans {
        let plan_id = format!("plan:{}", rp.name);
        let mut phases_out = Vec::with_capacity(rp.phases.len());
        for ph in rp.phases {
            let target_job_id = ph.target_raw.as_deref().and_then(|raw| {
                resolve_job_id(raw, &rp.crate_name, &job_by_crate_name, &job_by_short)
            });
            if let Some(ref jid) = target_job_id {
                insert_edge(
                    &mut edges_map,
                    FlowEdge {
                        from: plan_id.clone(),
                        to: jid.clone(),
                        kind: FlowEdgeKind::PlanPhase,
                        async_edge: true,
                        label: Some(format!("phase: {}", ph.name)),
                        emits_events: Vec::new(),
                        diff: None,
                    },
                );
            }
            phases_out.push(PlanPhase {
                name: ph.name,
                blocking: ph.blocking,
                after: ph.after,
                target_job_id,
                target_label: ph.target_raw,
                diff: None,
            });
        }
        nodes.insert(
            plan_id.clone(),
            FlowNode {
                id: plan_id.clone(),
                kind: FlowNodeKind::Plan,
                subkind: Some("plan".to_string()),
                label: rp.name.clone(),
                crate_name: rp.crate_name.clone(),
                layer: None,
                detail: Some(format!("{} phases", phases_out.len())),
                spec_path: Some(rp.spec_path.clone()),
                spec_line: Some(rp.spec_line),
                spec_hash: None,
                diff: None,
            },
        );
        plans.push(ProcessPlan {
            id: plan_id,
            name: rp.name,
            crate_name: rp.crate_name,
            orchestrator: rp.orchestrator,
            spec_path: rp.spec_path,
            phases: phases_out,
        });
    }

    // Helper closure to ensure a ServiceOp node exists
    let ensure_service_op = |nodes: &mut BTreeMap<String, FlowNode>,
                             crate_name: &str,
                             service_name: &str,
                             op_name: &str|
     -> String {
        let id = format!("service_op:{crate_name}::{service_name}::{op_name}");
        if !nodes.contains_key(&id) {
            let key = format!("{crate_name}::{service_name}::{op_name}");
            let (spec_path, spec_line) = if let Some((p, l)) = service_op_lines.get(&key) {
                (Some(p.clone()), Some(*l))
            } else if let Some((p, l)) = sm_nodes
                .get(&format!("svc_op:{key}"))
                .or_else(|| sm_nodes.get(&format!("svc_query:{key}")))
            {
                (Some(p.clone()), *l)
            } else if let Some(p) =
                service_spec_by_key.get(&(crate_name.to_string(), service_name.to_string()))
            {
                (Some(p.clone()), Some(1))
            } else {
                (None, None)
            };
            nodes.insert(
                id.clone(),
                FlowNode {
                    id: id.clone(),
                    kind: FlowNodeKind::ServiceOp,
                    subkind: Some(service_name.to_string()),
                    label: format!("{service_name}::{op_name}"),
                    crate_name: crate_name.to_string(),
                    layer: None,
                    detail: None,
                    spec_path,
                    spec_line,
                    spec_hash: Some(op_name.to_string()),
                    diff: None,
                },
            );
        }
        id
    };

    // ── 5. GraphQL & HTTP Ingress: scan graphql/*.spec ──────────────────────────────────────
    let mut gql_sub_by_key: HashMap<(String, String), String> = HashMap::new(); // (server, name) -> node_id
    for rel_path in pillar_files("graphql") {
        let Some(content) = read_spec(&rel_path) else {
            continue;
        };
        let parts: Vec<&str> = rel_path.split('/').collect();
        let server_name = parts.get(1).copied().unwrap_or("server").to_string();
        let domain_crate = parts
            .get(2)
            .and_then(|s| s.strip_suffix(".spec"))
            .unwrap_or("_misc")
            .to_string();

        let entries = parse_graphql_spec(&content);
        for ent in entries {
            let (kind, prefix) = match ent.kind.as_str() {
                "gql_mutation" => (FlowNodeKind::GqlMutation, "gql_mutation"),
                "gql_query" => (FlowNodeKind::GqlQuery, "gql_query"),
                "gql_subscription" => (FlowNodeKind::GqlSubscription, "gql_subscription"),
                "http_route" => (FlowNodeKind::HttpRoute, "http_route"),
                _ => continue,
            };
            let id = format!("{prefix}:{server_name}::{}", ent.name);
            nodes.insert(
                id.clone(),
                FlowNode {
                    id: id.clone(),
                    kind,
                    subkind: Some(server_name.clone()),
                    label: ent.name.clone(),
                    crate_name: domain_crate.clone(),
                    layer: None,
                    detail: ent.sig.clone(),
                    spec_path: Some(rel_path.clone()),
                    spec_line: Some(ent.line),
                    spec_hash: None,
                    diff: None,
                },
            );
            if kind == FlowNodeKind::GqlSubscription {
                gql_sub_by_key.insert((server_name.clone(), ent.name.clone()), id.clone());
            }

            // Direct edges from ingress -> effect / service / repo
            for tgt in ent.targets {
                match tgt.tag.as_str() {
                    "effect" => {
                        if let Some(eid) = resolve_effect_target(
                            &tgt.target,
                            &domain_crate,
                            &effect_by_crate_name,
                            &effect_by_short,
                        ) {
                            insert_edge(
                                &mut edges_map,
                                FlowEdge {
                                    from: id.clone(),
                                    to: eid,
                                    kind: FlowEdgeKind::Calls,
                                    async_edge: false,
                                    label: None,
                                    emits_events: Vec::new(),
                                    diff: None,
                                },
                            );
                        }
                    }
                    "service" => {
                        if let Some((sc, sn, op)) = resolve_service_op_target(
                            &tgt.target,
                            &domain_crate,
                            &service_spec_by_key,
                            &service_by_short,
                        ) {
                            let sid = ensure_service_op(&mut nodes, &sc, &sn, &op);
                            insert_edge(
                                &mut edges_map,
                                FlowEdge {
                                    from: id.clone(),
                                    to: sid,
                                    kind: FlowEdgeKind::Calls,
                                    async_edge: false,
                                    label: None,
                                    emits_events: Vec::new(),
                                    diff: None,
                                },
                            );
                        }
                    }
                    "repo" => {
                        if let Some((eid, method)) = resolve_repo_to_entity(
                            &tgt.target,
                            &domain_crate,
                            &entity_by_crate_name,
                            &entity_by_short_name,
                        ) {
                            insert_edge(
                                &mut edges_map,
                                FlowEdge {
                                    from: id.clone(),
                                    to: eid,
                                    kind: FlowEdgeKind::Queries,
                                    async_edge: false,
                                    label: Some(format!("{method}()")),
                                    emits_events: Vec::new(),
                                    diff: None,
                                },
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // ── 6. Public Events: scan events/*.spec ────────────────────────────────────────────────
    for rel_path in pillar_files("events") {
        let Some(content) = read_spec(&rel_path) else {
            continue;
        };
        let (family, evts) = parse_public_events_spec(&content);
        if family.is_empty() {
            continue;
        }
        for ev in evts {
            let id = format!("event:{family}::{}", ev.name);
            let event_crate = ev
                .emitted_by
                .first()
                .map(|e| e.crate_name.clone())
                .unwrap_or_else(|| family.clone());
            nodes.insert(
                id.clone(),
                FlowNode {
                    id: id.clone(),
                    kind: FlowNodeKind::PublicEvent,
                    subkind: Some(family.clone()),
                    label: ev.name.clone(),
                    crate_name: event_crate,
                    layer: None,
                    detail: Some(family.clone()),
                    spec_path: Some(rel_path.clone()),
                    spec_line: Some(ev.line),
                    spec_hash: None,
                    diff: None,
                },
            );

            // Entity -> PublicEvent edges
            for em in ev.emitted_by {
                if let Some(eid) = entity_by_crate_name
                    .get(&(em.crate_name.clone(), em.entity_name.clone()))
                    .cloned()
                {
                    insert_edge(
                        &mut edges_map,
                        FlowEdge {
                            from: eid,
                            to: id.clone(),
                            kind: FlowEdgeKind::Emits,
                            async_edge: true,
                            label: Some(format!("on {}", em.entity_event)),
                            emits_events: vec![em.entity_event],
                            diff: None,
                        },
                    );
                }
            }

            // PublicEvent -> Job / GqlSubscription edges
            for con in ev.consumed_by {
                match con {
                    RawEventConsumer::Job {
                        crate_name,
                        job_name,
                        via,
                    } => {
                        let jid = job_by_crate_name
                            .get(&(crate_name.clone(), job_name.clone()))
                            .cloned()
                            .or_else(|| {
                                job_by_short
                                    .get(&job_name)
                                    .filter(|v| v.len() == 1)
                                    .map(|v| v[0].clone())
                            });
                        if let Some(jid) = jid {
                            insert_edge(
                                &mut edges_map,
                                FlowEdge {
                                    from: id.clone(),
                                    to: jid,
                                    kind: FlowEdgeKind::Consumes,
                                    async_edge: true,
                                    label: via,
                                    emits_events: Vec::new(),
                                    diff: None,
                                },
                            );
                        }
                    }
                    RawEventConsumer::GqlSubscription { server, sub_name } => {
                        if let Some(sid) = gql_sub_by_key.get(&(server, sub_name)).cloned() {
                            insert_edge(
                                &mut edges_map,
                                FlowEdge {
                                    from: id.clone(),
                                    to: sid,
                                    kind: FlowEdgeKind::Consumes,
                                    async_edge: true,
                                    label: Some("pushes to subscription".to_string()),
                                    emits_events: Vec::new(),
                                    diff: None,
                                },
                            );
                        }
                    }
                }
            }
        }
    }

    // ── 7. Effect & Job stage arrows (-> [service], [cmd], [create], [io], [spawn], [effect])
    let mut wire_staged_targets = |src_id: &str, src_crate: &str, targets: &[RawArrowTarget]| {
        for tgt in targets {
            match tgt.tag.as_str() {
                "service" => {
                    if let Some((sc, sn, op)) = resolve_service_op_target(
                        &tgt.target,
                        src_crate,
                        &service_spec_by_key,
                        &service_by_short,
                    ) {
                        let sid = ensure_service_op(&mut nodes, &sc, &sn, &op);
                        insert_edge(
                            &mut edges_map,
                            FlowEdge {
                                from: src_id.to_string(),
                                to: sid,
                                kind: FlowEdgeKind::Calls,
                                async_edge: false,
                                label: tgt.stage_badge.clone(),
                                emits_events: Vec::new(),
                                diff: None,
                            },
                        );
                    }
                }
                "effect" => {
                    if let Some(eid) = resolve_effect_target(
                        &tgt.target,
                        src_crate,
                        &effect_by_crate_name,
                        &effect_by_short,
                    ) {
                        insert_edge(
                            &mut edges_map,
                            FlowEdge {
                                from: src_id.to_string(),
                                to: eid,
                                kind: FlowEdgeKind::Calls,
                                async_edge: false,
                                label: tgt.stage_badge.clone(),
                                emits_events: Vec::new(),
                                diff: None,
                            },
                        );
                    }
                }
                "cmd" | "create" | "query" | "guard" => {
                    if let Some((eid, method)) = resolve_entity_method_target(
                        &tgt.target,
                        src_crate,
                        &entity_by_crate_name,
                        &entity_by_short_name,
                    ) {
                        let info = entity_methods
                            .get(&eid)
                            .and_then(|m| m.get(&method));
                        let is_mut = tgt.tag == "cmd"
                            || tgt.tag == "create"
                            || info.is_some_and(|i| i.is_mutation);
                        let emits = if is_mut {
                            info.map(|i| i.emitted_events.clone()).unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                        insert_edge(
                            &mut edges_map,
                            FlowEdge {
                                from: src_id.to_string(),
                                to: eid,
                                kind: if is_mut {
                                    FlowEdgeKind::Mutates
                                } else {
                                    FlowEdgeKind::Queries
                                },
                                async_edge: false,
                                label: Some(format!("{method}()")),
                                emits_events: emits,
                                diff: None,
                            },
                        );
                    }
                }
                "io" => {
                    let clean = tgt.target.trim().to_string();
                    if !clean.is_empty() {
                        let io_id = format!("io:{clean}");
                        if !nodes.contains_key(&io_id) {
                            let io_crate = clean
                                .split("::")
                                .next()
                                .unwrap_or(src_crate)
                                .to_string();
                            nodes.insert(
                                io_id.clone(),
                                FlowNode {
                                    id: io_id.clone(),
                                    kind: FlowNodeKind::Io,
                                    subkind: Some("io".to_string()),
                                    label: clean.clone(),
                                    crate_name: io_crate,
                                    layer: None,
                                    detail: Some("external io".to_string()),
                                    spec_path: None,
                                    spec_line: None,
                                    spec_hash: None,
                                    diff: None,
                                },
                            );
                        }
                        insert_edge(
                            &mut edges_map,
                            FlowEdge {
                                from: src_id.to_string(),
                                to: io_id,
                                kind: FlowEdgeKind::ExternalIo,
                                async_edge: false,
                                label: Some("io".to_string()),
                                emits_events: Vec::new(),
                                diff: None,
                            },
                        );
                    }
                }
                "spawn" => {
                    // e.g. RecordCollateralUpdate::spawn_fresh_in_op
                    let job_name = tgt.target.split("::").next().unwrap_or("").trim();
                    if let Some(jid) =
                        resolve_job_id(job_name, src_crate, &job_by_crate_name, &job_by_short)
                    {
                        insert_edge(
                            &mut edges_map,
                            FlowEdge {
                                from: src_id.to_string(),
                                to: jid,
                                kind: FlowEdgeKind::Spawns,
                                async_edge: true,
                                label: Some("spawns".to_string()),
                                emits_events: Vec::new(),
                                diff: None,
                            },
                        );
                    }
                }
                _ => {}
            }
        }
    };

    for (eid, crate_name, _rel, targets) in &parsed_effects {
        wire_staged_targets(eid, crate_name, targets);
    }
    for (jid, crate_name, _rel, targets) in &parsed_jobs {
        wire_staged_targets(jid, crate_name, targets);
    }

    // ── 7b. For changed/added service ops in a PR overlay, extract exact edges from patched bodies
    if let Some(ov) = overlay {
        for (crate_name, service_name, _rel, content) in &changed_service_contents {
            extract_changed_service_edges(
                crate_name,
                service_name,
                content,
                &ov.changed_service_ops,
                &service_spec_by_key,
                &service_by_short,
                &service_op_lines,
                &entity_by_crate_name,
                &entity_by_short_name,
                &entity_methods,
                &job_by_crate_name,
                &job_by_short,
                &mut nodes,
                &mut edges_map,
                &ensure_service_op,
            );
        }
    }

    let is_changed_service_op = |c: &str, s: &str, op: &str| -> bool {
        overlay.is_some_and(|ov| ov.changed_service_ops.contains(&format!("{c}::{s}::{op}")))
    };
    let is_changed_effect = |c: &str, e: &str| -> bool {
        overlay.is_some_and(|ov| ov.changed_effects.contains(&format!("{c}::{e}")))
    };
    let service_op_exists = |c: &str, s: &str, op: &str| -> bool {
        !overlay.is_some_and(|ov| ov.removed_service_ops.contains(&format!("{c}::{s}::{op}")))
    };

    // ── 8. Compiler-linked reverse_edges from index.json (authoritative Service→Service,
    //        Service→Entity, Service→Ledger, Service/Effect→Job, Ingress→Effect/Service) ─────
    if let Some(rev) = index.get("reverse_edges").and_then(|v| v.as_object()) {
        // 8a. service_called_by: caller -> ServiceOp
        if let Some(map) = rev.get("service_called_by").and_then(|v| v.as_object()) {
            for (target_key, callers_val) in map {
                let Some((tc, ts, top)) = split_triple(target_key) else {
                    continue;
                };
                if !service_op_exists(tc, ts, top) {
                    continue;
                }
                let to_id = ensure_service_op(&mut nodes, tc, ts, top);
                let Some(callers) = callers_val.as_array() else {
                    continue;
                };
                for c_val in callers {
                    let Some(c_str) = c_val.as_str() else { continue };
                    let Some((tag, body)) = parse_tagged_caller(c_str) else {
                        continue;
                    };
                    let from_id = match tag {
                        "service" => split_triple(body).and_then(|(cc, cs, cop)| {
                            if is_changed_service_op(cc, cs, cop) || !service_op_exists(cc, cs, cop)
                            {
                                None
                            } else {
                                Some(ensure_service_op(&mut nodes, cc, cs, cop))
                            }
                        }),
                        "effect" => split_pair(body).and_then(|(cc, ce)| {
                            if is_changed_effect(cc, ce) {
                                None
                            } else {
                                effect_by_crate_name
                                    .get(&(cc.to_string(), ce.to_string()))
                                    .cloned()
                            }
                        }),
                        "sweep" | "job" | "subscription" | "batch" => {
                            let mut parts = body.split("::");
                            match (parts.next(), parts.next()) {
                                (Some(cc), Some(cj)) => job_by_crate_name
                                    .get(&(cc.to_string(), cj.to_string()))
                                    .cloned(),
                                _ => None,
                            }
                        }
                        "gql_mutation" | "gql_query" | "gql_subscription" => {
                            let cand = format!("{tag}:{body}");
                            nodes.contains_key(&cand).then_some(cand)
                        }
                        _ => None,
                    };
                    if let Some(from_id) = from_id
                        && from_id != to_id
                    {
                        insert_edge(
                            &mut edges_map,
                            FlowEdge {
                                from: from_id,
                                to: to_id.clone(),
                                kind: FlowEdgeKind::Calls,
                                async_edge: false,
                                label: None,
                                emits_events: Vec::new(),
                                diff: None,
                            },
                        );
                    }
                }
            }
        }

        // 8b. effect_called_by: caller -> Effect
        if let Some(map) = rev.get("effect_called_by").and_then(|v| v.as_object()) {
            for (target_key, callers_val) in map {
                let Some((tc, te)) = split_pair(target_key) else {
                    continue;
                };
                let Some(to_id) = effect_by_crate_name
                    .get(&(tc.to_string(), te.to_string()))
                    .cloned()
                else {
                    continue;
                };
                let Some(callers) = callers_val.as_array() else {
                    continue;
                };
                for c_val in callers {
                    let Some(c_str) = c_val.as_str() else { continue };
                    let Some((tag, body)) = parse_tagged_caller(c_str) else {
                        continue;
                    };
                    let from_id = match tag {
                        "gql_mutation" | "gql_query" | "gql_subscription" | "http_route" => {
                            let cand = format!("{tag}:{body}");
                            nodes.contains_key(&cand).then_some(cand)
                        }
                        "service" => split_triple(body).and_then(|(cc, cs, cop)| {
                            if is_changed_service_op(cc, cs, cop) || !service_op_exists(cc, cs, cop)
                            {
                                None
                            } else {
                                Some(ensure_service_op(&mut nodes, cc, cs, cop))
                            }
                        }),
                        "effect" => split_pair(body).and_then(|(cc, ce)| {
                            if is_changed_effect(cc, ce) {
                                None
                            } else {
                                effect_by_crate_name
                                    .get(&(cc.to_string(), ce.to_string()))
                                    .cloned()
                            }
                        }),
                        _ => None,
                    };
                    if let Some(from_id) = from_id
                        && from_id != to_id
                    {
                        insert_edge(
                            &mut edges_map,
                            FlowEdge {
                                from: from_id,
                                to: to_id.clone(),
                                kind: FlowEdgeKind::Calls,
                                async_edge: false,
                                label: None,
                                emits_events: Vec::new(),
                                diff: None,
                            },
                        );
                    }
                }
            }
        }

        // 8c. entity_used_by: caller -> Entity (with exact method name & emitted events!)
        if let Some(map) = rev.get("entity_used_by").and_then(|v| v.as_object()) {
            for (target_key, callers_val) in map {
                let Some((tc, te)) = split_pair(target_key) else {
                    continue;
                };
                let Some(to_id) = entity_by_crate_name
                    .get(&(tc.to_string(), te.to_string()))
                    .cloned()
                else {
                    continue;
                };
                let Some(callers) = callers_val.as_array() else {
                    continue;
                };
                for c_val in callers {
                    let Some(c_str) = c_val.as_str() else { continue };
                    // Format: "[service] core-access::AccessService::add_permission_sets_to_role -> merge_permission_sets()"
                    let (caller_part, method_part) = match c_str.split_once(" -> ") {
                        Some((a, b)) => (a.trim(), b.trim().trim_end_matches("()")),
                        None => (c_str.trim(), ""),
                    };
                    let Some((tag, body)) = parse_tagged_caller(caller_part) else {
                        continue;
                    };
                    let from_id = match tag {
                        "service" => split_triple(body).and_then(|(cc, cs, cop)| {
                            if is_changed_service_op(cc, cs, cop) || !service_op_exists(cc, cs, cop)
                            {
                                None
                            } else {
                                Some(ensure_service_op(&mut nodes, cc, cs, cop))
                            }
                        }),
                        "effect" => {
                            let mut parts = body.split("::");
                            match (parts.next(), parts.next()) {
                                (Some(cc), Some(ce)) => {
                                    if is_changed_effect(cc, ce) {
                                        None
                                    } else {
                                        effect_by_crate_name
                                            .get(&(cc.to_string(), ce.to_string()))
                                            .cloned()
                                    }
                                }
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    let Some(from_id) = from_id else { continue };

                    let info = entity_methods
                        .get(&to_id)
                        .and_then(|m| m.get(method_part));
                    let is_mut = method_part == "create"
                        || info.is_some_and(|i| i.is_mutation);
                    let emits = if is_mut {
                        info.map(|i| i.emitted_events.clone()).unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    insert_edge(
                        &mut edges_map,
                        FlowEdge {
                            from: from_id,
                            to: to_id.clone(),
                            kind: if is_mut {
                                FlowEdgeKind::Mutates
                            } else {
                                FlowEdgeKind::Queries
                            },
                            async_edge: false,
                            label: if method_part.is_empty() {
                                None
                            } else {
                                Some(format!("{method_part}()"))
                            },
                            emits_events: emits,
                            diff: None,
                        },
                    );
                }
            }
        }

        // 8d. template_posted_by: ServiceOp -> Ledger Template
        if let Some(map) = rev.get("template_posted_by").and_then(|v| v.as_object()) {
            for (target_key, callers_val) in map {
                let Some((tc, tpl)) = split_pair(target_key) else {
                    continue;
                };
                let to_id = format!("ledger:{tc}::{tpl}");
                let Some(callers) = callers_val.as_array() else {
                    continue;
                };
                for c_val in callers {
                    let Some(c_str) = c_val.as_str() else { continue };
                    let Some((tag, body)) = parse_tagged_caller(c_str) else {
                        continue;
                    };
                    if tag == "service"
                        && let Some((cc, cs, cop)) = split_triple(body)
                    {
                        if !service_op_exists(cc, cs, cop) {
                            continue;
                        }
                        let from_id = ensure_service_op(&mut nodes, cc, cs, cop);
                        if !nodes.contains_key(&to_id) {
                            let sm_key = format!("ledger_tpl:{tc}::{tpl}");
                            let (sp, sl) = sm_nodes
                                .get(&sm_key)
                                .cloned()
                                .map(|(p, l)| (Some(p), l))
                                .unwrap_or((Some(format!("accounting/{tc}.spec")), Some(1)));
                            nodes.insert(
                                to_id.clone(),
                                FlowNode {
                                    id: to_id.clone(),
                                    kind: FlowNodeKind::Ledger,
                                    subkind: Some("template".to_string()),
                                    label: tpl.to_string(),
                                    crate_name: tc.to_string(),
                                    layer: None,
                                    detail: Some("ledger posting".to_string()),
                                    spec_path: sp,
                                    spec_line: sl,
                                    spec_hash: None,
                                    diff: None,
                                },
                            );
                        }
                        insert_edge(
                            &mut edges_map,
                            FlowEdge {
                                from: from_id,
                                to: to_id.clone(),
                                kind: FlowEdgeKind::PostsLedger,
                                async_edge: false,
                                label: Some("posts".to_string()),
                                emits_events: Vec::new(),
                                diff: None,
                            },
                        );
                    }
                }
            }
        }

        // 8e. job_spawned_by: ServiceOp / Effect -> Job
        if let Some(map) = rev.get("job_spawned_by").and_then(|v| v.as_object()) {
            for (target_key, callers_val) in map {
                let Some((tc, tj)) = split_pair(target_key) else {
                    continue;
                };
                let Some(to_id) = job_by_crate_name
                    .get(&(tc.to_string(), tj.to_string()))
                    .cloned()
                else {
                    continue;
                };
                let Some(callers) = callers_val.as_array() else {
                    continue;
                };
                for c_val in callers {
                    let Some(c_str) = c_val.as_str() else { continue };
                    let Some((tag, body)) = parse_tagged_caller(c_str) else {
                        continue;
                    };
                    let from_id = match tag {
                        "service" => split_triple(body).and_then(|(cc, cs, cop)| {
                            if !service_op_exists(cc, cs, cop) {
                                None
                            } else {
                                Some(ensure_service_op(&mut nodes, cc, cs, cop))
                            }
                        }),
                        "effect" => split_pair(body).and_then(|(cc, ce)| {
                            if is_changed_effect(cc, ce) {
                                None
                            } else {
                                effect_by_crate_name
                                    .get(&(cc.to_string(), ce.to_string()))
                                    .cloned()
                                    .or_else(|| {
                                        if ce == "EodProcessManager" {
                                            plans.first().map(|p| p.id.clone())
                                        } else {
                                            None
                                        }
                                    })
                            }
                        }),
                        _ => None,
                    };
                    if let Some(from_id) = from_id
                        && from_id != to_id
                    {
                        insert_edge(
                            &mut edges_map,
                            FlowEdge {
                                from: from_id,
                                to: to_id.clone(),
                                kind: FlowEdgeKind::Spawns,
                                async_edge: true,
                                label: Some("spawns".to_string()),
                                emits_events: Vec::new(),
                                diff: None,
                            },
                        );
                    }
                }
            }
        }
    }

    // Populate architectural layer (`ingress` | `app` | `domain` | `adapter` | `lib`) on every node
    let final_nodes: Vec<FlowNode> = nodes
        .into_values()
        .map(|mut n| {
            n.layer = resolve_node_layer(&n, &crate_layers);
            n
        })
        .collect();

    // Deduplicate edges that share (from, to, kind) by merging labels/emits_events
    let merged_edges = merge_parallel_edges(edges_map.into_values().collect());

    Ok(FlowGraph {
        nodes: final_nodes,
        edges: merged_edges,
        plans,
        diff_summary: None,
    })
}

fn resolve_node_layer(node: &FlowNode, crate_layers: &HashMap<String, String>) -> Option<String> {
    match node.kind {
        FlowNodeKind::GqlMutation
        | FlowNodeKind::GqlQuery
        | FlowNodeKind::GqlSubscription
        | FlowNodeKind::HttpRoute => {
            if let Some(ref srv) = node.subkind
                && let Some(l) = crate_layers.get(srv)
            {
                return Some(l.clone());
            }
            Some("ingress".to_string())
        }
        FlowNodeKind::Io => {
            if let Some(l) = crate_layers.get(&node.crate_name) {
                return Some(l.clone());
            }
            let kebab = node.crate_name.replace('_', "-");
            if let Some(l) = crate_layers.get(&kebab) {
                return Some(l.clone());
            }
            Some("adapter".to_string())
        }
        _ => {
            if let Some(l) = crate_layers.get(&node.crate_name) {
                return Some(l.clone());
            }
            let kebab = node.crate_name.replace('_', "-");
            crate_layers.get(&kebab).cloned()
        }
    }
}

/// Extract ServiceOp nodes and outgoing edges directly from a modified/added `services/*.spec`
/// file so PR diffs reflect added/removed/rewired service calls without needing a separate head index.
#[allow(clippy::too_many_arguments)]
fn extract_changed_service_edges<F>(
    crate_name: &str,
    service_name: &str,
    content: &str,
    changed_service_ops: &HashSet<String>,
    service_spec_by_key: &HashMap<(String, String), String>,
    service_by_short: &HashMap<String, Vec<(String, String)>>,
    service_op_lines: &HashMap<String, (String, usize)>,
    entity_by_crate_name: &HashMap<(String, String), String>,
    entity_by_short_name: &HashMap<String, Vec<String>>,
    entity_methods: &HashMap<String, HashMap<String, EntityMethodInfo>>,
    job_by_crate_name: &HashMap<(String, String), String>,
    job_by_short: &HashMap<String, Vec<String>>,
    nodes: &mut BTreeMap<String, FlowNode>,
    edges_map: &mut BTreeMap<(String, String, &'static str, String), FlowEdge>,
    ensure_service_op: &F,
) where
    F: Fn(&mut BTreeMap<String, FlowNode>, &str, &str, &str) -> String,
{
    // 1. Parse `deps: field: Type<...> [kind], ...`
    let mut deps: HashMap<String, (String, String)> = HashMap::new(); // field -> (clean_type, kind)
    let mut candidate_entities: Vec<String> = Vec::new();
    for ((c, _e), eid) in entity_by_crate_name {
        if c == crate_name {
            candidate_entities.push(eid.clone());
        }
    }

    for line in content.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("deps:") {
            for part in split_top_level_commas(rest) {
                let p = part.trim();
                let Some((field, rhs)) = p.split_once(':') else {
                    continue;
                };
                let field = field.trim().to_string();
                let rhs = rhs.trim();
                let (ty_part, kind_part) = match rhs.rsplit_once('[') {
                    Some((a, b)) => (a.trim(), b.trim_end_matches(']').trim().to_string()),
                    None => (rhs, "dep".to_string()),
                };
                let clean_ty = clean_dep_type_name(ty_part);
                if kind_part == "repo"
                    && let Some((eid, _)) = resolve_repo_to_entity(
                        &format!("{clean_ty}::x"),
                        crate_name,
                        entity_by_crate_name,
                        entity_by_short_name,
                    )
                    && !candidate_entities.contains(&eid)
                {
                    candidate_entities.push(eid);
                }
                deps.insert(field, (clean_ty, kind_part));
            }
            break;
        }
    }

    // 2. Walk every `op <name>(...)` / `query <name>(...)` block
    let mut current_op: Option<String> = None;
    for raw in content.lines() {
        let indent = raw.len() - raw.trim_start().len();
        let t = raw.trim();
        if t.is_empty() {
            continue;
        }
        if indent == 0 {
            if let Some(rest) = t.strip_prefix("op ").or_else(|| t.strip_prefix("query ")) {
                if let Some(op_name) = rest.split('(').next().map(str::trim)
                    && !op_name.is_empty()
                    && changed_service_ops
                        .contains(&format!("{crate_name}::{service_name}::{op_name}"))
                {
                    let op_id = ensure_service_op(nodes, crate_name, service_name, op_name);
                    current_op = Some(op_id);
                } else {
                    current_op = None;
                }
            } else {
                current_op = None;
            }
            continue;
        }

        let Some(ref from_id) = current_op else {
            continue;
        };

        // 2a. Scan `self.<dep>.<method>(` and `self.<method>(`
        let mut scan = t;
        while let Some(idx) = scan.find("self.") {
            let after = &scan[idx + 5..];
            let first = take_ident(after);
            let rest1 = &after[first.len()..];
            if let Some(after_dot) = rest1.strip_prefix('.') {
                let second = take_ident(after_dot);
                if !second.is_empty() && after_dot[second.len()..].starts_with('(') {
                    if let Some((dep_ty, dep_kind)) = deps.get(first) {
                        if dep_kind == "service"
                            || service_spec_by_key
                                .contains_key(&(crate_name.to_string(), dep_ty.clone()))
                            || service_by_short.contains_key(dep_ty)
                        {
                            if let Some((sc, sn, op)) = resolve_service_op_target(
                                &format!("{dep_ty}::{second}"),
                                crate_name,
                                service_spec_by_key,
                                service_by_short,
                            ) && service_op_lines.contains_key(&format!("{sc}::{sn}::{op}"))
                            {
                                let to_id = ensure_service_op(nodes, &sc, &sn, &op);
                                if &to_id != from_id {
                                    insert_edge(
                                        edges_map,
                                        FlowEdge {
                                            from: from_id.clone(),
                                            to: to_id,
                                            kind: FlowEdgeKind::Calls,
                                            async_edge: false,
                                            label: None,
                                            emits_events: Vec::new(),
                                            diff: None,
                                        },
                                    );
                                }
                            }
                        } else if dep_kind == "repo"
                            && let Some((eid, _)) = resolve_repo_to_entity(
                                &format!("{dep_ty}::{second}"),
                                crate_name,
                                entity_by_crate_name,
                                entity_by_short_name,
                            )
                        {
                            if second.starts_with("create") {
                                let emits = entity_methods
                                    .get(&eid)
                                    .and_then(|m| m.get("create"))
                                    .map(|i| i.emitted_events.clone())
                                    .unwrap_or_default();
                                insert_edge(
                                    edges_map,
                                    FlowEdge {
                                        from: from_id.clone(),
                                        to: eid,
                                        kind: FlowEdgeKind::Mutates,
                                        async_edge: false,
                                        label: Some("create()".to_string()),
                                        emits_events: emits,
                                        diff: None,
                                    },
                                );
                            }
                        }
                    }
                }
            } else if !first.is_empty() && rest1.starts_with('(') {
                // Direct self.<op>(...) call inside the same service
                if service_op_lines.contains_key(&format!("{crate_name}::{service_name}::{first}")) {
                    let to_id = ensure_service_op(nodes, crate_name, service_name, first);
                    if &to_id != from_id {
                        insert_edge(
                            edges_map,
                            FlowEdge {
                                from: from_id.clone(),
                                to: to_id,
                                kind: FlowEdgeKind::Calls,
                                async_edge: false,
                                label: None,
                                emits_events: Vec::new(),
                                diff: None,
                            },
                        );
                    }
                }
            }
            scan = &scan[idx + 5..];
        }

        // 2b. Scan `<var>.<entity_cmd>(` against candidate entities in this crate / repo deps
        let bytes = t.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'.' && i + 1 < bytes.len() {
                // Skip `self.` receiver
                let before_dot = &t[..i];
                let recv = before_dot
                    .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or("");
                if recv != "self" && !recv.is_empty() && recv != "ctx" && recv != "io" && recv != "tx"
                {
                    let method = take_ident(&t[i + 1..]);
                    let after_m = &t[i + 1 + method.len()..];
                    if !method.is_empty()
                        && after_m.starts_with('(')
                        && !matches!(
                            method,
                            "clone"
                                | "into"
                                | "unwrap"
                                | "ok_or"
                                | "map"
                                | "iter"
                                | "collect"
                                | "len"
                                | "is_empty"
                                | "did_execute"
                                | "id"
                                | "op"
                                | "scope"
                        )
                    {
                        for eid in &candidate_entities {
                            if let Some(info) =
                                entity_methods.get(eid).and_then(|m| m.get(method))
                            {
                                insert_edge(
                                    edges_map,
                                    FlowEdge {
                                        from: from_id.clone(),
                                        to: eid.clone(),
                                        kind: if info.is_mutation {
                                            FlowEdgeKind::Mutates
                                        } else {
                                            FlowEdgeKind::Queries
                                        },
                                        async_edge: false,
                                        label: Some(format!("{method}()")),
                                        emits_events: if info.is_mutation {
                                            info.emitted_events.clone()
                                        } else {
                                            Vec::new()
                                        },
                                        diff: None,
                                    },
                                );
                                break;
                            }
                        }
                    }
                }
            }
            i += 1;
        }

        // 2c. Scan `<JobName>::spawn`
        if let Some(sp_idx) = t.find("::spawn") {
            let before = &t[..sp_idx];
            let job_name = before
                .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
                .unwrap_or("");
            if !job_name.is_empty()
                && let Some(jid) =
                    resolve_job_id(job_name, crate_name, job_by_crate_name, job_by_short)
            {
                insert_edge(
                    edges_map,
                    FlowEdge {
                        from: from_id.clone(),
                        to: jid,
                        kind: FlowEdgeKind::Spawns,
                        async_edge: true,
                        label: Some("spawns".to_string()),
                        emits_events: Vec::new(),
                        diff: None,
                    },
                );
            }
        }
    }
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, ch) in s.char_indices() {
        match ch {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth = (depth - 1).max(0),
            ',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

fn clean_dep_type_name(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(inner) = s.strip_prefix("Arc<").and_then(|r| r.strip_suffix('>')) {
        s = inner.trim();
    }
    if let Some(before_gen) = s.split('<').next() {
        s = before_gen.trim();
    }
    s.rsplit("::").next().unwrap_or(s).trim().to_string()
}

fn take_ident(s: &str) -> &str {
    let end = s
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap_or(s.len());
    &s[..end]
}

fn edge_kind_key(k: FlowEdgeKind) -> &'static str {
    match k {
        FlowEdgeKind::Calls => "calls",
        FlowEdgeKind::Mutates => "mutates",
        FlowEdgeKind::Queries => "queries",
        FlowEdgeKind::PostsLedger => "posts_ledger",
        FlowEdgeKind::Spawns => "spawns",
        FlowEdgeKind::Emits => "emits",
        FlowEdgeKind::Consumes => "consumes",
        FlowEdgeKind::ExternalIo => "external_io",
        FlowEdgeKind::PlanPhase => "plan_phase",
    }
}

fn insert_edge(
    map: &mut BTreeMap<(String, String, &'static str, String), FlowEdge>,
    edge: FlowEdge,
) {
    let key = (
        edge.from.clone(),
        edge.to.clone(),
        edge_kind_key(edge.kind),
        edge.label.clone().unwrap_or_default(),
    );
    map.entry(key)
        .and_modify(|existing| {
            for ev in &edge.emits_events {
                if !existing.emits_events.contains(ev) {
                    existing.emits_events.push(ev.clone());
                }
            }
        })
        .or_insert(edge);
}

fn merge_parallel_edges(edges: Vec<FlowEdge>) -> Vec<FlowEdge> {
    let mut grouped: BTreeMap<(String, String, &'static str), FlowEdge> = BTreeMap::new();
    let mut labels_by_key: HashMap<(String, String, &'static str), BTreeSet<String>> =
        HashMap::new();

    for e in edges {
        let key = (e.from.clone(), e.to.clone(), edge_kind_key(e.kind));
        if let Some(ref lbl) = e.label
            && !lbl.is_empty()
        {
            labels_by_key
                .entry(key.clone())
                .or_default()
                .insert(lbl.clone());
        }
        grouped
            .entry(key)
            .and_modify(|existing| {
                for ev in &e.emits_events {
                    if !existing.emits_events.contains(ev) {
                        existing.emits_events.push(ev.clone());
                    }
                }
            })
            .or_insert(e);
    }

    let mut out = Vec::with_capacity(grouped.len());
    for (k, mut edge) in grouped {
        if let Some(lbls) = labels_by_key.get(&k)
            && !lbls.is_empty()
        {
            let v: Vec<&String> = lbls.iter().collect();
            if v.len() <= 2 {
                edge.label = Some(
                    v.iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                );
            } else {
                edge.label = Some(format!("{}, +{}", v[0], v.len() - 1));
            }
        }
        out.push(edge);
    }
    out
}

fn load_sourcemap_specs(path: &Path) -> HashMap<String, (String, Option<usize>)> {
    let mut out = HashMap::new();
    let Ok(raw) = std::fs::read_to_string(path) else {
        return out;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return out;
    };
    let Some(nodes) = val.get("nodes").and_then(|v| v.as_object()) else {
        return out;
    };
    for (k, v) in nodes {
        let Some(spec) = v.get("spec").and_then(|s| s.as_str()) else {
            continue;
        };
        if let Some((file, line_str)) = spec.rsplit_once(':')
            && let Ok(line) = line_str.parse::<usize>()
        {
            out.insert(k.clone(), (file.to_string(), Some(line)));
        } else {
            out.insert(k.clone(), (spec.to_string(), Some(1)));
        }
    }
    out
}

fn list_files_for_pillar(index: &serde_json::Value, pillar: &str) -> Vec<String> {
    index
        .get("files")
        .and_then(|f| f.get(pillar))
        .and_then(|arr| arr.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_pillar_rel_path(rel_path: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = rel_path.split('/').collect();
    if parts.len() >= 3 {
        let crate_name = parts[1].to_string();
        let stem = parts[2].strip_suffix(".spec")?.to_string();
        Some((crate_name, stem))
    } else {
        None
    }
}

fn parse_entity_methods(content: &str) -> HashMap<String, EntityMethodInfo> {
    let mut out: HashMap<String, EntityMethodInfo> = HashMap::new();
    let mut section = "";
    let mut current_method: Option<String> = None;

    for raw in content.lines() {
        if raw.trim().is_empty() {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        let t = raw.trim();

        if indent == 0 {
            current_method = None;
            if t.starts_with("create ") {
                section = "create";
                current_method = Some("create".to_string());
                out.entry("create".to_string()).or_insert(EntityMethodInfo {
                    is_mutation: true,
                    emitted_events: Vec::new(),
                });
            } else if t == "commands:" {
                section = "commands";
            } else if t == "assertions:" {
                section = "assertions";
            } else if t == "functions:" {
                section = "functions";
            } else {
                section = "";
            }
            continue;
        }

        if section == "create" && indent >= 2 {
            if let Some(ev) = extract_emitted_event(t) {
                let entry = out.entry("create".to_string()).or_insert(EntityMethodInfo {
                    is_mutation: true,
                    emitted_events: Vec::new(),
                });
                if !entry.emitted_events.contains(&ev) {
                    entry.emitted_events.push(ev);
                }
            }
        } else if section == "commands" {
            if indent == 2 {
                if let Some(name) = t.split('(').next().map(str::trim)
                    && !name.is_empty()
                {
                    current_method = Some(name.to_string());
                    out.entry(name.to_string()).or_insert(EntityMethodInfo {
                        is_mutation: true,
                        emitted_events: Vec::new(),
                    });
                }
            } else if indent >= 4
                && let Some(ref cm) = current_method
                && let Some(ev) = extract_emitted_event(t)
                && let Some(info) = out.get_mut(cm)
                && !info.emitted_events.contains(&ev)
            {
                info.emitted_events.push(ev);
            }
        } else if (section == "assertions" || section == "functions") && indent == 2 {
            if let Some(name) = t.split('(').next().map(str::trim)
                && !name.is_empty()
            {
                out.entry(name.to_string()).or_insert(EntityMethodInfo {
                    is_mutation: false,
                    emitted_events: Vec::new(),
                });
            }
        }
    }
    out
}

fn extract_emitted_event(trimmed: &str) -> Option<String> {
    let rest = trimmed
        .strip_prefix("emit ")
        .or_else(|| trimmed.strip_prefix("emits "))?
        .trim();
    // Take the event path before `{`, `(`, or whitespace (e.g. `FooEvent::Accepted` or `Accepted`)
    let head = rest
        .split(|c: char| c.is_whitespace() || c == '{' || c == '(' || c == ',')
        .next()?
        .trim();
    let variant = head.rsplit("::").next()?.trim();
    if variant.is_empty()
        || !variant
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        None
    } else {
        Some(variant.to_string())
    }
}

struct RawArrowTarget {
    tag: String,
    target: String,
    stage_badge: Option<String>,
}

fn parse_staged_spec(content: &str) -> (Option<String>, Vec<RawArrowTarget>) {
    let mut stage_kinds: Vec<String> = Vec::new();
    let mut current_stage: Option<String> = None;
    let mut targets: Vec<RawArrowTarget> = Vec::new();
    let mut in_stages = false;

    for raw in content.lines() {
        let t = raw.trim();
        if raw.starts_with("stages:") {
            in_stages = true;
            continue;
        }
        if !raw.starts_with(' ') && !t.is_empty() && !raw.starts_with("stages:") {
            in_stages = false;
            current_stage = None;
        }
        if !in_stages {
            continue;
        }
        if let Some(rest) = t.strip_prefix("stage [")
            && let Some(end) = rest.find(']')
        {
            let kind = rest[..end].to_string();
            stage_kinds.push(kind.clone());
            current_stage = Some(kind);
            continue;
        }
        if let Some(rest) = t.strip_prefix("-> [")
            && let Some((tag, after)) = rest.split_once("] ")
        {
            targets.push(RawArrowTarget {
                tag: tag.trim().to_string(),
                target: after.trim().to_string(),
                stage_badge: current_stage.clone(),
            });
        }
    }

    let detail = if stage_kinds.is_empty() {
        None
    } else {
        Some(stage_kinds.join(" → "))
    };
    (detail, targets)
}

fn detect_job_subkind(content: &str) -> String {
    for line in content.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some(word) = t.split_whitespace().next() {
            return word.to_string();
        }
    }
    "job".to_string()
}

struct RawPlanPhase {
    name: String,
    blocking: bool,
    after: Vec<String>,
    target_raw: Option<String>,
}

struct RawPlan {
    name: String,
    crate_name: String,
    orchestrator: Option<String>,
    spec_path: String,
    spec_line: usize,
    phases: Vec<RawPlanPhase>,
}

fn parse_plans_spec(content: &str, rel_path: &str) -> Vec<RawPlan> {
    let mut out = Vec::new();
    let mut cur: Option<RawPlan> = None;

    for (idx0, raw) in content.lines().enumerate() {
        let t = raw.trim();
        if let Some(rest) = t.strip_prefix("plan ") {
            if let Some(prev) = cur.take() {
                out.push(prev);
            }
            let name = rest
                .split_whitespace()
                .next()
                .unwrap_or("Plan")
                .trim_end_matches(':')
                .to_string();
            let mut crate_name = "lana-app".to_string();
            let mut orchestrator = None;
            if let Some(bracket_start) = rest.find('[')
                && let Some(bracket_end) = rest.rfind(']')
            {
                let meta = &rest[bracket_start + 1..bracket_end];
                for part in meta.split(',') {
                    let part = part.trim();
                    if let Some(c) = part.strip_prefix("crate:") {
                        crate_name = c.trim().to_string();
                    } else if let Some(o) = part.strip_prefix("orchestrator:") {
                        orchestrator = Some(o.trim().to_string());
                    }
                }
            }
            cur = Some(RawPlan {
                name,
                crate_name,
                orchestrator,
                spec_path: rel_path.to_string(),
                spec_line: idx0 + 1,
                phases: Vec::new(),
            });
            continue;
        }

        if let Some(ref mut plan) = cur
            && let Some(rest) = t.strip_prefix("phase ")
        {
            let phase_name = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_string();
            let blocking = rest.contains("[blocking]");
            let mut after = Vec::new();
            if let Some(after_idx) = rest.find("after [") {
                let slice = &rest[after_idx + "after [".len()..];
                if let Some(end) = slice.find(']') {
                    for dep in slice[..end].split(',') {
                        let d = dep.trim();
                        if !d.is_empty() {
                            after.push(d.to_string());
                        }
                    }
                }
            }
            let target_raw = if let Some(arrow_idx) = rest.find("-> ") {
                let after_arrow = &rest[arrow_idx + 3..];
                let tgt = after_arrow
                    .split(" after [")
                    .next()
                    .unwrap_or(after_arrow)
                    .trim();
                if tgt.is_empty() {
                    None
                } else {
                    Some(tgt.to_string())
                }
            } else {
                None
            };
            plan.phases.push(RawPlanPhase {
                name: phase_name,
                blocking,
                after,
                target_raw,
            });
        }
    }
    if let Some(last) = cur {
        out.push(last);
    }
    out
}

struct RawGqlEntry {
    kind: String,
    name: String,
    sig: Option<String>,
    line: usize,
    targets: Vec<RawArrowTarget>,
}

fn parse_graphql_spec(content: &str) -> Vec<RawGqlEntry> {
    let mut out = Vec::new();
    let mut cur: Option<RawGqlEntry> = None;

    for (idx0, raw) in content.lines().enumerate() {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if !raw.starts_with(' ') {
            if let Some(prev) = cur.take() {
                out.push(prev);
            }
            for kw in ["gql_mutation", "gql_query", "gql_subscription", "http_route"] {
                if let Some(rest) = t.strip_prefix(&format!("{kw} ")) {
                    let body = rest.trim_end_matches(':');
                    let (name, sig) = if kw == "http_route" {
                        // e.g. POST /webhook/custodian/{provider}(path: ...) -> Response
                        let name_part = body.split('(').next().unwrap_or(body).trim().to_string();
                        (name_part, Some(body.to_string()))
                    } else {
                        let name_part = body.split('(').next().unwrap_or(body).trim().to_string();
                        let ret_part = body
                            .split("->")
                            .nth(1)
                            .map(|s| format!("-> {}", s.trim()));
                        (name_part, ret_part)
                    };
                    cur = Some(RawGqlEntry {
                        kind: kw.to_string(),
                        name,
                        sig,
                        line: idx0 + 1,
                        targets: Vec::new(),
                    });
                    break;
                }
            }
        } else if let Some(ref mut ent) = cur
            && let Some(rest) = t.strip_prefix("-> [")
            && let Some((tag, after)) = rest.split_once("] ")
        {
            ent.targets.push(RawArrowTarget {
                tag: tag.trim().to_string(),
                target: after.trim().to_string(),
                stage_badge: None,
            });
        }
    }
    if let Some(last) = cur {
        out.push(last);
    }
    out
}

struct RawEventEmitter {
    crate_name: String,
    entity_name: String,
    entity_event: String,
}

enum RawEventConsumer {
    Job {
        crate_name: String,
        job_name: String,
        via: Option<String>,
    },
    GqlSubscription {
        server: String,
        sub_name: String,
    },
}

struct RawPublicEvent {
    name: String,
    line: usize,
    emitted_by: Vec<RawEventEmitter>,
    consumed_by: Vec<RawEventConsumer>,
}

fn parse_public_events_spec(content: &str) -> (String, Vec<RawPublicEvent>) {
    let mut family = String::new();
    let mut out = Vec::new();
    let mut cur: Option<RawPublicEvent> = None;
    let mut mode = "";

    for (idx0, raw) in content.lines().enumerate() {
        let t = raw.trim();
        if let Some(rest) = t.strip_prefix("public_events ") {
            family = rest.trim().to_string();
            continue;
        }
        if let Some(rest) = t.strip_prefix("event ")
            && !raw.starts_with(' ')
        {
            if let Some(prev) = cur.take() {
                out.push(prev);
            }
            cur = Some(RawPublicEvent {
                name: rest.trim().trim_end_matches(':').to_string(),
                line: idx0 + 1,
                emitted_by: Vec::new(),
                consumed_by: Vec::new(),
            });
            mode = "";
            continue;
        }
        let Some(ref mut ev) = cur else { continue };
        if t == "emitted_by:" {
            mode = "emit";
        } else if t == "consumed_by:" {
            mode = "consume";
        } else if let Some(item) = t.strip_prefix("- ") {
            if mode == "emit" {
                // e.g. entity core-access::Role on Initialized [persistent]
                if let Some(rest) = item.strip_prefix("entity ")
                    && let Some((ent_path, after_on)) = rest.split_once(" on ")
                    && let Some((cn, en)) = split_pair(ent_path.trim())
                {
                    let ev_variant = after_on
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_string();
                    ev.emitted_by.push(RawEventEmitter {
                        crate_name: cn.to_string(),
                        entity_name: en.to_string(),
                        entity_event: ev_variant,
                    });
                }
            } else if mode == "consume" {
                if let Some(rest) = item.strip_prefix("job ") {
                    let (job_path, via) = match rest.split_once(" (") {
                        Some((a, b)) => (a.trim(), Some(b.trim_end_matches(')').to_string())),
                        None => (rest.trim(), None),
                    };
                    if let Some((cn, jn)) = split_pair(job_path) {
                        ev.consumed_by.push(RawEventConsumer::Job {
                            crate_name: cn.to_string(),
                            job_name: jn.to_string(),
                            via,
                        });
                    }
                } else if let Some(rest) = item.strip_prefix("gql_subscription ")
                    && let Some((srv, sub)) = split_pair(rest.trim())
                {
                    ev.consumed_by.push(RawEventConsumer::GqlSubscription {
                        server: srv.to_string(),
                        sub_name: sub.to_string(),
                    });
                }
            }
        }
    }
    if let Some(last) = cur {
        out.push(last);
    }
    (family, out)
}

fn parse_tagged_caller(s: &str) -> Option<(&str, &str)> {
    let rest = s.strip_prefix('[')?;
    let (tag, body) = rest.split_once("] ")?;
    Some((tag.trim(), body.trim()))
}

fn split_pair(s: &str) -> Option<(&str, &str)> {
    let mut parts = s.split("::");
    let a = parts.next()?.trim();
    let b = parts.next()?.trim();
    if a.is_empty() || b.is_empty() {
        None
    } else {
        Some((a, b))
    }
}

fn split_triple(s: &str) -> Option<(&str, &str, &str)> {
    let mut parts = s.split("::");
    let a = parts.next()?.trim();
    let b = parts.next()?.trim();
    let c = parts.next()?.trim();
    if a.is_empty() || b.is_empty() || c.is_empty() {
        None
    } else {
        Some((a, b, c))
    }
}

fn resolve_effect_target(
    raw: &str,
    default_crate: &str,
    by_crate: &HashMap<(String, String), String>,
    by_short: &HashMap<String, Vec<String>>,
) -> Option<String> {
    // Format: crate::EffectName::execute  OR  crate::EffectName  OR  EffectName::run
    let segs: Vec<&str> = raw.split("::").map(str::trim).collect();
    if segs.len() >= 2 {
        if let Some(id) = by_crate.get(&(segs[0].to_string(), segs[1].to_string())) {
            return Some(id.clone());
        }
        if let Some(id) = by_crate.get(&(default_crate.to_string(), segs[0].to_string())) {
            return Some(id.clone());
        }
        if let Some(v) = by_short.get(segs[1]).filter(|v| v.len() == 1) {
            return Some(v[0].clone());
        }
        if let Some(v) = by_short.get(segs[0]).filter(|v| v.len() == 1) {
            return Some(v[0].clone());
        }
    } else if segs.len() == 1 {
        if let Some(id) = by_crate.get(&(default_crate.to_string(), segs[0].to_string())) {
            return Some(id.clone());
        }
        if let Some(v) = by_short.get(segs[0]).filter(|v| v.len() == 1) {
            return Some(v[0].clone());
        }
    }
    None
}

fn resolve_service_op_target(
    raw: &str,
    default_crate: &str,
    by_key: &HashMap<(String, String), String>,
    by_short: &HashMap<String, Vec<(String, String)>>,
) -> Option<(String, String, String)> {
    let segs: Vec<&str> = raw.split("::").map(str::trim).collect();
    if segs.len() == 3 {
        return Some((
            segs[0].to_string(),
            segs[1].to_string(),
            segs[2].to_string(),
        ));
    }
    if segs.len() == 2 {
        let svc = segs[0];
        let op = segs[1];
        if by_key.contains_key(&(default_crate.to_string(), svc.to_string())) {
            return Some((default_crate.to_string(), svc.to_string(), op.to_string()));
        }
        if let Some(list) = by_short.get(svc) {
            if list.len() == 1 {
                return Some((list[0].0.clone(), svc.to_string(), op.to_string()));
            }
            if let Some((c, _)) = list.iter().find(|(c, _)| c == default_crate) {
                return Some((c.clone(), svc.to_string(), op.to_string()));
            }
        }
    }
    None
}

fn resolve_entity_method_target(
    raw: &str,
    default_crate: &str,
    by_crate: &HashMap<(String, String), String>,
    by_short: &HashMap<String, Vec<String>>,
) -> Option<(String, String)> {
    let segs: Vec<&str> = raw.split("::").map(str::trim).collect();
    if segs.len() == 3 {
        let id = by_crate.get(&(segs[0].to_string(), segs[1].to_string()))?;
        return Some((id.clone(), segs[2].trim_end_matches("()").to_string()));
    }
    if segs.len() == 2 {
        let ent = segs[0];
        let method = segs[1].trim_end_matches("()").to_string();
        if let Some(id) = by_crate.get(&(default_crate.to_string(), ent.to_string())) {
            return Some((id.clone(), method));
        }
        if let Some(v) = by_short.get(ent).filter(|v| v.len() == 1) {
            return Some((v[0].clone(), method));
        }
    }
    None
}

fn resolve_repo_to_entity(
    raw: &str,
    default_crate: &str,
    by_crate: &HashMap<(String, String), String>,
    by_short: &HashMap<String, Vec<String>>,
) -> Option<(String, String)> {
    // e.g. core-access::UserRepo::find_by_id_in_op -> entity core-access::User
    let segs: Vec<&str> = raw.split("::").map(str::trim).collect();
    let (crate_hint, repo_name, method) = match segs.as_slice() {
        [c, r, m] => (*c, *r, *m),
        [r, m] => (default_crate, *r, *m),
        _ => return None,
    };
    let entity_name = repo_name.strip_suffix("Repo").unwrap_or(repo_name);
    if let Some(id) = by_crate.get(&(crate_hint.to_string(), entity_name.to_string())) {
        return Some((id.clone(), method.to_string()));
    }
    if let Some(v) = by_short.get(entity_name).filter(|v| v.len() == 1) {
        return Some((v[0].clone(), method.to_string()));
    }
    None
}

fn resolve_job_id(
    raw: &str,
    default_crate: &str,
    by_crate: &HashMap<(String, String), String>,
    by_short: &HashMap<String, Vec<String>>,
) -> Option<String> {
    let segs: Vec<&str> = raw.split("::").map(str::trim).collect();
    if segs.len() >= 2 {
        if let Some(id) = by_crate.get(&(segs[0].to_string(), segs[1].to_string())) {
            return Some(id.clone());
        }
        if let Some(v) = by_short.get(segs[1]).filter(|v| v.len() == 1) {
            return Some(v[0].clone());
        }
    } else if segs.len() == 1 {
        if let Some(id) = by_crate.get(&(default_crate.to_string(), segs[0].to_string())) {
            return Some(id.clone());
        }
        if let Some(v) = by_short.get(segs[0]).filter(|v| v.len() == 1) {
            return Some(v[0].clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn extracts_qualified_and_unqualified_emitted_events() {
        assert_eq!(
            extract_emitted_event("emit Initialized { id = builder.id() }"),
            Some("Initialized".to_string())
        );
        assert_eq!(
            extract_emitted_event(
                "emit AltCreditFacilityProposalEvent::Accepted { status = Foo::Bar }"
            ),
            Some("Accepted".to_string())
        );
        assert_eq!(
            extract_emitted_event("emit Posted { id = ManualTransactionId::from(self.id) }"),
            Some("Posted".to_string())
        );
    }

    #[test]
    fn parses_real_compiled_atlas_if_present() {
        let dir = Path::new("../../data/atlases/GaloyMoney__lana-bank@8a349fb332");
        if !dir.join("index.json").exists() {
            return;
        }
        let g = build_flow_graph(dir).expect("build_flow_graph");
        assert!(g.nodes.len() > 500, "expected >500 flow nodes, got {}", g.nodes.len());
        assert!(g.edges.len() > 1000, "expected >1000 flow edges, got {}", g.edges.len());
        assert!(!g.plans.is_empty(), "expected EodPlan");
        let ids: HashSet<&str> = g.nodes.iter().map(|n| n.id.as_str()).collect();
        for e in &g.edges {
            assert!(ids.contains(e.from.as_str()), "dangling from: {}", e.from);
            assert!(ids.contains(e.to.as_str()), "dangling to: {}", e.to);
        }
    }
}
