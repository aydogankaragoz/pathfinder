//! Learning paths: ordered steps that close the gap between a profile and its goal,
//! and progress through them.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{
    gap::{GapReport, Transfer},
    profile::Level,
    skills::{SkillGraph, SkillId, normalize},
};

/// Hours to get from nothing to working level (3), by how specific the skill is.
const HOURS_OFF_GRAPH: u32 = 60;
const HOURS_ROOT: u32 = 50;
const HOURS_CHILD: u32 = 35;
const HOURS_LEAF: u32 = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Todo,
    Done,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Coaching {
    pub summary: String,
    pub skip: Vec<String>,
    pub focus: Vec<String>,
    /// `llm` or `fallback`.
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub skill: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_id: Option<SkillId>,
    pub from: Option<Level>,
    pub to: Level,
    pub hours: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer: Option<Transfer>,
    pub status: StepStatus,
    #[serde(default)]
    pub minutes_spent: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coaching: Option<Coaching>,
}

impl Step {
    pub fn minutes_left(&self) -> u32 {
        match self.status {
            StepStatus::Done => 0,
            StepStatus::Todo => (self.hours * 60).saturating_sub(self.minutes_spent),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LearningPath {
    pub steps: Vec<Step>,
    /// Bumped every time the path is rebuilt.
    pub version: u32,
    /// Unix seconds of the last study session, for catching up after missed days.
    #[serde(default)]
    pub last_session_at: Option<u64>,
}

/// What a rebuild changed, so the developer isn't surprised.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PathChange {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub retimed: Vec<String>,
    pub kept_done: Vec<String>,
}

impl PathChange {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.retimed.is_empty()
    }
}

/// Estimated hours to go from `from` to `to`, before any transfer discount.
pub fn base_hours(graph: &SkillGraph, skill: &str, from: Option<Level>, to: Level) -> u32 {
    let per_working_level = match graph.find(skill) {
        None => HOURS_OFF_GRAPH,
        Some(node) => match graph.depth(node.id) {
            0 => HOURS_ROOT,
            1 => HOURS_CHILD,
            _ => HOURS_LEAF,
        },
    };
    let levels = u32::from(to.get().saturating_sub(from.map_or(0, Level::get)));
    (per_working_level * levels).div_ceil(3).max(1)
}

/// Steps for every missing skill: prerequisites first (graph depth), then the order the
/// gap report gives.
pub fn plan(graph: &SkillGraph, gap: &GapReport) -> Vec<Step> {
    let mut steps: Vec<Step> = gap
        .missing
        .iter()
        .map(|item| {
            let base = base_hours(graph, &item.skill, item.current, item.target);
            let saves = item
                .transfer
                .as_ref()
                .map_or(0, |t| u32::from(t.saves_percent));
            Step {
                skill: item.skill.clone(),
                graph_id: item.graph_id,
                from: item.current,
                to: item.target,
                hours: (base * (100 - saves.min(90))).div_ceil(100).max(1),
                transfer: item.transfer.clone(),
                status: StepStatus::Todo,
                minutes_spent: 0,
                coaching: None,
            }
        })
        .collect();
    // Stable: same-depth steps keep the gap's order, and a parent always sorts before its child.
    steps.sort_by_key(|step| step.graph_id.map_or(0, |id| graph.depth(id)));
    steps
}

/// Replace `old` with freshly planned steps, keeping done steps and time already spent.
pub fn rebuild(old: Option<&LearningPath>, planned: Vec<Step>) -> (LearningPath, PathChange) {
    let Some(old) = old else {
        let change = PathChange {
            added: planned.iter().map(|s| s.skill.clone()).collect(),
            ..PathChange::default()
        };
        return (
            LearningPath {
                steps: planned,
                version: 1,
                last_session_at: None,
            },
            change,
        );
    };

    let find_old = |skill: &str| {
        let key = normalize(skill);
        old.steps.iter().find(|s| normalize(&s.skill) == key)
    };
    let mut change = PathChange::default();

    // Done steps stay, first, as a record of what has been learned.
    let mut steps: Vec<Step> = old
        .steps
        .iter()
        .filter(|s| s.status == StepStatus::Done)
        .cloned()
        .collect();
    change.kept_done = steps.iter().map(|s| s.skill.clone()).collect();

    for mut step in planned {
        if steps
            .iter()
            .any(|s| normalize(&s.skill) == normalize(&step.skill))
        {
            continue;
        }
        match find_old(&step.skill) {
            Some(previous) => {
                if previous.hours != step.hours || previous.to != step.to {
                    change.retimed.push(step.skill.clone());
                }
                step.minutes_spent = previous.minutes_spent;
                step.coaching = previous.coaching.clone();
            }
            None => change.added.push(step.skill.clone()),
        }
        steps.push(step);
    }

    change.removed = old
        .steps
        .iter()
        .filter(|s| s.status == StepStatus::Todo)
        .filter(|s| {
            !steps
                .iter()
                .any(|n| normalize(&n.skill) == normalize(&s.skill))
        })
        .map(|s| s.skill.clone())
        .collect();

    (
        LearningPath {
            steps,
            version: old.version + 1,
            last_session_at: old.last_session_at,
        },
        change,
    )
}

#[derive(Debug, Clone, Serialize)]
pub struct StepSummary {
    pub skill: String,
    pub to: Level,
    pub hours: u32,
    pub minutes_left: u32,
}

impl From<&Step> for StepSummary {
    fn from(step: &Step) -> Self {
        Self {
            skill: step.skill.clone(),
            to: step.to,
            hours: step.hours,
            minutes_left: step.minutes_left(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub version: u32,
    pub done: usize,
    pub total: usize,
    pub percent: u8,
    pub hours_total: u32,
    pub hours_left: u32,
    pub current: Option<StepSummary>,
    pub after_that: Option<StepSummary>,
    pub finished: bool,
}

impl LearningPath {
    pub fn progress(&self) -> Progress {
        let total = self.steps.len();
        let done = self
            .steps
            .iter()
            .filter(|s| s.status == StepStatus::Done)
            .count();
        let hours_total: u32 = self.steps.iter().map(|s| s.hours).sum();
        let minutes_left: u32 = self.steps.iter().map(Step::minutes_left).sum();
        let mut todo = self.steps.iter().filter(|s| s.status == StepStatus::Todo);
        let percent = if hours_total == 0 {
            100
        } else {
            let done_minutes = (hours_total * 60).saturating_sub(minutes_left);
            u8::try_from(done_minutes * 100 / (hours_total * 60)).unwrap_or(100)
        };
        Progress {
            version: self.version,
            done,
            total,
            percent,
            hours_total,
            hours_left: minutes_left.div_ceil(60),
            current: todo.next().map(StepSummary::from),
            after_that: todo.next().map(StepSummary::from),
            finished: done == total,
        }
    }

    pub fn step_mut(&mut self, skill: &str) -> Option<&mut Step> {
        let key = normalize(skill);
        self.steps.iter_mut().find(|s| normalize(&s.skill) == key)
    }

    pub fn current_step(&self) -> Option<&Step> {
        self.steps.iter().find(|s| s.status == StepStatus::Todo)
    }

    pub fn touch(&mut self) {
        self.last_session_at = Some(now_unix());
    }
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gap::GapItem, profile::TargetOrigin};

    fn graph() -> SkillGraph {
        SkillGraph::embedded().expect("embedded graph is valid")
    }

    fn level(n: u8) -> Level {
        Level::try_from(n).expect("valid level")
    }

    fn gap(items: &[(&str, Option<u8>, u8)]) -> GapReport {
        let graph = graph();
        GapReport {
            goal: "test".into(),
            missing: items
                .iter()
                .map(|(skill, from, to)| GapItem {
                    skill: (*skill).into(),
                    graph_id: graph.find(skill).map(|s| s.id),
                    current: from.map(level),
                    target: level(*to),
                    origin: TargetOrigin::Goal,
                    reason: None,
                    transfer: None,
                })
                .collect(),
            already_covered: vec![],
            excluded: vec![],
        }
    }

    fn names(steps: &[Step]) -> Vec<&str> {
        steps.iter().map(|s| s.skill.as_str()).collect()
    }

    #[test]
    fn effort_scales_with_levels_and_specificity() {
        let graph = graph();
        assert_eq!(base_hours(&graph, "JavaScript", None, level(3)), 50);
        assert_eq!(base_hours(&graph, "Next.js", Some(level(2)), level(3)), 9);
        assert_eq!(base_hours(&graph, "Rust", None, level(3)), 60);
    }

    #[test]
    fn plans_parents_before_children() {
        let steps = plan(
            &graph(),
            &gap(&[("Next.js", None, 3), ("JavaScript", None, 3)]),
        );
        assert_eq!(names(&steps), ["JavaScript", "Next.js"]);
    }

    #[test]
    fn rebuild_keeps_done_steps_and_reports_changes() {
        let graph = graph();
        let first = plan(
            &graph,
            &gap(&[("Docker", None, 3), ("Kubernetes", None, 3)]),
        );
        let (mut path, change) = rebuild(None, first);
        assert_eq!(change.added, ["Docker", "Kubernetes"]);

        path.step_mut("Docker").expect("Docker step").status = StepStatus::Done;
        path.step_mut("Kubernetes")
            .expect("Kubernetes step")
            .minutes_spent = 90;

        let second = plan(
            &graph,
            &gap(&[("Kubernetes", None, 4), ("Terraform", None, 3)]),
        );
        let (path, change) = rebuild(Some(&path), second);
        assert_eq!(names(&path.steps), ["Docker", "Kubernetes", "Terraform"]);
        assert_eq!(change.kept_done, ["Docker"]);
        assert_eq!(change.added, ["Terraform"]);
        assert_eq!(change.retimed, ["Kubernetes"]);
        assert!(change.removed.is_empty());
        assert_eq!(path.steps[1].minutes_spent, 90);
        assert_eq!(path.version, 2);
    }

    #[test]
    fn progress_points_at_current_and_next_step() {
        let steps = plan(&graph(), &gap(&[("Docker", None, 3), ("Linux", None, 3)]));
        let (mut path, _) = rebuild(None, steps);
        path.steps[0].status = StepStatus::Done;
        let progress = path.progress();
        assert_eq!((progress.done, progress.total), (1, 2));
        assert_eq!(progress.current.map(|s| s.skill), Some("Linux".into()));
        assert!(progress.after_that.is_none());
        assert_eq!(progress.percent, 50);
    }
}
