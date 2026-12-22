# AGENTS.md

Guidance for coding agents working in `conao3/rust-clawscope`.

## Overview

`clawscope` is a small Rust CLI (edition 2024, MSRV 1.85) that inspects OpenClaw agent sessions from `sessions.json` using an AWS CLI-style command grammar.

### Module responsibilities

- `src/main.rs`: CLI definitions (`clap`), pre-parse `--debug` detection on raw unexpanded arguments, `HOME` default path resolution, single exit-code path via `run() -> Result<i32>`, and `BrokenPipe`-safe stdout writing.
- `src/grammar.rs`: `pascal_case` helper, command-tree-aware `file://` parameter expansion (1 MiB cap, strips one trailing `\r\n` or `\n`, reads `file:///dev/stdin` from inherited stdin, skips `--sessions-file` via `ValueHint::FilePath`, stops at `--`), and trailing `help` rewriting (aborted on unknown flags).
- `src/sessions.rs`: Bounded 64 MiB `sessions.json` reading, streaming `serde::de::Visitor` parsing (reads only `updatedAt` as integer milliseconds, ignores unknown fields, last-write-wins for duplicate keys), status classification (`< 5 minutes` is `active`, `>= 5 minutes` is `stopped`), sorting (`updated_at DESC`, `session_key ASC`), `limit` truncation, dynamic-width `render_text`, and unit + deterministic property tests.
- `src/output.rs`: `OutputFormat` (`json`, `text`, `table`), terminal text sanitization (`sanitize_terminal_text` escapes control, Bidi, and format characters for human output while keeping raw JSON intact), and generic `text`/`table` renderers.
- `src/error.rs`: `Error` enum implementing `Display` and `std::error::Error` with fixed exit codes.
- `tests/cli.rs`: End-to-end CLI integration tests covering default path, `HOME`, `BrokenPipe`, `file://`/`file:///dev/stdin`, `help` hierarchy, `--version`, `--debug`, non-UTF-8 arguments, Bidi escaping, and `--output table` field order (`preserve_order`).

## Grammar and CLI contract

- Command shape: `clawscope [global options] <command> <subcommand> [--parameter value ...]`.
- JSON keys use `PascalCase` (`Sessions`, `SessionKey`, `Status`, `UpdatedAt`, `LastActive`).
- `serde_json` uses `preserve_order` intentionally so `--output table` preserves struct field order.
- `file://` expansion applies only to known non-path long option values before `--`. `file:///dev/stdin` reads from inherited `std::io::stdin().lock()` and never reopens `/dev/stdin`.
- Exit codes:
  - `0`: success (including `BrokenPipe` on stdout)
  - `252`: syntax, UTF-8, or parameter error (including bad or oversized paramfiles and unknown flags)
  - `254`: sessions file read, size-limit, parse, or all-invalid error
  - `255`: other failures (including unset or empty `HOME` without `--sessions-file`)

## Verification commands

Run with Nix (uses `flake-parts` + `treefmt-nix` with `nixfmt` and `rustfmt` edition 2024):

```bash
nix fmt -- --ci
nix develop --command make check
nix build .#packages.x86_64-linux.default --no-link
```

`make check` runs `nix fmt -- --ci`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`, `cargo build --locked`, and `cargo package --locked --allow-dirty`.

## Versioning and releases

- `Cargo.toml` is the single source of truth for the package version. `flake.nix` reads `pname`, `version`, `description`, and `repository` directly via `builtins.fromTOML`.
- Releases are dispatched manually via `.github/workflows/release.yml` (`patch`, `minor`, or `major`). It updates `Cargo.toml` and `Cargo.lock` (`cargo update --workspace --offline`), pushes the version commit and tag atomically, publishes to crates.io via OIDC Trusted Publishing, and creates the GitHub Release idempotently.
- Do not modify action versions in `.github/workflows/*.yml` without updating `.github/workflows/actions.lock` via `gh actions-lock`.
