mod api;
mod flow_diff;
mod flows;
mod github;
mod mcp;
mod store;

#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use tower_http::cors::{Any, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

use crate::github::GitHubAuthConfig;
use crate::store::Store;

pub fn build_app(store: Arc<Store>, web_dist: Option<PathBuf>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let mut router = Router::new()
        .merge(api::router())
        .merge(mcp::router());

    if let Some(dist) = web_dist
        && dist.join("index.html").exists()
    {
        tracing::info!(dist = %dist.display(), "serving web UI static assets");
        let index = dist.join("index.html");
        router = router.fallback_service(ServeDir::new(dist).fallback(ServeFile::new(index)));
    }

    router
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(store)
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("archetype_server=info,tower_http=info")),
        )
        .init();

    let host = std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string());
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    let data_dir = PathBuf::from(
        std::env::var("DATA_DIR").unwrap_or_else(|_| "./data".to_string()),
    );
    let gh_auth = GitHubAuthConfig::from_env();
    let public_url = std::env::var("PUBLIC_URL").ok();
    let web_dist = std::env::var("WEB_DIST_DIR")
        .ok()
        .map(PathBuf::from)
        .or_else(|| {
            let p = PathBuf::from("web/dist");
            p.join("index.html").exists().then_some(p)
        })
        .or_else(|| {
            let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
            let p = exe_dir.join("web/dist");
            p.join("index.html").exists().then_some(p)
        });

    let store = Arc::new(Store::new(data_dir.clone(), gh_auth, public_url)?);
    let app = build_app(Arc::clone(&store), web_dist);

    let addr: SocketAddr = format!("{host}:{port}").parse()?;
    tracing::info!(
        %addr,
        data_dir = %data_dir.display(),
        has_gh_token = store.git.has_gh_token(),
        "archetype-server listening (REST: /api/*, MCP: /mcp)"
    );

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode};
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    fn run_git(dir: &std::path::Path, args: &[&str]) {
        let st = std::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .status()
            .expect("git");
        assert!(st.success(), "git {:?} failed", args);
    }

    fn make_sample_repo(dir: &std::path::Path) {
        std::fs::create_dir_all(dir.join("core/demo/src")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[workspace]\nmembers = [\"core/demo\"]\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("core/demo/Cargo.toml"),
            "[package]\nname = \"core-demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nes-entity = \"0.24\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("core/demo/src/lib.rs"),
            r#"
#[derive(EsEvent)]
pub enum ItemEvent {
    Initialized { id: ItemId, name: String },
    Closed,
}

#[derive(EsEntity)]
pub struct Item {
    pub id: ItemId,
    pub name: String,
    pub closed: bool,
    events: EntityEvents<ItemEvent>,
}

impl TryFromEvents<ItemEvent> for Item {
    fn try_from_events(events: EntityEvents<ItemEvent>) -> Result<Self, EsEntityError> {
        let mut id = None;
        let mut name = None;
        let mut closed = false;
        for ev in events.iter_all() {
            match ev {
                ItemEvent::Initialized { id: i, name: n } => {
                    id = Some(*i);
                    name = Some(n.clone());
                }
                ItemEvent::Closed => closed = true,
            }
        }
        Ok(Self { id: id.unwrap(), name: name.unwrap(), closed, events })
    }
}

impl Item {
    pub fn close(&mut self) -> Result<Idempotent<()>, ItemError> {
        idempotency_guard!(self.events.iter_all(), already_applied: ItemEvent::Closed);
        self.events.push(ItemEvent::Closed);
        Ok(Idempotent::Executed(()))
    }
}
"#,
        )
        .unwrap();

        run_git(dir, &["init"]);
        run_git(dir, &["config", "user.email", "test@example.com"]);
        run_git(dir, &["config", "user.name", "Test"]);
        run_git(dir, &["add", "."]);
        run_git(dir, &["commit", "-m", "initial item"]);

        // Commit 2: add a required field to Initialized without #[serde(default)]
        std::fs::write(
            dir.join("core/demo/src/lib.rs"),
            r#"
#[derive(EsEvent)]
pub enum ItemEvent {
    Initialized { id: ItemId, name: String, weight: u32 },
    Closed,
}

#[derive(EsEntity)]
pub struct Item {
    pub id: ItemId,
    pub name: String,
    pub weight: u32,
    pub closed: bool,
    events: EntityEvents<ItemEvent>,
}

impl TryFromEvents<ItemEvent> for Item {
    fn try_from_events(events: EntityEvents<ItemEvent>) -> Result<Self, EsEntityError> {
        let mut id = None;
        let mut name = None;
        let mut weight = None;
        let mut closed = false;
        for ev in events.iter_all() {
            match ev {
                ItemEvent::Initialized { id: i, name: n, weight: w } => {
                    id = Some(*i);
                    name = Some(n.clone());
                    weight = Some(*w);
                }
                ItemEvent::Closed => closed = true,
            }
        }
        Ok(Self { id: id.unwrap(), name: name.unwrap(), weight: weight.unwrap(), closed, events })
    }
}

impl Item {
    pub fn close(&mut self) -> Result<Idempotent<()>, ItemError> {
        idempotency_guard!(self.events.iter_all(), already_applied: ItemEvent::Closed);
        self.events.push(ItemEvent::Closed);
        Ok(Idempotent::Executed(()))
    }
}
"#,
        )
        .unwrap();
        run_git(dir, &["add", "."]);
        run_git(dir, &["commit", "-m", "feat: add weight to Item"]);
    }

    async fn send_json(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        let req_body = if let Some(b) = body {
            builder = builder.header("content-type", "application/json");
            Body::from(serde_json::to_vec(&b).unwrap())
        } else {
            Body::empty()
        };
        let resp = app.clone().oneshot(builder.body(req_body).unwrap()).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let val = serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).to_string()));
        (status, val)
    }

    #[tokio::test]
    async fn rest_and_mcp_compile_atlas_and_review_end_to_end() {
        let base = std::env::temp_dir().join(format!("archetype-srv-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo_dir = base.join("sample-repo");
        let data_dir = base.join("data");
        make_sample_repo(&repo_dir);

        let store = Arc::new(Store::new(data_dir, GitHubAuthConfig::None, None).unwrap());
        let app = build_app(store, None);

        // 1. Health check
        let (st, val) = send_json(&app, Method::GET, "/health", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(val["status"], "ok");

        // 2. MCP initialize + tools/list
        let (st, init) = send_json(
            &app,
            Method::POST,
            "/mcp",
            Some(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "test", "version": "0.1" } }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(init["result"]["serverInfo"]["name"], "archetype");

        let (st, tools) = send_json(
            &app,
            Method::POST,
            "/mcp",
            Some(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 10);

        // 3. MCP compile_business_diff using explicit base_ref + head_ref on local sample repo
        let (st, rev) = send_json(
            &app,
            Method::POST,
            "/mcp",
            Some(json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "compile_business_diff",
                    "arguments": {
                        "url": repo_dir.to_string_lossy(),
                        "base_ref": "HEAD~1",
                        "head_ref": "HEAD"
                    }
                }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(rev["result"]["isError"], false);
        let text = rev["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("feat: add weight to Item"), "{text}");
        assert!(text.contains("BREAKING_EVENT_SCHEMA_NO_MIGRATION"), "{text}");
        let diff_id = text
            .lines()
            .find_map(|l| l.strip_prefix("diff_id: "))
            .unwrap()
            .trim()
            .to_string();

        // 3b. MCP progressive disclosure: pillar-filtered diffs, flow diff, list & batched read_business_context
        let (st, diff_resp) = send_json(
            &app,
            Method::POST,
            "/mcp",
            Some(json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "get_business_diff",
                    "arguments": { "diff_id": &diff_id, "section": "diffs", "pillar": "entities" }
                }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(diff_resp["result"]["content"][0]["text"].as_str().unwrap().contains("Item.spec"));

        let (st, flow_resp) = send_json(
            &app,
            Method::POST,
            "/mcp",
            Some(json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "get_business_flow_diff",
                    "arguments": { "diff_id": &diff_id }
                }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(flow_resp["result"]["isError"], false);

        let (st, list_resp) = send_json(
            &app,
            Method::POST,
            "/mcp",
            Some(json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "list_business_context",
                    "arguments": { "diff_id": &diff_id, "pillar": "entities" }
                }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(list_resp["result"]["content"][0]["text"].as_str().unwrap().contains("entities/core-demo/Item.spec"));

        let (st, read_resp) = send_json(
            &app,
            Method::POST,
            "/mcp",
            Some(json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "tools/call",
                "params": {
                    "name": "read_business_context",
                    "arguments": { "diff_id": &diff_id, "paths": ["entities/core-demo/Item.spec"] }
                }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(read_resp["result"]["content"][0]["text"].as_str().unwrap().contains("entity Item"));

        // 4. REST compile_atlas + read file + history
        let (st, atlas_resp) = send_json(
            &app,
            Method::POST,
            "/api/compile/atlas",
            Some(json!({ "url": repo_dir.to_string_lossy(), "wait": true })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let atlas_id = atlas_resp["meta"]["id"].as_str().unwrap().to_string();

        let (st, spec_val) = send_json(
            &app,
            Method::GET,
            &format!("/api/atlas/{atlas_id}/file/entities/core-demo/Item.spec"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(spec_val.as_str().unwrap().contains("weight: u32"));

        let (st, hist) = send_json(&app, Method::GET, "/api/history", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(hist["atlases"].as_array().unwrap().len(), 1);
        assert_eq!(hist["reviews"].as_array().unwrap().len(), 1);

        let _ = std::fs::remove_dir_all(&base);
    }
}
