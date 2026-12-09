//! Learning paths: ordered steps that close the gap between a profile and its goal.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LearningPath {
    pub steps: Vec<serde_json::Value>,
}
