# Work log

Decisions that shaped `pathfinder`, and why. Each decision has an ID; the commits that
carry it out end with a `Decision: Dn` trailer.

## About your build

| | |
|---|---|
| Stack you built in | Rust (axum 0.8, tokio, serde, reqwest) |
| Interface (API, CLI, UI, other) | HTTP JSON API, plus `demo.sh` that walks through it with curl |
| Coding agent(s) and model(s) | Claude (Claude Opus 5.5) in a Claude cloud agent session with shell access |
| LLM used in the agent feature | Anthropic Messages API (model configurable, default `claude-haiku-5-5`) |
| Extensions built, if any | Transfer discounts ("what you can skip"), daily time-boxed sessions that survive missed days, LLM fault injection for demos |

## How this was built

I missed the original deadline and built this for the late skills-verification window.
The whole build happened in one session on 9 Dec, so every entry below says "day 6".
I picked the stack and how the code gets delivered. Beyond that, I gave the coding agent
the brief and let it work on its own. It proposed and made most design decisions, wrote
the code and the tests, and drafted this log. The "Agent's role" line in each decision
says who decided what.

## Decisions

### D1. Rust with axum, a JSON API, no UI

- **When:** day 6
- **Area:** architecture, interface
- **Context:** my distance is "far", so the choice was Rust or Elixir, and there was one
  session to build it in.
- **Options considered:** Elixir with Phoenix; Rust with actix-web; Rust with axum.
- **Choice:** Rust with axum and tokio, exposing a JSON API. No front end.
- **Why:** the Rust toolchain was ready in the agent's environment, so it could compile
  and test from the first minute. axum is the most common web framework in the tokio
  ecosystem, and its extractors are close to the FastAPI patterns I know from Python.
  Trade-off: no UI, so the demo is curl and JSON.
- **Agent's role:** the agent recommended Rust over Elixir and I accepted. It picked axum
  over actix-web, set up the crate, and wrote `CLAUDE.md` with the rules it follows here.
- **Commits:** see `git log --grep="Decision: D1"`
- **Looking back:** same choice.

---

## Anything else

Session logs: this was built in a cloud agent session that doesn't write local session
log files into the repo. The agent configuration that applies to future sessions is in
`CLAUDE.md` and `.claude/settings.json`.
