//! The agent feature: an LLM that reads the goal and coaches each step, with rules
//! that take over when it fails.
//!
//! The LLM's output is untrusted. Skills must exist in the graph (or be named in the
//! goal), levels must be 1 to 5, text is length-capped, and anything that fails those
//! checks is dropped. If nothing usable is left, the rule-based answer is used and the
//! response says so.

use serde::{Deserialize, Serialize};

use crate::{
    goal::{self, OFF_GRAPH_LANGUAGES},
    llm::{LlmError, Prompt, SharedLlm, extract_json},
    path::{Coaching, LearningPath, Step, StepStatus},
    profile::{Goal, Level, Profile, TargetOrigin, TargetSkill},
    skills::{SkillGraph, normalize},
};

const MAX_GOAL_SKILLS: usize = 8;
const MAX_TEXT: usize = 240;
const MAX_LIST: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Llm,
    /// Some parts from the LLM, the rest from rules.
    Mixed,
    Fallback,
}

/// How an agent answer was produced. Returned with every agent-backed response.
#[derive(Debug, Clone, Serialize)]
pub struct AgentReport {
    pub source: Source,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_reason: Option<String>,
    /// LLM suggestions that failed validation and were dropped.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rejected: Vec<String>,
}

#[derive(Clone)]
pub struct Agent {
    llm: SharedLlm,
}

impl Agent {
    pub fn new(llm: SharedLlm) -> Self {
        Self { llm }
    }

    pub fn describe(&self) -> String {
        self.llm.describe()
    }

    fn report(
        &self,
        source: Source,
        fallback_reason: Option<String>,
        rejected: Vec<String>,
    ) -> AgentReport {
        AgentReport {
            source,
            model: self.llm.describe(),
            fallback_reason,
            rejected,
        }
    }

    /// Target skills for a goal. Asks the LLM; falls back to keyword rules.
    pub async fn resolve_goal(
        &self,
        graph: &SkillGraph,
        known: &[String],
        goal: &Goal,
    ) -> (Vec<TargetSkill>, AgentReport) {
        let prompt = goal_prompt(graph, known, goal);
        let outcome = match self.llm.complete(&prompt).await {
            Ok(reply) => extract_json::<GoalReply>(&reply),
            Err(err) => Err(err),
        };
        let reply = match outcome {
            Ok(reply) => reply,
            Err(err) => return self.goal_fallback(graph, goal, &err, Vec::new()),
        };

        let mut rejected = Vec::new();
        let mut targets: Vec<TargetSkill> = Vec::new();
        for suggestion in reply.skills.into_iter().take(MAX_GOAL_SKILLS * 2) {
            match validate_goal_skill(graph, goal, &suggestion) {
                Ok(target) => {
                    let key = normalize(&target.skill);
                    if !targets.iter().any(|t| normalize(&t.skill) == key) {
                        targets.push(target);
                    }
                }
                Err(why) => rejected.push(format!("{}: {why}", suggestion.name)),
            }
            if targets.len() == MAX_GOAL_SKILLS {
                break;
            }
        }
        if targets.is_empty() {
            let err = LlmError::BadResponse("no valid skills in the answer".into());
            return self.goal_fallback(graph, goal, &err, rejected);
        }

        // A stack goal must contain the stack itself, whatever the LLM thought.
        let mut source = Source::Llm;
        if let Goal::Stack { .. } = goal {
            for rule in goal::resolve_by_rules(graph, goal) {
                let key = normalize(&rule.skill);
                if !targets.iter().any(|t| normalize(&t.skill) == key) {
                    targets.insert(0, rule);
                    source = Source::Mixed;
                }
            }
        }
        (targets, self.report(source, None, rejected))
    }

    fn goal_fallback(
        &self,
        graph: &SkillGraph,
        goal: &Goal,
        err: &LlmError,
        rejected: Vec<String>,
    ) -> (Vec<TargetSkill>, AgentReport) {
        tracing::warn!(%err, "goal resolution fell back to rules");
        (
            goal::resolve_by_rules(graph, goal),
            self.report(Source::Fallback, Some(err.to_string()), rejected),
        )
    }

    /// Fill in coaching for every unfinished step: what to skip, what to focus on.
    pub async fn coach(&self, profile: &Profile, path: &mut LearningPath) -> AgentReport {
        let todo: Vec<&Step> = path
            .steps
            .iter()
            .filter(|s| s.status == StepStatus::Todo)
            .collect();
        if todo.is_empty() {
            return self.report(Source::Llm, None, Vec::new());
        }

        let prompt = coach_prompt(profile, &todo);
        let outcome = match self.llm.complete(&prompt).await {
            Ok(reply) => extract_json::<CoachReply>(&reply),
            Err(err) => Err(err),
        };
        let (llm_steps, failure) = match outcome {
            Ok(reply) => (reply.steps, None),
            Err(err) => {
                tracing::warn!(%err, "coaching fell back to rules");
                (Vec::new(), Some(err.to_string()))
            }
        };

        let mut from_llm = 0;
        let mut rejected = Vec::new();
        for step in path
            .steps
            .iter_mut()
            .filter(|s| s.status == StepStatus::Todo)
        {
            let key = normalize(&step.skill);
            let suggestion = llm_steps.iter().find(|s| normalize(&s.skill) == key);
            step.coaching = Some(match suggestion.map(validate_coaching) {
                Some(Ok(coaching)) => {
                    from_llm += 1;
                    coaching
                }
                Some(Err(why)) => {
                    rejected.push(format!("{}: {why}", step.skill));
                    fallback_coaching(step)
                }
                None => fallback_coaching(step),
            });
        }

        let total = todo_count(path);
        let source = match from_llm {
            0 => Source::Fallback,
            n if n == total => Source::Llm,
            _ => Source::Mixed,
        };
        let reason = match (source, failure) {
            (_, Some(reason)) => Some(reason),
            (Source::Llm, None) => None,
            (_, None) => Some(format!(
                "LLM covered {from_llm} of {total} steps; rules filled in the rest"
            )),
        };
        self.report(source, reason, rejected)
    }
}

fn todo_count(path: &LearningPath) -> usize {
    path.steps
        .iter()
        .filter(|s| s.status == StepStatus::Todo)
        .count()
}

#[derive(Debug, Deserialize)]
struct GoalReply {
    skills: Vec<GoalSuggestion>,
}

#[derive(Debug, Deserialize)]
struct GoalSuggestion {
    name: String,
    level: u8,
    #[serde(default)]
    reason: String,
}

#[derive(Debug, Deserialize)]
struct CoachReply {
    steps: Vec<CoachSuggestion>,
}

#[derive(Debug, Deserialize)]
struct CoachSuggestion {
    skill: String,
    summary: String,
    #[serde(default)]
    skip: Vec<String>,
    #[serde(default)]
    focus: Vec<String>,
}

fn validate_goal_skill(
    graph: &SkillGraph,
    goal: &Goal,
    suggestion: &GoalSuggestion,
) -> Result<TargetSkill, &'static str> {
    let level = Level::try_from(suggestion.level).map_err(|_| "level outside 1 to 5")?;
    let name = if let Some(skill) = graph.find(&suggestion.name) {
        skill.name.clone()
    } else {
        // Off-graph skills are allowed only when the developer asked for them.
        let key = normalize(&suggestion.name);
        let mentioned = goal
            .text()
            .split(|c: char| !c.is_alphanumeric() && c != '#' && c != '+')
            .any(|word| normalize(word) == key);
        let known_language = OFF_GRAPH_LANGUAGES.iter().any(|l| normalize(l) == key);
        if key.is_empty() || !(mentioned || known_language) {
            return Err("not in the skill graph and not named in the goal");
        }
        OFF_GRAPH_LANGUAGES
            .iter()
            .find(|l| normalize(l) == key)
            .map_or_else(|| suggestion.name.trim().to_owned(), |l| (*l).to_owned())
    };
    Ok(TargetSkill {
        skill: name,
        level,
        origin: TargetOrigin::Goal,
        reason: Some(clip(&suggestion.reason)).filter(|r| !r.is_empty()),
    })
}

fn validate_coaching(suggestion: &CoachSuggestion) -> Result<Coaching, &'static str> {
    let summary = clip(&suggestion.summary);
    if summary.is_empty() {
        return Err("empty summary");
    }
    let list = |items: &[String]| -> Vec<String> {
        items
            .iter()
            .map(|s| clip(s))
            .filter(|s| !s.is_empty())
            .take(MAX_LIST)
            .collect()
    };
    Ok(Coaching {
        summary,
        skip: list(&suggestion.skip),
        focus: list(&suggestion.focus),
        source: "llm".into(),
    })
}

/// Trim, collapse whitespace and cap length, cutting at a character boundary.
fn clip(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= MAX_TEXT {
        collapsed
    } else {
        let cut: String = collapsed.chars().take(MAX_TEXT - 1).collect();
        format!("{cut}…")
    }
}

/// Where to focus when learning a skill, for the few skills where generic advice is weak.
const FOCUS_HINTS: &[(&str, &[&str])] = &[
    (
        "Rust",
        &[
            "ownership and borrowing",
            "traits and generics",
            "error handling with Result and ?",
            "async with tokio",
        ],
    ),
    (
        "Elixir",
        &[
            "pattern matching",
            "processes and OTP supervisors",
            "immutability and pipelines",
        ],
    ),
    (
        "Kubernetes",
        &[
            "pods, deployments and services",
            "config and secrets",
            "debugging with kubectl",
        ],
    ),
    (
        "PostgreSQL",
        &["indexes and EXPLAIN", "JSONB", "transactions and locking"],
    ),
];

pub fn fallback_coaching(step: &Step) -> Coaching {
    let level = step.to.get();
    let mut summary = format!(
        "Reach level {level} in {}: about {} hours.",
        step.skill, step.hours
    );
    let mut skip = Vec::new();
    if let Some(transfer) = &step.transfer {
        summary.push_str(&format!(
            " Your {} saves about {}%.",
            transfer.from, transfer.saves_percent
        ));
        skip.push(format!(
            "concepts you already use in {}; skim them and spend the time on differences",
            transfer.from
        ));
    }
    let key = normalize(&step.skill);
    let focus = FOCUS_HINTS
        .iter()
        .find(|(skill, _)| normalize(skill) == key)
        .map_or_else(
            || {
                vec![
                    format!("the core concepts of {}", step.skill),
                    format!("a small project that uses {}", step.skill),
                    "reading idiomatic code from a well-known project".to_owned(),
                ]
            },
            |(_, hints)| hints.iter().map(|h| (*h).to_owned()).collect(),
        );
    Coaching {
        summary,
        skip,
        focus,
        source: "fallback".into(),
    }
}

fn goal_prompt(graph: &SkillGraph, known: &[String], goal: &Goal) -> Prompt {
    let mut names: Vec<&str> = graph.iter().map(|s| s.name.as_str()).collect();
    names.sort_unstable();
    let kind = match goal {
        Goal::Role { .. } => "a role",
        Goal::Project { .. } => "a project",
        Goal::Stack { .. } => "a stack",
    };
    Prompt {
        system: "You map a developer's goal to the skills it needs. Answer with one JSON \
                 object and nothing else."
            .into(),
        user: format!(
            "Goal ({kind}): {goal}\n\
             Skills the developer already has: {known}\n\n\
             Choose at most {MAX_GOAL_SKILLS} skills this goal needs, mostly from this list: \
             {names}.\n\
             You may also use a language or framework named in the goal even if it is not \
             in the list. Give the level needed, from 1 (aware) to 5 (expert), and a short \
             reason. Include skills the developer already has if the goal needs them; the \
             service works out the gap.\n\n\
             Answer as: {{\"skills\": [{{\"name\": \"...\", \"level\": 3, \"reason\": \"...\"}}]}}",
            goal = goal.text(),
            known = if known.is_empty() {
                "none listed".to_owned()
            } else {
                known.join(", ")
            },
            names = names.join(", "),
        ),
        max_tokens: 800,
    }
}

fn coach_prompt(profile: &Profile, todo: &[&Step]) -> Prompt {
    let known = profile
        .skills
        .iter()
        .map(|s| format!("{} ({})", s.skill, s.level.get()))
        .collect::<Vec<_>>()
        .join(", ");
    let steps = todo
        .iter()
        .map(|s| {
            format!(
                "- {}: level {} to {}, {} hours{}",
                s.skill,
                s.from.map_or(0, Level::get),
                s.to.get(),
                s.hours,
                s.transfer
                    .as_ref()
                    .map(|t| format!(", knows {} already", t.from))
                    .unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    Prompt {
        system: "You are a senior engineer coaching a developer through a learning path. Be \
                 concrete and brief. Answer with one JSON object and nothing else."
            .into(),
        user: format!(
            "Developer: {years} years of experience. Knows: {known}.\nGoal: {goal}\n\n\
             Steps:\n{steps}\n\n\
             For each step, write a one-sentence summary of how to approach it given what \
             they know, up to {MAX_LIST} things they can skip because they already know them, \
             and up to {MAX_LIST} things to focus on.\n\n\
             Answer as: {{\"steps\": [{{\"skill\": \"...\", \"summary\": \"...\", \"skip\": \
             [\"...\"], \"focus\": [\"...\"]}}]}}",
            years = profile.years_experience,
            goal = profile.goal.text(),
        ),
        max_tokens: 2000,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;

    use super::*;
    use crate::llm::{Llm, LlmError, Unconfigured};

    /// Replays canned replies, in order.
    struct Scripted(Mutex<Vec<Result<String, LlmError>>>);

    #[async_trait]
    impl Llm for Scripted {
        async fn complete(&self, _prompt: &Prompt) -> Result<String, LlmError> {
            let mut replies = self.0.lock().expect("lock");
            if replies.is_empty() {
                Err(LlmError::NotConfigured)
            } else {
                replies.remove(0)
            }
        }

        fn describe(&self) -> String {
            "scripted".into()
        }
    }

    fn agent(replies: Vec<Result<String, LlmError>>) -> Agent {
        Agent::new(Arc::new(Scripted(Mutex::new(replies))))
    }

    fn graph() -> SkillGraph {
        SkillGraph::embedded().expect("embedded graph is valid")
    }

    #[tokio::test]
    async fn uses_validated_llm_skills() {
        let reply = r#"{"skills":[
            {"name":"Rust","level":4,"reason":"the language"},
            {"name":"postgres","level":3,"reason":"alias, not a graph name"},
            {"name":"PostgreSQL","level":3,"reason":"storage"},
            {"name":"Quantum Basket Weaving","level":2,"reason":"invented"},
            {"name":"Docker","level":9,"reason":"bad level"}
        ]}"#;
        let goal = Goal::Role {
            title: "Rust backend engineer".into(),
        };
        let (targets, report) = agent(vec![Ok(reply.into())])
            .resolve_goal(&graph(), &[], &goal)
            .await;
        let names: Vec<_> = targets.iter().map(|t| t.skill.as_str()).collect();
        assert_eq!(names, ["Rust", "PostgreSQL"]);
        assert_eq!(report.source, Source::Llm);
        assert_eq!(report.rejected.len(), 3);
    }

    #[tokio::test]
    async fn falls_back_to_rules_when_the_llm_fails() {
        let goal = Goal::Stack {
            name: "Kubernetes".into(),
        };
        let (targets, report) = Agent::new(Arc::new(Unconfigured))
            .resolve_goal(&graph(), &[], &goal)
            .await;
        assert_eq!(targets[0].skill, "Kubernetes");
        assert_eq!(report.source, Source::Fallback);
        assert!(report.fallback_reason.is_some());
    }

    #[tokio::test]
    async fn falls_back_when_the_reply_is_not_json() {
        let goal = Goal::Stack {
            name: "Rust".into(),
        };
        let (targets, report) = agent(vec![Ok("Learn Rust, obviously!".into())])
            .resolve_goal(&graph(), &[], &goal)
            .await;
        assert_eq!(targets[0].skill, "Rust");
        assert_eq!(report.source, Source::Fallback);
    }

    #[tokio::test]
    async fn stack_goal_always_contains_the_stack() {
        let goal = Goal::Stack {
            name: "Rust".into(),
        };
        let reply = r#"{"skills":[{"name":"Linux","level":3,"reason":"tooling"}]}"#;
        let (targets, report) = agent(vec![Ok(reply.into())])
            .resolve_goal(&graph(), &[], &goal)
            .await;
        assert_eq!(targets[0].skill, "Rust");
        assert_eq!(report.source, Source::Mixed);
    }

    #[test]
    fn clip_caps_long_text_on_a_char_boundary() {
        let long = "ğ".repeat(500);
        let clipped = clip(&long);
        assert_eq!(clipped.chars().count(), MAX_TEXT);
        assert!(clipped.ends_with('…'));
    }
}
