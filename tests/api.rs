//! End-to-end tests through the HTTP router: the five core capabilities, with a
//! scripted LLM in place of the real one.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode},
};
use http_body_util::BodyExt;
use pathfinder::{
    AppState, build_router,
    llm::{Llm, LlmError, Prompt},
    skills::SkillGraph,
    store::Store,
};
use serde_json::{Value, json};
use tower::ServiceExt;

/// Answers each prompt with the next canned reply; fails once they run out.
struct Scripted(Mutex<Vec<Result<String, LlmError>>>);

#[async_trait]
impl Llm for Scripted {
    async fn complete(&self, _prompt: &Prompt) -> Result<String, LlmError> {
        let mut replies = self.0.lock().expect("lock");
        if replies.is_empty() {
            Err(LlmError::Http {
                status: 503,
                detail: "script exhausted".into(),
            })
        } else {
            replies.remove(0)
        }
    }

    fn describe(&self) -> String {
        "scripted".into()
    }
}

fn app(replies: Vec<Result<String, LlmError>>) -> Router {
    let graph = SkillGraph::embedded().expect("embedded graph is valid");
    let llm = Arc::new(Scripted(Mutex::new(replies)));
    build_router(AppState::new(graph, Store::in_memory(), llm))
}

async fn call(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .expect("valid request");
    let response = app.clone().oneshot(request).await.expect("router answers");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("JSON body")
    };
    (status, value)
}

fn skills_of(list: &Value, field: &str) -> Vec<String> {
    list.as_array()
        .expect("array")
        .iter()
        .map(|item| item[field].as_str().expect("string").to_owned())
        .collect()
}

fn new_profile() -> Value {
    json!({
        "name": "Aydogan",
        "years_experience": 15,
        "skills": [
            { "skill": "python", "level": 5 },
            { "skill": "SQL", "level": 4 },
            { "skill": "Docker", "level": 4 },
            { "skill": "C++", "level": 3 }
        ],
        "goal": { "kind": "role", "title": "Backend engineer building Rust services on Kubernetes" }
    })
}

const GOAL_REPLY: &str = r#"{"skills":[
    {"name":"Rust","level":4,"reason":"main language of the role"},
    {"name":"Kubernetes","level":3,"reason":"where the services run"},
    {"name":"PostgreSQL","level":3,"reason":"typical storage"},
    {"name":"Made Up Skill","level":3,"reason":"not real"}
]}"#;

const COACH_REPLY: &str = r#"{"steps":[
    {"skill":"Rust","summary":"Use your C++ memory model, then fight the borrow checker on small CLIs.","skip":["what a pointer is"],"focus":["ownership","traits"]},
    {"skill":"Kubernetes","summary":"Your Docker images are the starting point; learn deployments next.","skip":["building images"],"focus":["deployments","services"]}
]}"#;

#[tokio::test]
async fn full_flow_covers_the_five_core_capabilities() {
    let app = app(vec![Ok(GOAL_REPLY.into()), Ok(COACH_REPLY.into())]);

    // 1. Skill profile, with the goal resolved by the LLM.
    let (status, created) = call(&app, Method::POST, "/profiles", Some(new_profile())).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["agent"]["source"], "llm");
    assert_eq!(
        created["agent"]["rejected"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        created["skills"][0]["skill"], "Python",
        "names are made canonical"
    );
    let id = created["id"].as_str().expect("id").to_owned();

    // 2. Gap analysis: prerequisites added, known skills credited.
    let (status, gap) = call(&app, Method::GET, &format!("/profiles/{id}/gap"), None).await;
    assert_eq!(status, StatusCode::OK);
    let missing = skills_of(&gap["missing"], "skill");
    assert!(missing.contains(&"Rust".to_owned()));
    assert!(
        missing.contains(&"DevOps".to_owned()),
        "Kubernetes needs DevOps"
    );
    let postgres = gap["missing"]
        .as_array()
        .and_then(|m| m.iter().find(|g| g["skill"] == "PostgreSQL"))
        .expect("PostgreSQL is missing");
    assert_eq!(postgres["transfer"]["from"], "SQL");

    // 3. Learning path with hours.
    let (status, built) = call(&app, Method::POST, &format!("/profiles/{id}/path"), None).await;
    assert_eq!(status, StatusCode::OK);
    let steps = skills_of(&built["path"]["steps"], "skill");
    let devops = steps
        .iter()
        .position(|s| s == "DevOps")
        .expect("DevOps step");
    let k8s = steps
        .iter()
        .position(|s| s == "Kubernetes")
        .expect("Kubernetes step");
    assert!(devops < k8s, "prerequisite comes first: {steps:?}");
    assert!(built["progress"]["hours_total"].as_u64().unwrap_or(0) > 0);

    // 5. Agent feature: coaching, from the LLM where it answered and rules elsewhere.
    let (status, coached) = call(
        &app,
        Method::POST,
        &format!("/profiles/{id}/path/coach"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(coached["agent"]["source"], "mixed");
    let rust = coached["path"]["steps"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["skill"] == "Rust"))
        .expect("Rust step");
    assert_eq!(rust["coaching"]["source"], "llm");
    let devops_step = coached["path"]["steps"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["skill"] == "DevOps"))
        .expect("DevOps step");
    assert_eq!(devops_step["coaching"]["source"], "fallback");

    // 4. Progress check: complete the current step, see what's next.
    let first = steps[0].clone();
    let (status, update) = call(
        &app,
        Method::POST,
        &format!("/profiles/{id}/path/steps/{first}/complete"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(update["progress"]["done"], 1);
    assert_eq!(update["progress"]["current"]["skill"], steps[1].as_str());

    // ...and what happens when the path changes.
    let (status, changed) = call(
        &app,
        Method::POST,
        &format!("/profiles/{id}/gap"),
        Some(json!({ "add": [{ "skill": "redis", "level": 3 }], "remove": ["PostgreSQL"] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(changed["path_change"]["added"], json!(["Redis"]));
    assert_eq!(changed["path_change"]["removed"], json!(["PostgreSQL"]));
    assert_eq!(changed["path_change"]["kept_done"], json!([first]));
}

#[tokio::test]
async fn every_agent_call_falls_back_when_the_llm_is_down() {
    let app = app(vec![
        Err(LlmError::Timeout(std::time::Duration::from_secs(20))),
        Ok("I'd rather not answer in JSON today.".into()),
    ]);
    let (status, created) = call(&app, Method::POST, "/profiles", Some(new_profile())).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["agent"]["source"], "fallback");
    assert!(
        created["agent"]["fallback_reason"]
            .as_str()
            .is_some_and(|r| r.contains("timed out"))
    );
    let targets = skills_of(&created["targets"], "skill");
    assert!(
        targets.contains(&"Rust".to_owned()),
        "rules still find Rust: {targets:?}"
    );

    let id = created["id"].as_str().expect("id");
    call(&app, Method::POST, &format!("/profiles/{id}/path"), None).await;
    let (status, coached) = call(
        &app,
        Method::POST,
        &format!("/profiles/{id}/path/coach"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(coached["agent"]["source"], "fallback");
    assert!(
        coached["path"]["steps"]
            .as_array()
            .expect("steps")
            .iter()
            .all(|s| s["coaching"]["source"] == "fallback")
    );
}

#[tokio::test]
async fn bad_input_gets_clear_errors() {
    let app = app(vec![]);
    let (status, _) = call(
        &app,
        Method::POST,
        "/profiles",
        Some(json!({ "name": "X", "skills": [{ "skill": "Go", "level": 7 }], "goal": { "kind": "stack", "name": "Rust" } })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, body) = call(
        &app,
        Method::GET,
        "/profiles/00000000-0000-0000-0000-000000000000/progress",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body["error"].as_str().is_some());
}
