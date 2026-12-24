# archetype

Deterministic entity **Atlas** and **semantic Diff** tool for event-sourced Rust repositories built on `es-entity`.

`archetype` parses Rust source directly (zero compilation of the target repo) and emits **one canonical, span-free entity representation** plus an optional companion **`.sourcemap`** tying every entity and method back to its exact Rust `file:start..end`.

## Usage

### 1. Atlas mode (default)

Generate a complete entity snapshot of a repository:

```sh
# Parse current working tree to stdout
archetype /path/to/repo

# Write atlas + companion .sourcemap
archetype /path/to/repo -o atlas.archetype --sourcemap

# Generate self-contained interactive HTML UI (zero server, works via file://)
archetype /path/to/repo -o atlas.html

# Parse a specific git ref without touching the working tree
archetype /path/to/repo --ref main -o main.archetype --sourcemap
```

### 2. Diff mode

Compare two git refs (or `<base>` against the current working tree) to emit a focused, LLM-ready entity diff with inline `@ file:start-end` source spans:

```sh
# Diff main against current working tree
archetype diff main /path/to/repo

# Diff any git ref range + companion diff sourcemap
archetype diff main..HEAD /path/to/repo -o pr.diff.archetype --sourcemap

# Generate self-contained interactive PR Review HTML UI
archetype diff main..HEAD /path/to/repo -o pr-diff.html
```

Passing `-o <file>.html` (or `--html`) emits a single self-contained HTML file with the SolidJS + Tailwind v4 Spec Diff viewer embedded directly inside the `archetype` binary (no backend, no network required).

## What It Captures (Entities Only)

For every `#[derive(EsEntity)]` entity, `archetype` captures ten things:

1. **Fields**: type, visibility, optionality (`Option<T>`), defaults, and nested child aggregates (`Nested<T>` / `SoftDelete`).
2. **Events**: `#[derive(EsEvent)]` variants and their payload fields (struct, tuple, and unit variants).
3. **Creation**: `New<Entity>` required/optional inputs, creation validation guards, and initial events with their field values.
4. **Commands**: refusals (including transitive checks inside helper functions), idempotency rules (`idempotency_guard!` with full `already_applied` patterns, `resets_on`, and early no-op returns), and recorded events (including unit/fieldless events).
5. **Values written into each event**: field-level expressions written when recording each event (resolving local bindings).
6. **Order of events**: inferred lifecycle transitions (`Initialized -> DueRecorded -> OverdueRecorded -> Settled`) derived from creation, hydration state effects, refusal guards, and `resets_on`.
7. **What each event changes**: `TryFromEvents` hydration field/value transitions (`builder` chains, assignments, compound ops, and collection mutations) plus command in-memory mutations.
8. **Queries with a rule**: read-only methods with real logic and their rule expressions (plain field getters, tests, and imports are omitted).
9. **Who uses it**: jobs, routes, services, and functions across the workspace that create or invoke commands on the entity.
10. **What leaves it**: public event projections from publishers and database columns from `#[derive(EsRepo)]`.

## Optional Repo Config (`archetype.toml`)

Target repositories require **zero code changes**. If a repository has custom layer directories, you may optionally place an `archetype.toml` at its root:

```toml
[layers]
ingress = ["servers/"]
app = ["app/"]
domain = ["core/"]
lib = ["lib/"]
adapter = ["adapters/"]

exclude_prefixes = ["examples/"]
```

## Architecture

```text
crates/
├── ir/       # Span-free entity-only DomainAtlas, DomainDiff, SourceMap, DiffSourceMap
├── loader/   # Parallel worktree & git-ref (ls-tree + cat-file --batch) loader
├── hooks/    # Entity AST extraction (es-entity + entity callers & publisher projections)
├── linker/   # Helper refusal propagation, hydration/event linking, event-order inference
├── differ/   # Structural base..head entity semantic diff
├── render/   # Canonical .archetype renderer, sourcemap writer & embedded single-file HTML renderer
└── cli/      # `archetype` (Atlas default) and `archetype diff <base>[..<head>]`
ui/           # SolidJS + Tailwind v4 lossless Spec Diff UI bundled into ui/dist/index.html
```

### Rebuilding the UI

`ui/dist/index.html` is checked in so `cargo build --release` works without Node. If you modify `ui/src/*`:

```sh
cd ui && pnpm install && pnpm build
cargo build --release
```
