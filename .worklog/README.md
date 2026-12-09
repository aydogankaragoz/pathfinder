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
| Extensions built, if any | "What you can skip" transfer discounts (D3), path change diffs (D4), LLM fault injection for demos (D5), daily time-boxed sessions that absorb missed days (D7) |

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

### D2. Skill graph compiled in; profiles in memory with an optional JSON file

- **When:** day 6
- **Area:** data
- **Context:** the service needs the skill graph on every request and has to keep
  profiles. It's a single-user tool that runs locally.
- **Options considered:** SQLite with sqlx; Postgres; an in-memory map behind a
  `RwLock`, mirrored to a JSON file.
- **Choice:** the graph is embedded with `include_str!` and validated at startup
  (dangling parents and cycles fail fast). Profiles live in a `RwLock<HashMap>`; when
  `DATA_PATH` is set, every write is saved to a temp file and renamed into place.
- **Why:** no database to install, and judges can run it with `cargo run`. Typed
  newtypes (`SkillId`, `Level` limited to 1 to 5 by `TryFrom`) catch bad input at the
  serde boundary. Trade-off: rewriting the whole file on every change doesn't scale, but
  `Store` is the only module that knows about it, so swapping in SQLite later touches one file.
- **Agent's role:** the agent proposed and built this. It also added loose name matching
  ("nodejs" finds "Node.js"), so skill names typed by people and by the LLM resolve the same way.
- **Commits:** see `git log --grep="Decision: D2"`
- **Looking back:** fine for this size. With more time: SQLite, so progress history can
  be queried.

### D3. The graph's parent links are prerequisites, and siblings transfer

- **When:** day 6
- **Area:** domain
- **Context:** the gap analysis has to start from the skill graph, but the graph only
  has `parent_id`. It says nothing about what a goal needs or how skills relate. Rust,
  my target stack, isn't even in it.
- **Options considered:** treat the graph as a flat list of names; read parent links as
  "builds on" (Next.js needs Node.js, which needs JavaScript); hand-write a separate
  prerequisite table.
- **Choice:** parents are prerequisites, added at working level (3) before the skill
  that needs them. A known sibling (Django when learning FastAPI) or a known child
  lowers the effort, and the gap report says how much and why. Skills outside the graph
  (Rust, Elixir) are kept as custom skills, with a small transfer table (C++ to Rust).
  Removed skills go on an exclusion list, so re-resolving the goal won't add them back.
- **Why:** this uses the graph's real structure without inventing a second taxonomy, and
  it delivers the "what can you skip" idea from the brief. Trade-off: parent links are a
  rough stand-in for prerequisites (Jest sits under JavaScript, which is fine; Kotlin
  under Android is odd).
- **Agent's role:** the agent designed the rules. It also wrote keyword templates for
  roles (backend, devops, AI, ...) as the no-LLM fallback for turning a goal into skills.
- **Commits:** see `git log --grep="Decision: D3"`
- **Follow-up:** the first end-to-end run with my own profile (Python 5, SQL 4, Docker 4)
  gave silly numbers: 50 hours of "DevOps" and "API" as prerequisites, and PostgreSQL
  with no credit for SQL. A second commit lowers prerequisites to level 2, drops a
  prerequisite when you already know a skill under it, gives credit for a known parent,
  and adds a small table of related skills (Docker to Kubernetes, FastAPI to REST API).
- **Looking back:** the transfer percentages are guesses. I'd want real data behind them.

### D4. Rebuild the path on every gap change, keeping finished work

- **When:** day 6
- **Area:** domain, progress
- **Context:** the progress check must say what's done, what's next, and what happens
  when the path changes. Goals and hand-edited gaps change the path at any time.
- **Options considered:** freeze a path once built and only add to it; rebuild from
  scratch on every change; rebuild, but carry state over by skill and report a diff.
- **Choice:** every goal or gap change re-plans the path. Done steps stay at the top as
  a record, time logged on a step carries over, and the response lists what was
  `added`, `removed`, `retimed` and `kept_done`. Marking a step done raises that skill in
  the profile, so it won't come back as a gap. Effort is hours per level, scaled by how
  specific the skill is (root 50 h to working level, leaf 25 h, off-graph 60 h), minus
  any transfer discount.
- **Why:** the path always matches the current goal, and the diff tells the developer
  what moved instead of quietly reshuffling. Trade-off: steps are keyed by skill name,
  so one skill can't appear twice at different levels.
- **Agent's role:** the agent proposed the diff-on-rebuild design and wrote the
  `rebuild` tests alongside it (done steps kept, time kept, retimed detected).
- **Commits:** see `git log --grep="Decision: D4"`
- **Looking back:** the flat hours-per-level model is crude, but it's in one function
  (`path::base_hours`) and easy to replace.

### D5. The LLM proposes, the service validates, rules catch every failure

- **When:** day 6
- **Area:** agent feature, reliability
- **Context:** the agent feature has to do real work, and judges score how it behaves
  when an LLM call fails. A failure can be a timeout, an HTTP error, no API key, or an
  answer that isn't what was asked for.
- **Options considered:** return an error when the LLM fails; let the LLM generate the
  whole path; use the LLM for the two jobs rules do badly (reading a free-text goal,
  writing step-specific advice) behind a trait, and treat its output as untrusted input.
- **Choice:** an `Llm` trait with three implementations: `Anthropic` (Messages API via
  reqwest, timeout, one retry on 429/5xx/timeouts), `Unconfigured` (no key), and
  `Faulty` (`LLM_FAULT=error|timeout|garbage`, to demo failures on purpose). `Agent`
  uses it to (1) map the goal to skills and (2) coach each step on what to skip and what
  to focus on. Every suggested skill must exist in the graph or be named in the goal,
  levels must be 1 to 5, text is capped, and rejected items are listed in the response.
  If the call fails or nothing valid is left, the keyword rules from D3 answer instead.
  Every response says `source: llm | mixed | fallback` and why.
- **Why:** the service never fails because the LLM did. The path itself (ordering,
  hours, progress) stays deterministic and testable, and the LLM only adds what rules
  can't. The call runs outside the store lock, and coaching isn't saved if the path was
  rebuilt during the call. Trade-off: the LLM can't add prerequisites the graph
  doesn't know about.
- **Agent's role:** the agent designed the trait split and the validation rules, and
  wrote tests with a scripted fake LLM (valid, invalid and missing answers). There was no
  API key in the build environment, so the real Anthropic path was only tested against
  a local mock server (D6).
- **Commits:** see `git log --grep="Decision: D5"`
- **Looking back:** structured outputs (tool use with a JSON schema) would replace the
  "find the JSON in the reply" parsing.

### D6. Test through the router, and test the HTTP client against a mock

- **When:** day 6
- **Area:** testing
- **Context:** unit tests cover the domain modules, but the scoring is about the five
  capabilities working together and about the agent's failure behaviour. There's no API
  key in the build environment.
- **Options considered:** a shell script against a running server; tests that call the
  real Anthropic API; in-process tests through `tower::ServiceExt::oneshot` with a
  scripted `Llm`, plus a local axum mock of the Messages API for the real client.
- **Choice:** the last one. `tests/api.rs` runs all five capabilities in one flow, then
  runs the same flow with the LLM timing out and answering in prose. `tests/anthropic_client.rs`
  checks the real client: success, retry on 529, no retry on 400, and timeouts.
- **Why:** fast, deterministic, no network or key needed, and it exercises the real
  serialization and routing. Trade-off: nothing here proves the prompts produce good
  answers from a real model. That needs a key and a manual run.
- **Agent's role:** the agent wrote the tests. The first run caught a real gap: axum's
  default rejection for a bad body is plain text, while every other error is JSON. The
  agent added an `ApiJson` extractor so all errors share one shape.
- **Commits:** see `git log --grep="Decision: D6"`
- **Looking back:** I'd add a small eval set of goals with expected skills, run against
  the real model, to tune the prompt.

### D7. Extension: a fixed-size daily session that absorbs missed days

- **When:** day 6
- **Area:** extension, progress
- **Context:** the brief suggests "a path that fits into the 20 minutes before standup
  and still works after a day you missed". Total hours mean little to someone with 20
  minutes a day.
- **Options considered:** a calendar schedule with due dates that go overdue; spreading
  missed time over the next days; keeping every session the same size and moving the
  finish date.
- **Choice:** `GET /profiles/{id}/today?minutes=20` returns one session: the current
  step, one focus item (cycling through the step's coaching), "session 3 of about 105",
  days to finish at this pace, and, after a gap, how many days were missed. Missed days
  never make the next session bigger; the finish date moves instead.
- **Why:** a backlog that grows every missed day is how people quit learning plans.
  Pure function over the path (`LearningPath::today`), so it's unit-tested with a fake
  clock. Trade-off: no reminders or calendar export.
- **Agent's role:** the agent picked this extension from the brief's examples, designed
  the "same size, moving finish date" rule and wrote it test-first with a fake clock.
- **Commits:** see `git log --grep="Decision: D7"`
- **Looking back:** same choice.

---

## Anything else

Session logs: this was built in a cloud agent session that doesn't write local session
log files into the repo. The agent configuration that applies to future sessions is in
`CLAUDE.md` and `.claude/settings.json`.
