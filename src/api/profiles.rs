//! Skill profile: create, read, update and delete.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use uuid::Uuid;

use super::error::{ApiError, ApiResult};
use crate::{
    AppState, goal,
    profile::{Goal, Profile, SkillLevel},
};

#[derive(Debug, Deserialize)]
pub struct NewProfile {
    pub name: String,
    #[serde(default)]
    pub years_experience: u8,
    #[serde(default)]
    pub skills: Vec<SkillLevel>,
    pub goal: Goal,
}

#[derive(Debug, Deserialize)]
pub struct ProfileChanges {
    pub name: Option<String>,
    pub years_experience: Option<u8>,
    pub skills: Option<Vec<SkillLevel>>,
}

pub async fn create(
    State(state): State<AppState>,
    Json(input): Json<NewProfile>,
) -> ApiResult<(StatusCode, Json<Profile>)> {
    if input.name.trim().is_empty() {
        return Err(ApiError::BadRequest("name must not be empty".into()));
    }
    let profile = Profile {
        id: Uuid::new_v4(),
        name: input.name.trim().to_owned(),
        years_experience: input.years_experience,
        skills: canonical_skills(&state, input.skills),
        targets: goal::resolve_by_rules(&state.graph, &input.goal),
        goal: input.goal,
        excluded: Vec::new(),
        path: None,
    };
    state.store.insert(profile.clone()).await?;
    Ok((StatusCode::CREATED, Json(profile)))
}

pub async fn list(State(state): State<AppState>) -> Json<Vec<Profile>> {
    Json(state.store.list().await)
}

pub async fn get(State(state): State<AppState>, Path(id): Path<Uuid>) -> ApiResult<Json<Profile>> {
    state
        .store
        .get(id)
        .await
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("profile {id}")))
}

pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(changes): Json<ProfileChanges>,
) -> ApiResult<Json<Profile>> {
    let skills = changes.skills.map(|s| canonical_skills(&state, s));
    state
        .store
        .update(id, |profile| {
            if let Some(name) = changes.name {
                profile.name = name;
            }
            if let Some(years) = changes.years_experience {
                profile.years_experience = years;
            }
            if let Some(skills) = skills {
                profile.skills = skills;
            }
            profile.clone()
        })
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::NotFound(format!("profile {id}")))
}

pub async fn delete(State(state): State<AppState>, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    if state.store.remove(id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound(format!("profile {id}")))
    }
}

/// Spell graph skills the way the graph does ("nodejs" becomes "Node.js") and merge
/// duplicates, keeping the highest level.
fn canonical_skills(state: &AppState, skills: Vec<SkillLevel>) -> Vec<SkillLevel> {
    let mut merged: Vec<SkillLevel> = Vec::with_capacity(skills.len());
    for SkillLevel { skill, level } in skills {
        let name = state
            .graph
            .find(&skill)
            .map_or_else(|| skill.trim().to_owned(), |s| s.name.clone());
        match merged.iter_mut().find(|s| s.skill == name) {
            Some(existing) => existing.level = existing.level.max(level),
            None => merged.push(SkillLevel { skill: name, level }),
        }
    }
    merged
}
