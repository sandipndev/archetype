use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde::{Deserialize, Serialize};
use tokio::process::Command;
use tokio::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedTarget {
    Repo {
        owner: String,
        repo: String,
        git_ref: Option<String>,
    },
    Commit {
        owner: String,
        repo: String,
        sha: String,
    },
    PullRequest {
        owner: String,
        repo: String,
        number: u64,
    },
    Compare {
        owner: String,
        repo: String,
        base: String,
        head: String,
        three_dot: bool,
    },
    Local {
        path: PathBuf,
    },
}

#[derive(Debug, Clone)]
pub struct ResolvedAtlasTarget {
    pub repo_path: PathBuf,
    pub owner: String,
    pub repo: String,
    pub git_ref: String,
    pub sha: String,
    pub github_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ResolvedReviewTarget {
    pub repo_path: PathBuf,
    pub owner: String,
    pub repo: String,
    pub base_sha: String,
    pub head_sha: String,
    pub pr_number: Option<u64>,
    pub title: Option<String>,
    pub body: Option<String>,
    pub github_url: Option<String>,
}

/// Parse a GitHub URL (repo, tree, commit, pull, compare), `owner/repo[#pr|@sha]`, or local path.
pub fn parse_target(raw: &str) -> Result<ParsedTarget> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("target URL or repo cannot be empty");
    }

    // Local filesystem path (if it exists on disk)
    let as_path = Path::new(trimmed);
    if (trimmed.starts_with('/') || trimmed.starts_with("./") || trimmed.starts_with("../"))
        && as_path.exists()
    {
        return Ok(ParsedTarget::Local {
            path: std::fs::canonicalize(as_path).unwrap_or_else(|_| as_path.to_path_buf()),
        });
    }

    // Strip query string / fragment
    let without_frag = trimmed.split('#').next().unwrap_or(trimmed);
    let has_hash_pr = !trimmed.starts_with("http") && trimmed.contains('#');

    if has_hash_pr {
        let (repo_part, pr_str) = trimmed
            .split_once('#')
            .ok_or_else(|| anyhow!("invalid PR shorthand: {trimmed}"))?;
        let (owner, repo) = parse_owner_repo(repo_part)?;
        let number: u64 = pr_str
            .trim()
            .parse()
            .with_context(|| format!("invalid PR number in `{trimmed}`"))?;
        return Ok(ParsedTarget::PullRequest {
            owner,
            repo,
            number,
        });
    }

    // Normalize `git@github.com:owner/repo.git`
    if let Some(rest) = without_frag.strip_prefix("git@github.com:") {
        let (owner, repo) = parse_owner_repo(rest)?;
        return Ok(ParsedTarget::Repo {
            owner,
            repo,
            git_ref: None,
        });
    }

    // Normalize `https://github.com/...` or `github.com/...`
    let clean_url = without_frag.split('?').next().unwrap_or(without_frag);
    let gh_path = clean_url
        .strip_prefix("https://github.com/")
        .or_else(|| clean_url.strip_prefix("http://github.com/"))
        .or_else(|| clean_url.strip_prefix("github.com/"));

    if let Some(path) = gh_path {
        let segs: Vec<&str> = path
            .trim_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        if segs.len() < 2 {
            bail!("invalid GitHub URL `{raw}`: expected at least owner/repo");
        }
        let owner = validate_slug(segs[0], "owner")?;
        let repo = validate_slug(segs[1].trim_end_matches(".git"), "repo")?;

        if segs.len() == 2 {
            return Ok(ParsedTarget::Repo {
                owner,
                repo,
                git_ref: None,
            });
        }
        match segs[2] {
            "pull" | "pulls" if segs.len() >= 4 => {
                let number: u64 = segs[3]
                    .parse()
                    .with_context(|| format!("invalid PR number in `{raw}`"))?;
                return Ok(ParsedTarget::PullRequest {
                    owner,
                    repo,
                    number,
                });
            }
            "commit" | "commits" if segs.len() >= 4 => {
                let sha = validate_ref(segs[3])?;
                return Ok(ParsedTarget::Commit { owner, repo, sha });
            }
            "compare" if segs.len() >= 4 => {
                let range_str = segs[3..].join("/");
                if let Some((b, h)) = range_str.split_once("...") {
                    return Ok(ParsedTarget::Compare {
                        owner,
                        repo,
                        base: validate_ref(b)?,
                        head: validate_ref(h)?,
                        three_dot: true,
                    });
                } else if let Some((b, h)) = range_str.split_once("..") {
                    return Ok(ParsedTarget::Compare {
                        owner,
                        repo,
                        base: validate_ref(b)?,
                        head: validate_ref(h)?,
                        three_dot: false,
                    });
                } else {
                    bail!("invalid GitHub compare range `{range_str}`");
                }
            }
            "tree" | "blob" if segs.len() >= 4 => {
                let git_ref = validate_ref(segs[3])?;
                return Ok(ParsedTarget::Repo {
                    owner,
                    repo,
                    git_ref: Some(git_ref),
                });
            }
            _ => {
                return Ok(ParsedTarget::Repo {
                    owner,
                    repo,
                    git_ref: None,
                });
            }
        }
    }

    // Shorthand `owner/repo@ref` or `owner/repo`
    if let Some((repo_part, r)) = clean_url.split_once('@') {
        let (owner, repo) = parse_owner_repo(repo_part)?;
        let r = validate_ref(r)?;
        if is_likely_sha(&r) {
            return Ok(ParsedTarget::Commit {
                owner,
                repo,
                sha: r,
            });
        }
        return Ok(ParsedTarget::Repo {
            owner,
            repo,
            git_ref: Some(r),
        });
    }

    let (owner, repo) = parse_owner_repo(clean_url)?;
    Ok(ParsedTarget::Repo {
        owner,
        repo,
        git_ref: None,
    })
}

fn parse_owner_repo(s: &str) -> Result<(String, String)> {
    let trimmed = s.trim().trim_matches('/');
    let (owner, repo) = trimmed
        .split_once('/')
        .ok_or_else(|| anyhow!("expected `owner/repo` or GitHub URL, got `{s}`"))?;
    let repo = repo.trim_end_matches(".git");
    if repo.contains('/') {
        bail!("unexpected extra path segments in `{s}`");
    }
    Ok((validate_slug(owner, "owner")?, validate_slug(repo, "repo")?))
}

fn validate_slug(s: &str, kind: &str) -> Result<String> {
    if s.is_empty()
        || s.len() > 120
        || s == "."
        || s == ".."
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        bail!("invalid GitHub {kind} `{s}`");
    }
    Ok(s.to_string())
}

fn validate_ref(s: &str) -> Result<String> {
    let t = s.trim();
    if t.is_empty()
        || t.len() > 200
        || t.starts_with('-')
        || t.contains("..")
        || t.chars().any(|c| c.is_whitespace() || c == '\0')
    {
        bail!("invalid git ref `{s}`");
    }
    Ok(t.to_string())
}

fn is_likely_sha(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

#[derive(Debug, Clone)]
pub enum GitHubAuthConfig {
    None,
    Token(String),
    App {
        app_id: String,
        private_key: String,
    },
}

impl GitHubAuthConfig {
    pub fn from_env() -> Self {
        if let Some(tok) = std::env::var("GH_TOKEN")
            .ok()
            .or_else(|| std::env::var("GITHUB_TOKEN").ok())
            .filter(|t| !t.trim().is_empty())
        {
            return Self::Token(tok);
        }
        if let (Some(app_id), Some(private_key)) = (
            std::env::var("GH_APP_ID")
                .ok()
                .or_else(|| std::env::var("GITHUB_APP_ID").ok())
                .filter(|s| !s.trim().is_empty()),
            std::env::var("GH_APP_PRIVATE_KEY")
                .ok()
                .or_else(|| std::env::var("GITHUB_APP_PRIVATE_KEY").ok())
                .filter(|s| !s.trim().is_empty()),
        ) {
            return Self::App {
                app_id: app_id.trim().to_string(),
                private_key,
            };
        }
        Self::None
    }
}

struct CachedInstallationToken {
    token: String,
    expires_at: Instant,
}

struct GitHubAppAuth {
    app_id: String,
    encoding_key: EncodingKey,
    installations: Mutex<HashMap<String, u64>>,
    tokens: Mutex<HashMap<u64, CachedInstallationToken>>,
}

#[derive(Serialize)]
struct AppJwtClaims<'a> {
    iat: i64,
    exp: i64,
    iss: &'a str,
}

#[derive(Deserialize)]
struct GhInstallationResponse {
    id: u64,
}

#[derive(Deserialize)]
struct GhAccessTokenResponse {
    token: String,
    expires_at: Option<String>,
}

/// Normalize a GitHub App PEM key passed either raw, with literal `\n`, or base64-encoded.
fn normalize_pem_key(raw: &str) -> Result<Vec<u8>> {
    let trimmed = raw.trim();
    if trimmed.contains("BEGIN") {
        let unescaped = trimmed.replace("\\n", "\n");
        return Ok(unescaped.into_bytes());
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .context("GH_APP_PRIVATE_KEY is neither a PEM block nor valid base64")?;
    Ok(decoded)
}

impl GitHubAppAuth {
    fn new(app_id: String, raw_private_key: &str) -> Result<Self> {
        let pem = normalize_pem_key(raw_private_key)?;
        let encoding_key = EncodingKey::from_rsa_pem(&pem)
            .context("failed to parse GH_APP_PRIVATE_KEY as RSA PEM")?;
        Ok(Self {
            app_id,
            encoding_key,
            installations: Mutex::new(HashMap::new()),
            tokens: Mutex::new(HashMap::new()),
        })
    }

    fn mint_jwt(&self) -> Result<String> {
        let now = chrono::Utc::now().timestamp();
        let claims = AppJwtClaims {
            iat: now - 60,
            exp: now + 9 * 60,
            iss: &self.app_id,
        };
        jsonwebtoken::encode(&Header::new(Algorithm::RS256), &claims, &self.encoding_key)
            .context("failed to sign GitHub App JWT")
    }

    async fn installation_token_for(
        &self,
        http: &reqwest::Client,
        owner: &str,
        repo: &str,
    ) -> Result<Option<String>> {
        let repo_key = format!("{owner}/{repo}");
        let cached_inst = { self.installations.lock().await.get(&repo_key).copied() };

        let inst_id = if let Some(id) = cached_inst {
            id
        } else {
            let jwt = self.mint_jwt()?;
            let url = format!("https://api.github.com/repos/{owner}/{repo}/installation");
            let resp = http
                .get(&url)
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28")
                .bearer_auth(&jwt)
                .send()
                .await
                .with_context(|| format!("GitHub App installation lookup failed for {repo_key}"))?;
            if resp.status() == reqwest::StatusCode::NOT_FOUND {
                return Ok(None);
            }
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                bail!("GitHub App installation lookup returned {status} for {repo_key}: {body}");
            }
            let inst: GhInstallationResponse = resp
                .json()
                .await
                .context("failed to decode GitHub App installation response")?;
            self.installations.lock().await.insert(repo_key, inst.id);
            inst.id
        };

        {
            let tokens = self.tokens.lock().await;
            if let Some(entry) = tokens.get(&inst_id)
                && entry.expires_at > Instant::now() + Duration::from_secs(300)
            {
                return Ok(Some(entry.token.clone()));
            }
        }

        let jwt = self.mint_jwt()?;
        let url = format!("https://api.github.com/app/installations/{inst_id}/access_tokens");
        let resp = http
            .post(&url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .bearer_auth(&jwt)
            .send()
            .await
            .with_context(|| {
                format!("GitHub App access_tokens request failed for installation {inst_id}")
            })?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            bail!("GitHub App access_tokens returned {status} for installation {inst_id}: {body}");
        }
        let tok: GhAccessTokenResponse = resp
            .json()
            .await
            .context("failed to decode GitHub App access_tokens response")?;

        let ttl = tok
            .expires_at
            .as_deref()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .and_then(|dt| {
                let secs = (dt.with_timezone(&chrono::Utc) - chrono::Utc::now()).num_seconds();
                (secs > 60).then_some(Duration::from_secs(secs as u64))
            })
            .unwrap_or_else(|| Duration::from_secs(55 * 60));

        let token = tok.token;
        self.tokens.lock().await.insert(
            inst_id,
            CachedInstallationToken {
                token: token.clone(),
                expires_at: Instant::now() + ttl,
            },
        );
        Ok(Some(token))
    }
}

enum ResolvedGitHubAuth {
    None,
    Token(String),
    App(GitHubAppAuth),
}

pub struct GitManager {
    repos_dir: PathBuf,
    auth: ResolvedGitHubAuth,
    http: reqwest::Client,
    repo_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

#[derive(Deserialize)]
struct GhPrResponse {
    title: Option<String>,
    body: Option<String>,
    html_url: Option<String>,
    base: GhPrRef,
    head: GhPrRef,
}

#[derive(Deserialize)]
struct GhPrRef {
    sha: String,
}

impl GitManager {
    pub fn new(repos_dir: PathBuf, auth: GitHubAuthConfig) -> Result<Self> {
        std::fs::create_dir_all(&repos_dir)?;
        let http = reqwest::Client::builder()
            .user_agent("archetype-server/0.1")
            .build()?;
        let resolved = match auth {
            GitHubAuthConfig::None => ResolvedGitHubAuth::None,
            GitHubAuthConfig::Token(t) if !t.trim().is_empty() => ResolvedGitHubAuth::Token(t),
            GitHubAuthConfig::Token(_) => ResolvedGitHubAuth::None,
            GitHubAuthConfig::App {
                app_id,
                private_key,
            } => ResolvedGitHubAuth::App(GitHubAppAuth::new(app_id, &private_key)?),
        };
        Ok(Self {
            repos_dir,
            auth: resolved,
            http,
            repo_locks: Mutex::new(HashMap::new()),
        })
    }

    pub fn has_gh_token(&self) -> bool {
        !matches!(self.auth, ResolvedGitHubAuth::None)
    }

    async fn token_for(&self, owner: &str, repo: &str) -> Result<Option<String>> {
        match &self.auth {
            ResolvedGitHubAuth::None => Ok(None),
            ResolvedGitHubAuth::Token(tok) => Ok(Some(tok.clone())),
            ResolvedGitHubAuth::App(app) => app.installation_token_for(&self.http, owner, repo).await,
        }
    }

    async fn lock_for(&self, key: &str) -> Arc<Mutex<()>> {
        let mut map = self.repo_locks.lock().await;
        map.entry(key.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    fn mirror_path(&self, owner: &str, repo: &str) -> PathBuf {
        self.repos_dir.join(format!("{owner}__{repo}.git"))
    }

    fn auth_header_for(token: &str) -> String {
        let creds = format!("x-access-token:{token}");
        let encoded = base64::engine::general_purpose::STANDARD.encode(creds.as_bytes());
        format!("AUTHORIZATION: basic {encoded}")
    }

    fn redact(text: &str, token: Option<&str>) -> String {
        let mut out = text.to_string();
        if let Some(tok) = token {
            out = out.replace(tok, "***");
            let hdr = Self::auth_header_for(tok);
            out = out.replace(&hdr, "AUTHORIZATION: ***");
        }
        out
    }

    async fn run_git_network(
        &self,
        owner: &str,
        repo: &str,
        cwd: Option<&Path>,
        args: &[&str],
    ) -> Result<String> {
        let token = self.token_for(owner, repo).await?;
        let mut cmd = Command::new("git");
        cmd.env("GIT_TERMINAL_PROMPT", "0");
        if let Some(dir) = cwd {
            cmd.arg("-C").arg(dir);
        }
        if let Some(tok) = token.as_deref() {
            let hdr = Self::auth_header_for(tok);
            cmd.arg("-c")
                .arg(format!("http.https://github.com/.extraheader={hdr}"));
        }
        cmd.args(args);
        let out = cmd
            .output()
            .await
            .with_context(|| format!("failed to spawn git {:?}", args))?;
        if !out.status.success() {
            let stderr = Self::redact(&String::from_utf8_lossy(&out.stderr), token.as_deref());
            bail!("git {:?} failed: {}", args, stderr.trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    async fn run_git_local(&self, repo_path: &Path, args: &[&str]) -> Result<String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(repo_path)
            .args(args)
            .output()
            .await
            .with_context(|| format!("failed to spawn git {:?}", args))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            bail!("git {:?} failed: {}", args, stderr.trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// Ensure a bare mirror exists on disk for `owner/repo` (never embeds GH_TOKEN in git config).
    async fn ensure_mirror(&self, owner: &str, repo: &str) -> Result<PathBuf> {
        let mirror = self.mirror_path(owner, repo);
        if mirror.join("HEAD").exists() {
            return Ok(mirror);
        }
        if mirror.exists() {
            let _ = std::fs::remove_dir_all(&mirror);
        }
        let tmp_mirror = self
            .repos_dir
            .join(format!(".tmp-{owner}__{repo}-{}", uuid::Uuid::new_v4()));
        let url = format!("https://github.com/{owner}/{repo}.git");
        tracing::info!(owner, repo, "cloning bare mirror");
        let res = self
            .run_git_network(
                owner,
                repo,
                None,
                &[
                    "clone",
                    "--bare",
                    "--no-tags",
                    &url,
                    tmp_mirror.to_string_lossy().as_ref(),
                ],
            )
            .await;
        if let Err(e) = res {
            let _ = std::fs::remove_dir_all(&tmp_mirror);
            return Err(e);
        }
        if let Err(e) = std::fs::rename(&tmp_mirror, &mirror) {
            let _ = std::fs::remove_dir_all(&tmp_mirror);
            if !mirror.join("HEAD").exists() {
                return Err(e.into());
            }
        }
        Ok(mirror)
    }

    async fn has_commit(&self, repo_path: &Path, rev: &str) -> bool {
        self.run_git_local(repo_path, &["cat-file", "-e", &format!("{rev}^{{commit}}")])
            .await
            .is_ok()
    }

    async fn resolve_rev(&self, repo_path: &Path, rev: &str) -> Result<String> {
        // Try exact rev, then `refs/heads/<rev>`, then `refs/tags/<rev>`
        for candidate in [
            rev.to_string(),
            format!("refs/heads/{rev}"),
            format!("refs/tags/{rev}"),
        ] {
            if let Ok(sha) = self
                .run_git_local(repo_path, &["rev-parse", "--verify", &format!("{candidate}^{{commit}}")])
                .await
                && !sha.is_empty()
            {
                return Ok(sha);
            }
        }
        bail!("could not resolve git ref `{rev}` in {}", repo_path.display())
    }

    async fn fetch_default_branch(&self, owner: &str, repo: &str, mirror: &Path) -> Result<()> {
        let head_ref = self
            .run_git_local(mirror, &["symbolic-ref", "HEAD"])
            .await
            .ok()
            .filter(|r| r.starts_with("refs/heads/"))
            .unwrap_or_else(|| "refs/heads/main".to_string());
        let refspec = format!("+{head_ref}:{head_ref}");
        if self
            .run_git_network(owner, repo, Some(mirror), &["fetch", "--no-tags", "origin", &refspec])
            .await
            .is_ok()
        {
            return Ok(());
        }
        // Fallback to common default branch names if HEAD symbolic-ref differed
        for fallback in ["refs/heads/main", "refs/heads/master"] {
            if fallback == head_ref {
                continue;
            }
            let spec = format!("+{fallback}:{fallback}");
            if self
                .run_git_network(owner, repo, Some(mirror), &["fetch", "--no-tags", "origin", &spec])
                .await
                .is_ok()
            {
                return Ok(());
            }
        }
        Ok(())
    }

    async fn fetch_for_ref(
        &self,
        owner: &str,
        repo: &str,
        mirror: &Path,
        target_ref: &str,
    ) -> Result<()> {
        // Strip ~N / ^N revision suffixes when fetching the underlying ref name.
        let base_ref = target_ref
            .split(['~', '^'])
            .next()
            .unwrap_or(target_ref)
            .trim();
        if base_ref.is_empty() || base_ref == "HEAD" {
            return self.fetch_default_branch(owner, repo, mirror).await;
        }
        // Try targeted fetch first (works for branches, tags, PR refs, and reachable SHAs on GitHub)
        let candidates: Vec<String> = if base_ref.starts_with("refs/") {
            vec![base_ref.to_string()]
        } else if is_likely_sha(base_ref) {
            vec![base_ref.to_string()]
        } else {
            vec![
                format!("+refs/heads/{base_ref}:refs/heads/{base_ref}"),
                format!("+refs/tags/{base_ref}:refs/tags/{base_ref}"),
                base_ref.to_string(),
            ]
        };
        for refspec in candidates {
            if self
                .run_git_network(
                    owner,
                    repo,
                    Some(mirror),
                    &["fetch", "--no-tags", "origin", &refspec],
                )
                .await
                .is_ok()
            {
                return Ok(());
            }
        }
        // Never fetch `+refs/heads/*:refs/heads/*` on huge monorepos — refresh only the default branch.
        self.fetch_default_branch(owner, repo, mirror).await
    }

    async fn fetch_github_pr(&self, owner: &str, repo: &str, number: u64) -> Result<GhPrResponse> {
        let token = self.token_for(owner, repo).await?;
        let url = format!("https://api.github.com/repos/{owner}/{repo}/pulls/{number}");
        let mut req = self
            .http
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(tok) = token.as_deref() {
            req = req.bearer_auth(tok);
        }
        let resp = req
            .send()
            .await
            .with_context(|| format!("GitHub API request failed for {owner}/{repo}#{number}"))?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            bail!(
                "GitHub API returned {status} for {owner}/{repo}#{number}: {}",
                Self::redact(&text, token.as_deref())
            );
        }
        let pr: GhPrResponse = resp
            .json()
            .await
            .context("failed to decode GitHub PR API response")?;
        Ok(pr)
    }

    async fn commit_title_and_body(
        &self,
        repo_path: &Path,
        sha: &str,
    ) -> (Option<String>, Option<String>) {
        let title = self
            .run_git_local(repo_path, &["log", "-1", "--format=%s", sha])
            .await
            .ok()
            .filter(|s| !s.is_empty());
        let body = self
            .run_git_local(repo_path, &["log", "-1", "--format=%b", sha])
            .await
            .ok()
            .filter(|s| !s.is_empty());
        (title, body)
    }

    pub async fn resolve_atlas_target(
        &self,
        input: &str,
        ref_override: Option<&str>,
    ) -> Result<ResolvedAtlasTarget> {
        let parsed = parse_target(input)?;
        match parsed {
            ParsedTarget::Local { path } => {
                let r = ref_override.unwrap_or("HEAD");
                let sha = self.resolve_rev(&path, r).await?;
                let repo = path
                    .file_name()
                    .map(|n| n.to_string_lossy().trim_end_matches(".git").to_string())
                    .unwrap_or_else(|| "local".to_string());
                Ok(ResolvedAtlasTarget {
                    repo_path: path,
                    owner: "local".to_string(),
                    repo,
                    git_ref: r.to_string(),
                    sha,
                    github_url: None,
                })
            }
            ParsedTarget::Repo {
                owner,
                repo,
                git_ref,
            } => {
                let lock = self.lock_for(&format!("{owner}/{repo}")).await;
                let _guard = lock.lock().await;
                let mirror = self.ensure_mirror(&owner, &repo).await?;
                let wanted = ref_override
                    .map(|s| s.to_string())
                    .or(git_ref)
                    .unwrap_or_else(|| "HEAD".to_string());
                if wanted == "HEAD" {
                    let _ = self.fetch_default_branch(&owner, &repo, &mirror).await;
                } else if !is_likely_sha(&wanted) || !self.has_commit(&mirror, &wanted).await {
                    let _ = self.fetch_for_ref(&owner, &repo, &mirror, &wanted).await;
                }
                let sha = self.resolve_rev(&mirror, &wanted).await?;
                Ok(ResolvedAtlasTarget {
                    repo_path: mirror,
                    github_url: Some(format!("https://github.com/{owner}/{repo}")),
                    owner,
                    repo,
                    git_ref: wanted,
                    sha,
                })
            }
            ParsedTarget::Commit { owner, repo, sha } => {
                let lock = self.lock_for(&format!("{owner}/{repo}")).await;
                let _guard = lock.lock().await;
                let mirror = self.ensure_mirror(&owner, &repo).await?;
                if !self.has_commit(&mirror, &sha).await {
                    self.fetch_for_ref(&owner, &repo, &mirror, &sha).await?;
                }
                let full_sha = self.resolve_rev(&mirror, &sha).await?;
                Ok(ResolvedAtlasTarget {
                    repo_path: mirror,
                    github_url: Some(format!("https://github.com/{owner}/{repo}")),
                    owner,
                    repo,
                    git_ref: sha,
                    sha: full_sha,
                })
            }
            ParsedTarget::PullRequest {
                owner,
                repo,
                number,
            } => {
                let api_pr = match self.fetch_github_pr(&owner, &repo, number).await {
                    Ok(pr) => Some(pr),
                    Err(err) => {
                        tracing::warn!(
                            owner,
                            repo,
                            number,
                            error = %err,
                            "GitHub PR API unavailable; falling back to refs/pull/{number}/head"
                        );
                        None
                    }
                };
                let lock = self.lock_for(&format!("{owner}/{repo}")).await;
                let _guard = lock.lock().await;
                let mirror = self.ensure_mirror(&owner, &repo).await?;
                let pr_head_ref = format!("refs/pull/{number}/head");
                let target_rev = if let Some(pr) = api_pr {
                    if !self.has_commit(&mirror, &pr.head.sha).await {
                        let _ = self
                            .fetch_for_ref(
                                &owner,
                                &repo,
                                &mirror,
                                &format!("+{pr_head_ref}:{pr_head_ref}"),
                            )
                            .await;
                        if !self.has_commit(&mirror, &pr.head.sha).await {
                            let _ = self.fetch_for_ref(&owner, &repo, &mirror, &pr.head.sha).await;
                        }
                    }
                    pr.head.sha
                } else {
                    self.run_git_network(
                        &owner,
                        &repo,
                        Some(&mirror),
                        &[
                            "fetch",
                            "--no-tags",
                            "origin",
                            &format!("+{pr_head_ref}:{pr_head_ref}"),
                        ],
                    )
                    .await
                    .with_context(|| {
                        format!(
                            "failed to fetch {pr_head_ref} for {owner}/{repo}#{number} after GitHub PR API fallback"
                        )
                    })?;
                    pr_head_ref
                };
                let full_sha = self.resolve_rev(&mirror, &target_rev).await?;
                Ok(ResolvedAtlasTarget {
                    repo_path: mirror,
                    github_url: Some(format!("https://github.com/{owner}/{repo}")),
                    owner,
                    repo,
                    git_ref: format!("pull/{number}"),
                    sha: full_sha,
                })
            }
            ParsedTarget::Compare {
                owner, repo, head, ..
            } => {
                let lock = self.lock_for(&format!("{owner}/{repo}")).await;
                let _guard = lock.lock().await;
                let mirror = self.ensure_mirror(&owner, &repo).await?;
                if !self.has_commit(&mirror, &head).await {
                    self.fetch_for_ref(&owner, &repo, &mirror, &head).await?;
                }
                let full_sha = self.resolve_rev(&mirror, &head).await?;
                Ok(ResolvedAtlasTarget {
                    repo_path: mirror,
                    github_url: Some(format!("https://github.com/{owner}/{repo}")),
                    owner,
                    repo,
                    git_ref: head,
                    sha: full_sha,
                })
            }
        }
    }

    pub async fn resolve_review_target(
        &self,
        input: &str,
        range_override: Option<&str>,
    ) -> Result<ResolvedReviewTarget> {
        let parsed = parse_target(input)?;
        match parsed {
            ParsedTarget::Local { path } => {
                let range = range_override.unwrap_or("HEAD~1..HEAD");
                let (base_sha, head_sha) = self.resolve_range(&path, range).await?;
                let (title, body) = self.commit_title_and_body(&path, &head_sha).await;
                let repo = path
                    .file_name()
                    .map(|n| n.to_string_lossy().trim_end_matches(".git").to_string())
                    .unwrap_or_else(|| "local".to_string());
                Ok(ResolvedReviewTarget {
                    repo_path: path,
                    owner: "local".to_string(),
                    repo,
                    base_sha,
                    head_sha,
                    pr_number: None,
                    title,
                    body,
                    github_url: None,
                })
            }
            ParsedTarget::PullRequest {
                owner,
                repo,
                number,
            } => {
                let api_pr = match self.fetch_github_pr(&owner, &repo, number).await {
                    Ok(pr) => Some(pr),
                    Err(err) => {
                        tracing::warn!(
                            owner,
                            repo,
                            number,
                            error = %err,
                            "GitHub PR API unavailable; falling back to git PR refs"
                        );
                        None
                    }
                };
                let lock = self.lock_for(&format!("{owner}/{repo}")).await;
                let _guard = lock.lock().await;
                let mirror = self.ensure_mirror(&owner, &repo).await?;
                let pr_head_ref = format!("refs/pull/{number}/head");

                if let Some(pr) = api_pr {
                    // Ensure both base and head SHAs are present in the bare mirror
                    if !self.has_commit(&mirror, &pr.head.sha).await {
                        let _ = self
                            .run_git_network(
                                &owner,
                                &repo,
                                Some(&mirror),
                                &[
                                    "fetch",
                                    "--no-tags",
                                    "origin",
                                    &format!("+{pr_head_ref}:{pr_head_ref}"),
                                ],
                            )
                            .await;
                    }
                    if !self.has_commit(&mirror, &pr.base.sha).await {
                        let _ = self.fetch_for_ref(&owner, &repo, &mirror, &pr.base.sha).await;
                    }
                    if !self.has_commit(&mirror, &pr.head.sha).await {
                        let _ = self.fetch_for_ref(&owner, &repo, &mirror, &pr.head.sha).await;
                    }

                    let head_sha = self.resolve_rev(&mirror, &pr.head.sha).await?;
                    let raw_base = self.resolve_rev(&mirror, &pr.base.sha).await?;
                    // Use merge-base so PR review shows ONLY the PR's own changes (not unrelated base commits)
                    let base_sha = self
                        .run_git_local(&mirror, &["merge-base", &raw_base, &head_sha])
                        .await
                        .unwrap_or(raw_base);

                    Ok(ResolvedReviewTarget {
                        repo_path: mirror,
                        github_url: pr.html_url.or_else(|| {
                            Some(format!("https://github.com/{owner}/{repo}/pull/{number}"))
                        }),
                        owner,
                        repo,
                        base_sha,
                        head_sha,
                        pr_number: Some(number),
                        title: pr.title,
                        body: pr.body,
                    })
                } else {
                    // Fallback for contents:read-only credentials (e.g. GitOps reader GitHub App):
                    // resolve head via refs/pull/<n>/head and base via refs/pull/<n>/merge^1 (or default HEAD).
                    self.run_git_network(
                        &owner,
                        &repo,
                        Some(&mirror),
                        &[
                            "fetch",
                            "--no-tags",
                            "origin",
                            &format!("+{pr_head_ref}:{pr_head_ref}"),
                        ],
                    )
                    .await
                    .with_context(|| {
                        format!(
                            "failed to fetch {pr_head_ref} for {owner}/{repo}#{number} after GitHub PR API fallback"
                        )
                    })?;
                    let head_sha = self.resolve_rev(&mirror, &pr_head_ref).await?;

                    let pr_merge_ref = format!("refs/pull/{number}/merge");
                    let fetched_merge = self
                        .run_git_network(
                            &owner,
                            &repo,
                            Some(&mirror),
                            &[
                                "fetch",
                                "--no-tags",
                                "origin",
                                &format!("+{pr_merge_ref}:{pr_merge_ref}"),
                            ],
                        )
                        .await
                        .is_ok();

                    let base_sha = if fetched_merge
                        && let Ok(merge_parent1) = self
                            .run_git_local(
                                &mirror,
                                &["rev-parse", "--verify", &format!("{pr_merge_ref}^1^{{commit}}")],
                            )
                            .await
                    {
                        self.run_git_local(&mirror, &["merge-base", &merge_parent1, &head_sha])
                            .await
                            .unwrap_or(merge_parent1)
                    } else {
                        let _ = self.fetch_default_branch(&owner, &repo, &mirror).await;
                        match self
                            .run_git_local(&mirror, &["merge-base", "HEAD", &head_sha])
                            .await
                        {
                            Ok(mb) if mb != head_sha => mb,
                            _ => self
                                .resolve_rev(&mirror, &format!("{head_sha}~1"))
                                .await
                                .with_context(|| {
                                    format!(
                                        "could not determine base commit for {owner}/{repo}#{number} via git fallback"
                                    )
                                })?,
                        }
                    };

                    let (commit_title, body) = self.commit_title_and_body(&mirror, &head_sha).await;
                    Ok(ResolvedReviewTarget {
                        repo_path: mirror,
                        github_url: Some(format!("https://github.com/{owner}/{repo}/pull/{number}")),
                        owner,
                        repo,
                        base_sha,
                        head_sha,
                        pr_number: Some(number),
                        title: commit_title.or_else(|| Some(format!("PR #{number}"))),
                        body,
                    })
                }
            }
            ParsedTarget::Commit { owner, repo, sha } => {
                let lock = self.lock_for(&format!("{owner}/{repo}")).await;
                let _guard = lock.lock().await;
                let mirror = self.ensure_mirror(&owner, &repo).await?;
                if !self.has_commit(&mirror, &sha).await {
                    self.fetch_for_ref(&owner, &repo, &mirror, &sha).await?;
                }
                let head_sha = self.resolve_rev(&mirror, &sha).await?;
                let base_sha = self
                    .resolve_rev(&mirror, &format!("{head_sha}~1"))
                    .await
                    .with_context(|| format!("commit {head_sha} has no parent commit"))?;
                let (title, body) = self.commit_title_and_body(&mirror, &head_sha).await;
                Ok(ResolvedReviewTarget {
                    repo_path: mirror,
                    github_url: Some(format!("https://github.com/{owner}/{repo}/commit/{head_sha}")),
                    owner,
                    repo,
                    base_sha,
                    head_sha,
                    pr_number: None,
                    title,
                    body,
                })
            }
            ParsedTarget::Compare {
                owner,
                repo,
                base,
                head,
                three_dot,
            } => {
                let lock = self.lock_for(&format!("{owner}/{repo}")).await;
                let _guard = lock.lock().await;
                let mirror = self.ensure_mirror(&owner, &repo).await?;
                for r in [&base, &head] {
                    if !is_likely_sha(r) || !self.has_commit(&mirror, r).await {
                        let _ = self.fetch_for_ref(&owner, &repo, &mirror, r).await;
                    }
                }
                let head_sha = self.resolve_rev(&mirror, &head).await?;
                let raw_base = self.resolve_rev(&mirror, &base).await?;
                let base_sha = if three_dot {
                    self.run_git_local(&mirror, &["merge-base", &raw_base, &head_sha])
                        .await
                        .unwrap_or(raw_base)
                } else {
                    raw_base
                };
                let (title, body) = self.commit_title_and_body(&mirror, &head_sha).await;
                Ok(ResolvedReviewTarget {
                    repo_path: mirror,
                    github_url: Some(format!(
                        "https://github.com/{owner}/{repo}/compare/{base_sha}..{head_sha}"
                    )),
                    owner,
                    repo,
                    base_sha,
                    head_sha,
                    pr_number: None,
                    title,
                    body,
                })
            }
            ParsedTarget::Repo {
                owner,
                repo,
                git_ref,
            } => {
                let lock = self.lock_for(&format!("{owner}/{repo}")).await;
                let _guard = lock.lock().await;
                let mirror = self.ensure_mirror(&owner, &repo).await?;
                let range = range_override
                    .map(|s| s.to_string())
                    .or_else(|| git_ref.map(|r| format!("{r}~1..{r}")))
                    .unwrap_or_else(|| "HEAD~1..HEAD".to_string());
                if let Some((b, h)) = range.split_once("...").or_else(|| range.split_once("..")) {
                    for r in [b.trim(), h.trim()] {
                        if !r.is_empty() && (!is_likely_sha(r) || !self.has_commit(&mirror, r).await) {
                            let _ = self.fetch_for_ref(&owner, &repo, &mirror, r).await;
                        }
                    }
                } else {
                    let _ = self.fetch_default_branch(&owner, &repo, &mirror).await;
                }
                let (base_sha, head_sha) = self.resolve_range(&mirror, &range).await?;
                let (title, body) = self.commit_title_and_body(&mirror, &head_sha).await;
                Ok(ResolvedReviewTarget {
                    repo_path: mirror,
                    github_url: Some(format!(
                        "https://github.com/{owner}/{repo}/compare/{base_sha}..{head_sha}"
                    )),
                    owner,
                    repo,
                    base_sha,
                    head_sha,
                    pr_number: None,
                    title,
                    body,
                })
            }
        }
    }

    async fn resolve_range(&self, repo_path: &Path, range: &str) -> Result<(String, String)> {
        let trimmed = range.trim();
        if let Some((b, h)) = trimmed.split_once("...") {
            let head_sha = self.resolve_rev(repo_path, if h.is_empty() { "HEAD" } else { h }).await?;
            let raw_base = self.resolve_rev(repo_path, if b.is_empty() { "HEAD~1" } else { b }).await?;
            let base_sha = self
                .run_git_local(repo_path, &["merge-base", &raw_base, &head_sha])
                .await
                .unwrap_or(raw_base);
            return Ok((base_sha, head_sha));
        }
        if let Some((b, h)) = trimmed.split_once("..") {
            let head_sha = self.resolve_rev(repo_path, if h.is_empty() { "HEAD" } else { h }).await?;
            let base_sha = self.resolve_rev(repo_path, if b.is_empty() { "HEAD~1" } else { b }).await?;
            return Ok((base_sha, head_sha));
        }
        // Single commit SHA or ref -> diff against its parent
        let head_sha = self.resolve_rev(repo_path, trimmed).await?;
        let base_sha = self.resolve_rev(repo_path, &format!("{head_sha}~1")).await?;
        Ok((base_sha, head_sha))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_github_url_formats() {
        assert_eq!(
            parse_target("https://github.com/org/lana-bank/pull/12526/files").unwrap(),
            ParsedTarget::PullRequest {
                owner: "org".into(),
                repo: "lana-bank".into(),
                number: 12526
            }
        );
        assert_eq!(
            parse_target("org/lana-bank#12526").unwrap(),
            ParsedTarget::PullRequest {
                owner: "org".into(),
                repo: "lana-bank".into(),
                number: 12526
            }
        );
        assert_eq!(
            parse_target("https://github.com/org/lana-bank/commit/df739613cd").unwrap(),
            ParsedTarget::Commit {
                owner: "org".into(),
                repo: "lana-bank".into(),
                sha: "df739613cd".into()
            }
        );
        assert_eq!(
            parse_target("https://github.com/org/lana-bank/compare/main...feat/risk").unwrap(),
            ParsedTarget::Compare {
                owner: "org".into(),
                repo: "lana-bank".into(),
                base: "main".into(),
                head: "feat/risk".into(),
                three_dot: true
            }
        );
        assert_eq!(
            parse_target("https://github.com/org/lana-bank/tree/main").unwrap(),
            ParsedTarget::Repo {
                owner: "org".into(),
                repo: "lana-bank".into(),
                git_ref: Some("main".into())
            }
        );
        assert_eq!(
            parse_target("org/lana-bank@df739613cd").unwrap(),
            ParsedTarget::Commit {
                owner: "org".into(),
                repo: "lana-bank".into(),
                sha: "df739613cd".into()
            }
        );
    }

    #[test]
    fn normalizes_raw_escaped_and_base64_pem_keys() {
        let raw = "-----BEGIN RSA PRIVATE KEY-----\nLINE1\nLINE2\n-----END RSA PRIVATE KEY-----";
        assert_eq!(normalize_pem_key(&format!("{raw}\n")).unwrap(), raw.as_bytes());

        let escaped =
            "-----BEGIN RSA PRIVATE KEY-----\\nLINE1\\nLINE2\\n-----END RSA PRIVATE KEY-----";
        assert_eq!(normalize_pem_key(escaped).unwrap(), raw.as_bytes());

        let b64 = base64::engine::general_purpose::STANDARD.encode(raw.as_bytes());
        assert_eq!(normalize_pem_key(&b64).unwrap(), raw.as_bytes());
    }
}
