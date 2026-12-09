//! The skill graph from the starter kit: a forest of skills, each with an optional parent.
//!
//! A parent is treated as a prerequisite ("TypeScript" builds on "JavaScript"), and two
//! skills with the same parent are siblings, whose know-how partly transfers.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

const EMBEDDED_GRAPH: &str = include_str!("../data/skills.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SkillId(pub u32);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Skill {
    pub id: SkillId,
    pub name: String,
    pub parent_id: Option<SkillId>,
}

#[derive(Debug, thiserror::Error)]
pub enum GraphError {
    #[error("skill graph is not valid JSON: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("skill {child} points to unknown parent {parent}")]
    UnknownParent { child: String, parent: u32 },
    #[error("skill graph has a cycle through {0}")]
    Cycle(String),
}

#[derive(Debug, Clone)]
pub struct SkillGraph {
    skills: HashMap<SkillId, Skill>,
    by_name: HashMap<String, SkillId>,
}

impl SkillGraph {
    /// The graph shipped with the starter kit, compiled into the binary.
    pub fn embedded() -> Result<Self, GraphError> {
        Self::from_json(EMBEDDED_GRAPH)
    }

    pub fn from_json(json: &str) -> Result<Self, GraphError> {
        let list: Vec<Skill> = serde_json::from_str(json)?;
        let by_name = list
            .iter()
            .map(|skill| (normalize(&skill.name), skill.id))
            .collect();
        let skills: HashMap<_, _> = list.into_iter().map(|skill| (skill.id, skill)).collect();
        let graph = Self { skills, by_name };
        graph.validate()?;
        Ok(graph)
    }

    fn validate(&self) -> Result<(), GraphError> {
        for skill in self.skills.values() {
            if let Some(parent) = skill.parent_id
                && !self.skills.contains_key(&parent)
            {
                return Err(GraphError::UnknownParent {
                    child: skill.name.clone(),
                    parent: parent.0,
                });
            }
            // A chain longer than the graph itself can only be a cycle.
            if self.ancestors(skill.id).count() > self.skills.len() {
                return Err(GraphError::Cycle(skill.name.clone()));
            }
        }
        Ok(())
    }

    pub fn get(&self, id: SkillId) -> Option<&Skill> {
        self.skills.get(&id)
    }

    /// Case- and punctuation-insensitive lookup: "nodejs", "Node.js" and "node js" all match.
    pub fn find(&self, name: &str) -> Option<&Skill> {
        self.by_name
            .get(&normalize(name))
            .and_then(|id| self.skills.get(id))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Skill> {
        self.skills.values()
    }

    pub fn len(&self) -> usize {
        self.skills.len()
    }

    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }

    /// Parent, grandparent, ... nearest first.
    pub fn ancestors(&self, id: SkillId) -> impl Iterator<Item = &Skill> {
        let mut next = self.get(id).and_then(|skill| skill.parent_id);
        let mut steps = 0;
        let limit = self.skills.len() + 2;
        std::iter::from_fn(move || {
            steps += 1;
            if steps > limit {
                return None;
            }
            let skill = self.get(next?)?;
            next = skill.parent_id;
            Some(skill)
        })
    }

    /// Number of ancestors: 0 for a root skill.
    pub fn depth(&self, id: SkillId) -> usize {
        self.ancestors(id).count()
    }

    /// Other skills with the same parent. Root skills have no siblings.
    pub fn siblings(&self, id: SkillId) -> impl Iterator<Item = &Skill> {
        let parent = self.get(id).and_then(|skill| skill.parent_id);
        self.skills
            .values()
            .filter(move |skill| skill.id != id && parent.is_some() && skill.parent_id == parent)
    }
}

/// Lowercase and drop everything but letters and digits, so names compare loosely.
pub fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric() || *c == '#' || *c == '+')
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph() -> SkillGraph {
        SkillGraph::embedded().expect("embedded graph is valid")
    }

    #[test]
    fn loads_the_starter_kit_graph() {
        assert_eq!(graph().len(), 100);
    }

    #[test]
    fn finds_skills_loosely_by_name() {
        let graph = graph();
        assert_eq!(graph.find("nodejs").map(|s| s.id), Some(SkillId(33)));
        assert_eq!(graph.find("  Node.js ").map(|s| s.id), Some(SkillId(33)));
        assert_eq!(graph.find("c#").map(|s| s.id), Some(SkillId(91)));
        assert!(graph.find("Cobol").is_none());
    }

    #[test]
    fn walks_ancestors_nearest_first() {
        let graph = graph();
        let next = graph.find("Next.js").expect("Next.js exists").id;
        let names: Vec<_> = graph.ancestors(next).map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Node.js", "JavaScript"]);
        assert_eq!(graph.depth(next), 2);
    }

    #[test]
    fn siblings_share_a_parent() {
        let graph = graph();
        let django = graph.find("Django").expect("Django exists").id;
        let siblings: Vec<_> = graph.siblings(django).map(|s| s.name.as_str()).collect();
        assert!(siblings.contains(&"FastAPI"));
        assert!(!siblings.contains(&"Django"));
    }

    #[test]
    fn rejects_cycles_and_dangling_parents() {
        let cycle = r#"[{"id":1,"name":"A","parent_id":2},{"id":2,"name":"B","parent_id":1}]"#;
        assert!(matches!(
            SkillGraph::from_json(cycle),
            Err(GraphError::Cycle(_))
        ));
        let dangling = r#"[{"id":1,"name":"A","parent_id":9}]"#;
        assert!(matches!(
            SkillGraph::from_json(dangling),
            Err(GraphError::UnknownParent { .. })
        ));
    }
}
