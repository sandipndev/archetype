use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use archetype_loader::{LoadedRepo, SourceTree};
use archetype_render::HtmlContext;
use clap::{Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(
    name = "archetype",
    about = "Deterministic domain-invariant atlas and semantic diff tool for event-sourced Rust repositories"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Repository root path (default: current directory)
    #[arg(default_value = ".")]
    path: PathBuf,

    /// Optional git ref to inspect instead of the working tree (e.g. main, HEAD, commit SHA)
    #[arg(long = "ref")]
    git_ref: Option<String>,

    /// Output file path (defaults to stdout; `.html` outputs the self-contained interactive UI)
    #[arg(short, long)]
    out: Option<PathBuf>,

    /// Emit the normalized `.domain/` Atlas directory tree to this path
    #[arg(long = "domain")]
    domain_dir: Option<PathBuf>,

    /// Emit the self-contained interactive HTML UI (also inferred automatically when `-o` ends with `.html`)
    #[arg(long)]
    html: bool,

    /// Override GitHub repository URL for HTML source links (defaults to `origin` remote)
    #[arg(long)]
    github_url: Option<String>,

    /// Generate a companion .sourcemap file (or specify an explicit sourcemap path)
    #[arg(long)]
    sourcemap: Option<Option<PathBuf>>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Diff two git refs (or <base> against the working tree)
    Diff {
        /// Git ref range: `<base>..<head>` or `<base>` (compares `<base>` to current working tree)
        range: String,

        /// Repository root path (default: current directory)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Output file path (defaults to stdout; `.html` outputs the self-contained interactive UI)
        #[arg(short, long)]
        out: Option<PathBuf>,

        /// Emit the self-contained LLM-ready `review.spec` (Summary + Unified Spec Diffs + Touched Stacks + Omission Radar)
        #[arg(long)]
        review: bool,

        /// Emit the structured machine-readable `PrReviewBundle` JSON (Layer 4/5 for CI & tool-calling agents)
        #[arg(long = "review-json")]
        review_json: bool,

        /// Write `review.spec`, `review.json`, and `sourcemap.json` into this directory
        #[arg(long = "review-dir")]
        review_dir: Option<PathBuf>,

        /// Emit the self-contained interactive HTML UI (also inferred automatically when `-o` ends with `.html`)
        #[arg(long)]
        html: bool,

        /// Override GitHub repository URL for HTML source links (defaults to `origin` remote)
        #[arg(long)]
        github_url: Option<String>,

        /// Generate a companion .sourcemap file (or specify an explicit sourcemap path)
        #[arg(long)]
        sourcemap: Option<Option<PathBuf>>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Some(Commands::Diff {
            range,
            path,
            out,
            review,
            review_json,
            review_dir,
            html,
            github_url,
            sourcemap,
        }) => run_diff(
            &path,
            &range,
            out.as_deref(),
            review,
            review_json,
            review_dir.as_deref(),
            html,
            github_url.as_deref(),
            sourcemap,
        ),
        None => run_atlas(
            &cli.path,
            cli.git_ref.as_deref(),
            cli.out.as_deref(),
            cli.domain_dir.as_deref(),
            cli.html,
            cli.github_url.as_deref(),
            cli.sourcemap,
        ),
    }
}

fn build_atlas(
    repo_root: &Path,
    tree: &SourceTree,
) -> Result<(LoadedRepo, archetype_ir::DomainAtlas, archetype_ir::SourceMap)> {
    let loaded = LoadedRepo::load(repo_root, tree)?;
    let facts = archetype_hooks::run_all_hooks(&loaded);
    let (atlas, sm) = archetype_linker::link(&loaded, facts);
    Ok((loaded, atlas, sm))
}

fn loaded_files_map(loaded: &LoadedRepo) -> std::collections::BTreeMap<String, String> {
    loaded
        .files
        .iter()
        .map(|f| (f.rel_path.clone(), f.source.clone()))
        .collect()
}

fn wants_html(html_flag: bool, out_path: Option<&Path>) -> bool {
    if html_flag {
        return true;
    }
    out_path
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
        .unwrap_or(false)
}

fn detect_html_context(
    repo_root: &Path,
    base_tree: Option<&SourceTree>,
    head_tree: &SourceTree,
    github_url_override: Option<&str>,
    base_loaded: Option<&LoadedRepo>,
    head_loaded: &LoadedRepo,
) -> HtmlContext {
    // Only embed machine-local `repo_root` when inspecting the live working tree;
    // `--ref <git-ref>` exports omit `repo_root` so HTML is byte-for-byte deterministic across machines.
    let repo_root_opt = match head_tree {
        SourceTree::Worktree => Some(
            std::fs::canonicalize(repo_root)
                .unwrap_or_else(|_| repo_root.to_path_buf())
                .to_string_lossy()
                .to_string(),
        ),
        SourceTree::GitRef(_) => None,
    };

    let github_url = github_url_override
        .and_then(normalize_github_url)
        .or_else(|| {
            git_stdout(repo_root, &["remote", "get-url", "origin"])
                .and_then(|raw| normalize_github_url(&raw))
        });

    let base_sha = base_tree.and_then(|bt| {
        let r = match bt {
            SourceTree::GitRef(s) => s.as_str(),
            SourceTree::Worktree => "HEAD",
        };
        git_stdout(repo_root, &["rev-parse", r])
    });

    let ref_to_resolve = match head_tree {
        SourceTree::GitRef(r) => r.as_str(),
        SourceTree::Worktree => "HEAD",
    };
    let head_sha = git_stdout(repo_root, &["rev-parse", ref_to_resolve]);

    HtmlContext {
        repo_root: repo_root_opt,
        github_url,
        base_sha,
        head_sha,
        head_files: loaded_files_map(head_loaded),
        base_files: base_loaded.map(loaded_files_map).unwrap_or_default(),
    }
}

fn git_stdout(repo_root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn normalize_github_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/').trim_end_matches(".git");
    if let Some(rest) = trimmed.strip_prefix("git@github.com:") {
        return Some(format!("https://github.com/{rest}"));
    }
    if let Some(rest) = trimmed.strip_prefix("ssh://git@github.com/") {
        return Some(format!("https://github.com/{rest}"));
    }
    if trimmed.starts_with("https://github.com/") || trimmed.starts_with("http://github.com/") {
        return Some(trimmed.replace("http://", "https://"));
    }
    None
}

fn run_atlas(
    repo_root: &Path,
    git_ref: Option<&str>,
    out_path: Option<&Path>,
    domain_dir: Option<&Path>,
    html_flag: bool,
    github_url_override: Option<&str>,
    sourcemap_opt: Option<Option<PathBuf>>,
) -> Result<()> {
    let tree = match git_ref {
        Some(r) => SourceTree::GitRef(r.to_string()),
        None => SourceTree::Worktree,
    };
    let (loaded, atlas, mut sm) = build_atlas(repo_root, &tree)?;

    if let Some(dir) = domain_dir {
        let stats = archetype_render::write_domain_dir(&atlas, &sm, dir)
            .with_context(|| format!("failed to write .domain atlas to {}", dir.display()))?;
        eprintln!(
            "wrote .domain atlas to {}: {} files ({} entities, {} values, {} db, {} accounting, {} events, {} jobs, {} effects, {} services, {} graphql; {} KB)",
            dir.display(),
            stats.total_files,
            stats.entity_files,
            stats.value_files,
            stats.db_files,
            stats.accounting_files,
            stats.event_files,
            stats.job_files,
            stats.effect_files,
            stats.service_files,
            stats.graphql_files,
            stats.total_bytes / 1024
        );
        return Ok(());
    }

    let rendered = if wants_html(html_flag, out_path) {
        let ctx = detect_html_context(repo_root, None, &tree, github_url_override, None, &loaded);
        archetype_render::render_atlas_html(&atlas, &sm, &ctx)
            .context("failed to serialize HTML atlas payload")?
    } else {
        archetype_render::render_atlas(&atlas, &mut sm)
    };

    write_output(&rendered, out_path)?;

    if let Some(explicit_sm) = sourcemap_opt {
        let sm_path = resolve_sourcemap_path(explicit_sm, out_path, "atlas.archetype.sourcemap");
        let sm_json = serde_json::to_string_pretty(&sm)?;
        std::fs::write(&sm_path, sm_json)
            .with_context(|| format!("failed to write sourcemap to {}", sm_path.display()))?;
        eprintln!("wrote sourcemap: {}", sm_path.display());
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_diff(
    repo_root: &Path,
    range: &str,
    out_path: Option<&Path>,
    review_flag: bool,
    review_json_flag: bool,
    review_dir: Option<&Path>,
    html_flag: bool,
    github_url_override: Option<&str>,
    sourcemap_opt: Option<Option<PathBuf>>,
) -> Result<()> {
    let (base_tree, head_tree) = parse_range(range);
    let ((base_loaded, base_facts), (head_loaded, head_facts)) = std::thread::scope(|s| {
        let base_h = s.spawn(|| -> Result<_> {
            let loaded = LoadedRepo::load(repo_root, &base_tree)?;
            let facts = archetype_hooks::run_all_hooks(&loaded);
            Ok((loaded, facts))
        });
        let head_h = s.spawn(|| -> Result<_> {
            let loaded = LoadedRepo::load(repo_root, &head_tree)?;
            let facts = archetype_hooks::run_all_hooks(&loaded);
            Ok((loaded, facts))
        });
        let b = base_h.join().expect("base load thread panicked")?;
        let h = head_h.join().expect("head load thread panicked")?;
        Ok::<_, anyhow::Error>((b, h))
    })?;

    let ((base_atlas, base_sm), (head_atlas, head_sm)) =
        archetype_linker::link_diff_pair(&base_loaded, base_facts, &head_loaded, head_facts);

    if review_flag || review_json_flag || review_dir.is_some() {
        let changed_repo_files =
            collect_changed_repo_files(repo_root, &base_tree, &head_tree, &base_loaded, &head_loaded);
        let ctx = archetype_render::ReviewContext { changed_repo_files };

        if let Some(dir) = review_dir {
            let (changed_specs, spec_bytes) = archetype_render::write_review_dir(
                &base_atlas,
                &base_sm,
                &head_atlas,
                &head_sm,
                &ctx,
                dir,
            )
            .with_context(|| format!("failed to write review dir to {}", dir.display()))?;
            eprintln!(
                "wrote review.spec + review.json + sourcemap.json to {}: {} changed spec files ({} KB)",
                dir.display(),
                changed_specs,
                (spec_bytes + 1023) / 1024
            );
            return Ok(());
        }

        let bundle = archetype_render::build_review_bundle(
            &base_atlas,
            &base_sm,
            &head_atlas,
            &head_sm,
            &ctx,
        );
        if review_json_flag {
            let json = serde_json::to_string_pretty(&bundle)?;
            write_output(&json, out_path)?;
        } else {
            let rendered = archetype_render::format_review_spec(&bundle);
            write_output(&rendered, out_path)?;
            if let Some(explicit_sm) = sourcemap_opt {
                let sm_path =
                    resolve_sourcemap_path(explicit_sm, out_path, "review.spec.sourcemap.json");
                let sm_json = serde_json::to_string_pretty(&bundle.sourcemap)?;
                std::fs::write(&sm_path, sm_json).with_context(|| {
                    format!("failed to write sourcemap to {}", sm_path.display())
                })?;
                eprintln!("wrote sourcemap: {}", sm_path.display());
            }
        }
        return Ok(());
    }

    let (diff, mut diff_sm) = archetype_differ::diff(&base_atlas, &base_sm, &head_atlas, &head_sm);

    let rendered = if wants_html(html_flag, out_path) {
        let ctx = detect_html_context(
            repo_root,
            Some(&base_tree),
            &head_tree,
            github_url_override,
            Some(&base_loaded),
            &head_loaded,
        );
        archetype_render::render_diff_html(
            &base_atlas,
            &head_atlas,
            &diff,
            &base_sm,
            &head_sm,
            &diff_sm,
            &ctx,
        )
        .context("failed to serialize HTML diff payload")?
    } else {
        archetype_render::render_diff(&diff, &mut diff_sm)
    };

    write_output(&rendered, out_path)?;

    if let Some(explicit_sm) = sourcemap_opt {
        let sm_path = resolve_sourcemap_path(explicit_sm, out_path, "diff.archetype.sourcemap");
        let sm_json = serde_json::to_string_pretty(&diff_sm)?;
        std::fs::write(&sm_path, sm_json)
            .with_context(|| format!("failed to write sourcemap to {}", sm_path.display()))?;
        eprintln!("wrote sourcemap: {}", sm_path.display());
    }
    Ok(())
}

fn collect_changed_repo_files(
    repo_root: &Path,
    base_tree: &SourceTree,
    head_tree: &SourceTree,
    base_loaded: &LoadedRepo,
    head_loaded: &LoadedRepo,
) -> Vec<String> {
    let mut changed: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    // Ask git for the complete list of changed paths (covers tests, UI, docs, GraphQL, SQL, etc.)
    let git_out = match (base_tree, head_tree) {
        (SourceTree::GitRef(b), SourceTree::GitRef(h)) => {
            git_stdout(repo_root, &["diff", "--name-only", b.as_str(), h.as_str()])
        }
        (SourceTree::GitRef(b), SourceTree::Worktree) => {
            git_stdout(repo_root, &["diff", "--name-only", b.as_str()])
        }
        _ => None,
    };
    if let Some(out) = git_out {
        for line in out.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                changed.insert(trimmed.to_string());
            }
        }
    }

    // Also include untracked / loaded file diffs when comparing against the live worktree (or if git failed)
    let base_map = loaded_files_map(base_loaded);
    let head_map = loaded_files_map(head_loaded);
    for (p, hc) in &head_map {
        if base_map.get(p) != Some(hc) {
            changed.insert(p.clone());
        }
    }
    for p in base_map.keys() {
        if !head_map.contains_key(p) {
            changed.insert(p.clone());
        }
    }

    changed.into_iter().collect()
}

fn parse_range(range: &str) -> (SourceTree, SourceTree) {
    if let Some((base, head)) = range.split_once("..") {
        let base_ref = if base.is_empty() { "HEAD" } else { base };
        let head_tree = if head.is_empty() {
            SourceTree::Worktree
        } else {
            SourceTree::GitRef(head.to_string())
        };
        (SourceTree::GitRef(base_ref.to_string()), head_tree)
    } else {
        (SourceTree::GitRef(range.to_string()), SourceTree::Worktree)
    }
}

fn write_output(content: &str, out_path: Option<&Path>) -> Result<()> {
    match out_path {
        Some(p) => {
            if let Some(parent) = p.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(p, content)
                .with_context(|| format!("failed to write output to {}", p.display()))?;
            eprintln!("wrote output: {}", p.display());
        }
        None => {
            print!("{content}");
        }
    }
    Ok(())
}

fn resolve_sourcemap_path(
    explicit: Option<PathBuf>,
    out_path: Option<&Path>,
    fallback: &str,
) -> PathBuf {
    if let Some(p) = explicit {
        return p;
    }
    if let Some(out) = out_path {
        let mut s = out.as_os_str().to_os_string();
        s.push(".sourcemap");
        return PathBuf::from(s);
    }
    PathBuf::from(fallback)
}
