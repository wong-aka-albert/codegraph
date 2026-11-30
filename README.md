# codegraph

Deterministic code graph service for AI coding agents: symbols, calls, impact, and a
repository map, exposed over MCP (stdio) and as a host-agnostic Rust library.

> **Status: P0/P1 done; multi-language part of P2 done.** Graph model, queries, MCP
> server, CLI, node-link import, native parsers for **Rust, JavaScript, TypeScript,
> Python, C/C++, Java and Go**, cross-file linking, incremental indexing, parallel parsing
> with
> cancellation, edge-precision auditing, differential tests, and a freshness loop
> (staleness reporting, `--auto-index`, `--watch`) are implemented and tested.
> Still open: multi-root routing, Streamable HTTP, configuration layering.

## Why

`grep` and `read` are excellent for text; they are poor at answering "who calls this",
"what breaks if I change it", or "where is the definition of X". codegraph keeps a
small, deterministic graph of definitions and references so an agent can ask those
questions directly, then verify the answer by reading `file:line`.

Design rules:

- **Deterministic**: tree-sitter/AST facts, no LLM required;
- **Explainable**: every edge is `EXTRACTED` (seen in the AST) or `INFERRED`
  (resolved by name/imports); ambiguous matches are reported, never guessed;
- **Budgeted**: every query has depth/limit/token budgets; the full graph never goes
  into a tool result;
- **Best-effort**: a missing or broken index returns an error, never crashes the
  agent; callers can fall back to `grep`/`read`.

## Quick start

```bash
cargo build --workspace
cargo test --workspace

cd /path/to/repo

# Build a symbol graph. Rust / JavaScript / TypeScript / Python / C-C++ / Java / Go are
# extracted natively; any other language contributes file nodes only (reported in
# `status.coverage`).
# Re-runs are incremental (--full forces a rebuild); parsing is parallel across files
# (--threads 1 for serial).
codegraph index .

# File discovery is configurable and never silent:
#   --exclude 'docs/theme/*.js'   extra gitignore-style patterns (repeatable)
#   --include build               keep a dir the name rules would prune
#   --no-gitignore                ignore .gitignore (still obeys .codegraphignore)
# `status` reports pruned_dirs / kept_dirs / excluded_files / restored_files so
# "not scanned" is distinguishable from "not in the code". build/dist/vendor are
# only pruned on evidence (artifact markers or no git-tracked files inside), and
# files git still tracks are kept even when a hidden-name or .gitignore rule drops them.
codegraph index . --exclude '**/*.min.js' --include build

# Inspect the index
codegraph stats
codegraph status          # link counters + coverage + staleness + skipped dirs
codegraph code-map        # compact repo map (crate/dir → hottest symbols)
codegraph import-cycles   # file-level import cycles
codegraph query build_index
codegraph callers build_index --depth 2
codegraph impact UnresolvedRef --depth 2

# Audit: every edge is re-checked against the source it points at
codegraph verify

# Or load a graph produced by another analyzer (see below):
codegraph import graph.json --out .codegraph/graph.json
```

Default graph location: `<workspace>/.codegraph/graph.json` (plus `manifest.json`).

### Import an external graph

`codegraph import` accepts a generic node-link JSON document:

```json
{
  "root": "/path/to/repo",
  "nodes": [
    {"id": "src/lib.rs::run", "label": "run", "kind": "function",
     "file": "src/lib.rs", "line": 3, "end_line": 5}
  ],
  "links": [
    {"source": "file:src/lib.rs", "target": "src/lib.rs::run",
     "relation": "contains", "confidence": "EXTRACTED", "line": 3}
  ]
}
```

Field aliases such as `source_file`/`source_location` and `_src`/`_tgt` are accepted.

## MCP server

The server speaks JSON-RPC 2.0 over stdio (NDJSON). stdout carries protocol frames
only; diagnostics go to stderr.

```json
{
  "mcpServers": {
    "codegraph": {
      "command": "codegraph",
      "args": ["mcp", "--graph", "/abs/path/to/.codegraph/graph.json", "--watch", "2"]
    }
  }
}
```

`--auto-index` indexes once at startup; `--watch <secs>` re-indexes incrementally
whenever source files change (graph is swapped in place; a failed rebuild keeps the
old graph). Both write only to stderr. Without them, re-run `codegraph index .`
yourself — `status.stale` tells you when the graph is out of date.

Both read the same discovery options as `codegraph index` (`--exclude`, `--include`,
`--no-gitignore`) plus `<root>/.codegraphignore`; index-built and MCP-rebuilt graphs
therefore cover the same files.

Tools:

| Tool | Purpose |
|---|---|
| `find_symbol` | Find definitions by name/id/path; returns file:line + signature |
| `callers` | Reverse `calls` traversal with call-site locations |
| `callees` | Forward `calls` traversal |
| `impact` | Reverse traversal over calls/imports/references/implements/contains; takes one `target` or many `targets` (e.g. the files you just changed) |
| `code_map` | Compact repo map grouped by crate/top-level directory |
| `graph_stats` | Node/edge/confidence counts |
| `import_cycles` | File-level circular import groups |
| `status` | Index state, counts, per-language coverage, staleness, warnings |
| `refresh` | Reload the graph file from disk (does not re-parse) |

When a result is empty, tools add a `note`/`notes` field if the graph is stale or a
language in the repo has no parser — so "not found" never silently means "not analyzed".

See [docs/protocol.md](docs/protocol.md) for schemas and examples.

`codegraph verify` is a maintenance command (not an MCP tool): it re-reads the source
for every `calls`/`references`/`implements` edge and reports **location precision**
(does the target name really appear at `file:line`) and **explained ratio** (can each
`INFERRED` edge be justified by a unique name, a qualified path, or an import).

## Architecture

```
codegraph-cli   →   codegraph-mcp   →   codegraph-core
      ↘                             ↗        ↑
              codegraph-rust  ──────┘        │
              codegraph-langs ───────────────┘
```

- `codegraph-core`: graph model, extractor trait, indexing, linking, queries, storage.
  No MCP/CLI/async/host dependencies, no language grammar.
- `codegraph-rust`: Rust tree-sitter parser implementing the `Extractor` contract.
- `codegraph-langs`: JavaScript, TypeScript, Python, C/C++, Java and Go parsers — one
  generic tree-sitter walker driven by a per-language spec. Both providers are injected
  into the registry at the host (CLI) boundary.
- `codegraph-mcp`: JSON-RPC/MCP server and tool definitions. No analysis logic.
- `codegraph-cli`: `codegraph` binary; argument parsing and terminal formatting only.

## Documentation

- [docs/design.md](docs/design.md) — goals, data model, indexing, resolution, query
  semantics, performance, security, roadmap.
- [docs/protocol.md](docs/protocol.md) — MCP tool contracts.
- [AGENTS.md](AGENTS.md) — repository conventions for contributors and agents.

## License

MIT. See `LICENSE`.