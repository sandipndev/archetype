use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use archetype_ir::Layer;
use rayon::prelude::*;
use serde::Deserialize;
use walkdir::WalkDir;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RepoConfig {
    #[serde(default)]
    pub layers: LayerConfig,
    #[serde(default)]
    pub exclude_prefixes: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct LayerConfig {
    #[serde(default)]
    pub ingress: Vec<String>,
    #[serde(default)]
    pub app: Vec<String>,
    #[serde(default)]
    pub domain: Vec<String>,
    #[serde(default)]
    pub lib: Vec<String>,
    #[serde(default)]
    pub adapter: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CrateInfo {
    pub name: String,
    pub rel_dir: String,
    pub layer: Layer,
    pub deps: BTreeSet<String>,
    pub dep_versions: BTreeMap<String, String>,
}

#[derive(Debug)]
pub struct LoadedFile {
    pub rel_path: String,
    pub crate_name: String,
    pub crate_dir: String,
    pub layer: Layer,
    pub source: String,
}

#[derive(Debug)]
pub struct LoadedRepo {
    pub repo_name: String,
    pub git_ref: String,
    pub crates: BTreeMap<String, CrateInfo>,
    pub files: Vec<LoadedFile>,
    pub lock_versions: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub enum SourceTree {
    Worktree,
    GitRef(String),
}

impl LoadedRepo {
    pub fn load(repo_root: &Path, source_tree: &SourceTree) -> Result<Self> {
        let repo_name = repo_root
            .canonicalize()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "repo".to_string());

        let (git_ref, raw_files) = match source_tree {
            SourceTree::Worktree => ("WORKTREE".to_string(), read_worktree(repo_root)?),
            SourceTree::GitRef(r) => {
                let resolved = resolve_git_ref(repo_root, r)?;
                let label = if r == &resolved || r.starts_with(&resolved) || resolved.starts_with(r)
                {
                    resolved
                } else {
                    format!("{r} ({resolved})")
                };
                (label, read_git_ref(repo_root, r)?)
            }
        };

        let config = raw_files
            .get("archetype.toml")
            .and_then(|s| toml::from_str::<RepoConfig>(s).ok())
            .unwrap_or_default();

        let lock_versions = raw_files
            .get("Cargo.lock")
            .map(|s| parse_cargo_lock(s))
            .unwrap_or_default();

        let mut crates_by_dir: BTreeMap<String, CrateInfo> = BTreeMap::new();
        for (path, content) in &raw_files {
            if path.ends_with("/Cargo.toml") || path == "Cargo.toml" {
                let dir = path
                    .strip_suffix("/Cargo.toml")
                    .or_else(|| path.strip_suffix("Cargo.toml"))
                    .unwrap_or("")
                    .to_string();
                if is_excluded_dir(&dir, &config.exclude_prefixes) {
                    continue;
                }
                if let Some(info) = parse_crate_manifest(&dir, content, &config, &lock_versions) {
                    crates_by_dir.insert(dir, info);
                }
            }
        }

        let dir_keys: Vec<String> = crates_by_dir.keys().cloned().collect();

        let mut files: Vec<LoadedFile> = raw_files
            .into_iter()
            .filter(|(path, _)| {
                path.ends_with(".rs") && !is_excluded_rs(path, &config.exclude_prefixes)
            })
            .filter_map(|(path, source)| {
                let cdir = find_owning_crate_dir(&path, &dir_keys)?;
                let cinfo = crates_by_dir.get(&cdir)?;
                Some(LoadedFile {
                    rel_path: path,
                    crate_name: cinfo.name.clone(),
                    crate_dir: cinfo.rel_dir.clone(),
                    layer: cinfo.layer,
                    source,
                })
            })
            .collect();
        files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));

        let mut crates = BTreeMap::new();
        for (_, info) in crates_by_dir {
            crates.insert(info.name.clone(), info);
        }

        Ok(Self {
            repo_name,
            git_ref,
            crates,
            files,
            lock_versions,
        })
    }

    pub fn active_hooks(&self) -> BTreeSet<String> {
        let mut deps = BTreeSet::new();
        for c in self.crates.values() {
            deps.insert(c.name.clone());
            for d in &c.deps {
                deps.insert(d.clone());
            }
        }
        let mut hooks = BTreeSet::new();
        hooks.insert("visibility".to_string());
        hooks.insert("creusot".to_string());
        if deps.contains("es-entity") {
            hooks.insert("es-entity".to_string());
        }
        if deps.contains("cala-ledger")
            || deps.contains("core-holding")
            || deps.contains("cala-units")
        {
            hooks.insert("cala".to_string());
        }
        if deps.contains("obix") {
            hooks.insert("obix".to_string());
        }
        if deps.contains("job") {
            hooks.insert("job".to_string());
        }
        if deps.contains("effects") {
            hooks.insert("effects".to_string());
        }
        if deps.contains("errlanes") {
            hooks.insert("errlanes".to_string());
        }
        if deps.contains("use-case")
            || deps.contains("io-permit")
            || deps.contains("permission-sets-macro")
        {
            hooks.insert("use-case".to_string());
        }
        if deps.contains("async-graphql") || deps.contains("graphql-guards") {
            hooks.insert("graphql".to_string());
        }
        if deps.contains("core-decision-policy") {
            hooks.insert("decision-policy".to_string());
        }
        if deps.contains("text-policy")
            || deps.contains("money-policy")
            || deps.contains("domain-config")
        {
            hooks.insert("value-invariants".to_string());
        }
        if deps.contains("core-eod") || deps.contains("lana-app") {
            hooks.insert("plans".to_string());
        }
        hooks
    }
}

fn is_excluded_dir(dir: &str, extra: &[String]) -> bool {
    if dir.starts_with("dev/")
        || dir == "dev"
        || dir.starts_with("controller")
        || dir.starts_with("target")
        || dir.contains("/fixtures/")
        || dir.starts_with("fixtures")
    {
        return true;
    }
    extra.iter().any(|p| dir.starts_with(p.as_str()))
}

fn is_excluded_rs(path: &str, extra: &[String]) -> bool {
    if !path.contains("/src/") && !path.starts_with("src/") {
        return true;
    }
    if path.contains("/tests/")
        || path.ends_with("_test.rs")
        || path.ends_with("/test_utils.rs")
        || path.ends_with("/test_support.rs")
        || path.starts_with("dev/")
        || path.starts_with("controller/")
        || path.starts_with("lana/cli/src/paysim/")
        || path.starts_with("lib/test-db/")
    {
        return true;
    }
    extra.iter().any(|p| path.starts_with(p.as_str()))
}

fn find_owning_crate_dir(file_path: &str, crate_dirs: &[String]) -> Option<String> {
    let mut best: Option<&String> = None;
    for dir in crate_dirs {
        let matches = if dir.is_empty() {
            true
        } else {
            file_path.starts_with(&format!("{dir}/"))
        };
        if matches && best.is_none_or(|b| dir.len() > b.len()) {
            best = Some(dir);
        }
    }
    best.cloned()
}

fn parse_crate_manifest(
    dir: &str,
    content: &str,
    config: &RepoConfig,
    lock_versions: &BTreeMap<String, String>,
) -> Option<CrateInfo> {
    let value: toml::Value = toml::from_str(content).ok()?;
    let pkg = value.get("package")?.as_table()?;
    let name = pkg.get("name")?.as_str()?.to_string();

    let mut deps = BTreeSet::new();
    let mut dep_versions = BTreeMap::new();
    if let Some(tbl) = value.get("dependencies").and_then(|v| v.as_table()) {
        for (dep_key, dep_val) in tbl {
            let real_name = dep_val
                .get("package")
                .and_then(|v| v.as_str())
                .unwrap_or(dep_key.as_str())
                .to_string();
            deps.insert(real_name.clone());
            if let Some(ver) = lock_versions.get(&real_name) {
                dep_versions.insert(real_name, ver.clone());
            } else if let Some(ver) = dep_val.as_str() {
                dep_versions.insert(real_name, ver.to_string());
            } else if let Some(ver) = dep_val.get("version").and_then(|v| v.as_str()) {
                dep_versions.insert(real_name, ver.to_string());
            }
        }
    }

    let layer = classify_layer(dir, &name, config);

    Some(CrateInfo {
        name,
        rel_dir: dir.to_string(),
        layer,
        deps,
        dep_versions,
    })
}

fn classify_layer(dir: &str, name: &str, config: &RepoConfig) -> Layer {
    if config.layers.ingress.iter().any(|p| dir.starts_with(p)) {
        return Layer::Ingress;
    }
    if config.layers.app.iter().any(|p| dir.starts_with(p)) {
        return Layer::App;
    }
    if config.layers.domain.iter().any(|p| dir.starts_with(p)) {
        return Layer::Domain;
    }
    if config.layers.adapter.iter().any(|p| dir.starts_with(p)) {
        return Layer::Adapter;
    }
    if config.layers.lib.iter().any(|p| dir.starts_with(p)) {
        return Layer::Lib;
    }

    if dir.ends_with("-server")
        || dir.ends_with("-cli")
        || dir.ends_with("-mcp")
        || name.ends_with("-server")
        || name.ends_with("-mcp")
    {
        return Layer::Ingress;
    }
    if dir == "lana/app" || dir.starts_with("lana/") {
        return Layer::App;
    }
    if dir.starts_with("core/") {
        return Layer::Domain;
    }
    if dir.starts_with("lib/") {
        if dir.ends_with("-client")
            || matches!(
                name,
                "bitgo"
                    | "circle"
                    | "komainu"
                    | "gotenberg"
                    | "cloud-storage"
                    | "cloud-sql-proxy"
                    | "hsm"
                    | "dbt"
                    | "dw-job"
                    | "xmllint"
                    | "ssrf-guard"
            )
        {
            return Layer::Adapter;
        }
        return Layer::Lib;
    }
    Layer::Domain
}

fn parse_cargo_lock(content: &str) -> BTreeMap<String, String> {
    let mut versions = BTreeMap::new();
    let Ok(val) = toml::from_str::<toml::Value>(content) else {
        return versions;
    };
    let Some(pkgs) = val.get("package").and_then(|v| v.as_array()) else {
        return versions;
    };
    for pkg in pkgs {
        if let (Some(name), Some(ver)) = (
            pkg.get("name").and_then(|v| v.as_str()),
            pkg.get("version").and_then(|v| v.as_str()),
        ) {
            versions
                .entry(name.to_string())
                .or_insert_with(|| ver.to_string());
        }
    }
    versions
}

fn read_worktree(repo_root: &Path) -> Result<BTreeMap<String, String>> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in WalkDir::new(repo_root)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !matches!(
                name.as_ref(),
                "target"
                    | "node_modules"
                    | ".git"
                    | ".nix-deps"
                    | "apps"
                    | "docs-site"
                    | "dw"
                    | "tf"
                    | "bats"
            )
        })
        .filter_map(|e| e.ok())
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if name.ends_with(".rs")
            || name == "Cargo.toml"
            || name == "Cargo.lock"
            || name == "archetype.toml"
        {
            paths.push(entry.into_path());
        }
    }

    let items: Vec<(String, String)> = paths
        .into_par_iter()
        .filter_map(|abs| {
            let rel = abs.strip_prefix(repo_root).ok()?;
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            let content = std::fs::read_to_string(&abs).ok()?;
            Some((rel_str, content))
        })
        .collect();

    Ok(items.into_iter().collect())
}

fn resolve_git_ref(repo_root: &Path, git_ref: &str) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["rev-parse", "--short", git_ref])
        .output()
        .context("failed to run git rev-parse")?;
    if !output.status.success() {
        bail!(
            "git rev-parse failed for `{git_ref}`: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn read_git_ref(repo_root: &Path, git_ref: &str) -> Result<BTreeMap<String, String>> {
    let ls = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["ls-tree", "-r", "-z", git_ref])
        .output()
        .context("failed to run git ls-tree")?;
    if !ls.status.success() {
        bail!(
            "git ls-tree failed for `{git_ref}`: {}",
            String::from_utf8_lossy(&ls.stderr).trim()
        );
    }

    let mut wanted: Vec<(String, String)> = Vec::new();
    for rec in ls.stdout.split(|&b| b == 0) {
        if rec.is_empty() {
            continue;
        }
        let Some(tab_pos) = rec.iter().position(|&b| b == b'\t') else {
            continue;
        };
        let meta = std::str::from_utf8(&rec[..tab_pos]).unwrap_or("");
        let path = std::str::from_utf8(&rec[tab_pos + 1..]).unwrap_or("");
        let mut parts = meta.split_whitespace();
        let _mode = parts.next();
        let kind = parts.next();
        let oid = parts.next();
        if kind != Some("blob") {
            continue;
        }
        let Some(oid) = oid else {
            continue;
        };
        let keep = path.ends_with(".rs")
            || path == "Cargo.toml"
            || path.ends_with("/Cargo.toml")
            || path == "Cargo.lock"
            || path == "archetype.toml";
        if keep
            && !path.starts_with("apps/")
            && !path.starts_with("docs-site/")
            && !path.starts_with("dw/")
            && !path.starts_with("tf/")
        {
            wanted.push((oid.to_string(), path.to_string()));
        }
    }

    if wanted.is_empty() {
        return Ok(BTreeMap::new());
    }

    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("failed to spawn git cat-file --batch")?;

    let mut stdin = child.stdin.take().context("missing cat-file stdin")?;
    let oids_for_writer: Vec<String> = wanted.iter().map(|(o, _)| o.clone()).collect();
    let writer = std::thread::spawn(move || -> Result<()> {
        for oid in oids_for_writer {
            writeln!(stdin, "{oid}")?;
        }
        drop(stdin);
        Ok(())
    });

    let stdout = child.stdout.take().context("missing cat-file stdout")?;
    let mut reader = BufReader::new(stdout);
    let mut files = BTreeMap::new();
    let mut header = String::new();

    for (_, path) in wanted {
        header.clear();
        let n = reader.read_line(&mut header)?;
        if n == 0 {
            break;
        }
        let mut parts = header.split_whitespace();
        let _oid = parts.next();
        let kind = parts.next();
        let size_str = parts.next();
        if kind != Some("blob") {
            continue;
        }
        let size: usize = size_str.and_then(|s| s.parse().ok()).unwrap_or(0);
        let mut buf = vec![0u8; size];
        reader.read_exact(&mut buf)?;
        let mut trailing_nl = [0u8; 1];
        let _ = reader.read_exact(&mut trailing_nl);
        if let Ok(text) = String::from_utf8(buf) {
            files.insert(path, text);
        }
    }

    let _ = writer.join();
    let status = child.wait()?;
    if !status.success() {
        bail!("git cat-file --batch exited with {status}");
    }

    Ok(files)
}
