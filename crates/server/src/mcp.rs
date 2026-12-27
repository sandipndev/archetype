use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::store::{JobKind, JobStatus, Store};

const PROTOCOL_VERSION: &str = "2025-03-26";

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
                "instructions": "Archetype compiles event-sourced Rust repositories into normalized .domain/ specs and self-contained PR review.spec bundles (Summary, Unified Spec Diffs, DAG-Normalized Touched Stacks, and Omission Radar). Call `compile_review` with any GitHub PR/commit/compare URL to analyze a PR without reading raw Rust code, or `compile_atlas` + `read_atlas_file` to inspect unchanged domain invariants."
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
            "name": "compile_review",
            "description": "Clone/fetch a GitHub PR, commit, compare URL, or repo+range using server GH_TOKEN and compile its self-contained Domain Invariance review.spec (Summary, Unified Spec Diffs, DAG-Normalized Touched Stacks, Omission Radar). Serves instantaneously from cache if already compiled.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "GitHub PR URL (https://github.com/org/repo/pull/123 or org/repo#123), commit URL (https://github.com/org/repo/commit/<sha>), compare URL (https://github.com/org/repo/compare/base...head), or repo URL/shorthand."
                    },
                    "range": {
                        "type": "string",
                        "description": "Optional git range (<base>..<head> or <base>...<head>) when `url` is a repo rather than a PR/commit/compare link."
                    },
                    "include_spec": {
                        "type": "boolean",
                        "description": "Include the full review.spec text in the response (default: true). Set false for metadata + summary only."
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
            "name": "compile_atlas",
            "description": "Clone/fetch a GitHub repo at a ref (branch, tag, or commit SHA) and compile its complete normalized .domain/ Atlas (entities, db, accounting, events, jobs, effects, services, graphql, crates.spec).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": {
                        "type": "string",
                        "description": "GitHub repo URL (https://github.com/org/repo), tree URL, commit URL, PR URL, or `owner/repo` shorthand."
                    },
                    "ref": {
                        "type": "string",
                        "description": "Optional branch, tag, or commit SHA (defaults to HEAD / repo default branch)."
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
            "name": "get_review",
            "description": "Fetch an already-compiled review.spec (or a specific section: summary, diffs, stacks, radar) by review_id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "review_id": {
                        "type": "string",
                        "description": "The review_id returned by `compile_review` or `list_cached`."
                    },
                    "section": {
                        "type": "string",
                        "enum": ["all", "summary", "diffs", "stacks", "radar"],
                        "description": "Which section of review.spec to return (default: all)."
                    }
                },
                "required": ["review_id"]
            }
        },
        {
            "name": "list_atlas_files",
            "description": "List .spec files inside a compiled .domain/ Atlas, optionally filtered by pillar (entities, db, accounting, events, jobs, effects, services, graphql, crates), crate_name, or substring query.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "atlas_id": { "type": "string" },
                    "pillar": {
                        "type": "string",
                        "enum": ["entities", "db", "accounting", "events", "jobs", "effects", "services", "graphql", "crates"]
                    },
                    "crate_name": { "type": "string" },
                    "query": { "type": "string" }
                },
                "required": ["atlas_id"]
            }
        },
        {
            "name": "read_atlas_file",
            "description": "Read a single .spec file from a compiled .domain/ Atlas (e.g. `entities/core-credit/CreditFacility.spec`, `jobs/_plans.spec`, `crates.spec`). Use this to inspect unchanged dependencies during a PR review.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "atlas_id": { "type": "string" },
                    "path": { "type": "string", "description": "Relative .spec path returned by `list_atlas_files`." }
                },
                "required": ["atlas_id", "path"]
            }
        },
        {
            "name": "lookup_source",
            "description": "Resolve sourcemap nodes in a compiled atlas or review to exact Rust file:start..end locations and GitHub blob permalinks.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["atlas", "review"] },
                    "id": { "type": "string", "description": "atlas_id or review_id." },
                    "query": { "type": "string", "description": "Substring to match against node_id, spec anchor, or Rust file path." },
                    "limit": { "type": "integer", "description": "Max results (default: 25, max: 100)." }
                },
                "required": ["kind", "id", "query"]
            }
        },
        {
            "name": "list_cached",
            "description": "List all previously compiled Atlases and Reviews cached on the server.",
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

async fn call_tool(store: &Arc<Store>, name: &str, args: Value) -> Value {
    match name {
        "compile_review" => {
            let Some(url) = args.get("url").and_then(|v| v.as_str()) else {
                return tool_err("missing required argument `url`");
            };
            let range = args.get("range").and_then(|v| v.as_str());
            let include_spec = args
                .get("include_spec")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);

            let job = store.create_job(JobKind::Review, url.to_string()).await;
            match store
                .compile_review(url, range, force, Some(&job.job_id))
                .await
            {
                Ok((meta, cached)) => {
                    let mut out = String::new();
                    out.push_str(&format!("review_id: {}\n", meta.id));
                    out.push_str(&format!(
                        "repo: {}/{} ({}..{})\n",
                        meta.owner,
                        meta.repo,
                        &meta.base_sha[..meta.base_sha.len().min(10)],
                        &meta.head_sha[..meta.head_sha.len().min(10)]
                    ));
                    out.push_str(&format!(
                        "cached: {} | compile_ms: {}\n",
                        cached, meta.compile_ms
                    ));
                    if let Some(gh) = &meta.github_url {
                        out.push_str(&format!("github_url: {gh}\n"));
                    }
                    if let Some(title) = &meta.title {
                        out.push_str(&format!("\n### PR / Commit Intent\n{title}\n"));
                        if let Some(body) = &meta.body
                            && !body.trim().is_empty()
                        {
                            out.push_str(&format!("\n{}\n", body.trim()));
                        }
                    }
                    if include_spec {
                        match store.read_review_spec(&meta.id) {
                            Ok(spec) => {
                                out.push_str("\n---\n");
                                out.push_str(&spec);
                            }
                            Err(e) => return tool_err(format!("compiled but failed to read spec: {e}")),
                        }
                    } else {
                        out.push_str(&format!(
                            "\nsummary: {}\n",
                            serde_json::to_string_pretty(&meta.summary).unwrap_or_default()
                        ));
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
        "compile_atlas" => {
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
                        "atlas_id: {}\nrepo: {}/{} @ {} ({})\ncached: {} | compile_ms: {}\nstats: {} files ({} entities, {} values, {} db, {} accounting, {} events, {} jobs, {} effects, {} services, {} graphql; {} KB)\n",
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
                        "\nUse `list_atlas_files` and `read_atlas_file` with this `atlas_id` to inspect specific domain specs.",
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
        "get_review" => {
            let Some(review_id) = args.get("review_id").and_then(|v| v.as_str()) else {
                return tool_err("missing required argument `review_id`");
            };
            let section = args
                .get("section")
                .and_then(|v| v.as_str())
                .unwrap_or("all");
            match store.read_review_spec(review_id) {
                Ok(spec) => tool_ok(slice_review_section(&spec, section)),
                Err(e) => tool_err(format!("{e:#}")),
            }
        }
        "list_atlas_files" => {
            let Some(atlas_id) = args.get("atlas_id").and_then(|v| v.as_str()) else {
                return tool_err("missing required argument `atlas_id`");
            };
            let pillar = args.get("pillar").and_then(|v| v.as_str());
            let crate_name = args.get("crate_name").and_then(|v| v.as_str());
            let query = args.get("query").and_then(|v| v.as_str());
            match store.list_atlas_files(atlas_id, pillar, crate_name, query) {
                Ok(files) => {
                    let mut text = format!("{} matching file(s) in {}:\n", files.len(), atlas_id);
                    for f in files {
                        text.push_str(&f);
                        text.push('\n');
                    }
                    tool_ok(text)
                }
                Err(e) => tool_err(format!("{e:#}")),
            }
        }
        "read_atlas_file" => {
            let Some(atlas_id) = args.get("atlas_id").and_then(|v| v.as_str()) else {
                return tool_err("missing required argument `atlas_id`");
            };
            let Some(path) = args.get("path").and_then(|v| v.as_str()) else {
                return tool_err("missing required argument `path`");
            };
            match store.read_atlas_file(atlas_id, path) {
                Ok(content) => tool_ok(content),
                Err(e) => tool_err(format!("{e:#}")),
            }
        }
        "lookup_source" => {
            let Some(kind) = args.get("kind").and_then(|v| v.as_str()) else {
                return tool_err("missing required argument `kind`");
            };
            let Some(id) = args.get("id").and_then(|v| v.as_str()) else {
                return tool_err("missing required argument `id`");
            };
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(25)
                .min(100) as usize;
            match store.lookup_source(kind, id, query, limit) {
                Ok(matches) => {
                    let text = serde_json::to_string_pretty(&matches).unwrap_or_default();
                    tool_ok(text)
                }
                Err(e) => tool_err(format!("{e:#}")),
            }
        }
        "list_cached" => {
            let val = json!({
                "atlases": store.list_atlases(),
                "reviews": store.list_reviews(),
            });
            tool_ok(serde_json::to_string_pretty(&val).unwrap_or_default())
        }
        other => tool_err(format!("unknown tool `{other}`")),
    }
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
        return spec.to_string();
    };
    let rest = &spec[start..];
    // Find the next `## ` section header after line 0
    if let Some(after_first_nl) = rest.find('\n')
        && let Some(next_sec) = rest[after_first_nl + 1..].find("\n## ")
    {
        return rest[..after_first_nl + 1 + next_sec].trim_end().to_string();
    }
    rest.trim_end().to_string()
}

fn list_resources(store: &Arc<Store>) -> Vec<Value> {
    let mut out = Vec::new();
    for r in store.list_reviews() {
        let name = r
            .title
            .clone()
            .unwrap_or_else(|| format!("Review {}", r.id));
        out.push(json!({
            "uri": format!("archetype://review/{}/spec", r.id),
            "name": name,
            "mimeType": "text/plain"
        }));
    }
    for a in store.list_atlases() {
        out.push(json!({
            "uri": format!("archetype://atlas/{}/index", a.id),
            "name": format!("Atlas {}/{} ({})", a.owner, a.repo, a.git_ref),
            "mimeType": "application/json"
        }));
    }
    out
}

fn read_resource(store: &Arc<Store>, uri: &str) -> anyhow::Result<Value> {
    let Some(rest) = uri.strip_prefix("archetype://") else {
        anyhow::bail!("unsupported resource URI `{uri}`");
    };
    if let Some(sub) = rest.strip_prefix("review/")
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
            _ => anyhow::bail!("unknown review resource `{kind}`"),
        };
    }
    if let Some(sub) = rest.strip_prefix("atlas/")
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
