# archetype

Deterministic domain-invariant **Atlas** and **semantic Diff** tool for event-sourced Rust repositories built on the Galoy stack (`es-entity`, `cala` / `core-holding`, `obix`, `job`, `effects`, `errlanes`, `use-case`, `async-graphql`, `creusot`).

`archetype` parses Rust source directly (zero compilation of the target repo, ~200ms on a 90+ crate workspace) and emits **one canonical, span-free domain representation** plus an optional companion **`.sourcemap`** tying every node and output line back to its exact Rust `file:start..end`.

## Usage

### 1. Atlas mode (default)

Generate a complete end-to-end domain snapshot of a repository:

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

Compare two git refs (or `<base>` against the current working tree) to emit a razor-sharp, LLM-ready domain diff — covering `crate_dependencies`, `rerouted_call_paths`, `affected_use_cases` (with pass-through route/trigger folding), `internal_logic_changes`, `invariants` (with untruncated guards, moved-guard detection, and event payload field diffs), `ledger`, `events_and_effects` (including public events & OBIX publisher mappings), `boundaries_and_authz`, `plans`, `escape_hatches`, and `blast_radius`, with inline `@ file:start-end` source spans:

```sh
# Diff main against current working tree
archetype diff main /path/to/repo

# Diff any git ref range + companion diff sourcemap
archetype diff main..HEAD /path/to/repo -o pr.diff.archetype --sourcemap

# Generate self-contained interactive PR Review HTML UI
archetype diff main..HEAD /path/to/repo -o pr-diff.html
```

Passing `-o <file>.html` (or `--html`) emits a single self-contained HTML file (~80–250 KB) with the SolidJS + Tailwind v4 Spec Diff viewer embedded directly inside the `archetype` binary (no backend, no network required):

- **Lossless Before / After Spec Diff** — Side-by-side (`Split`) and `Unified` monospace code diffs of canonical `.archetype` blocks (`deps`, `call_paths`, `configs`, `entities` + companion `events`, `ledger`, `effects`/`triggers`/`publishers`/`public_events`, `rejections`, `use_cases`, `internal`) with collapsible unchanged context lines.
- **Raw `.archetype` Tab + 1-Click Copy for LLM** — Inspect, filter, and copy the exact LLM-optimized text diff with line count and token estimate.
- **Direct Source Navigation** — Every block links straight to its exact `file:start..end` in VS Code (`vscode://file/...`) and GitHub (`blob/<sha>/...`).

## What It Captures (Auto-Detected via `Cargo.toml`)

- **`es-entity`**: `EsEntity` state & nested child aggregates (`SoftDelete`), `EsEvent` streams, `EsRepo` columns/scopes/`post_persist_hook`/`forgettable`, `TryFromEvents` hydration map, `IntoEvents` builders, and the 4 entity method shapes (`cmd`, `factory`, `guard`, `query`) including `idempotency_guard!`, guard-to-rejection rules, emitted events, and mutated fields.
- **`cala` / `core-holding`**: `purposes!` (`Debit`/`Credit`, `entity`, `on_bs`/`off_bs`), `TemplateFamily` double-entry legs, and legacy `NewTxTemplate` definitions.
- **`obix`**: `OutboxEvent` catalogs, `publisher.rs` private-to-public event projections (with pattern guards), and persistent/ephemeral channels.
- **`effects` / `job`**: `Effect` contracts (`NAME`, `Capabilities`, `Args`/`Done`/`Error`, `Run` phase transitions, `JobEffectArgs` queues/dedup), all 10 host registrations (`SynchronousHost`, `JobHost`, `BisectingBatchHost`, `IsolatedBatchHost`, `SweepHost`, `SubscriptionHost`, `EphemeralSubscriptionHost`, `KeyedSubscriptionHost`, `InboxHost`, `ResidentHost`), `OutboxTrigger`/`EphemeralTrigger` matchers, `Sweep` definitions, and cross-module causal wiring.
- **`errlanes`**: `Rejection` leaves & codes, `compose`/`delegate`/`Lift` (`unhandled = fatal`) families, and `Classify` faults.
- **`use-case` / `io-permit` / `graphql`**: RBAC `mint_*` and `ctx.check` guards, repository scopes, `IoPermit` outbound I/O markers, service transactional steps, surface entry points, `permission_set!`, and GraphQL ingress routes.
- **`decision-policy` / `plans` / `value-invariants` / `creusot`**: `ProcessDefinition`/`ProcessConclusion` precedence & case hooks, EOD & PII erasure DAGs, `text_newtype_impls!`, `define_domain_config!`, and Creusot `#[requires]`/`#[ensures]` contracts.
- **`visibility` & `escape_hatches`**: `pub` vs `pub(crate)` visibility changes, `lint:allow(...)` suppressions, `pg_advisory_*` locks, in-memory caches, and direct SQL writes outside repos.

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
├── ir/       # Span-free DomainAtlas, DomainDiff, SourceMap, DiffSourceMap
├── loader/   # Parallel worktree & git-ref (ls-tree + cat-file --batch) loader
├── hooks/    # Pluggable per-library AST hooks (es-entity, cala, obix, effects, errlanes, ...)
├── linker/   # Cross-file const resolution, host/trigger linking, causal event DAG
├── differ/   # Structural base..head semantic diff + 1-hop blast radius
├── render/   # Canonical .archetype renderer, sourcemap writer & embedded single-file HTML renderer
└── cli/      # `archetype` (Atlas default) and `archetype diff <base>[..<head>]`
ui/           # SolidJS + Tailwind v4 lossless Spec Diff UI bundled into ui/dist/index.html via vite-plugin-singlefile
```

### Rebuilding the UI

`ui/dist/index.html` is checked in so `cargo build --release` works without Node. If you modify `ui/src/*`:

```sh
cd ui && pnpm install && pnpm build
cargo build --release
```
