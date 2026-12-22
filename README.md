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

Pick fields from the JSON with `jq`, for example the keys of the active sessions:

```bash
clawscope session list-sessions | jq -r '.Sessions[] | select(.Status == "active") | .SessionKey'
```

```
agent:main:main
```

**Status values:**
- `active`: session was updated less than 5 minutes ago; a future timestamp is treated as just now
- `stopped`: session has not been updated recently

### Parameters

`clawscope session list-sessions`:

- `--sessions-file <PATH>`: OpenClaw `sessions.json` to read (default `~/.openclaw/agents/main/sessions/sessions.json`). Not subject to `file://` value expansion.
- `--status <active|stopped>`: Only include sessions of this status.
- `--limit <N>`: Show at most N sessions after filtering and sorting. Zero shows no rows.

Common to every subcommand:

- Known non-path option values starting with `file://` (for example `--status file://status.txt` or `--limit=file://limit.txt`) are replaced by the content of that file, up to 1 MiB, with one trailing newline (`\r\n` or `\n`) removed. Read inherited stdin with `file:///dev/stdin`. Values after `--` and `--sessions-file` are never expanded.
- Global options: `--output json|text|table` (default `json`; `text` prints the session table), `--debug`, `--version`.
- `help` works at every level: `clawscope help`, `clawscope session help`, `clawscope session list-sessions help`.
- Exit codes: `0` success (including `BrokenPipe` on stdout), `252` syntax or parameter error, `254` the sessions file cannot be read or parsed, `255` other failures (including unset or empty `HOME` without `--sessions-file`).

## Data Source

Reads from `~/.openclaw/agents/main/sessions/sessions.json`, or the file given with `--sessions-file` (capped at 64 MiB).

The file must be a JSON object keyed by session name, with an integer
`updatedAt` timestamp in milliseconds in each entry. If only some entries
are invalid, they are skipped and a warning is printed to stderr, leaving
stdout usable as JSON. Duplicate keys use last-write-wins semantics before
counting skipped entries. Invalid JSON, a non-object root, a file exceeding
64 MiB, and a nonempty index with no valid entries return exit code 254.
An empty index or filter result is not an error.

## Requirements

- An OpenClaw installation, or a standalone `sessions.json` file passed via `--sessions-file`
- Rust 1.85+ (edition 2024) when building from source, or Nix with flakes enabled (`x86_64-linux`, `aarch64-darwin`)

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
