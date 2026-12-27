<p align="center"><img src="docs/assets/banner.png" alt="clawscope: Inspect your OpenClaw agent sessions from the command line" width="880"></p>
<p align="center"><strong>Inspect your OpenClaw agent sessions from the command line</strong></p>
<p align="center"><a href="https://github.com/conao3/rust-clawscope/actions/workflows/ci.yml"><img src="https://github.com/conao3/rust-clawscope/actions/workflows/ci.yml/badge.svg?branch=master" alt="CI"></a> <a href="https://crates.io/crates/clawscope"><img src="https://img.shields.io/crates/v/clawscope?style=flat" alt="crates.io"></a> <a href="https://github.com/conao3/rust-clawscope/stargazers"><img src="https://img.shields.io/github/stars/conao3/rust-clawscope?style=flat" alt="GitHub stars"></a></p>
<p align="center"><a href="#quick-start">Quick start</a> | <a href="#commands">Commands</a> | <a href="#documentation">Documentation</a> | <a href="#license">License</a></p>
<h1>clawscope</h1>

OpenClaw stores session metadata in raw per-agent JSON files under `~/.openclaw/agents/<agent>/sessions/sessions.json` with epoch-millisecond `updatedAt` timestamps. Checking which agents are currently active or stopped by hand means digging through nested directories and converting timestamps yourself.

`clawscope` reads those session files directly and renders a sorted status table or structured PascalCase JSON from the command line.

## Quick start

Install `clawscope` (v0.2.1) with Cargo or Nix:

```bash
# Cargo
cargo install clawscope

# Nix (one-off run)
nix run github:conao3/rust-clawscope -- session list-sessions --output text

# Nix (install to profile)
nix profile install github:conao3/rust-clawscope
```

List your OpenClaw sessions:

```bash
clawscope session list-sessions
```

## Example output

Before (`~/.openclaw/agents/<agent>/sessions/sessions.json`):

```json
{"sess-01": {"updatedAt": 1735344900000}}
```

After (`clawscope session list-sessions --output table`):

```text
AGENT   SESSION   STATUS   UPDATED
worker  sess-01   active   2m ago
planner sess-04   stopped  42m ago
```

Request machine-readable PascalCase JSON for scripts and pipelines:

```bash
clawscope session list-sessions --output json --status active
```

## Commands

```bash
clawscope session list-sessions [OPTIONS]
```

| Flag | Values | Description |
| --- | --- | --- |
| `--output` | `json`, `text`, `table` | Select the output format |
| `--status` | `active`, `stopped` | Filter sessions by computed status |
| `--limit` | `<N>` | Cap the number of returned sessions |
| `--agent` | `<name>` | Restrict inspection to a single agent directory |

## Capabilities

- **Activity detection**: classifies any session updated within the last 5 minutes as `active` and older entries as `stopped`.
- **Sorted output**: orders sessions consistently across agents so recent activity surfaces first.
- **Fault tolerance**: skips malformed or invalid entries in `sessions.json` while reporting valid sessions cleanly.
- **Script-friendly JSON**: outputs PascalCase JSON objects ready for `jq` and automation tools.

## Documentation

See [docs/reference.md](docs/reference.md) for output schemas, status rules, and detailed flag behavior.

## License

Licensed under the [Apache-2.0](LICENSE) license. Copyright (c) conao3.
