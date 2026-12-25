use laravel::model::{BelongsTo, HasMany, model};
use laravel::time::Timestamp;

use crate::{ComponentStatus, IncidentSource, IncidentState};

#[model]
pub struct StatusIncident {
    pub id: i64,
    pub component: String,
    pub severity: ComponentStatus,
    pub title: Option<String>,
    pub message: Option<String>,
    #[default]
    pub source: IncidentSource,
    pub state: Option<IncidentState>,
    pub postmortem: Option<String>,
    pub created_by: Option<String>,
    pub affected_by: Option<String>,
    pub started_at: Timestamp,
    pub resolved_at: Option<Timestamp>,
    /// The last "still down" reminder.
    pub reminded_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[has_many(foreign_key = "incident_id")]
    pub updates: HasMany<StatusIncidentNote>,
}

/// One step in the timeline of an incident.
#[model(table = "status_incident_updates")]
pub struct StatusIncidentNote {
    pub id: i64,
    pub incident_id: i64,
    pub state: IncidentState,
    pub message: String,
    pub author: Option<String>,
    pub created_at: Timestamp,

    #[belongs_to]
    pub incident: BelongsTo<StatusIncident>,
}
