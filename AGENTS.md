# AGENTS.md

Guidance for coding agents working in `conao3/rust-clawscope`.

## Overview

`clawscope` is a small Rust CLI (edition 2024, MSRV 1.88) that inspects OpenClaw agent sessions from `sessions.json` using an AWS CLI-style command grammar.

### Module responsibilities

- `src/main.rs`: CLI definitions (`clap`), pre-parse `--debug` detection on raw unexpanded arguments, `HOME` lookup, single exit-code path via `run() -> Result<i32>`, and `BrokenPipe`-safe stdout writing.
- `src/lib.rs`: Library crate `clawscope` that holds every module below. `unsafe_code` is denied except in `generated`.
- `src/agent.rs`: `--agent` name validation (one path component) and the sessions path of an agent.
- `src/grammar.rs`: `pascal_case` helper, command-tree-aware `file://` parameter expansion (1 MiB cap, strips one trailing `\r\n` or `\n`, reads `file:///dev/stdin` from inherited stdin, skips `--sessions-file` via `ValueHint::FilePath`, stops at `--`), and trailing `help` rewriting (aborted on unknown flags).
- `src/stream.rs`: Member by member parsing of one JSON object through a reusable window (256 KiB, grows with large members), so peak memory follows the largest member (up to about 16 times it, at most the input size) and what the caller keeps. A member larger than the window is parsed again after each growth. It runs the `serde_json` slice parser on the window because `from_reader` is much slower, and keeps the errors of a whole-input parse (read error, size limit, UTF-8, then JSON, with positions in the whole input).
- `src/sessions.rs`: Bounded 64 MiB `sessions.json` reading through `stream`, `serde::de::Visitor` parsing of entries (reads only `updatedAt` as milliseconds, truncates finite non-integers, ignores unknown fields, last-write-wins for duplicate keys), reporting of skipped keys through a callback, dynamic-width `render_text`, and unit + deterministic property tests, including a comparison of windowed reading with a whole-input parse. It calls the generated rules for classification, ordering, and limits.
- `src/output.rs`: `OutputFormat` (`json`, `text`, `table`), terminal text sanitization (`sanitize_terminal_text` escapes control, Bidi, and format characters for human output while keeping raw JSON intact), `render_json`, and `render_table` (one column table for a list of objects with the same flat fields, a key-value box otherwise).
- `src/error.rs`: `Error` enum implementing `Display` and `std::error::Error` with fixed exit codes.
- `src/generated/`: Rust code that `leanfran generate` writes from `lean/Clawscope.lean`. Never edit it by hand.
- `tests/cli.rs`: End-to-end CLI integration tests covering default path, `--agent`, `HOME`, `BrokenPipe`, `file://`/`file:///dev/stdin`, `help` hierarchy, `--version`, `--debug`, non-UTF-8 arguments, Bidi escaping, empty results, and `--output table` field order (`preserve_order`).

## Lean rules

- `lean/Clawscope.lean` is the source of the rules: status classification (`< 5 minutes` is `active`, `>= 5 minutes` is `stopped`), the 5 minute limit on future timestamps, relative time, sorting (`updatedAt` descending, then key ascending), and `limit`. Each rule has theorems.
- `lean/Audit/` runs `#assay` on the definitions. `lake build --wfail` fails on `sorry`, on a broken version that satisfies every theorem, and on a theorem that rejects none. Theorems state their inputs as an offset from a threshold so that small random inputs reach both sides of it.
- After a change of the definitions, run `make generate` and commit `src/generated/`.
- Keep three versions in step: `leanfran` in `Cargo.toml` (also the version of the generator in `flake.nix`, whose source hash changes with it), `lean4` of nixpkgs, and `lean/lean-toolchain` with the `leanassay` tag in `lean/lakefile.toml`.

## Grammar and CLI contract

- Command shape: `clawscope [global options] <command> <subcommand> [--parameter value ...]`.
- JSON keys use `PascalCase` (`Sessions`, `SessionKey`, `Status`, `UpdatedAt`, `LastActive`).
- `serde_json` uses `preserve_order` intentionally so `--output table` preserves struct field order.
- `--agent <NAME>` (default `main`) and `--sessions-file <PATH>` are mutually exclusive.
- `updatedAt` more than 5 minutes in the future is invalid. Invalid entries are skipped with a count on stderr, and their sanitized keys appear only with `--debug`.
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

`make check` runs `nix fmt -- --ci`, `lake build --wfail` in `lean/`, a comparison of `src/generated/` with fresh `leanfran generate` output, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`, `cargo build --locked`, and `cargo package --locked --allow-dirty`. CI runs the same checks on `ubuntu-latest` and `macos-latest`.

## Versioning and releases

- `Cargo.toml` is the single source of truth for the package version. `flake.nix` reads `pname`, `version`, `description`, and `repository` directly via `builtins.fromTOML`.
- Releases are dispatched manually via `.github/workflows/release.yml` (`patch`, `minor`, or `major`). It updates `Cargo.toml` and `Cargo.lock` (`cargo update --workspace --offline`), pushes the version commit and tag atomically, publishes to crates.io via OIDC Trusted Publishing, and creates the GitHub Release idempotently.
- Do not modify action versions in `.github/workflows/*.yml` without updating `.github/workflows/actions.lock` via `gh actions-lock`.
