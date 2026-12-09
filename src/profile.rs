//! A developer's skill profile and goal, as stored by the service.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::path::LearningPath;

/// Proficiency from 1 (heard of it) to 5 (could teach it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Level(u8);

impl Level {
    pub const MIN: Level = Level(1);
    pub const BASIC: Level = Level(2);
    pub const WORKING: Level = Level(3);
    pub const MAX: Level = Level(5);

    pub fn get(self) -> u8 {
        self.0
    }
}

impl TryFrom<u8> for Level {
    type Error = String;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        if (1..=5).contains(&value) {
            Ok(Level(value))
        } else {
            Err(format!("level must be between 1 and 5, got {value}"))
        }
    }
}

impl From<Level> for u8 {
    fn from(level: Level) -> u8 {
        level.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillLevel {
    /// Skill name. Names from the skill graph are matched loosely; other names are
    /// kept as custom skills.
    pub skill: String,
    pub level: Level,
}

/// What the developer is working towards.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Goal {
    /// A job title, e.g. "Senior backend engineer (Rust)".
    Role { title: String },
    /// A project to deliver, e.g. "real-time dashboard for factory energy data".
    Project { description: String },
    /// A stack to pick up, e.g. "Next.js".
    Stack { name: String },
}

impl Goal {
    pub fn text(&self) -> &str {
        match self {
            Goal::Role { title } => title,
            Goal::Project { description } => description,
            Goal::Stack { name } => name,
        }
    }
}

/// Why a skill is a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetOrigin {
    /// Derived from the goal, by the LLM or by the fallback rules.
    Goal,
    /// Needed because a target skill builds on it.
    Prerequisite,
    /// Added by hand.
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetSkill {
    pub skill: String,
    pub level: Level,
    pub origin: TargetOrigin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: Uuid,
    pub name: String,
    pub years_experience: u8,
    pub skills: Vec<SkillLevel>,
    pub goal: Goal,
    /// Skills the goal calls for, before subtracting what the developer knows.
    #[serde(default)]
    pub targets: Vec<TargetSkill>,
    /// Skills removed by hand. Goal resolution won't add them back.
    #[serde(default)]
    pub excluded: Vec<String>,
    #[serde(default)]
    pub path: Option<LearningPath>,
}

impl Profile {
    /// The developer's current level in a skill, if they have it.
    pub fn level_of(&self, skill: &str) -> Option<Level> {
        let key = crate::skills::normalize(skill);
        self.skills
            .iter()
            .find(|s| crate::skills::normalize(&s.skill) == key)
            .map(|s| s.level)
    }

    /// Record a new level, never lowering an existing one.
    pub fn raise_level(&mut self, skill: &str, level: Level) {
        let key = crate::skills::normalize(skill);
        match self
            .skills
            .iter_mut()
            .find(|s| crate::skills::normalize(&s.skill) == key)
        {
            Some(existing) => existing.level = existing.level.max(level),
            None => self.skills.push(SkillLevel {
                skill: skill.to_owned(),
                level,
            }),
        }
    }

    pub fn is_excluded(&self, skill: &str) -> bool {
        let key = crate::skills::normalize(skill);
        self.excluded
            .iter()
            .any(|s| crate::skills::normalize(s) == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_rejects_out_of_range_values() {
        assert!(serde_json::from_str::<Level>("0").is_err());
        assert!(serde_json::from_str::<Level>("6").is_err());
        assert_eq!(
            serde_json::from_str::<Level>("3").ok(),
            Some(Level::WORKING)
        );
    }

    #[test]
    fn goal_is_tagged_by_kind() {
        let goal: Goal =
            serde_json::from_str(r#"{"kind":"stack","name":"Rust"}"#).expect("valid goal");
        assert_eq!(
            goal,
            Goal::Stack {
                name: "Rust".into()
            }
        );
    }
}
