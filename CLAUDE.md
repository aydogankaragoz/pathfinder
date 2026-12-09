# CLAUDE.md

Guidance for coding agents working in this repository.

## What this is

`pathfinder` is a Rust HTTP service that turns a developer's skill profile and goal
into a personal learning path. Built for the Proxify "Go beyond your stack" challenge.

## Commands

- Build: `cargo build`
- Test: `cargo test`
- Lint: `cargo clippy --all-targets -- -D warnings`
- Format: `cargo fmt` (run before every commit)
- Run: `cargo run` (listens on `127.0.0.1:3000` unless `PORT` is set)

## Ground rules

- Idiomatic Rust: no `unwrap()`/`expect()` outside tests and startup; errors go through
  `ApiError` (`src/api/error.rs`) or a module's own `thiserror` enum.
- Domain logic (`skills`, `gap`, `path`) is pure and synchronous. Only `agent`, `llm`,
  `store` and `api` touch async or I/O.
- Every LLM call must have a deterministic fallback. Never return an error to the
  client just because the LLM failed; report `source: "fallback"` and the reason instead.
- LLM output is untrusted input: validate it against the skill graph before using it.
- Never commit secrets. The API key is read from `ANTHROPIC_API_KEY` only.

## Work log

Every design decision gets an entry in `.worklog/README.md` (`D1`, `D2`, ...) in the same
commit as its first code. Tag the commits that carry a decision out with a trailer line:

```
Decision: D3
```

Never squash, rebase or force-push.
