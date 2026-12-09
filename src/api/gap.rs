//! Goal and gap analysis endpoints.

use axum::{
    Json,
    extract::{Path, State},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::error::{ApiError, ApiJson, ApiResult};
use crate::{
    AppState,
    agent::AgentReport,
    gap,
    gap::GapReport,
    path::PathChange,
    profile::{Goal, Level, TargetOrigin, TargetSkill},
    skills::normalize,
};

/// The new gap, and how the learning path changed with it (if there is one).
#[derive(Debug, Serialize)]
pub struct GapResponse {
    pub gap: GapReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_change: Option<PathChange>,
    /// How the goal was turned into skills, when it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentReport>,
}

impl GapResponse {
    fn after_change(
        graph: &crate::skills::SkillGraph,
        profile: &mut crate::profile::Profile,
    ) -> Self {
        let path_change = profile
            .path
            .is_some()
            .then(|| super::path::replan(graph, profile));
        Self {
            gap: gap::analyze(graph, profile),
            path_change,
            agent: None,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ManualTarget {
    pub skill: String,
    pub level: Level,
}

#[derive(Debug, Default, Deserialize)]
pub struct GapChanges {
    #[serde(default)]
    pub add: Vec<ManualTarget>,
    #[serde(default)]
    pub remove: Vec<String>,
}

/// Set a new goal and work out its target skills.
pub async fn set_goal(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    ApiJson(goal): ApiJson<Goal>,
) -> ApiResult<Json<GapResponse>> {
    if goal.text().trim().is_empty() {
        return Err(ApiError::BadRequest("goal must not be empty".into()));
    }
    let known = state
        .store
        .get(id)
        .await
        .ok_or_else(|| ApiError::NotFound(format!("profile {id}")))?
        .skills
        .into_iter()
        .map(|s| s.skill)
        .collect::<Vec<_>>();
    // The LLM call happens outside the store lock, so a slow LLM doesn't block writes.
    let (targets, report) = state.agent.resolve_goal(&state.graph, &known, &goal).await;
    let graph = state.graph.clone();
    state
        .store
        .update(id, |profile| {
            profile.goal = goal;
            // Hand-added targets survive a goal change; goal-derived ones are replaced.
            profile.targets.retain(|t| t.origin == TargetOrigin::Manual);
            let wanted: Vec<_> = targets
                .into_iter()
                .filter(|t| !profile.is_excluded(&t.skill))
                .collect();
            profile.targets.extend(wanted);
            GapResponse {
                agent: Some(report),
                ..GapResponse::after_change(&graph, profile)
            }
        })
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("profile {id}")))
}

pub async fn get_gap(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<GapReport>> {
    let profile = state
        .store
        .get(id)
        .await
        .ok_or_else(|| ApiError::NotFound(format!("profile {id}")))?;
    Ok(Json(gap::analyze(&state.graph, &profile)))
}

/// Add or remove skills from the gap by hand.
pub async fn change_gap(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    ApiJson(changes): ApiJson<GapChanges>,
) -> ApiResult<Json<GapResponse>> {
    let graph = state.graph.clone();
    state
        .store
        .update(id, |profile| {
            for name in &changes.remove {
                let key = normalize(name);
                profile.targets.retain(|t| normalize(&t.skill) != key);
                if !profile.is_excluded(name) {
                    profile.excluded.push(canonical(&graph, name));
                }
            }
            for ManualTarget { skill, level } in changes.add {
                let skill = canonical(&graph, &skill);
                let key = normalize(&skill);
                profile.excluded.retain(|s| normalize(s) != key);
                profile.targets.retain(|t| normalize(&t.skill) != key);
                profile.targets.push(TargetSkill {
                    skill,
                    level,
                    origin: TargetOrigin::Manual,
                    reason: Some("added by you".into()),
                });
            }
            GapResponse::after_change(&graph, profile)
        })
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("profile {id}")))
}

fn canonical(graph: &crate::skills::SkillGraph, name: &str) -> String {
    graph
        .find(name)
        .map_or_else(|| name.trim().to_owned(), |s| s.name.clone())
}
