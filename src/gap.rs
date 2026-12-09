//! Gap analysis: which target skills the developer is missing, and what they already
//! know that makes some of them cheaper to learn.

use serde::Serialize;

use crate::{
    profile::{Level, Profile, TargetOrigin, TargetSkill},
    skills::{SkillGraph, SkillId, normalize},
};

/// Level a prerequisite needs before the skill built on it can be learned.
const PREREQUISITE_LEVEL: Level = Level::WORKING;

/// Off-graph languages and the graph skills that carry over to them.
const LANGUAGE_TRANSFERS: &[(&str, &str, u8)] = &[
    ("Rust", "C++", 35),
    ("Rust", "Golang", 20),
    ("Rust", "C#", 10),
    ("Scala", "Java", 35),
    ("Swift", "Kotlin", 30),
    ("Swift", "iOS", 25),
    ("Elixir", "Python", 10),
    ("Ruby", "Python", 30),
    ("Ruby", "PHP", 20),
    ("Haskell", "Python", 5),
];

/// Known skill that makes a missing one faster to learn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Transfer {
    pub from: String,
    /// Share of the usual effort you can skip, in percent.
    pub saves_percent: u8,
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GapItem {
    pub skill: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph_id: Option<SkillId>,
    pub current: Option<Level>,
    pub target: Level,
    pub origin: TargetOrigin,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfer: Option<Transfer>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CoveredSkill {
    pub skill: String,
    pub current: Level,
    pub target: Level,
}

#[derive(Debug, Clone, Serialize)]
pub struct GapReport {
    pub goal: String,
    pub missing: Vec<GapItem>,
    pub already_covered: Vec<CoveredSkill>,
    pub excluded: Vec<String>,
}

/// Targets plus their graph prerequisites, without excluded skills. Each prerequisite
/// comes before the first skill that needs it.
pub fn expand_targets(graph: &SkillGraph, profile: &Profile) -> Vec<TargetSkill> {
    let mut expanded: Vec<TargetSkill> = Vec::new();
    for target in profile
        .targets
        .iter()
        .filter(|t| !profile.is_excluded(&t.skill))
    {
        if let Some(skill) = graph.find(&target.skill) {
            let mut chain: Vec<_> = graph.ancestors(skill.id).collect();
            chain.reverse(); // root first
            for ancestor in chain.into_iter().filter(|a| !profile.is_excluded(&a.name)) {
                merge(
                    &mut expanded,
                    TargetSkill {
                        skill: ancestor.name.clone(),
                        level: PREREQUISITE_LEVEL.min(target.level),
                        origin: TargetOrigin::Prerequisite,
                        reason: Some(format!("{} builds on it", skill.name)),
                    },
                );
            }
        }
        merge(&mut expanded, target.clone());
    }
    expanded
}

fn merge(targets: &mut Vec<TargetSkill>, new: TargetSkill) {
    let key = normalize(&new.skill);
    match targets.iter_mut().find(|t| normalize(&t.skill) == key) {
        Some(existing) => {
            existing.level = existing.level.max(new.level);
            // A skill wanted for itself is more than a prerequisite.
            if existing.origin == TargetOrigin::Prerequisite {
                existing.origin = new.origin;
                existing.reason = new.reason;
            }
        }
        None => targets.push(new),
    }
}

pub fn analyze(graph: &SkillGraph, profile: &Profile) -> GapReport {
    let mut missing = Vec::new();
    let mut already_covered = Vec::new();
    for target in expand_targets(graph, profile) {
        let current = profile.level_of(&target.skill);
        match current {
            Some(level) if level >= target.level => already_covered.push(CoveredSkill {
                skill: target.skill,
                current: level,
                target: target.level,
            }),
            _ => missing.push(GapItem {
                graph_id: graph.find(&target.skill).map(|s| s.id),
                transfer: best_transfer(graph, profile, &target.skill),
                skill: target.skill,
                current,
                target: target.level,
                origin: target.origin,
                reason: target.reason,
            }),
        }
    }
    GapReport {
        goal: profile.goal.text().to_owned(),
        missing,
        already_covered,
        excluded: profile.excluded.clone(),
    }
}

/// The known skill (at working level or above) that saves the most effort on `skill`.
pub fn best_transfer(graph: &SkillGraph, profile: &Profile, skill: &str) -> Option<Transfer> {
    let knows = |name: &str| {
        profile
            .level_of(name)
            .is_some_and(|level| level >= Level::WORKING)
    };
    let mut candidates: Vec<Transfer> = Vec::new();

    if let Some(node) = graph.find(skill) {
        for sibling in graph.siblings(node.id).filter(|s| knows(&s.name)) {
            candidates.push(Transfer {
                from: sibling.name.clone(),
                saves_percent: 30,
                why: format!(
                    "{} and {} are both {} skills, so most concepts carry over",
                    sibling.name,
                    node.name,
                    node.parent_id
                        .and_then(|p| graph.get(p))
                        .map_or("related", |p| p.name.as_str())
                ),
            });
        }
        if let Some(child) = graph
            .iter()
            .find(|s| s.parent_id == Some(node.id) && knows(&s.name))
        {
            candidates.push(Transfer {
                from: child.name.clone(),
                saves_percent: 40,
                why: format!(
                    "you already use {} through {}; this fills in the foundations",
                    node.name, child.name
                ),
            });
        }
    }

    let key = normalize(skill);
    for (target, from, saves) in LANGUAGE_TRANSFERS {
        if normalize(target) == key && knows(from) {
            candidates.push(Transfer {
                from: (*from).to_owned(),
                saves_percent: *saves,
                why: format!("concepts from {from} map onto {target}"),
            });
        }
    }
    candidates.into_iter().max_by_key(|t| t.saves_percent)
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::profile::{Goal, SkillLevel};

    fn graph() -> SkillGraph {
        SkillGraph::embedded().expect("embedded graph is valid")
    }

    fn level(n: u8) -> Level {
        Level::try_from(n).expect("valid level")
    }

    fn profile(skills: &[(&str, u8)], targets: &[(&str, u8)]) -> Profile {
        Profile {
            id: Uuid::nil(),
            name: "Test".into(),
            years_experience: 5,
            skills: skills
                .iter()
                .map(|(skill, l)| SkillLevel {
                    skill: (*skill).into(),
                    level: level(*l),
                })
                .collect(),
            goal: Goal::Stack {
                name: "test".into(),
            },
            targets: targets
                .iter()
                .map(|(skill, l)| TargetSkill {
                    skill: (*skill).into(),
                    level: level(*l),
                    origin: TargetOrigin::Goal,
                    reason: None,
                })
                .collect(),
            excluded: vec![],
            path: None,
        }
    }

    #[test]
    fn adds_prerequisites_root_first() {
        let profile = profile(&[], &[("Next.js", 3)]);
        let names: Vec<_> = expand_targets(&graph(), &profile)
            .into_iter()
            .map(|t| t.skill)
            .collect();
        assert_eq!(names, ["JavaScript", "Node.js", "Next.js"]);
    }

    #[test]
    fn known_skills_are_covered_not_missing() {
        let profile = profile(&[("JavaScript", 4), ("Node.js", 2)], &[("Next.js", 3)]);
        let report = analyze(&graph(), &profile);
        let missing: Vec<_> = report.missing.iter().map(|g| g.skill.as_str()).collect();
        assert_eq!(missing, ["Node.js", "Next.js"]);
        assert_eq!(report.already_covered[0].skill, "JavaScript");
    }

    #[test]
    fn excluded_skills_drop_out() {
        let mut profile = profile(&[], &[("Next.js", 3)]);
        profile.excluded.push("javascript".into());
        let missing: Vec<_> = analyze(&graph(), &profile)
            .missing
            .into_iter()
            .map(|g| g.skill)
            .collect();
        assert_eq!(missing, ["Node.js", "Next.js"]);
    }

    #[test]
    fn sibling_framework_transfers() {
        let profile = profile(&[("Python", 5), ("Django", 4)], &[("FastAPI", 3)]);
        let transfer = best_transfer(&graph(), &profile, "FastAPI").expect("a transfer");
        assert_eq!(transfer.from, "Django");
    }

    #[test]
    fn off_graph_language_transfers() {
        let profile = profile(&[("C++", 3)], &[("Rust", 3)]);
        let transfer = best_transfer(&graph(), &profile, "Rust").expect("a transfer");
        assert_eq!(
            (transfer.from.as_str(), transfer.saves_percent),
            ("C++", 35)
        );
    }
}
