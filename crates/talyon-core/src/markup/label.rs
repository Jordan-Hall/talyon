use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Label {
    #[serde(default)]
    pub id: String,
    pub symbol: String,
    pub timeframe: String,
    /// `keep` / `delete` of an auto line, or `manual` for a user-drawn one.
    pub kind: String,
    pub features: Vec<f64>,
    pub positive: bool,
    #[serde(default)]
    pub created_ms: i64,
}
