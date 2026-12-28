use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::flows::{FlowDiffStatus, FlowGraph};
use crate::store::{JobKind, JobStatus, Store};

const PROTOCOL_VERSION: &str = "2025-03-26";
/// Specs at or below this size are auto-inlined in `compile_business_diff(detail="overview")`
/// so small diffs finish in a single round-trip while larger diffs stay compact.
const AUTO_INLINE_SPEC_MAX_BYTES: usize = 3_500;

const MCP_INSTRUCTIONS: &str = "\
Archetype deterministically compiles event-sourced Rust codebases into a canonical Business Representation (entities & statecharts, value objects, domain rejections vs faults, services, async jobs, outbox effects, accounting/ledger rules, public events, and API/app execution flows).

STRICT SCOPE — BUSINESS & DOMAIN ANALYSIS ONLY:
- Analyze Archetype outputs ONLY to understand business behavior, domain invariants, state transitions, guards, rejections vs faults, cross-crate workflows, async jobs/effects, accounting/retention rules, and blast radius.
- Do NOT use Archetype for syntax, formatting, code style, UI/CSS, helper/adapter internals, or low-level implementation details. Treat Omission Radar files strictly as out-of-scope boundaries.

PROGRESSIVE DISCLOSURE (MINIMIZE CONTEXT WINDOW USAGE):
1. Level 1 (Triage): Call `compile_business_diff` with a GitHub PR URL, commit URL, compare URL, OR repo URL + `base_ref` & `head_ref` (branches, tags, or SHAs). By default (`detail=\"overview\"`) it returns only a compact triage overview (Summary, Flow Diff counts, Omission Radar, `web_url`) — auto-inlining full diffs only when tiny.
2. Level 2 (Targeted Business Diff): Pull only what changed via `get_business_diff(diff_id, section=\"diffs\", pillar=...)`, `get_business_diff(..., section=\"stacks\")`, and/or `get_business_flow_diff(diff_id)` (compact changed nodes/edges/async hops only).
3. Level 3 (1-Hop Unchanged Business Context): Only when needed to verify a specific unchanged business invariant, call `list_business_context` + batched `read_business_context(diff_id, paths=[...])` directly on `diff_id`. Do NOT call `compile_business_model` when analyzing a diff.
4. Level 4 (Standalone / Citations): Use `compile_business_model` only for standalone architecture exploration with no diff, and `lookup_source` only when exact GitHub file:line citations are needed.";

pub fn router() -> Router<Arc<Store>> {
    Router::new().route(
        "/mcp",
        post(handle_mcp_post)
            .get(handle_mcp_get)
            .delete(handle_mcp_delete),
    )
}

async fn handle_mcp_get() -> Response {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, HeaderValue::from_static("POST, DELETE"))],
        "Streamable HTTP MCP server: send JSON-RPC requests via POST /mcp",
    )
        .into_response()
}

async fn handle_mcp_delete() -> StatusCode {
    StatusCode::NO_CONTENT
}

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i64,
    message: String,
}

impl JsonRpcResponse {
    fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        }
    }

    fn err(id: Value, code: i64, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

async fn handle_mcp_post(
    State(store): State<Arc<Store>>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Response {
    let incoming_session = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(String::from);

    if let Some(arr) = payload.as_array() {
        let mut responses = Vec::new();
        let mut new_session: Option<String> = None;
        for item in arr {
            match serde_json::from_value::<JsonRpcRequest>(item.clone()) {
                Ok(req) => {
                    if let Some((resp, sess)) = dispatch_one(&store, req).await {
                        if sess.is_some() {
                            new_session = sess;
                        }
                        responses.push(resp);
                    }
                }
                Err(e) => {
                    responses.push(JsonRpcResponse::err(
                        Value::Null,
                        -32600,
                        format!("invalid JSON-RPC request: {e}"),
                    ));
                }
            }
        }
        if responses.is_empty() {
            return StatusCode::ACCEPTED.into_response();
        }
        return json_response(StatusCode::OK, json!(responses), new_session.or(incoming_session));
    }

    let req: JsonRpcRequest = match serde_json::from_value(payload) {
        Ok(r) => r,
        Err(e) => {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!(JsonRpcResponse::err(
                    Value::Null,
                    -32700,
                    format!("invalid JSON-RPC payload: {e}")
                )),
                incoming_session,
            );
        }
    };

    match dispatch_one(&store, req).await {
        Some((resp, new_session)) => {
            json_response(StatusCode::OK, json!(resp), new_session.or(incoming_session))
        }
        None => StatusCode::ACCEPTED.into_response(),
    }
}

fn json_response(status: StatusCode, body: Value, session_id: Option<String>) -> Response {
    let mut resp = (status, Json(body)).into_response();
    if let Some(sid) = session_id
        && let Ok(hv) = HeaderValue::from_str(&sid)
    {
        resp.headers_mut().insert("mcp-session-id", hv);
    }
    resp
}

async fn dispatch_one(
    store: &Arc<Store>,
    req: JsonRpcRequest,
) -> Option<(JsonRpcResponse, Option<String>)> {
    let id = req.id?;

    match req.method.as_str() {
        "initialize" => {
            let client_ver = req
                .params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or(PROTOCOL_VERSION);
            let negotiated = match client_ver {
                "2024-11-05" | "2025-03-26" | "2025-06-18" => client_ver,
                _ => PROTOCOL_VERSION,
            };
            let session_id = uuid::Uuid::new_v4().to_string();
            let result = json!({
                "protocolVersion": negotiated,
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "subscribe": false, "listChanged": false }
                },
                "serverInfo": {
                    "name": "archetype",
                    "version": env!("CARGO_PKG_VERSION")
                },
                "instructions": MCP_INSTRUCTIONS
            });
            Some((JsonRpcResponse::ok(id, result), Some(session_id)))
        }
        "ping" => Some((JsonRpcResponse::ok(id, json!({})), None)),
        "tools/list" => Some((JsonRpcResponse::ok(id, json!({ "tools": tool_definitions() })), None)),
        "tools/call" => {
            let name = req
                .params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let res = call_tool(store, name, args).await;
            Some((JsonRpcResponse::ok(id, res), None))
        }
        "resources/list" => {
            let resources = list_resources(store);
            Some((JsonRpcResponse::ok(id, json!({ "resources": resources })), None))
        }
        "resources/read" => {
            let uri = req
                .params
                .get("uri")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            match read_resource(store, uri) {
                Ok(val) => Some((JsonRpcResponse::ok(id, val), None)),
                Err(e) => Some((JsonRpcResponse::err(id, -32602, format!("{e:#}")), None)),
            }
        }
        other => Some((
            JsonRpcResponse::err(id, -32601, format!("method not found: `{other}`")),
            None,
        )),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "compile_business_diff",
            "description": "Level 1 (Triage): Compile the deterministic business-domain diff for a GitHub PR URL, commit URL, compare URL, OR any two git refs on a repository (`base_ref` + `head_ref` branches/tags/SHAs, or `range`). Returns a compact overview (Summary, Flow Diff counts, Omission Radar, clickable `web_url`) by default to minimize context usage. Business analysis only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "GitHub PR URL (https://github.com/org/repo/pull/123 or org/repo#123), commit URL, compare URL (https://github.com/org/repo/compare/base...head), or repo URL/shorthand (`org/repo`) when diffing via `base_ref`/`head_ref` or `range`."
                    },
                    "base_ref": {
                        "type": "string",
                        "description": "Base git ref (branch, tag, or commit SHA, e.g. `main`, `v1.2.0`, `4a22c614`) for ref-based diffing when `url` is a repository. Computes merge-base diff `base_ref...head_ref`."
                    },
                    "head_ref": {
                        "type": "string",
                        "description": "Head git ref (branch, tag, or commit SHA, e.g. `feat/alt-credit`, `HEAD`) for ref-based diffing. Defaults to `HEAD` when `base_ref` is given."
                    },
                    "range": {
                        "type": "string",
                        "description": "Explicit git range (`<base>...<head>` for merge-base or `<base>..<head>` for direct 2-dot diff) when `url` is a repo. Ignored if `base_ref` or `head_ref` is set."
                    },
                    "detail": {
                        "type": "string",
                        "enum": ["overview", "full"],
                        "description": "Response detail level (default: `overview`). `overview` returns compact Summary + Flow Diff stats + Omission Radar (~1-2 KB, auto-inlining full spec only if <=3.5 KB). Pass `full` only when you want the entire compiled diff at once."
                    },
                    "force": {
                        "type": "boolean",
                        "description": "Force recompile even if cached on disk (default: false)."
                    }
                },
                "required": ["url"]
            }
        },
        {
            "name": "get_business_diff",
            "description": "Level 2 (Targeted Business Diff): Fetch a specific section of a compiled business diff (`diffs`, `stacks`, `summary`, `radar`, or `all`). Filter `diffs` by `pillar` or `file` to minimize context tokens.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "diff_id": {
                        "type": "string",
                        "description": "The `diff_id` returned by `compile_business_diff` or `list_cached`."
                    },
                    "section": {
                        "type": "string",
                        "enum": ["diffs", "stacks", "summary", "radar", "all"],
                        "description": "Which section to return (default: `diffs`)."
                    },
                    "pillar": {
                        "type": "string",
                        "enum": ["entities", "db", "accounting", "events", "jobs", "effects", "services", "graphql", "crates"],
                        "description": "Optional domain pillar filter when `section` is `diffs` (e.g. `entities`, `services`, `accounting`)."
                    },
                    "file": {
                        "type": "string",
                        "description": "Optional path substring filter when `section` is `diffs` (e.g. `AltCreditFacilityProposal.spec`)."
                    }
                },
                "required": ["diff_id"]
            }
        },
        {
            "name": "get_business_flow_diff",
            "description": "Level 2 (Flow Graph Diff): Return a compact text summary of ONLY the added, modified, and removed business flow nodes, edges (including async job/outbox hops and emitted events), and affected API/job entrypoints for a compiled business diff.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "diff_id": {
                        "type": "string",
                        "description": "The `diff_id` returned by `compile_business_diff`."
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Max changed nodes/edges to display per group (default: 50, max: 150)."
                    }
                },
                "required": ["diff_id"]
            }
        },
        {
            "name": "list_business_context",
            "description": "Level 3 (1-Hop Context Discovery): List unchanged business `.spec` files in a compiled diff's embedded base snapshot, filtered by pillar, crate_name, or query. Use this instead of `compile_business_model` when analyzing a diff.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "diff_id": { "type": "string" },
                    "pillar": {
                        "type": "string",
                        "enum": ["entities", "db", "accounting", "events", "jobs", "effects", "services", "graphql", "crates"]
                    },
                    "crate_name": { "type": "string" },
                    "query": { "type": "string" }
                },
                "required": ["diff_id"]
            }
        },
        {
            "name": "read_business_context",
            "description": "Level 3 (Batched 1-Hop Context Read): Read 1 to 8 unchanged business `.spec` files from a compiled diff's base snapshot in a SINGLE call to verify surrounding domain invariants. Prefer batching related paths over multiple calls.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "diff_id": { "type": "string" },
                    "paths": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1,
                        "maxItems": 8,
                        "description": "Relative `.spec` paths returned by `list_business_context` (max 8 per batch)."
                    },
                    "max_chars_per_file": {
                        "type": "integer",
                        "description": "Optional truncation cap per file to protect context window (default: 8000)."
                    }
                },
                "required": ["diff_id", "paths"]
            }
        },
        {
            "name": "compile_business_model",
            "description": "Level 4 (Standalone Repo Exploration — NOT for diffs): Compile the complete canonical business model (`.domain/` specs) of a repository at a branch/tag/SHA when exploring architecture with no diff. For PRs or ref diffs, use `compile_business_diff` + `list_business_context` + `read_business_context` instead.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "GitHub repo URL (https://github.com/org/repo), tree URL, commit URL, PR URL, or `owner/repo` shorthand."
                    },
                    "ref": {
                        "type": "string",
                        "description": "Optional branch, tag, or commit SHA (defaults to default branch HEAD)."
                    },
                    "force": {
                        "type": "boolean",
                        "description": "Force recompile even if cached on disk (default: false)."
                    }
                },
                "required": ["url"]
            }
        },
        {
            "name": "list_business_specs",
            "description": "Level 4: List `.spec` files inside a standalone compiled business model (`model_id`), optionally filtered by pillar, crate_name, or query.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "model_id": { "type": "string" },
                    "pillar": {
                        "type": "string",
                        "enum": ["entities", "db", "accounting", "events", "jobs", "effects", "services", "graphql", "crates"]
                    },
                    "crate_name": { "type": "string" },
                    "query": { "type": "string" }
                },
                "required": ["model_id"]
            }
        },
        {
            "name": "read_business_spec",
            "description": "Level 4: Read a single `.spec` file from a standalone compiled business model (`model_id`, e.g. `entities/core-credit/CreditFacility.spec`).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "model_id": { "type": "string" },
                    "path": { "type": "string", "description": "Relative .spec path returned by `list_business_specs`." }
                },
                "required": ["model_id", "path"]
            }
        },
        {
            "name": "lookup_source",
            "description": "Level 4 (Citations Only): Resolve business spec nodes/anchors in a compiled business model or business diff to exact Rust file:start..end locations and GitHub blob permalinks for citing business findings.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["model", "diff"] },
                    "id": { "type": "string", "description": "`model_id` or `diff_id`." },
                    "query": { "type": "string", "description": "Substring to match against node_id, spec anchor, or Rust file path." },
                    "limit": { "type": "integer", "description": "Max results (default: 15, max: 50)." }
                },
                "required": ["kind", "id", "query"]
            }
        },
        {
            "name": "list_cached",
            "description": "List previously compiled Business Diffs and Business Models cached on the server in a compact 1-line-per-entry format.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }
    ])
}

fn tool_ok(text: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

fn tool_err(msg: impl Into<String>) -> Value {
    json!({
        "content": [{ "type": "text", "text": msg.into() }],
        "isError": true
    })
}

fn arg_diff_id(args: &Value) -> Option<&str> {
    args.get("diff_id")
        .or_else(|| args.get("review_id"))
        .and_then(|v| v.as_str())
}

fn arg_model_id(args: &Value) -> Option<&str> {
    args.get("model_id")
        .or_else(|| args.get("atlas_id"))
        .and_then(|v| v.as_str())
}

async fn call_tool(store: &Arc<Store>, name: &str, args: Value) -> Value {
    match name {
        "compile_business_diff" | "compile_review" => {
            let Some(url) = args.get("url").and_then(|v| v.as_str()) else {
                return tool_err("missing required argument `url`");
            };
            let base_ref = args
                .get("base_ref")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let head_ref = args
                .get("head_ref")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let explicit_range = args
                .get("range")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let computed_range: Option<String> = match (base_ref, head_ref) {
                (Some(b), Some(h)) => Some(format!("{b}...{h}")),
                (Some(b), None) => Some(format!("{b}...HEAD")),
                (None, Some(h)) => Some(format!("{h}~1..{h}")),
                (None, None) => explicit_range.map(String::from),
            };

            let detail_full = match args.get("detail").and_then(|v| v.as_str()) {
                Some("full") => true,
                Some("overview") => false,
                _ => args
                    .get("include_spec")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            };
            let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);

            let job_label = match &computed_range {
                Some(r) => format!("{url} ({r})"),
                None => url.to_string(),
            };
            let job = store.create_job(JobKind::Review, job_label).await;
            match store
                .compile_review(url, computed_range.as_deref(), force, Some(&job.job_id))
                .await
            {
                Ok((meta, cached)) => {
                    let mut out = String::new();
                    out.push_str(&format!("diff_id: {}\n", meta.id));
                    out.push_str(&format!(
                        "repo: {}/{} ({}..{})\n",
                        meta.owner,
                        meta.repo,
                        &meta.base_sha[..meta.base_sha.len().min(10)],
                        &meta.head_sha[..meta.head_sha.len().min(10)]
                    ));
                    if let Some(web_url) = store.review_web_url(&meta.id) {
                        out.push_str(&format!("web_url: {web_url}\n"));
                    }
                    if let Some(gh) = &meta.github_url {
                        out.push_str(&format!("github_url: {gh}\n"));
                    }
                    out.push_str(&format!(
                        "cached: {} | compile_ms: {} | has_base_snapshot: {}\n",
                        cached, meta.compile_ms, meta.has_base
                    ));

                    if let Ok(flow_json) = store.read_review_diff_flows_json(&meta.id).await
                        && let Ok(fg) = serde_json::from_str::<FlowGraph>(&flow_json)
                        && let Some(ds) = fg.diff_summary
                    {
                        out.push_str(&format!(
                            "flow_diff: +{} added, ~{} modified, -{} removed nodes | +{} added, -{} removed edges | {} affected entrypoints\n",
                            ds.added_nodes,
                            ds.modified_nodes,
                            ds.removed_nodes,
                            ds.added_edges,
                            ds.removed_edges,
                            ds.affected_root_ids.len()
                        ));
                    }

                    if let Some(title) = &meta.title {
                        out.push_str(&format!("\n### Change Intent\n{title}\n"));
                        if let Some(body) = &meta.body
                            && !body.trim().is_empty()
                        {
                            let body_trimmed = body.trim();
                            if body_trimmed.len() > 600 && !detail_full {
                                out.push_str(&format!("\n{}…\n", truncate_str(body_trimmed, 600)));
                            } else {
                                out.push_str(&format!("\n{body_trimmed}\n"));
                            }
                        }
                    }

                    match store.read_review_spec(&meta.id) {
                        Ok(spec) => {
                            if detail_full || spec.len() <= AUTO_INLINE_SPEC_MAX_BYTES {
                                out.push_str("\n---\n");
                                out.push_str(&spec);
                            } else {
                                out.push_str("\n---\n");
                                out.push_str(&slice_review_section(&spec, "summary"));
                                let radar = slice_review_section(&spec, "radar");
                                if !radar.is_empty() && radar.starts_with("## 4.") {
                                    out.push_str("\n\n");
                                    out.push_str(&radar);
                                }
                                out.push_str(&format!(
                                    "\n\n[Progressive disclosure: full business diff is {} bytes. Drill down selectively via `get_business_diff(diff_id=\"{}\", section=\"diffs\", pillar=...)`, `get_business_diff(..., section=\"stacks\")`, `get_business_flow_diff(diff_id=\"{}\")`, or `list_business_context` + `read_business_context`.]\n",
                                    spec.len(),
                                    meta.id,
                                    meta.id
                                ));
                            }
                        }
                        Err(e) => {
                            return tool_err(format!("compiled but failed to read spec: {e}"));
                        }
                    }
                    tool_ok(out)
                }
                Err(e) => {
                    let msg = format!("{e:#}");
                    store
                        .update_job(&job.job_id, |j| {
                            j.status = JobStatus::Failed;
                            j.error = Some(msg.clone());
                            j.finished_at = Some(chrono::Utc::now());
                        })
                        .await;
                    tool_err(msg)
                }
            }
        }
        "get_business_diff" | "get_review" => {
            let Some(diff_id) = arg_diff_id(&args) else {
                return tool_err("missing required argument `diff_id`");
            };
            let section = args
                .get("section")
                .and_then(|v| v.as_str())
                .unwrap_or("diffs");
            let pillar = args
                .get("pillar")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let file = args
                .get("file")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            match store.read_review_spec(diff_id) {
                Ok(spec) => {
                    let sliced = slice_review_section(&spec, section);
                    let out = if section == "diffs" && (pillar.is_some() || file.is_some()) {
                        filter_spec_diffs_section(&sliced, pillar, file)
                    } else {
                        sliced
                    };
                    tool_ok(out)
                }
                Err(e) => tool_err(format!("{e:#}")),
            }
        }
        "get_business_flow_diff" | "get_flow_diff" => {
            let Some(diff_id) = arg_diff_id(&args) else {
                return tool_err("missing required argument `diff_id`");
            };
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(50)
                .clamp(1, 150) as usize;
            match store.read_review_diff_flows_json(diff_id).await {
                Ok(raw) => match serde_json::from_str::<FlowGraph>(&raw) {
                    Ok(fg) => tool_ok(format_compact_flow_diff(diff_id, &fg, limit)),
                    Err(e) => tool_err(format!("failed to decode flow diff: {e}")),
                },
                Err(e) => tool_err(format!("{e:#}")),
            }
        }
        "list_business_context" | "list_review_files" => {
            let Some(diff_id) = arg_diff_id(&args) else {
                return tool_err("missing required argument `diff_id`");
            };
            let pillar = args.get("pillar").and_then(|v| v.as_str());
            let crate_name = args.get("crate_name").and_then(|v| v.as_str());
            let query = args.get("query").and_then(|v| v.as_str());
            match store.list_review_base_files(diff_id, pillar, crate_name, query) {
                Ok(files) => {
                    let mut text = format!(
                        "{} matching base business spec file(s) for {}:\n",
                        files.len(),
                        diff_id
                    );
                    for f in files {
                        text.push_str(&f);
                        text.push('\n');
                    }
                    tool_ok(text)
                }
                Err(e) => tool_err(format!("{e:#}")),
            }
        }
        "read_business_context" | "read_review_files" => {
            let Some(diff_id) = arg_diff_id(&args) else {
                return tool_err("missing required argument `diff_id`");
            };
            let Some(paths_arr) = args.get("paths").and_then(|v| v.as_array()) else {
                return tool_err("missing required array argument `paths`");
            };
            if paths_arr.is_empty() {
                return tool_err("`paths` must contain at least 1 file path");
            }
            let max_chars = args
                .get("max_chars_per_file")
                .and_then(|v| v.as_u64())
                .unwrap_or(8_000)
                .clamp(500, 40_000) as usize;
            let mut out = String::new();
            for item in paths_arr.iter().take(8) {
                let Some(path) = item.as_str() else { continue };
                out.push_str(&format!("=== {path} ===\n"));
                match store.read_review_base_file(diff_id, path) {
                    Ok(content) => {
                        if content.len() > max_chars {
                            out.push_str(truncate_str(&content, max_chars));
                            out.push_str(&format!(
                                "\n... [truncated at {max_chars}/{} bytes]\n\n",
                                content.len()
                            ));
                        } else {
                            out.push_str(&content);
                            if !content.ends_with('\n') {
                                out.push('\n');
                            }
                            out.push('\n');
                        }
                    }
                    Err(e) => {
                        out.push_str(&format!("[error: {e:#}]\n\n"));
                    }
                }
            }
            if paths_arr.len() > 8 {
                out.push_str("[note: capped at 8 files per batch; call again if more are needed]\n");
            }
            tool_ok(out)
        }
        "compile_business_model" | "compile_atlas" => {
            let Some(url) = args.get("url").and_then(|v| v.as_str()) else {
                return tool_err("missing required argument `url`");
            };
            let git_ref = args.get("ref").and_then(|v| v.as_str());
            let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);

            let job = store.create_job(JobKind::Atlas, url.to_string()).await;
            match store
                .compile_atlas(url, git_ref, force, Some(&job.job_id))
                .await
            {
                Ok((meta, cached)) => {
                    let mut text = format!(
                        "model_id: {}\nrepo: {}/{} @ {} ({})\ncached: {} | compile_ms: {}\nstats: {} files ({} entities, {} values, {} db, {} accounting, {} events, {} jobs, {} effects, {} services, {} graphql; {} KB)\n",
                        meta.id,
                        meta.owner,
                        meta.repo,
                        meta.git_ref,
                        &meta.sha[..meta.sha.len().min(10)],
                        cached,
                        meta.compile_ms,
                        meta.stats.total_files,
                        meta.stats.entity_files,
                        meta.stats.value_files,
                        meta.stats.db_files,
                        meta.stats.accounting_files,
                        meta.stats.event_files,
                        meta.stats.job_files,
                        meta.stats.effect_files,
                        meta.stats.service_files,
                        meta.stats.graphql_files,
                        meta.stats.total_bytes / 1024,
                    );
                    text.push_str(
                        "\nUse `list_business_specs` and `read_business_spec` with this `model_id` to inspect specific domain specs.",
                    );
                    tool_ok(text)
                }
                Err(e) => {
                    let msg = format!("{e:#}");
                    store
                        .update_job(&job.job_id, |j| {
                            j.status = JobStatus::Failed;
                            j.error = Some(msg.clone());
                            j.finished_at = Some(chrono::Utc::now());
                        })
                        .await;
                    tool_err(msg)
                }
            }
        }
        "list_business_specs" | "list_atlas_files" => {
            let Some(model_id) = arg_model_id(&args) else {
                return tool_err("missing required argument `model_id`");
            };
            let pillar = args.get("pillar").and_then(|v| v.as_str());
            let crate_name = args.get("crate_name").and_then(|v| v.as_str());
            let query = args.get("query").and_then(|v| v.as_str());
            match store.list_atlas_files(model_id, pillar, crate_name, query) {
                Ok(files) => {
                    let mut text = format!("{} matching file(s) in {}:\n", files.len(), model_id);
                    for f in files {
                        text.push_str(&f);
                        text.push('\n');
                    }
                    tool_ok(text)
                }
                Err(e) => tool_err(format!("{e:#}")),
            }
        }
        "read_business_spec" | "read_atlas_file" => {
            let Some(model_id) = arg_model_id(&args) else {
                return tool_err("missing required argument `model_id`");
            };
            let Some(path) = args.get("path").and_then(|v| v.as_str()) else {
                return tool_err("missing required argument `path`");
            };
            match store.read_atlas_file(model_id, path) {
                Ok(content) => tool_ok(content),
                Err(e) => tool_err(format!("{e:#}")),
            }
        }
        "lookup_source" => {
            let Some(raw_kind) = args.get("kind").and_then(|v| v.as_str()) else {
                return tool_err("missing required argument `kind`");
            };
            let kind = match raw_kind {
                "model" | "atlas" => "atlas",
                "diff" | "review" => "review",
                other => return tool_err(format!("invalid kind `{other}` (expected `model` or `diff`)")),
            };
            let Some(id) = args.get("id").and_then(|v| v.as_str()) else {
                return tool_err("missing required argument `id`");
            };
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(15)
                .min(50) as usize;
            match store.lookup_source(kind, id, query, limit) {
                Ok(matches) => {
                    let mut out = format!("{} match(es):\n", matches.len());
                    for m in matches {
                        let side = m.side.as_deref().unwrap_or("-");
                        let url = m.github_permalink.as_deref().unwrap_or("");
                        out.push_str(&format!(
                            "- [{}] {} -> {}:{}-{} {}\n",
                            side, m.node_id, m.file, m.start_line, m.end_line, url
                        ));
                    }
                    tool_ok(out)
                }
                Err(e) => tool_err(format!("{e:#}")),
            }
        }
        "list_cached" => {
            let reviews = store.list_reviews();
            let atlases = store.list_atlases();
            let mut out = format!("Cached Business Diffs ({}):\n", reviews.len());
            for r in &reviews {
                let pr = r
                    .pr_number
                    .map(|n| format!(" #{n}"))
                    .unwrap_or_default();
                let title = r.title.as_deref().unwrap_or("");
                out.push_str(&format!(
                    "- {}{} | spec_files={} (alerts H:{} W:{}) | {}\n",
                    r.id,
                    pr,
                    r.summary.spec_files_total,
                    r.summary.high_alerts,
                    r.summary.warn_alerts,
                    truncate_str(title, 80)
                ));
            }
            out.push_str(&format!("\nCached Business Models ({}):\n", atlases.len()));
            for a in &atlases {
                out.push_str(&format!(
                    "- {} ({} files, {} KB)\n",
                    a.id,
                    a.stats.total_files,
                    a.stats.total_bytes / 1024
                ));
            }
            tool_ok(out)
        }
        other => tool_err(format!("unknown tool `{other}`")),
    }
}

fn truncate_str(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn slice_review_section(spec: &str, section: &str) -> String {
    let header = match section {
        "summary" => "## 1. SUMMARY",
        "diffs" => "## 2. UNIFIED SPEC DIFFS",
        "stacks" => "## 3. TOUCHED RESOLVED STACKS",
        "radar" => "## 4. OMISSION RADAR",
        _ => return spec.to_string(),
    };
    let Some(start) = spec.find(header) else {
        return String::new();
    };
    let rest = &spec[start..];
    if let Some(after_first_nl) = rest.find('\n')
        && let Some(next_sec) = rest[after_first_nl + 1..].find("\n## ")
    {
        return rest[..after_first_nl + 1 + next_sec].trim_end().to_string();
    }
    rest.trim_end().to_string()
}

/// Filter `## 2. UNIFIED SPEC DIFFS` blocks (`### +++/---/~~~ <path> ...`) by pillar and/or file substring.
fn filter_spec_diffs_section(
    diffs_section: &str,
    pillar: Option<&str>,
    file: Option<&str>,
) -> String {
    let file_lower = file.map(|f| f.to_ascii_lowercase());
    let mut header_line = String::new();
    let mut blocks: Vec<(&str, String)> = Vec::new();
    let mut current_path: Option<&str> = None;
    let mut current_buf = String::new();

    for line in diffs_section.lines() {
        if line.starts_with("## ") && header_line.is_empty() {
            header_line = line.to_string();
            continue;
        }
        if let Some(rest) = line.strip_prefix("### ") {
            if let Some(p) = current_path.take() {
                blocks.push((p, std::mem::take(&mut current_buf)));
            }
            let path = rest
                .split_whitespace()
                .nth(1)
                .unwrap_or(rest.trim());
            current_path = Some(path);
            current_buf.push_str(line);
            current_buf.push('\n');
        } else if current_path.is_some() {
            current_buf.push_str(line);
            current_buf.push('\n');
        }
    }
    if let Some(p) = current_path {
        blocks.push((p, current_buf));
    }

    let mut out = String::new();
    if !header_line.is_empty() {
        out.push_str(&header_line);
        out.push('\n');
    }
    let mut matched = 0usize;
    for (path, body) in blocks {
        if let Some(want_p) = pillar {
            let first_seg = path.split('/').next().unwrap_or("");
            let matches_pillar = first_seg == want_p
                || (want_p == "crates" && path == "crates.spec");
            if !matches_pillar {
                continue;
            }
        }
        if let Some(fl) = &file_lower
            && !path.to_ascii_lowercase().contains(fl)
        {
            continue;
        }
        out.push_str(&body);
        matched += 1;
    }
    if matched == 0 {
        out.push_str("(no spec diffs matched the requested pillar/file filter)\n");
    }
    out.trim_end().to_string()
}

fn format_compact_flow_diff(diff_id: &str, fg: &FlowGraph, limit: usize) -> String {
    let nodes_by_id: HashMap<&str, _> = fg.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut out = format!("# BUSINESS FLOW DIFF: {diff_id}\n");
    if let Some(ds) = &fg.diff_summary {
        out.push_str(&format!(
            "summary: +{} added, ~{} modified, -{} removed nodes | +{} added, -{} removed edges | {} affected entrypoints\n",
            ds.added_nodes,
            ds.modified_nodes,
            ds.removed_nodes,
            ds.added_edges,
            ds.removed_edges,
            ds.affected_root_ids.len()
        ));
        if !ds.affected_root_ids.is_empty() {
            out.push_str("\n## Affected Entrypoints\n");
            for rid in ds.affected_root_ids.iter().take(limit) {
                if let Some(n) = nodes_by_id.get(rid.as_str()) {
                    out.push_str(&format!("- [{:?}] {} ({})\n", n.kind, n.label, n.crate_name));
                } else {
                    out.push_str(&format!("- {rid}\n"));
                }
            }
        }
    }

    let changed_nodes: Vec<_> = fg.nodes.iter().filter(|n| n.diff.is_some()).collect();
    if !changed_nodes.is_empty() {
        out.push_str(&format!("\n## Changed Nodes ({})\n", changed_nodes.len()));
        for n in changed_nodes.iter().take(limit) {
            let tag = match n.diff {
                Some(FlowDiffStatus::Added) => "+",
                Some(FlowDiffStatus::Removed) => "-",
                Some(FlowDiffStatus::Modified) => "~",
                None => " ",
            };
            let spec = n
                .spec_path
                .as_deref()
                .map(|p| format!(" [{p}]"))
                .unwrap_or_default();
            out.push_str(&format!(
                "{tag} [{:?}] {} ({}){spec}\n",
                n.kind, n.label, n.crate_name
            ));
        }
        if changed_nodes.len() > limit {
            out.push_str(&format!("... (+{} more)\n", changed_nodes.len() - limit));
        }
    }

    let changed_edges: Vec<_> = fg.edges.iter().filter(|e| e.diff.is_some()).collect();
    if !changed_edges.is_empty() {
        out.push_str(&format!("\n## Changed Edges ({})\n", changed_edges.len()));
        for e in changed_edges.iter().take(limit) {
            let tag = match e.diff {
                Some(FlowDiffStatus::Added) => "+",
                Some(FlowDiffStatus::Removed) => "-",
                Some(FlowDiffStatus::Modified) => "~",
                None => " ",
            };
            let from_lbl = nodes_by_id
                .get(e.from.as_str())
                .map(|n| format!("{}::{}", n.crate_name, n.label))
                .unwrap_or_else(|| e.from.clone());
            let to_lbl = nodes_by_id
                .get(e.to.as_str())
                .map(|n| format!("{}::{}", n.crate_name, n.label))
                .unwrap_or_else(|| e.to.clone());
            let async_tag = if e.async_edge { " [async]" } else { "" };
            let ev_tag = if e.emits_events.is_empty() {
                String::new()
            } else {
                format!(" emits({})", e.emits_events.join(", "))
            };
            let lbl_tag = e
                .label
                .as_deref()
                .map(|l| format!(" \"{l}\""))
                .unwrap_or_default();
            out.push_str(&format!(
                "{tag} {from_lbl} --[{:?}{async_tag}{lbl_tag}]--> {to_lbl}{ev_tag}\n",
                e.kind
            ));
        }
        if changed_edges.len() > limit {
            out.push_str(&format!("... (+{} more)\n", changed_edges.len() - limit));
        }
    }

    if changed_nodes.is_empty() && changed_edges.is_empty() {
        out.push_str("\n(no flow graph node/edge changes)\n");
    }
    out
}

fn list_resources(store: &Arc<Store>) -> Vec<Value> {
    let mut out = Vec::new();
    for r in store.list_reviews() {
        let name = r
            .title
            .clone()
            .unwrap_or_else(|| format!("Business Diff {}", r.id));
        out.push(json!({
            "uri": format!("archetype://diff/{}/spec", r.id),
            "name": name,
            "mimeType": "text/plain"
        }));
    }
    for a in store.list_atlases() {
        out.push(json!({
            "uri": format!("archetype://model/{}/index", a.id),
            "name": format!("Business Model {}/{} ({})", a.owner, a.repo, a.git_ref),
            "mimeType": "application/json"
        }));
    }
    out
}

fn read_resource(store: &Arc<Store>, uri: &str) -> anyhow::Result<Value> {
    let Some(rest) = uri.strip_prefix("archetype://") else {
        anyhow::bail!("unsupported resource URI `{uri}`");
    };
    if let Some(sub) = rest
        .strip_prefix("diff/")
        .or_else(|| rest.strip_prefix("review/"))
        && let Some((id, kind)) = sub.split_once('/')
    {
        return match kind {
            "spec" => {
                let text = store.read_review_spec(id)?;
                Ok(json!({
                    "contents": [{ "uri": uri, "mimeType": "text/plain", "text": text }]
                }))
            }
            "json" => {
                let val = store.read_review_json(id)?;
                Ok(json!({
                    "contents": [{ "uri": uri, "mimeType": "application/json", "text": serde_json::to_string_pretty(&val)? }]
                }))
            }
            _ => anyhow::bail!("unknown business diff resource `{kind}`"),
        };
    }
    if let Some(sub) = rest
        .strip_prefix("model/")
        .or_else(|| rest.strip_prefix("atlas/"))
        && let Some((id, tail)) = sub.split_once('/')
    {
        if tail == "index" {
            let val = store.read_atlas_index(id)?;
            return Ok(json!({
                "contents": [{ "uri": uri, "mimeType": "application/json", "text": serde_json::to_string_pretty(&val)? }]
            }));
        }
        if let Some(rel) = tail.strip_prefix("file/") {
            let text = store.read_atlas_file(id, rel)?;
            return Ok(json!({
                "contents": [{ "uri": uri, "mimeType": "text/plain", "text": text }]
            }));
        }
    }
    anyhow::bail!("unrecognized archetype resource URI `{uri}`")
}
