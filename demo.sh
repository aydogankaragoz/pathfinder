#!/usr/bin/env bash
# Walk through the five core capabilities and the daily-session extension.
# Usage: ./demo.sh [base-url]   (needs curl and jq; start the service with `cargo run` first)
set -euo pipefail

BASE="${1:-http://127.0.0.1:3000}"
JSON=(-H 'content-type: application/json')

say() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
call() { curl -fsS "$@"; }

say "1. Skill profile: a Python backend developer who wants to build Rust services"
PROFILE=$(call -X POST "$BASE/profiles" "${JSON[@]}" -d '{
  "name": "Demo developer",
  "years_experience": 15,
  "skills": [
    {"skill": "python", "level": 5},
    {"skill": "FastAPI", "level": 4},
    {"skill": "SQL", "level": 4},
    {"skill": "Docker", "level": 4},
    {"skill": "C++", "level": 3}
  ],
  "goal": {"kind": "role", "title": "Senior backend engineer building Rust services on Kubernetes"}
}')
ID=$(jq -r .id <<<"$PROFILE")
jq '{id, skills, goal, targets: [.targets[] | {skill, level, reason}], agent}' <<<"$PROFILE"

say "2. Gap analysis: what's missing, what's covered, what transfers"
call "$BASE/profiles/$ID/gap" |
  jq '{missing: [.missing[] | {skill, current, target, origin, transfer: .transfer.from}], already_covered}'

say "3. Learning path: prerequisites first, hours per step"
call -X POST "$BASE/profiles/$ID/path" |
  jq '{steps: [.path.steps[] | {skill, from, to, hours, saves: .transfer.saves_percent}], progress}'

say "5. Agent feature: coaching for each step (source: llm, mixed or fallback)"
call -X POST "$BASE/profiles/$ID/path/coach" |
  jq '{agent, coaching: [.path.steps[] | {skill, summary: .coaching.summary, skip: .coaching.skip, focus: .coaching.focus, source: .coaching.source}]}'

say "Extension: today's 20-minute session"
call "$BASE/profiles/$ID/today?minutes=20" | jq .

say "4. Progress check: log 20 minutes, then finish the current step"
call -X POST "$BASE/profiles/$ID/path/sessions" "${JSON[@]}" -d '{"minutes": 20}' | jq .message
CURRENT=$(call "$BASE/profiles/$ID/progress" | jq -r .current.skill)
call -X POST "$BASE/profiles/$ID/path/steps/$(jq -rn --arg s "$CURRENT" '$s|@uri')/complete" | jq .

say "4b. The path changes: add Redis, drop Microservices"
call -X POST "$BASE/profiles/$ID/gap" "${JSON[@]}" \
  -d '{"add": [{"skill": "redis", "level": 3}], "remove": ["Microservices"]}' |
  jq '.path_change'
call "$BASE/profiles/$ID/progress" | jq .
