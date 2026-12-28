use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use archetype_loader::{LoadedRepo, SourceTree};
use archetype_render::{DomainDirStats, ReviewContext, ReviewSummary};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};

use crate::flow_diff::build_review_flow_diff;
use crate::flows::{FlowGraph, build_flow_graph};
use crate::github::{GitHubAuthConfig, GitManager, ResolvedReviewTarget};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AtlasMeta {
    pub id: String,
    pub owner: String,
    pub repo: String,
    pub git_ref: String,
    pub sha: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github_url: Option<String>,
    pub created_at: DateTime<Utc>,
    pub compile_ms: u64,
    pub stats: AtlasStatsOut,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AtlasStatsOut {
    pub entity_files: usize,
    pub value_files: usize,
    pub db_files: usize,
    pub accounting_files: usize,
    pub event_files: usize,
    pub job_files: usize,
    pub effect_files: usize,
    pub service_files: usize,
    pub graphql_files: usize,
    pub total_files: usize,
    pub total_bytes: usize,
}

impl From<DomainDirStats> for AtlasStatsOut {
    fn from(s: DomainDirStats) -> Self {
        Self {
            entity_files: s.entity_files,
            value_files: s.value_files,
            db_files: s.db_files,
            accounting_files: s.accounting_files,
            event_files: s.event_files,
            job_files: s.job_files,
            effect_files: s.effect_files,
            service_files: s.service_files,
            graphql_files: s.graphql_files,
            total_files: s.total_files,
            total_bytes: s.total_bytes,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewMeta {
    pub id: String,
    pub owner: String,
    pub repo: String,
    pub base_sha: String,
    pub head_sha: String,
    #[serde(default)]
    pub has_base: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr_number: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github_url: Option<String>,
    pub created_at: DateTime<Utc>,
    pub compile_ms: u64,
    pub summary: ReviewSummaryOut,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReviewSummaryOut {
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

impl From<ReviewSummary> for ReviewSummaryOut {
    fn from(s: ReviewSummary) -> Self {
        Self {
            repo_files_total: s.repo_files_total,
            repo_files_prod: s.repo_files_prod,
            repo_files_excluded: s.repo_files_excluded,
            migrations_changed: s.migrations_changed,
            spec_files_total: s.spec_files_total,
            spec_files_added: s.spec_files_added,
            spec_files_removed: s.spec_files_removed,
            spec_files_modified: s.spec_files_modified,
            unchanged_pillars: s.unchanged_pillars,
            high_alerts: s.high_alerts,
            warn_alerts: s.warn_alerts,
            info_alerts: s.info_alerts,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Atlas,
    Review,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Fetching,
    Compiling,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRecord {
    pub job_id: String,
    pub kind: JobKind,
    pub input: String,
    pub status: JobStatus,
    pub cached: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub started_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceMatch {
    pub node_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spec: Option<String>,
    pub file: String,
    pub start_line: usize,
    pub end_line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github_permalink: Option<String>,
}

pub struct Store {
    pub git: Arc<GitManager>,
    pub atlases_dir: PathBuf,
    pub reviews_dir: PathBuf,
    pub public_url: Option<String>,
    jobs: RwLock<HashMap<String, JobRecord>>,
    compile_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    flow_cache: RwLock<HashMap<PathBuf, Arc<String>>>,
}

impl Store {
    pub fn new(
        data_dir: PathBuf,
        gh_auth: GitHubAuthConfig,
        public_url: Option<String>,
    ) -> Result<Self> {
        let repos_dir = data_dir.join("repos");
        let atlases_dir = data_dir.join("atlases");
        let reviews_dir = data_dir.join("reviews");
        std::fs::create_dir_all(&atlases_dir)?;
        std::fs::create_dir_all(&reviews_dir)?;
        let git = Arc::new(GitManager::new(repos_dir, gh_auth)?);
        Ok(Self {
            git,
            atlases_dir,
            reviews_dir,
            public_url,
            jobs: RwLock::new(HashMap::new()),
            compile_locks: Mutex::new(HashMap::new()),
            flow_cache: RwLock::new(HashMap::new()),
        })
    }

    async fn compile_lock_for(&self, key: &str) -> Arc<Mutex<()>> {
        let mut map = self.compile_locks.lock().await;
        map.entry(key.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    pub async fn create_job(&self, kind: JobKind, input: String) -> JobRecord {
        let rec = JobRecord {
            job_id: uuid::Uuid::new_v4().to_string(),
            kind,
            input,
            status: JobStatus::Queued,
            cached: false,
            result_id: None,
            error: None,
            started_at: Utc::now(),
            finished_at: None,
        };
        self.jobs
            .write()
            .await
            .insert(rec.job_id.clone(), rec.clone());
        rec
    }

    pub async fn update_job(&self, job_id: &str, f: impl FnOnce(&mut JobRecord)) {
        if let Some(j) = self.jobs.write().await.get_mut(job_id) {
            f(j);
        }
    }

    pub async fn get_job(&self, job_id: &str) -> Option<JobRecord> {
        self.jobs.read().await.get(job_id).cloned()
    }

    pub async fn list_jobs(&self) -> Vec<JobRecord> {
        let mut jobs: Vec<JobRecord> = self.jobs.read().await.values().cloned().collect();
        jobs.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        jobs
    }

    /// Compile (or serve from cache) a normalized `.domain/` Atlas.
    pub async fn compile_atlas(
        &self,
        input: &str,
        ref_override: Option<&str>,
        force: bool,
        job_id: Option<&str>,
    ) -> Result<(AtlasMeta, bool)> {
        if let Some(jid) = job_id {
            self.update_job(jid, |j| j.status = JobStatus::Fetching).await;
        }
        let target = self
            .git
            .resolve_atlas_target(input, ref_override)
            .await?;

        let short_sha = short_sha(&target.sha);
        let atlas_id = format!("{}__{}@{short_sha}", target.owner, target.repo);
        let out_dir = self.atlases_dir.join(&atlas_id);

        let lock = self.compile_lock_for(&format!("atlas:{atlas_id}")).await;
        let _guard = lock.lock().await;

        if !force && out_dir.join("meta.json").exists() && out_dir.join("index.json").exists() {
            let meta = self.read_atlas_meta(&atlas_id)?;
            if let Some(jid) = job_id {
                self.update_job(jid, |j| {
                    j.status = JobStatus::Ready;
                    j.cached = true;
                    j.result_id = Some(atlas_id.clone());
                    j.finished_at = Some(Utc::now());
                })
                .await;
            }
            return Ok((meta, true));
        }

        if let Some(jid) = job_id {
            self.update_job(jid, |j| j.status = JobStatus::Compiling).await;
        }

        let tmp_dir = self
            .atlases_dir
            .join(format!(".tmp-{atlas_id}-{}", uuid::Uuid::new_v4()));
        let target_clone = target.clone();
        let tmp_clone = tmp_dir.clone();

        let (stats, compile_ms) = tokio::task::spawn_blocking(move || -> Result<_> {
            let t0 = Instant::now();
            let tree = SourceTree::GitRef(target_clone.sha.clone());
            let loaded = LoadedRepo::load(&target_clone.repo_path, &tree)?;
            let facts = archetype_hooks::run_all_hooks(&loaded);
            let (atlas, sm) = archetype_linker::link(&loaded, facts);
            let stats = archetype_render::write_domain_dir(&atlas, &sm, &tmp_clone)?;
            Ok((stats, t0.elapsed().as_millis() as u64))
        })
        .await
        .context("atlas compile task panicked")??;

        let meta = AtlasMeta {
            id: atlas_id.clone(),
            owner: target.owner,
            repo: target.repo,
            git_ref: target.git_ref,
            sha: target.sha,
            github_url: target.github_url,
            created_at: Utc::now(),
            compile_ms,
            stats: stats.into(),
        };
        std::fs::write(
            tmp_dir.join("meta.json"),
            serde_json::to_string_pretty(&meta)?,
        )?;

        if out_dir.exists() {
            let _ = std::fs::remove_dir_all(&out_dir);
        }
        std::fs::rename(&tmp_dir, &out_dir)?;
        self.flow_cache.write().await.remove(&out_dir);

        if let Some(jid) = job_id {
            self.update_job(jid, |j| {
                j.status = JobStatus::Ready;
                j.cached = false;
                j.result_id = Some(atlas_id.clone());
                j.finished_at = Some(Utc::now());
            })
            .await;
        }

        Ok((meta, false))
    }

    /// Compile (or serve from cache) a `review.spec` + `review.json` + `sourcemap.json` bundle.
    pub async fn compile_review(
        &self,
        input: &str,
        range_override: Option<&str>,
        force: bool,
        job_id: Option<&str>,
    ) -> Result<(ReviewMeta, bool)> {
        if let Some(jid) = job_id {
            self.update_job(jid, |j| j.status = JobStatus::Fetching).await;
        }
        let target = self
            .git
            .resolve_review_target(input, range_override)
            .await?;

        let b10 = short_sha(&target.base_sha);
        let h10 = short_sha(&target.head_sha);
        let review_id = format!("{}__{}@{b10}..{h10}", target.owner, target.repo);
        let out_dir = self.reviews_dir.join(&review_id);

        let lock = self.compile_lock_for(&format!("review:{review_id}")).await;
        let _guard = lock.lock().await;

        if !force && out_dir.join("meta.json").exists() && out_dir.join("review.spec").exists() {
            let meta = self.read_review_meta(&review_id)?;
            if let Some(jid) = job_id {
                self.update_job(jid, |j| {
                    j.status = JobStatus::Ready;
                    j.cached = true;
                    j.result_id = Some(review_id.clone());
                    j.finished_at = Some(Utc::now());
                })
                .await;
            }
            return Ok((meta, true));
        }

        if let Some(jid) = job_id {
            self.update_job(jid, |j| j.status = JobStatus::Compiling).await;
        }

        let tmp_dir = self
            .reviews_dir
            .join(format!(".tmp-{review_id}-{}", uuid::Uuid::new_v4()));
        let target_clone = target.clone();
        let tmp_clone = tmp_dir.clone();

        let (summary, compile_ms) = tokio::task::spawn_blocking(move || -> Result<_> {
            compile_review_blocking(&target_clone, &tmp_clone)
        })
        .await
        .context("review compile task panicked")??;

        let meta = ReviewMeta {
            id: review_id.clone(),
            owner: target.owner,
            repo: target.repo,
            base_sha: target.base_sha,
            head_sha: target.head_sha,
            has_base: tmp_dir.join("base").join("index.json").exists(),
            pr_number: target.pr_number,
            title: target.title,
            body: target.body,
            github_url: target.github_url,
            created_at: Utc::now(),
            compile_ms,
            summary: summary.into(),
        };
        std::fs::write(
            tmp_dir.join("meta.json"),
            serde_json::to_string_pretty(&meta)?,
        )?;

        if out_dir.exists() {
            let _ = std::fs::remove_dir_all(&out_dir);
        }
        std::fs::rename(&tmp_dir, &out_dir)?;
        self.flow_cache.write().await.remove(&out_dir);

        if let Some(jid) = job_id {
            self.update_job(jid, |j| {
                j.status = JobStatus::Ready;
                j.cached = false;
                j.result_id = Some(review_id.clone());
                j.finished_at = Some(Utc::now());
            })
            .await;
        }

        Ok((meta, false))
    }

    pub fn read_atlas_meta(&self, id: &str) -> Result<AtlasMeta> {
        let dir = self.atlas_dir(id)?;
        let raw = std::fs::read_to_string(dir.join("meta.json"))
            .with_context(|| format!("atlas `{id}` not found"))?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn read_atlas_index(&self, id: &str) -> Result<serde_json::Value> {
        let dir = self.atlas_dir(id)?;
        let raw = std::fs::read_to_string(dir.join("index.json"))
            .with_context(|| format!("atlas index for `{id}` not found"))?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn read_atlas_sourcemap(&self, id: &str) -> Result<serde_json::Value> {
        let dir = self.atlas_dir(id)?;
        let raw = std::fs::read_to_string(dir.join("sourcemap.json"))
            .with_context(|| format!("atlas sourcemap for `{id}` not found"))?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn read_atlas_file(&self, id: &str, rel_path: &str) -> Result<String> {
        let dir = self.atlas_dir(id)?;
        let full = safe_join_relative(&dir, rel_path)?;
        std::fs::read_to_string(&full)
            .with_context(|| format!("file `{rel_path}` not found in atlas `{id}`"))
    }

    pub fn list_atlas_files(
        &self,
        id: &str,
        pillar: Option<&str>,
        crate_name: Option<&str>,
        query: Option<&str>,
    ) -> Result<Vec<String>> {
        let idx = self.read_atlas_index(id)?;
        filter_index_files(&idx, id, pillar, crate_name, query)
    }

    pub fn list_review_base_files(
        &self,
        id: &str,
        pillar: Option<&str>,
        crate_name: Option<&str>,
        query: Option<&str>,
    ) -> Result<Vec<String>> {
        let (_, idx) = self.read_review_base_index(id)?;
        filter_index_files(&idx, id, pillar, crate_name, query)
    }

    pub fn review_web_url(&self, review_id: &str) -> Option<String> {
        self.public_url
            .as_deref()
            .map(|base| format!("{}/reviews/{review_id}", base.trim_end_matches('/')))
    }

    pub fn read_review_meta(&self, id: &str) -> Result<ReviewMeta> {
        let dir = self.review_dir(id)?;
        let raw = std::fs::read_to_string(dir.join("meta.json"))
            .with_context(|| format!("review `{id}` not found"))?;
        let mut meta: ReviewMeta = serde_json::from_str(&raw)?;
        if !meta.has_base {
            meta.has_base = self.resolve_review_base_dir(id, &meta).is_some();
        }
        Ok(meta)
    }

    fn resolve_review_base_dir(&self, id: &str, meta: &ReviewMeta) -> Option<PathBuf> {
        // Prefer a full compiled repo atlas at the exact base commit if one exists
        let full_id = format!(
            "{}__{}@{}",
            meta.owner,
            meta.repo,
            short_sha(&meta.base_sha)
        );
        let full_dir = self.atlases_dir.join(&full_id);
        if full_dir.join("index.json").exists() {
            return Some(full_dir);
        }
        // Otherwise use the review's embedded base snapshot (`reviews/<id>/base/`)
        if let Ok(rev_dir) = self.review_dir(id) {
            let embedded = rev_dir.join("base");
            if embedded.join("index.json").exists() {
                return Some(embedded);
            }
        }
        None
    }

    pub fn read_review_base_index(&self, id: &str) -> Result<(AtlasMeta, serde_json::Value)> {
        let rev_meta = self.read_review_meta(id)?;
        let base_dir = self
            .resolve_review_base_dir(id, &rev_meta)
            .ok_or_else(|| anyhow!("base snapshot not found for review `{id}`"))?;
        let meta_raw = std::fs::read_to_string(base_dir.join("meta.json"))
            .with_context(|| format!("base meta.json missing for review `{id}`"))?;
        let idx_raw = std::fs::read_to_string(base_dir.join("index.json"))
            .with_context(|| format!("base index.json missing for review `{id}`"))?;
        Ok((serde_json::from_str(&meta_raw)?, serde_json::from_str(&idx_raw)?))
    }

    pub fn read_review_base_file(&self, id: &str, rel_path: &str) -> Result<String> {
        let rev_meta = self.read_review_meta(id)?;
        let base_dir = self
            .resolve_review_base_dir(id, &rev_meta)
            .ok_or_else(|| anyhow!("base snapshot not found for review `{id}`"))?;
        let full = safe_join_relative(&base_dir, rel_path)?;
        std::fs::read_to_string(&full)
            .with_context(|| format!("base file `{rel_path}` not found for review `{id}`"))
    }

    pub fn read_review_base_sourcemap(&self, id: &str) -> Result<serde_json::Value> {
        let rev_meta = self.read_review_meta(id)?;
        let base_dir = self
            .resolve_review_base_dir(id, &rev_meta)
            .ok_or_else(|| anyhow!("base snapshot not found for review `{id}`"))?;
        let raw = std::fs::read_to_string(base_dir.join("sourcemap.json"))
            .with_context(|| format!("base sourcemap.json missing for review `{id}`"))?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub async fn read_atlas_flows_json(&self, id: &str) -> Result<Arc<String>> {
        let dir = self.atlas_dir(id)?;
        self.read_flows_for_dir(dir).await
    }

    pub async fn read_review_base_flows_json(&self, id: &str) -> Result<Arc<String>> {
        let rev_meta = self.read_review_meta(id)?;
        let base_dir = self
            .resolve_review_base_dir(id, &rev_meta)
            .ok_or_else(|| anyhow!("base snapshot not found for review `{id}`"))?;
        self.read_flows_for_dir(base_dir).await
    }

    pub async fn read_review_diff_flows_json(&self, id: &str) -> Result<Arc<String>> {
        let rev_meta = self.read_review_meta(id)?;
        let base_dir = self
            .resolve_review_base_dir(id, &rev_meta)
            .ok_or_else(|| anyhow!("base snapshot not found for review `{id}`"))?;
        let review_dir = self.review_dir(id)?;
        let cache_key = review_dir.join("__flow_diff__");
        if let Some(cached) = self.flow_cache.read().await.get(&cache_key) {
            return Ok(Arc::clone(cached));
        }
        let json = tokio::task::spawn_blocking(move || -> Result<String> {
            let built: FlowGraph = build_review_flow_diff(&base_dir, &review_dir)?;
            Ok(serde_json::to_string(&built)?)
        })
        .await??;
        let arc = Arc::new(json);
        self.flow_cache
            .write()
            .await
            .insert(cache_key, Arc::clone(&arc));
        Ok(arc)
    }

    async fn read_flows_for_dir(&self, dir: PathBuf) -> Result<Arc<String>> {
        if let Some(cached) = self.flow_cache.read().await.get(&dir) {
            return Ok(Arc::clone(cached));
        }
        let dir_clone = dir.clone();
        let json = tokio::task::spawn_blocking(move || -> Result<String> {
            let built: FlowGraph = build_flow_graph(&dir_clone)?;
            Ok(serde_json::to_string(&built)?)
        })
        .await??;
        let arc = Arc::new(json);
        self.flow_cache.write().await.insert(dir, Arc::clone(&arc));
        Ok(arc)
    }

    pub fn read_review_spec(&self, id: &str) -> Result<String> {
        let dir = self.review_dir(id)?;
        std::fs::read_to_string(dir.join("review.spec"))
            .with_context(|| format!("review.spec for `{id}` not found"))
    }

    pub fn read_review_json(&self, id: &str) -> Result<serde_json::Value> {
        let dir = self.review_dir(id)?;
        let raw = std::fs::read_to_string(dir.join("review.json"))
            .with_context(|| format!("review.json for `{id}` not found"))?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn read_review_sourcemap(&self, id: &str) -> Result<serde_json::Value> {
        let dir = self.review_dir(id)?;
        let raw = std::fs::read_to_string(dir.join("sourcemap.json"))
            .with_context(|| format!("sourcemap.json for `{id}` not found"))?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn list_atlases(&self) -> Vec<AtlasMeta> {
        let mut items = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.atlases_dir) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                if let Ok(meta) = self.read_atlas_meta(&name) {
                    items.push(meta);
                }
            }
        }
        items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        items
    }

    pub fn list_reviews(&self) -> Vec<ReviewMeta> {
        let mut items = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&self.reviews_dir) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                if let Ok(meta) = self.read_review_meta(&name) {
                    items.push(meta);
                }
            }
        }
        items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        items
    }

    pub fn lookup_source(
        &self,
        kind: &str,
        id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SourceMatch>> {
        let q = query.trim().to_ascii_lowercase();
        let mut matches = Vec::new();
        match kind {
            "atlas" => {
                let meta = self.read_atlas_meta(id)?;
                let sm = self.read_atlas_sourcemap(id)?;
                let gh_base = if meta.owner != "local" {
                    Some(format!(
                        "https://github.com/{}/{}/blob/{}",
                        meta.owner, meta.repo, meta.sha
                    ))
                } else {
                    None
                };
                if let Some(nodes) = sm.get("nodes").and_then(|v| v.as_object()) {
                    collect_sm_matches(nodes, None, &q, gh_base.as_deref(), limit, &mut matches);
                }
            }
            "review" => {
                let meta = self.read_review_meta(id)?;
                let sm = self.read_review_sourcemap(id)?;
                let head_base = if meta.owner != "local" {
                    Some(format!(
                        "https://github.com/{}/{}/blob/{}",
                        meta.owner, meta.repo, meta.head_sha
                    ))
                } else {
                    None
                };
                let base_base = if meta.owner != "local" {
                    Some(format!(
                        "https://github.com/{}/{}/blob/{}",
                        meta.owner, meta.repo, meta.base_sha
                    ))
                } else {
                    None
                };
                if let Some(nodes) = sm.get("head_nodes").and_then(|v| v.as_object()) {
                    collect_sm_matches(
                        nodes,
                        Some("head"),
                        &q,
                        head_base.as_deref(),
                        limit,
                        &mut matches,
                    );
                }
                if matches.len() < limit
                    && let Some(nodes) = sm.get("base_nodes").and_then(|v| v.as_object())
                {
                    collect_sm_matches(
                        nodes,
                        Some("base"),
                        &q,
                        base_base.as_deref(),
                        limit,
                        &mut matches,
                    );
                }
            }
            other => bail!("invalid kind `{other}`, expected `atlas` or `review`"),
        }
        Ok(matches)
    }

    fn atlas_dir(&self, id: &str) -> Result<PathBuf> {
        validate_artifact_id(id)?;
        Ok(self.atlases_dir.join(id))
    }

    fn review_dir(&self, id: &str) -> Result<PathBuf> {
        validate_artifact_id(id)?;
        Ok(self.reviews_dir.join(id))
    }
}

fn collect_sm_matches(
    nodes: &serde_json::Map<String, serde_json::Value>,
    side: Option<&str>,
    q_lower: &str,
    gh_blob_base: Option<&str>,
    limit: usize,
    out: &mut Vec<SourceMatch>,
) {
    for (node_id, val) in nodes {
        if out.len() >= limit {
            break;
        }
        let spec = val.get("spec").and_then(|v| v.as_str()).map(String::from);
        let Some(src) = val.get("src") else { continue };
        let file = src
            .get("file")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let start_line = src
            .get("start_line")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let end_line = src
            .get("end_line")
            .and_then(|v| v.as_u64())
            .unwrap_or(start_line as u64) as usize;

        let matched = q_lower.is_empty()
            || node_id.to_ascii_lowercase().contains(q_lower)
            || file.to_ascii_lowercase().contains(q_lower)
            || spec
                .as_deref()
                .is_some_and(|s| s.to_ascii_lowercase().contains(q_lower));
        if !matched {
            continue;
        }
        let github_permalink = gh_blob_base.map(|base| {
            if end_line > start_line {
                format!("{base}/{file}#L{start_line}-L{end_line}")
            } else {
                format!("{base}/{file}#L{start_line}")
            }
        });
        out.push(SourceMatch {
            node_id: node_id.clone(),
            side: side.map(String::from),
            spec,
            file,
            start_line,
            end_line,
            github_permalink,
        });
    }
}

fn compile_review_blocking(
    target: &ResolvedReviewTarget,
    out_dir: &Path,
) -> Result<(ReviewSummary, u64)> {
    let t0 = Instant::now();
    let base_tree = SourceTree::GitRef(target.base_sha.clone());
    let head_tree = SourceTree::GitRef(target.head_sha.clone());

    let ((base_loaded, base_facts), (head_loaded, head_facts)) = std::thread::scope(|s| {
        let bh = s.spawn(|| -> Result<_> {
            let loaded = LoadedRepo::load(&target.repo_path, &base_tree)?;
            let facts = archetype_hooks::run_all_hooks(&loaded);
            Ok((loaded, facts))
        });
        let hh = s.spawn(|| -> Result<_> {
            let loaded = LoadedRepo::load(&target.repo_path, &head_tree)?;
            let facts = archetype_hooks::run_all_hooks(&loaded);
            Ok((loaded, facts))
        });
        let b = bh.join().expect("base load thread panicked")?;
        let h = hh.join().expect("head load thread panicked")?;
        Ok::<_, anyhow::Error>((b, h))
    })?;

    let ((base_atlas, base_sm), (head_atlas, head_sm)) =
        archetype_linker::link_diff_pair(&base_loaded, base_facts, &head_loaded, head_facts);

    // Persist the PR's base snapshot inside the review bundle (`reviews/<id>/base/`)
    // so human reviewers get full in-context diffs without polluting full repo builds in `data/atlases/`.
    let embedded_base = out_dir.join("base");
    if let Ok(base_stats) =
        archetype_render::write_domain_dir(&base_atlas, &base_sm, &embedded_base)
    {
        let b10 = short_sha(&target.base_sha);
        let base_meta = AtlasMeta {
            id: format!("{}__{}@{b10}", target.owner, target.repo),
            owner: target.owner.clone(),
            repo: target.repo.clone(),
            git_ref: b10.to_string(),
            sha: target.base_sha.clone(),
            github_url: Some(format!(
                "https://github.com/{}/{}/tree/{}",
                target.owner, target.repo, target.base_sha
            )),
            created_at: Utc::now(),
            compile_ms: t0.elapsed().as_millis() as u64,
            stats: base_stats.into(),
        };
        if let Ok(meta_json) = serde_json::to_string_pretty(&base_meta) {
            let _ = std::fs::write(embedded_base.join("meta.json"), meta_json);
        }
    }

    let changed_repo_files = collect_changed_repo_files_sync(
        &target.repo_path,
        &target.base_sha,
        &target.head_sha,
        &base_loaded,
        &head_loaded,
    );
    let ctx = ReviewContext { changed_repo_files };

    let bundle =
        archetype_render::build_review_bundle(&base_atlas, &base_sm, &head_atlas, &head_sm, &ctx);
    let spec_text = archetype_render::format_review_spec(&bundle);

    std::fs::create_dir_all(out_dir)?;
    std::fs::write(out_dir.join("review.spec"), spec_text)?;
    std::fs::write(
        out_dir.join("sourcemap.json"),
        serde_json::to_string_pretty(&bundle.sourcemap)?,
    )?;
    std::fs::write(
        out_dir.join("review.json"),
        serde_json::to_string_pretty(&bundle)?,
    )?;

    Ok((bundle.summary, t0.elapsed().as_millis() as u64))
}

fn collect_changed_repo_files_sync(
    repo_root: &Path,
    base_sha: &str,
    head_sha: &str,
    base_loaded: &LoadedRepo,
    head_loaded: &LoadedRepo,
) -> Vec<String> {
    let mut changed: BTreeSet<String> = BTreeSet::new();
    if let Ok(out) = std::process::Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["diff", "--name-only", base_sha, head_sha])
        .output()
        && out.status.success()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let t = line.trim();
            if !t.is_empty() {
                changed.insert(t.to_string());
            }
        }
    }
    let base_map: BTreeMap<&str, &str> = base_loaded
        .files
        .iter()
        .map(|f| (f.rel_path.as_str(), f.source.as_str()))
        .collect();
    let head_map: BTreeMap<&str, &str> = head_loaded
        .files
        .iter()
        .map(|f| (f.rel_path.as_str(), f.source.as_str()))
        .collect();
    for (p, hc) in &head_map {
        if base_map.get(p) != Some(hc) {
            changed.insert((*p).to_string());
        }
    }
    for p in base_map.keys() {
        if !head_map.contains_key(p) {
            changed.insert((*p).to_string());
        }
    }
    changed.into_iter().collect()
}

fn short_sha(sha: &str) -> &str {
    &sha[..sha.len().min(10)]
}

pub fn validate_artifact_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 200
        || id.starts_with('.')
        || id.contains('/')
        || id.contains('\\')
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '@'))
    {
        bail!("invalid artifact id `{id}`");
    }
    Ok(())
}

pub fn safe_join_relative(root: &Path, rel: &str) -> Result<PathBuf> {
    let trimmed = rel.trim_start_matches('/');
    if trimmed.is_empty() {
        bail!("empty file path");
    }
    let p = Path::new(trimmed);
    let mut out = root.to_path_buf();
    for comp in p.components() {
        match comp {
            Component::Normal(seg) => out.push(seg),
            _ => bail!("invalid relative path `{rel}`"),
        }
    }
    Ok(out)
}

fn filter_index_files(
    idx: &serde_json::Value,
    id: &str,
    pillar: Option<&str>,
    crate_name: Option<&str>,
    query: Option<&str>,
) -> Result<Vec<String>> {
    let files_obj = idx
        .get("files")
        .and_then(|v| v.as_object())
        .ok_or_else(|| anyhow!("malformed index.json for `{id}`"))?;
    let mut out = Vec::new();
    let q_lower = query.map(|q| q.to_ascii_lowercase());
    for (p, arr) in files_obj {
        if let Some(want_p) = pillar
            && p != want_p
        {
            continue;
        }
        if let Some(list) = arr.as_array() {
            for item in list {
                let Some(path) = item.as_str() else { continue };
                if let Some(cn) = crate_name
                    && !path.contains(&format!("/{cn}/"))
                    && !path.ends_with(&format!("/{cn}.spec"))
                {
                    continue;
                }
                if let Some(ql) = &q_lower
                    && !path.to_ascii_lowercase().contains(ql)
                {
                    continue;
                }
                out.push(path.to_string());
            }
        }
    }
    out.sort();
    Ok(out)
}
