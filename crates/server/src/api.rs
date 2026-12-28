use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::store::{AtlasMeta, JobKind, JobRecord, JobStatus, ReviewMeta, SourceMatch, Store};

pub fn router() -> Router<Arc<Store>> {
    Router::new()
        .route("/api", get(landing))
        .route("/health", get(health))
        .route("/api/compile/atlas", post(compile_atlas))
        .route("/api/compile/review", post(compile_review))
        .route("/api/jobs", get(list_jobs))
        .route("/api/jobs/{job_id}", get(get_job))
        .route("/api/history", get(history))
        .route("/api/atlas/{id}", get(get_atlas))
        .route("/api/atlas/{id}/files", get(list_atlas_files))
        .route("/api/atlas/{id}/file/{*path}", get(get_atlas_file))
        .route("/api/atlas/{id}/sourcemap", get(get_atlas_sourcemap))
        .route("/api/atlas/{id}/flows", get(get_atlas_flows))
        .route("/api/review/{id}", get(get_review))
        .route("/api/review/{id}/spec", get(get_review_spec))
        .route("/api/review/{id}/sourcemap", get(get_review_sourcemap))
        .route("/api/review/{id}/flows", get(get_review_flows))
        .route("/api/review/{id}/base", get(get_review_base))
        .route("/api/review/{id}/base/file/{*path}", get(get_review_base_file))
        .route("/api/review/{id}/base/sourcemap", get(get_review_base_sourcemap))
        .route("/api/review/{id}/base/flows", get(get_review_base_flows))
        .route("/api/source/{kind}/{id}", get(lookup_source))
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad_request(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: msg.into(),
        }
    }

    fn not_found(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: msg.into(),
        }
    }

    fn internal(err: anyhow::Error) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: format!("{err:#}"),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({ "error": self.message })),
        )
            .into_response()
    }
}

async fn landing(State(store): State<Arc<Store>>) -> Json<serde_json::Value> {
    Json(json!({
        "service": "archetype-server",
        "version": env!("CARGO_PKG_VERSION"),
        "mcp_endpoint": "/mcp",
        "api_endpoints": [
            "GET  /health",
            "POST /api/compile/atlas",
            "POST /api/compile/review",
            "GET  /api/jobs",
            "GET  /api/jobs/:job_id",
            "GET  /api/history",
            "GET  /api/atlas/:id",
            "GET  /api/atlas/:id/files",
            "GET  /api/atlas/:id/file/*path",
            "GET  /api/atlas/:id/sourcemap",
            "GET  /api/review/:id",
            "GET  /api/review/:id/spec",
            "GET  /api/review/:id/sourcemap",
            "GET  /api/source/:kind/:id?q=..."
        ],
        "has_gh_token": store.git.has_gh_token(),
        "cached_atlases": store.list_atlases().len(),
        "cached_reviews": store.list_reviews().len()
    }))
}

async fn health(State(store): State<Arc<Store>>) -> Json<serde_json::Value> {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "has_gh_token": store.git.has_gh_token(),
        "cached_atlases": store.list_atlases().len(),
        "cached_reviews": store.list_reviews().len(),
    }))
}

#[derive(Debug, Deserialize)]
struct CompileAtlasRequest {
    url: String,
    #[serde(rename = "ref")]
    git_ref: Option<String>,
    /// Wait for compilation to complete before returning (default: true).
    #[serde(default = "default_true")]
    wait: bool,
    /// Force recompile even if cached on disk (default: false).
    #[serde(default)]
    force: bool,
}

#[derive(Debug, Deserialize)]
struct CompileReviewRequest {
    url: String,
    range: Option<String>,
    /// Wait for compilation to complete before returning (default: true).
    #[serde(default = "default_true")]
    wait: bool,
    /// Force recompile even if cached on disk (default: false).
    #[serde(default)]
    force: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Serialize)]
struct CompileAtlasResponse {
    job: JobRecord,
    #[serde(skip_serializing_if = "Option::is_none")]
    meta: Option<AtlasMeta>,
}

#[derive(Debug, Serialize)]
struct CompileReviewResponse {
    job: JobRecord,
    #[serde(skip_serializing_if = "Option::is_none")]
    meta: Option<ReviewMeta>,
}

async fn compile_atlas(
    State(store): State<Arc<Store>>,
    Json(req): Json<CompileAtlasRequest>,
) -> Result<(StatusCode, Json<CompileAtlasResponse>), ApiError> {
    if req.url.trim().is_empty() {
        return Err(ApiError::bad_request("`url` is required"));
    }
    let job = store.create_job(JobKind::Atlas, req.url.clone()).await;
    let job_id = job.job_id.clone();

    if req.wait {
        match store
            .compile_atlas(&req.url, req.git_ref.as_deref(), req.force, Some(&job_id))
            .await
        {
            Ok((meta, _cached)) => {
                let updated = store.get_job(&job_id).await.unwrap_or(job);
                Ok((
                    StatusCode::OK,
                    Json(CompileAtlasResponse {
                        job: updated,
                        meta: Some(meta),
                    }),
                ))
            }
            Err(e) => {
                let msg = format!("{e:#}");
                store
                    .update_job(&job_id, |j| {
                        j.status = JobStatus::Failed;
                        j.error = Some(msg.clone());
                        j.finished_at = Some(chrono::Utc::now());
                    })
                    .await;
                Err(ApiError::internal(e))
            }
        }
    } else {
        let store_bg = Arc::clone(&store);
        let url = req.url;
        let git_ref = req.git_ref;
        let force = req.force;
        let jid = job_id.clone();
        tokio::spawn(async move {
            if let Err(e) = store_bg
                .compile_atlas(&url, git_ref.as_deref(), force, Some(&jid))
                .await
            {
                let msg = format!("{e:#}");
                tracing::error!(job_id = %jid, error = %msg, "background atlas compile failed");
                store_bg
                    .update_job(&jid, |j| {
                        j.status = JobStatus::Failed;
                        j.error = Some(msg);
                        j.finished_at = Some(chrono::Utc::now());
                    })
                    .await;
            }
        });
        Ok((
            StatusCode::ACCEPTED,
            Json(CompileAtlasResponse { job, meta: None }),
        ))
    }
}

async fn compile_review(
    State(store): State<Arc<Store>>,
    Json(req): Json<CompileReviewRequest>,
) -> Result<(StatusCode, Json<CompileReviewResponse>), ApiError> {
    if req.url.trim().is_empty() {
        return Err(ApiError::bad_request("`url` is required"));
    }
    let job = store.create_job(JobKind::Review, req.url.clone()).await;
    let job_id = job.job_id.clone();

    if req.wait {
        match store
            .compile_review(&req.url, req.range.as_deref(), req.force, Some(&job_id))
            .await
        {
            Ok((meta, _cached)) => {
                let updated = store.get_job(&job_id).await.unwrap_or(job);
                Ok((
                    StatusCode::OK,
                    Json(CompileReviewResponse {
                        job: updated,
                        meta: Some(meta),
                    }),
                ))
            }
            Err(e) => {
                let msg = format!("{e:#}");
                store
                    .update_job(&job_id, |j| {
                        j.status = JobStatus::Failed;
                        j.error = Some(msg.clone());
                        j.finished_at = Some(chrono::Utc::now());
                    })
                    .await;
                Err(ApiError::internal(e))
            }
        }
    } else {
        let store_bg = Arc::clone(&store);
        let url = req.url;
        let range = req.range;
        let force = req.force;
        let jid = job_id.clone();
        tokio::spawn(async move {
            if let Err(e) = store_bg
                .compile_review(&url, range.as_deref(), force, Some(&jid))
                .await
            {
                let msg = format!("{e:#}");
                tracing::error!(job_id = %jid, error = %msg, "background review compile failed");
                store_bg
                    .update_job(&jid, |j| {
                        j.status = JobStatus::Failed;
                        j.error = Some(msg);
                        j.finished_at = Some(chrono::Utc::now());
                    })
                    .await;
            }
        });
        Ok((
            StatusCode::ACCEPTED,
            Json(CompileReviewResponse { job, meta: None }),
        ))
    }
}

async fn list_jobs(State(store): State<Arc<Store>>) -> Json<Vec<JobRecord>> {
    Json(store.list_jobs().await)
}

async fn get_job(
    State(store): State<Arc<Store>>,
    Path(job_id): Path<String>,
) -> Result<Json<JobRecord>, ApiError> {
    store
        .get_job(&job_id)
        .await
        .map(Json)
        .ok_or_else(|| ApiError::not_found(format!("job `{job_id}` not found")))
}

async fn history(State(store): State<Arc<Store>>) -> Json<serde_json::Value> {
    Json(json!({
        "atlases": store.list_atlases(),
        "reviews": store.list_reviews(),
    }))
}

async fn get_atlas(
    State(store): State<Arc<Store>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let meta = store
        .read_atlas_meta(&id)
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    let index = store
        .read_atlas_index(&id)
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok(Json(json!({ "meta": meta, "index": index })))
}

#[derive(Debug, Deserialize)]
struct AtlasFilesQuery {
    pillar: Option<String>,
    #[serde(rename = "crate")]
    crate_name: Option<String>,
    q: Option<String>,
}

async fn list_atlas_files(
    State(store): State<Arc<Store>>,
    Path(id): Path<String>,
    Query(q): Query<AtlasFilesQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let files = store
        .list_atlas_files(
            &id,
            q.pillar.as_deref(),
            q.crate_name.as_deref(),
            q.q.as_deref(),
        )
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok(Json(json!({ "id": id, "count": files.len(), "files": files })))
}

async fn get_atlas_file(
    State(store): State<Arc<Store>>,
    Path((id, path)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let content = store
        .read_atlas_file(&id, &path)
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok((
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        )],
        content,
    )
        .into_response())
}

async fn get_atlas_sourcemap(
    State(store): State<Arc<Store>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let sm = store
        .read_atlas_sourcemap(&id)
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok(Json(sm))
}

async fn get_atlas_flows(
    State(store): State<Arc<Store>>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let body = store
        .read_atlas_flows_json(&id)
        .await
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok((
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        )],
        (*body).clone(),
    )
        .into_response())
}

async fn get_review(
    State(store): State<Arc<Store>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let meta = store
        .read_review_meta(&id)
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    let bundle = store
        .read_review_json(&id)
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok(Json(json!({ "meta": meta, "bundle": bundle })))
}

async fn get_review_spec(
    State(store): State<Arc<Store>>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let spec = store
        .read_review_spec(&id)
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok((
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        )],
        spec,
    )
        .into_response())
}

async fn get_review_sourcemap(
    State(store): State<Arc<Store>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let sm = store
        .read_review_sourcemap(&id)
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok(Json(sm))
}

async fn get_review_base(
    State(store): State<Arc<Store>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (meta, index) = store
        .read_review_base_index(&id)
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok(Json(json!({ "meta": meta, "index": index })))
}

async fn get_review_base_file(
    State(store): State<Arc<Store>>,
    Path((id, path)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let content = store
        .read_review_base_file(&id, &path)
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok((
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        )],
        content,
    )
        .into_response())
}

async fn get_review_base_sourcemap(
    State(store): State<Arc<Store>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let sm = store
        .read_review_base_sourcemap(&id)
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok(Json(sm))
}

async fn get_review_base_flows(
    State(store): State<Arc<Store>>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let body = store
        .read_review_base_flows_json(&id)
        .await
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok((
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        )],
        (*body).clone(),
    )
        .into_response())
}

async fn get_review_flows(
    State(store): State<Arc<Store>>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let body = store
        .read_review_diff_flows_json(&id)
        .await
        .map_err(|e| ApiError::not_found(e.to_string()))?;
    Ok((
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        )],
        (*body).clone(),
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
struct SourceLookupQuery {
    #[serde(default)]
    q: String,
    limit: Option<usize>,
}

async fn lookup_source(
    State(store): State<Arc<Store>>,
    Path((kind, id)): Path<(String, String)>,
    Query(query): Query<SourceLookupQuery>,
) -> Result<Json<Vec<SourceMatch>>, ApiError> {
    let limit = query.limit.unwrap_or(25).min(200);
    let matches = store
        .lookup_source(&kind, &id, &query.q, limit)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok(Json(matches))
}
