//! Learning path and progress endpoints.

use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::error::{ApiError, ApiJson, ApiResult};
use crate::{
    AppState,
    agent::AgentReport,
    gap,
    path::{self, LearningPath, PathChange, Progress, StepStatus, TodayPlan},
    profile::Profile,
    skills::SkillGraph,
};

#[derive(Debug, Serialize)]
pub struct PathResponse {
    pub path: LearningPath,
    pub change: PathChange,
    pub progress: Progress,
}

#[derive(Debug, Serialize)]
pub struct StepUpdate {
    pub message: String,
    pub progress: Progress,
}

#[derive(Debug, Serialize)]
pub struct CoachResponse {
    pub path: LearningPath,
    pub agent: AgentReport,
}

#[derive(Debug, Deserialize)]
pub struct TodayQuery {
    /// Minutes available today. Defaults to 20, the time before a standup.
    #[serde(default = "default_minutes")]
    pub minutes: u32,
}

fn default_minutes() -> u32 {
    20
}

#[derive(Debug, Deserialize)]
pub struct SessionLog {
    pub minutes: u32,
}

/// Re-plan the path from the current gap. Used by every endpoint that changes the gap.
pub fn replan(graph: &SkillGraph, profile: &mut Profile) -> PathChange {
    let report = gap::analyze(graph, profile);
    let (path, change) = path::rebuild(profile.path.as_ref(), path::plan(graph, &report));
    profile.path = Some(path);
    change
}

pub async fn build(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<PathResponse>> {
    let graph = state.graph.clone();
    state
        .store
        .update(id, |profile| {
            let change = replan(&graph, profile);
            let path = profile.path.clone().unwrap_or_default();
            PathResponse {
                progress: path.progress(),
                path,
                change,
            }
        })
        .await?
        .map(Json)
        .ok_or_else(|| not_found(id))
}

/// Ask the agent to coach every unfinished step. Falls back to rule-based tips.
pub async fn coach(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<CoachResponse>> {
    let profile = state.store.get(id).await.ok_or_else(|| not_found(id))?;
    let mut path = profile.path.clone().ok_or_else(no_path)?;
    let version = path.version;
    let report = state.agent.coach(&profile, &mut path).await;

    // Save the tips, unless the path was rebuilt while the LLM was thinking.
    let saved = state
        .store
        .update(id, |stored| match stored.path.as_mut() {
            Some(current) if current.version == version => {
                for step in &mut current.steps {
                    if let Some(coached) = path.steps.iter().find(|s| s.skill == step.skill) {
                        step.coaching = coached.coaching.clone();
                    }
                }
                Ok(current.clone())
            }
            _ => Err(ApiError::BadRequest(
                "the path changed while coaching; try again".into(),
            )),
        })
        .await?
        .ok_or_else(|| not_found(id))??;
    Ok(Json(CoachResponse {
        path: saved,
        agent: report,
    }))
}

pub async fn get(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<LearningPath>> {
    let profile = state.store.get(id).await.ok_or_else(|| not_found(id))?;
    profile.path.map(Json).ok_or_else(no_path)
}

pub async fn progress(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Progress>> {
    let profile = state.store.get(id).await.ok_or_else(|| not_found(id))?;
    let path = profile.path.ok_or_else(no_path)?;
    Ok(Json(path.progress()))
}

/// Today's time-boxed session.
pub async fn today(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<TodayQuery>,
) -> ApiResult<Json<TodayPlan>> {
    if !(5..=480).contains(&query.minutes) {
        return Err(ApiError::BadRequest(
            "minutes must be between 5 and 480".into(),
        ));
    }
    let profile = state.store.get(id).await.ok_or_else(|| not_found(id))?;
    let path = profile.path.ok_or_else(no_path)?;
    path.today(query.minutes, path::now_unix())
        .map(Json)
        .ok_or_else(|| ApiError::BadRequest("the path is finished; set a new goal".into()))
}

/// Mark a step done. The developer's profile now has that skill at the step's level.
pub async fn complete_step(
    State(state): State<AppState>,
    Path((id, skill)): Path<(Uuid, String)>,
) -> ApiResult<Json<StepUpdate>> {
    state
        .store
        .update(id, |profile| {
            let path = profile.path.as_mut().ok_or_else(no_path)?;
            let step = path
                .step_mut(&skill)
                .ok_or_else(|| ApiError::NotFound(format!("step {skill}")))?;
            let message = if step.status == StepStatus::Done {
                format!("{} was already done", step.skill)
            } else {
                step.status = StepStatus::Done;
                format!(
                    "{} done: your profile now lists it at level {}",
                    step.skill,
                    step.to.get()
                )
            };
            let (name, level) = (step.skill.clone(), step.to);
            path.touch();
            let progress = path.progress();
            profile.raise_level(&name, level);
            Ok(StepUpdate { message, progress })
        })
        .await?
        .ok_or_else(|| not_found(id))?
        .map(Json)
}

/// Log study time against the current step.
pub async fn log_session(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    ApiJson(log): ApiJson<SessionLog>,
) -> ApiResult<Json<StepUpdate>> {
    if log.minutes == 0 || log.minutes > 24 * 60 {
        return Err(ApiError::BadRequest(
            "minutes must be between 1 and 1440".into(),
        ));
    }
    state
        .store
        .update(id, |profile| {
            let path = profile.path.as_mut().ok_or_else(no_path)?;
            let skill = path
                .current_step()
                .map(|s| s.skill.clone())
                .ok_or_else(|| ApiError::BadRequest("the path is already finished".into()))?;
            let step = path.step_mut(&skill).ok_or_else(no_path)?;
            step.minutes_spent += log.minutes;
            let message = if step.minutes_left() == 0 {
                format!(
                    "{} minutes on {}: that's the estimate used up. Mark it done when you can work at level {}",
                    log.minutes,
                    step.skill,
                    step.to.get()
                )
            } else {
                format!(
                    "{} minutes on {}, about {} hours to go on this step",
                    log.minutes,
                    step.skill,
                    step.minutes_left().div_ceil(60)
                )
            };
            path.touch();
            Ok(StepUpdate {
                message,
                progress: path.progress(),
            })
        })
        .await?
        .ok_or_else(|| not_found(id))?
        .map(Json)
}

fn not_found(id: Uuid) -> ApiError {
    ApiError::NotFound(format!("profile {id}"))
}

fn no_path() -> ApiError {
    ApiError::NotFound("learning path (POST /profiles/{id}/path to build one)".into())
}
