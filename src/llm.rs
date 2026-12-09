//! A small LLM client: one trait, the Anthropic Messages API behind it, and wrappers for
//! "not configured" and deliberate faults.

use std::{str::FromStr, sync::Arc, time::Duration};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::json;

const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1/messages";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const MAX_ATTEMPTS: u32 = 2;
const RETRY_DELAY: Duration = Duration::from_millis(400);

#[derive(Debug, Clone)]
pub struct Prompt {
    pub system: String,
    pub user: String,
    pub max_tokens: u32,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum LlmError {
    #[error("no LLM configured (set ANTHROPIC_API_KEY)")]
    NotConfigured,
    #[error("LLM call timed out after {0:?}")]
    Timeout(Duration),
    #[error("LLM returned HTTP {status}: {detail}")]
    Http { status: u16, detail: String },
    #[error("could not reach the LLM: {0}")]
    Transport(String),
    #[error("LLM response was not usable: {0}")]
    BadResponse(String),
}

impl LlmError {
    /// Worth another try: rate limits, overload, server errors, timeouts, network blips.
    fn is_transient(&self) -> bool {
        match self {
            LlmError::Timeout(_) | LlmError::Transport(_) => true,
            LlmError::Http { status, .. } => *status == 429 || *status >= 500,
            LlmError::NotConfigured | LlmError::BadResponse(_) => false,
        }
    }
}

#[async_trait]
pub trait Llm: Send + Sync {
    async fn complete(&self, prompt: &Prompt) -> Result<String, LlmError>;
    /// One line for logs and responses, e.g. "anthropic:claude-haiku-5-5".
    fn describe(&self) -> String;
}

pub type SharedLlm = Arc<dyn Llm>;

/// Used when no API key is set. Every call fails, so the fallbacks take over.
pub struct Unconfigured;

#[async_trait]
impl Llm for Unconfigured {
    async fn complete(&self, _prompt: &Prompt) -> Result<String, LlmError> {
        Err(LlmError::NotConfigured)
    }

    fn describe(&self) -> String {
        "none".into()
    }
}

pub struct Anthropic {
    http: reqwest::Client,
    api_key: String,
    model: String,
    url: String,
    timeout: Duration,
}

impl Anthropic {
    pub fn new(api_key: String, model: String, timeout: Duration) -> Result<Self, LlmError> {
        let http = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|err| LlmError::Transport(err.to_string()))?;
        Ok(Self {
            http,
            api_key,
            model,
            url: ANTHROPIC_URL.into(),
            timeout,
        })
    }

    /// Point the client at another endpoint, e.g. a local mock server in tests.
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.url = url.into();
        self
    }

    async fn call_once(&self, prompt: &Prompt) -> Result<String, LlmError> {
        let body = json!({
            "model": self.model,
            "max_tokens": prompt.max_tokens,
            "system": prompt.system,
            "messages": [{ "role": "user", "content": prompt.user }],
        });
        let response = self
            .http
            .post(&self.url)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .json(&body)
            .send()
            .await
            .map_err(|err| {
                if err.is_timeout() {
                    LlmError::Timeout(self.timeout)
                } else {
                    LlmError::Transport(err.without_url().to_string())
                }
            })?;

        let status = response.status();
        if !status.is_success() {
            let detail: String = response
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(200)
                .collect();
            return Err(LlmError::Http {
                status: status.as_u16(),
                detail,
            });
        }

        #[derive(Deserialize)]
        struct Reply {
            content: Vec<Block>,
        }
        #[derive(Deserialize)]
        struct Block {
            #[serde(default)]
            text: String,
        }
        let reply: Reply = response
            .json()
            .await
            .map_err(|err| LlmError::BadResponse(err.to_string()))?;
        let text: String = reply.content.into_iter().map(|b| b.text).collect();
        if text.trim().is_empty() {
            return Err(LlmError::BadResponse("empty reply".into()));
        }
        Ok(text)
    }
}

#[async_trait]
impl Llm for Anthropic {
    async fn complete(&self, prompt: &Prompt) -> Result<String, LlmError> {
        let mut attempt = 1;
        loop {
            match self.call_once(prompt).await {
                Err(err) if err.is_transient() && attempt < MAX_ATTEMPTS => {
                    tracing::warn!(%err, attempt, "LLM call failed, retrying");
                    tokio::time::sleep(RETRY_DELAY * attempt).await;
                    attempt += 1;
                }
                result => return result,
            }
        }
    }

    fn describe(&self) -> String {
        format!("anthropic:{}", self.model)
    }
}

/// Ways to break the LLM on purpose, to show and test the fallbacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultMode {
    #[default]
    None,
    /// Fail with HTTP 503.
    Error,
    /// Hang until the timeout.
    Timeout,
    /// Answer with text that isn't the JSON we asked for.
    Garbage,
}

impl FromStr for FaultMode {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "none" | "off" => Ok(FaultMode::None),
            "error" => Ok(FaultMode::Error),
            "timeout" => Ok(FaultMode::Timeout),
            "garbage" => Ok(FaultMode::Garbage),
            _ => Err(()),
        }
    }
}

/// Wraps a real client and fails in the chosen way instead of calling it.
pub struct Faulty {
    pub inner: SharedLlm,
    pub mode: FaultMode,
    pub timeout: Duration,
}

#[async_trait]
impl Llm for Faulty {
    async fn complete(&self, prompt: &Prompt) -> Result<String, LlmError> {
        match self.mode {
            FaultMode::None => self.inner.complete(prompt).await,
            FaultMode::Error => Err(LlmError::Http {
                status: 503,
                detail: "injected fault (LLM_FAULT=error)".into(),
            }),
            FaultMode::Timeout => {
                tokio::time::sleep(self.timeout).await;
                Err(LlmError::Timeout(self.timeout))
            }
            FaultMode::Garbage => Ok("Sure! Here are some great skills to learn: Rust, \
                more Rust, and a positive attitude."
                .into()),
        }
    }

    fn describe(&self) -> String {
        match self.mode {
            FaultMode::None => self.inner.describe(),
            mode => format!("{} (fault: {mode:?})", self.inner.describe()),
        }
    }
}

/// Pull the JSON object out of an LLM reply, which may wrap it in prose or a code fence.
pub fn extract_json<T: serde::de::DeserializeOwned>(reply: &str) -> Result<T, LlmError> {
    let start = reply.find('{');
    let end = reply.rfind('}');
    let (Some(start), Some(end)) = (start, end) else {
        return Err(LlmError::BadResponse("no JSON object in reply".into()));
    };
    if end < start {
        return Err(LlmError::BadResponse("no JSON object in reply".into()));
    }
    serde_json::from_str(&reply[start..=end])
        .map_err(|err| LlmError::BadResponse(format!("JSON did not match the schema: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize, PartialEq)]
    struct Answer {
        value: u8,
    }

    #[test]
    fn extracts_json_from_a_fenced_reply() {
        let reply = "Here you go:\n```json\n{\"value\": 3}\n```";
        assert_eq!(
            extract_json::<Answer>(reply).ok(),
            Some(Answer { value: 3 })
        );
    }

    #[test]
    fn rejects_replies_without_matching_json() {
        assert!(extract_json::<Answer>("no json here").is_err());
        assert!(extract_json::<Answer>("{\"other\": 1}").is_err());
    }

    #[test]
    fn transient_errors_are_retried_others_are_not() {
        assert!(
            LlmError::Http {
                status: 529,
                detail: String::new()
            }
            .is_transient()
        );
        assert!(
            !LlmError::Http {
                status: 400,
                detail: String::new()
            }
            .is_transient()
        );
        assert!(!LlmError::NotConfigured.is_transient());
    }

    #[tokio::test]
    async fn faulty_client_fails_as_configured() {
        let llm = Faulty {
            inner: Arc::new(Unconfigured),
            mode: FaultMode::Error,
            timeout: Duration::from_millis(10),
        };
        let prompt = Prompt {
            system: String::new(),
            user: String::new(),
            max_tokens: 10,
        };
        assert!(matches!(
            llm.complete(&prompt).await,
            Err(LlmError::Http { status: 503, .. })
        ));
    }
}
