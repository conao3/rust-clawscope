# clawscope Reference

Extended usage, data sources, requirements, and development. See [README.md](../README.md) for quick start.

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
