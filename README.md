<p align="center"><img src="docs/assets/banner.png" alt="clawscope: Inspect your OpenClaw agent sessions from the command line" width="880"></p>
<p align="center"><strong>Inspect your OpenClaw agent sessions from the command line</strong></p>
<p align="center">
  <a href="https://github.com/conao3/rust-clawscope/actions/workflows/ci.yml"><img src="https://github.com/conao3/rust-clawscope/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://crates.io/crates/clawscope"><img src="https://img.shields.io/crates/v/clawscope?style=flat" alt="crates.io"></a>
  <a href="https://github.com/conao3/rust-clawscope/stargazers"><img src="https://img.shields.io/github/stars/conao3/rust-clawscope?style=flat" alt="GitHub stars"></a>
</p>
<p align="center"><a href="#features">Features</a> | <a href="#installation">Installation</a> | <a href="#usage">Usage</a> | <a href="#license">License</a></p>
<h1>clawscope</h1>

A CLI tool to inspect [OpenClaw](https://openclaw.dev) agent sessions.

The name combines `claw` (from OpenClaw) and `scope`, for inspecting agent sessions.

### Why clawscope

OpenClaw stores session metadata as a raw JSON object keyed by session name with epoch millisecond `updatedAt` timestamps and arbitrary extra fields. Checking which sessions are active means piping files through `jq` and doing manual clock math.

One command turns that index into a sorted status view or clean PascalCase JSON:

```bash
nix run github:conao3/rust-clawscope -- session list-sessions --output text
```

**Before** (`~/.openclaw/agents/main/sessions/sessions.json`):

```json
{
  "agent:main:main": { "updatedAt": 1771829588000, "extra": { "...": "..." } },
  "agent:main:example:topic:1": { "updatedAt": 1771826108000 },
  "agent:codex-usage:main": { "updatedAt": 1771800908000 }
}
```

**After:**

```
SESSION                     STATUS    LAST ACTIVE
---------------------------------------------------
agent:main:main             active    2 minutes ago
agent:main:example:topic:1  stopped   1 hour ago
agent:codex-usage:main      stopped   8 hours ago
```

## Features

- List all OpenClaw sessions with their status and last active time
- Highlights active sessions (updated less than 5 minutes ago)
- Reads any OpenClaw agent with `--agent`
- Filters by status and limits the results to the most recently updated matches
- Human-readable relative timestamps ("2 minutes ago", "1 hour ago", etc.)
- Resilient parsing that skips individual invalid entries and warns on stderr

## Installation

Install from crates.io with Cargo:

```bash
cargo install clawscope
```

### From source

```bash
git clone https://github.com/conao3/rust-clawscope
cd rust-clawscope
cargo build --release
# Binary available at: ./target/release/clawscope
```

### With Nix

The flake supports `x86_64-linux` and `aarch64-darwin`.

```bash
nix run github:conao3/rust-clawscope -- session list-sessions --output text
```

Or install to your profile:

```bash
nix profile install github:conao3/rust-clawscope
```

## Usage

The CLI takes input in the AWS CLI grammar: `clawscope [global options] <command> <subcommand> [--parameter value ...]`.

### List sessions

```bash
clawscope session list-sessions --output text
```

**Example output:**

```
SESSION                     STATUS    LAST ACTIVE
---------------------------------------------------
agent:main:main             active    2 minutes ago
agent:main:example:topic:1  stopped   1 hour ago
agent:codex-usage:main      stopped   8 hours ago
```

Sessions are sorted newest first, which puts active sessions before stopped ones.
Sessions with identical timestamps are sorted by session key.

To show the five most recently updated active sessions:

```bash
clawscope session list-sessions --status active --limit 5 --output text
```

Without `--output text`, clawscope prints the same list as JSON:

```json
{
  "Sessions": [
    {
      "SessionKey": "agent:main:main",
      "Status": "active",
      "UpdatedAt": "2026-02-23T06:53:08+00:00",
      "LastActive": "2 minutes ago"
    }
  ]
}
```

`--output table` draws the JSON fields as columns:

```
----------------
| ListSessions |
------------------------------------------------------------------------------------
|                                     Sessions                                     |
+----------------------------+---------+---------------------------+---------------+
| SessionKey                 | Status  | UpdatedAt                 | LastActive    |
+----------------------------+---------+---------------------------+---------------+
| agent:main:main            | active  | 2026-02-23T06:53:08+00:00 | 2 minutes ago |
| agent:main:example:topic:1 | stopped | 2026-02-23T05:55:08+00:00 | 1 hour ago    |
| agent:codex-usage:main     | stopped | 2026-02-22T22:55:08+00:00 | 8 hours ago   |
+----------------------------+---------+---------------------------+---------------+
```

Pick fields from the JSON with `jq`, for example the keys of the active sessions:

```bash
clawscope session list-sessions | jq -r '.Sessions[] | select(.Status == "active") | .SessionKey'
```

```
agent:main:main
```

**Status values:**
- `active`: session was updated less than 5 minutes ago; a timestamp up to 5 minutes in the future is treated as just now
- `stopped`: session was updated 5 minutes ago or earlier

A timestamp more than 5 minutes in the future is invalid, and its entry is skipped.

### Parameters

`clawscope session list-sessions`:

- `--agent <NAME>`: OpenClaw agent whose `~/.openclaw/agents/<NAME>/sessions/sessions.json` is read (default `main`). The name is one directory name, without path separators.
- `--sessions-file <PATH>`: `sessions.json` to read instead of the file of an agent. Cannot be combined with `--agent`. Not subject to `file://` value expansion.
- `--status <active|stopped>`: Only include sessions of this status.
- `--limit <N>`: Show at most N sessions after filtering and sorting. Zero shows no rows.

Common to every subcommand:

- Known non-path option values starting with `file://` (for example `--status file://status.txt` or `--limit=file://limit.txt`) are replaced by the content of that file, up to 1 MiB, with one trailing newline (`\r\n` or `\n`) removed. Read inherited stdin with `file:///dev/stdin`. Values after `--` and `--sessions-file` are never expanded.
- Global options: `--output json|text|table` (default `json`; `text` prints a compact session list, `table` a bordered table with every JSON field), `--debug`, `--version`.
- `--debug` prints the arguments, the sessions file path, and the key of each skipped entry to stderr.
- `help` works at every level: `clawscope help`, `clawscope session help`, `clawscope session list-sessions help`.
- Exit codes: `0` success (including `BrokenPipe` on stdout), `252` syntax or parameter error, `254` the sessions file cannot be read or parsed, `255` other failures (including unset or empty `HOME` without `--sessions-file`).

## Data Source

Reads from `~/.openclaw/agents/main/sessions/sessions.json`, the file of the agent given with `--agent`, or the file given with `--sessions-file` (capped at 64 MiB).

The file must be a JSON object keyed by session name, with a numeric
`updatedAt` timestamp in milliseconds in each entry, at most 5 minutes in the
future. Numbers such as `1.5` and `1e3` are accepted, and the fraction is
dropped. If only some entries are invalid, they are skipped and a warning with
their count is printed to stderr, leaving stdout usable as JSON. `--debug` also
prints their keys. Duplicate keys use last-write-wins semantics before
counting skipped entries. Invalid JSON, a non-object root, a file exceeding
64 MiB, and a nonempty index with no valid entries return exit code 254.
An empty index or filter result is not an error.

## Requirements

- An OpenClaw installation, or a standalone `sessions.json` file passed via `--sessions-file`
- Rust 1.88+ (edition 2024) when building from source, or Nix with flakes enabled (`x86_64-linux`, `aarch64-darwin`)

## Development

```bash
nix develop --command make check
```

The rules for status, relative time, clock skew, ordering, and limits are Lean 4
definitions with proofs in [lean/Clawscope.lean](lean/Clawscope.lean).
[leanfran](https://github.com/conao3/lean-leanfran) compiles them to
`src/generated/`, so building the crate does not need Lean, and
[leanassay](https://github.com/conao3/lean-leanassay) checks in `lean/Audit/`
that the theorems reject broken versions of the definitions. After changing the
Lean definitions, run `nix develop --command make generate` and commit
`src/generated/`.

## Release

After CI passes on `master`, run [release.yml](.github/workflows/release.yml)
with a `patch`, `minor`, or `major` bump. The workflow verifies the package,
pushes the version commit and tag together, publishes to crates.io using
OIDC Trusted Publishing, and creates a GitHub Release with generated notes.

```bash
gh workflow run release.yml --repo conao3/rust-clawscope --ref master -f version_bump=patch
```

## License

Apache-2.0
