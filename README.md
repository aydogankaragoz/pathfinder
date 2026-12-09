# pathfinder

**Stack: Rust** (axum 0.8, tokio, serde, reqwest). Built for the Proxify "Go beyond your
stack" challenge, coming from Python.

`pathfinder` is an HTTP service that takes a developer's skills and a goal (a role, a
project or a stack) and returns a learning path they can work through step by step. It
shows what they can skip because of what they already know, and fits the work into a
few minutes a day.

## Run it

You need Rust 1.88 or newer (edition 2024, let chains).

```sh
cargo run                      # http://127.0.0.1:3000, profiles kept in memory
DATA_PATH=var/profiles.json cargo run   # keep profiles between restarts
```

The agent feature uses the Anthropic API when a key is set. Without one, the service
still works and every agent answer comes from the rule-based fallback, labelled as such.

```sh
ANTHROPIC_API_KEY=... cargo run
```

| Variable | Default | Meaning |
|---|---|---|
| `PORT` | `3000` | Port to listen on (localhost only) |
| `DATA_PATH` | unset | JSON file for profiles; unset keeps them in memory |
| `ANTHROPIC_API_KEY` | unset | Turns on the LLM |
| `LLM_MODEL` | `claude-haiku-5-5` | Model name |
| `LLM_TIMEOUT_SECS` | `20` | Per-attempt timeout (one retry on 429/5xx/timeouts) |
| `LLM_FAULT` | `none` | `error`, `timeout` or `garbage`: break the LLM on purpose to see the fallbacks |
| `RUST_LOG` | `info` | Log filter |

Then walk through everything with the demo script (needs `curl` and `jq`):

```sh
./demo.sh                      # against http://127.0.0.1:3000
LLM_FAULT=garbage cargo run    # in another terminal, then ./demo.sh again
```

Tests and lints:

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```

## The five core capabilities

| Capability | Endpoint | What it does |
|---|---|---|
| Skill profile | `POST /profiles`, `GET`/`PATCH`/`DELETE /profiles/{id}`, `PUT /profiles/{id}/goal` | Stores skills (levels 1 to 5), years of experience and a goal: `{"kind":"role","title":...}`, `{"kind":"project","description":...}` or `{"kind":"stack","name":...}`. Skill names are matched loosely against the graph (`nodejs` becomes `Node.js`). |
| Gap analysis | `GET /profiles/{id}/gap`, `POST /profiles/{id}/gap` | Starts from the starter kit's `skills.json`. Adds graph parents as prerequisites, splits targets into `missing` and `already_covered`, and shows `transfer`: a known skill that cuts the effort (SQL for PostgreSQL, C++ for Rust). `POST` adds or removes skills by hand. |
| Learning path | `POST /profiles/{id}/path`, `GET /profiles/{id}/path` | Orders missing skills with prerequisites first and estimates hours per step, minus transfer discounts. |
| Progress check | `GET /profiles/{id}/progress`, `POST /profiles/{id}/path/steps/{skill}/complete`, `POST /profiles/{id}/path/sessions` | Done/total, hours left, the current step and the one after it. Completing a step raises the skill in the profile. When the goal or gap changes, the path is rebuilt and the response lists what was `added`, `removed`, `retimed` and `kept_done`. |
| Agent feature | Goal resolution on `POST /profiles` and `PUT /profiles/{id}/goal`; `POST /profiles/{id}/path/coach` | An LLM maps a free-text goal to skills from the graph, and writes per-step coaching: a summary, what to skip, what to focus on. |

Extension: `GET /profiles/{id}/today?minutes=20` plans one session that fits in the
minutes you have, and after missed days keeps the same size and moves the finish date
instead of piling up a backlog.

## How the agent feature fails

Every agent-backed response carries an `agent` block:

```json
{ "source": "fallback", "model": "anthropic:claude-haiku-5-5",
  "fallback_reason": "LLM call timed out after 20s", "rejected": [] }
```

- `source` is `llm`, `mixed` (LLM for some parts, rules for the rest) or `fallback`.
- The LLM's answer is untrusted. Skills must exist in the graph or be named in the
  goal, levels must be 1 to 5, and text is length-capped. Anything else is dropped and
  listed in `rejected`.
- Timeouts, HTTP errors, a missing key and answers that aren't the requested JSON all
  fall back to keyword rules (goals) and template coaching (steps). The request still
  succeeds.
- Transient errors (429, 5xx, timeouts) get one retry. The LLM call runs outside the
  store lock, and coaching is not saved if the path was rebuilt during the call.

Try it without a key, or with `LLM_FAULT=error|timeout|garbage`.

## Layout

```
src/
  skills.rs   skill graph: lookup, ancestors, siblings (pure)
  goal.rs     rule-based goal resolution, the LLM fallback (pure)
  gap.rs      gap analysis and transfers (pure)
  path.rs     path planning, rebuild diffs, progress, daily sessions (pure)
  llm.rs      Llm trait, Anthropic client, fault injection
  agent.rs    LLM prompts, validation and fallbacks
  store.rs    in-memory store with optional JSON file
  api/        axum handlers and the JSON error type
tests/
  api.rs              all five capabilities end to end, with the LLM working and failing
  anthropic_client.rs the real client against a mock Messages API
```

## Agentic engineering

Built with Claude (Claude Opus 5.5) as the coding agent. Agent instructions are in
`CLAUDE.md`, and the permissions and format hook are in `.claude/settings.json`. Design
decisions, and who made each one, are in `.worklog/README.md`. Commits carry
`Decision: Dn` trailers.
