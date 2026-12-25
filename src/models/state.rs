use laravel::model::model;
use laravel::time::Timestamp;

use crate::ComponentStatus;

/// The confirmed status of a component.
#[model]
pub struct StatusComponent {
    pub id: i64,
    pub component: String,
    #[default]
    pub status: ComponentStatus,
    pub candidate_status: Option<ComponentStatus>,
    #[default]
    pub candidate_runs: i64,
    pub message: Option<String>,
    /// `false` while every probe of the component is skipped.
    #[default]
    pub configured: bool,
    /// The failing component that this one depends on.
    pub affected_by: Option<String>,
    pub changed_at: Option<Timestamp>,
    pub checked_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// One run of one probe. Without a status the probe was skipped.
#[model]
pub struct StatusCheck {
    pub id: i64,
    pub component: String,
    pub probe: String,
    pub status: Option<ComponentStatus>,
    pub response_ms: Option<i64>,
    pub message: Option<String>,
    pub checked_at: Timestamp,
}
