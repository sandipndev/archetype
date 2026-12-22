use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use archetype_loader::{LoadedRepo, SourceTree};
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

    /// Output file path (defaults to stdout; if set with --sourcemap, writes <out>.sourcemap)
    #[arg(short, long)]
    out: Option<PathBuf>,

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

        /// Output file path (defaults to stdout)
        #[arg(short, long)]
        out: Option<PathBuf>,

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
            sourcemap,
        }) => run_diff(&path, &range, out.as_deref(), sourcemap),
        None => run_atlas(
            &cli.path,
            cli.git_ref.as_deref(),
            cli.out.as_deref(),
            cli.sourcemap,
        ),
    }
}

fn build_atlas(
    repo_root: &Path,
    tree: &SourceTree,
) -> Result<(archetype_ir::DomainAtlas, archetype_ir::SourceMap)> {
    let loaded = LoadedRepo::load(repo_root, tree)?;
    let (active_hooks, facts) = archetype_hooks::run_all_hooks(&loaded);
    Ok(archetype_linker::link(&loaded, active_hooks, facts))
}

fn run_atlas(
    repo_root: &Path,
    git_ref: Option<&str>,
    out_path: Option<&Path>,
    sourcemap_opt: Option<Option<PathBuf>>,
) -> Result<()> {
    let tree = match git_ref {
        Some(r) => SourceTree::GitRef(r.to_string()),
        None => SourceTree::Worktree,
    };
    let (atlas, mut sm) = build_atlas(repo_root, &tree)?;
    let rendered = archetype_render::render_atlas(&atlas, &mut sm);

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

fn run_diff(
    repo_root: &Path,
    range: &str,
    out_path: Option<&Path>,
    sourcemap_opt: Option<Option<PathBuf>>,
) -> Result<()> {
    let (base_tree, head_tree) = parse_range(range);
    let (base_atlas, base_sm) = build_atlas(repo_root, &base_tree)?;
    let (head_atlas, head_sm) = build_atlas(repo_root, &head_tree)?;

    let (diff, mut diff_sm) = archetype_differ::diff(&base_atlas, &base_sm, &head_atlas, &head_sm);
    let rendered = archetype_render::render_diff(&diff, &mut diff_sm);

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
