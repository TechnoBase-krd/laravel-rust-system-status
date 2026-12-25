use laravel::db::Json;
use laravel::model::model;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::support::time::minutes;

/// A deploy, shown as a line on the charts.
#[model]
pub struct StatusDeploy {
    pub id: i64,
    pub version: String,
    pub commit: Option<String>,
    pub note: Option<String>,
    pub deployed_by: Option<String>,
    pub deployed_at: Timestamp,
    /// When the traffic before and after it was compared.
    pub compared_at: Option<Timestamp>,
    pub comparison: Option<Json<Vec<Regression>>>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A component that got worse after a deploy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Regression {
    pub component: String,
    pub error_rate_before: f64,
    pub error_rate_after: f64,
    pub p95_before: Option<i64>,
    pub p95_after: Option<i64>,
    pub errors_worse: bool,
    pub slower: bool,
}

impl StatusDeploy {
    /// "1.8.2 (a1b2c3d)", or the version alone when it is the commit.
    pub fn label(&self) -> String {
        let commit = self
            .commit
            .as_deref()
            .map(|commit| commit.chars().take(7).collect::<String>())
            .filter(|commit| !commit.is_empty() && !self.version.contains(commit.as_str()));

        match commit {
            Some(commit) => format!("{} ({commit})", self.version),
            None => self.version.clone(),
        }
    }

    /// The last deploy within `window` minutes before `at`.
    pub async fn just_before(at: Timestamp, window: i64) -> laravel::Result<Option<Self>> {
        if window <= 0 {
            return Ok(None);
        }

        let deploy = Self::query()
            .filter(Self::deployed_at.le(at) & Self::deployed_at.ge(at - minutes(window)))
            .order_by(Self::deployed_at.desc())
            .order_by(Self::id.desc())
            .first()
            .await?;

        Ok(deploy)
    }
}
