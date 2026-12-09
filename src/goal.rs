//! Rule-based goal resolution: turn a goal into target skills without an LLM.
//!
//! This is the fallback when the LLM is unavailable, so it has to give a sensible answer
//! on its own: role keywords map to skill sets, and skill names mentioned in the goal
//! are picked up directly.

use crate::{
    profile::{Goal, Level, TargetOrigin, TargetSkill},
    skills::{SkillGraph, normalize},
};

/// Languages people ask for that the starter kit's graph doesn't list.
pub const OFF_GRAPH_LANGUAGES: &[&str] = &[
    "Rust", "Elixir", "Scala", "Swift", "Ruby", "Clojure", "Haskell", "Erlang", "Zig",
];

/// Common short names for graph skills.
const ALIASES: &[(&str, &str)] = &[
    ("js", "JavaScript"),
    ("ts", "TypeScript"),
    ("node", "Node.js"),
    ("react", "React.js"),
    ("vue", "Vue.js"),
    ("next", "Next.js"),
    ("postgres", "PostgreSQL"),
    ("k8s", "Kubernetes"),
    ("gcp", "Google Cloud"),
    ("llm", "AI Engineering"),
    ("llms", "AI Engineering"),
    ("ml", "Machine Learning"),
];

struct RoleTemplate {
    keywords: &'static [&'static str],
    skills: &'static [(&'static str, u8)],
}

const ROLES: &[RoleTemplate] = &[
    RoleTemplate {
        keywords: &["backend", "back-end", "api"],
        skills: &[
            ("REST API", 4),
            ("SQL", 3),
            ("PostgreSQL", 3),
            ("Docker", 3),
            ("Microservices", 2),
            ("Git", 3),
        ],
    },
    RoleTemplate {
        keywords: &["frontend", "front-end", "ui"],
        skills: &[
            ("JavaScript", 4),
            ("TypeScript", 3),
            ("React.js", 3),
            ("HTML", 3),
            ("CSS", 3),
        ],
    },
    RoleTemplate {
        keywords: &["fullstack", "full-stack"],
        skills: &[
            ("TypeScript", 3),
            ("React.js", 3),
            ("Node.js", 3),
            ("REST API", 3),
            ("PostgreSQL", 3),
        ],
    },
    RoleTemplate {
        keywords: &["devops", "platform", "sre", "infrastructure", "cloud"],
        skills: &[
            ("Docker", 4),
            ("Kubernetes", 3),
            ("Terraform", 3),
            ("Linux", 3),
            ("GitHub Actions", 3),
            ("AWS", 3),
        ],
    },
    RoleTemplate {
        keywords: &["data", "analytics", "etl"],
        skills: &[
            ("Python", 4),
            ("SQL", 4),
            ("Data Engineering", 3),
            ("Pandas", 3),
        ],
    },
    RoleTemplate {
        keywords: &["ai", "llm", "rag", "agentic", "genai"],
        skills: &[
            ("AI Engineering", 3),
            ("Prompt Engineering", 3),
            ("RAG", 3),
            ("OpenAI API", 2),
            ("Python", 3),
        ],
    },
    RoleTemplate {
        keywords: &["mobile", "ios", "android", "app"],
        skills: &[("Mobile", 3), ("React Native", 3), ("Firebase", 2)],
    },
    RoleTemplate {
        keywords: &["qa", "test", "testing", "quality"],
        skills: &[
            ("QA", 3),
            ("Automation Testing", 3),
            ("Playwright", 3),
            ("Postman", 2),
        ],
    },
    RoleTemplate {
        keywords: &["manager", "management", "delivery", "lead", "scrum"],
        skills: &[
            ("Agile", 3),
            ("Scrum", 3),
            ("Project Management", 3),
            ("Jira", 2),
        ],
    },
];

const SENIOR_WORDS: &[&str] = &["senior", "lead", "principal", "staff", "expert"];

/// Target skills for `goal`, worked out by keyword rules alone.
pub fn resolve_by_rules(graph: &SkillGraph, goal: &Goal) -> Vec<TargetSkill> {
    let words = words(goal.text());
    let senior = words.iter().any(|w| SENIOR_WORDS.contains(&w.as_str()));
    let bump = |level: u8| level_or_working(level + u8::from(senior));
    let mut targets: Vec<TargetSkill> = Vec::new();
    let mut add = |skill: String, level: Level, reason: String| {
        let key = normalize(&skill);
        match targets.iter_mut().find(|t| normalize(&t.skill) == key) {
            Some(existing) => existing.level = existing.level.max(level),
            None => targets.push(TargetSkill {
                skill,
                level,
                origin: TargetOrigin::Goal,
                reason: Some(reason),
            }),
        }
    };

    // A stack goal is one skill, named directly.
    if let Goal::Stack { name } = goal {
        let skill = graph
            .find(name)
            .map_or_else(|| name.trim().to_owned(), |s| s.name.clone());
        add(skill, Level::WORKING, "the stack you want to learn".into());
        return targets;
    }

    // Skills named in the goal text, by their graph name, an alias or as an off-graph language.
    for skill in mentioned_skills(graph, &words) {
        add(skill, bump(3), "named in your goal".into());
    }

    // Skill sets for the kind of role the goal describes.
    for role in ROLES {
        if let Some(keyword) = role.keywords.iter().find(|k| words.contains(&normalize(k))) {
            for (skill, level) in role.skills {
                add(
                    (*skill).to_owned(),
                    bump(*level),
                    format!("usual for {keyword} work"),
                );
            }
        }
    }
    targets
}

/// Graph skills and off-graph languages that `words` mention, in canonical spelling.
fn mentioned_skills(graph: &SkillGraph, words: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    let mut push = |name: String| {
        if !found.contains(&name) {
            found.push(name);
        }
    };
    let pairs = words.windows(2).map(|w| format!("{}{}", w[0], w[1]));
    for candidate in words.iter().cloned().chain(pairs) {
        if let Some(skill) = graph.find(&candidate) {
            push(skill.name.clone());
        } else if let Some((_, target)) = ALIASES.iter().find(|(alias, _)| *alias == candidate) {
            push((*target).to_owned());
        } else if let Some(lang) = OFF_GRAPH_LANGUAGES
            .iter()
            .find(|lang| normalize(lang) == candidate)
        {
            push((*lang).to_owned());
        }
    }
    found
}

/// Split into normalized words: "Senior Backend (Rust/Node.js)" gives
/// ["senior", "backend", "rust", "nodejs"].
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '/' | ',' | '(' | ')' | ';' | ':'))
        .map(normalize)
        .filter(|w| !w.is_empty())
        .collect()
}

fn level_or_working(value: u8) -> Level {
    Level::try_from(value.min(Level::MAX.get())).unwrap_or(Level::WORKING)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph() -> SkillGraph {
        SkillGraph::embedded().expect("embedded graph is valid")
    }

    fn names(targets: &[TargetSkill]) -> Vec<&str> {
        targets.iter().map(|t| t.skill.as_str()).collect()
    }

    #[test]
    fn stack_goal_targets_that_one_skill() {
        let goal = Goal::Stack {
            name: "nextjs".into(),
        };
        assert_eq!(names(&resolve_by_rules(&graph(), &goal)), ["Next.js"]);
    }

    #[test]
    fn stack_goal_outside_the_graph_is_kept_as_custom_skill() {
        let goal = Goal::Stack {
            name: "Rust".into(),
        };
        assert_eq!(names(&resolve_by_rules(&graph(), &goal)), ["Rust"]);
    }

    #[test]
    fn role_goal_combines_named_skills_and_role_template() {
        let goal = Goal::Role {
            title: "Senior backend engineer (Rust, Kubernetes)".into(),
        };
        let targets = resolve_by_rules(&graph(), &goal);
        let names = names(&targets);
        assert!(names.contains(&"Rust"));
        assert!(names.contains(&"Kubernetes"));
        assert!(names.contains(&"REST API"));
        // "Senior" raises every level by one.
        let rest = targets
            .iter()
            .find(|t| t.skill == "REST API")
            .expect("REST API is a target");
        assert_eq!(rest.level, Level::MAX);
    }

    #[test]
    fn two_word_skills_and_aliases_are_found() {
        let goal = Goal::Project {
            description: "React Native app on k8s".into(),
        };
        let names = names(&resolve_by_rules(&graph(), &goal)).join(",");
        assert!(names.contains("React Native"), "{names}");
        assert!(names.contains("Kubernetes"), "{names}");
    }
}
