//! What an application can listen to.

use laravel::event::Event;
use laravel::time::Timestamp;

use crate::ComponentStatus;
use crate::models::{StatusDeploy, StatusIncident, StatusIncidentNote, StatusMaintenance, StatusSecurityEvent};

/// The confirmed status of a component changed.
#[derive(Event)]
pub struct ComponentStatusChanged {
    pub component: String,
    pub label: String,
    pub previous: ComponentStatus,
    pub current: ComponentStatus,
    pub message: Option<String>,
    pub changed_at: Timestamp,
}

impl ComponentStatusChanged {
    pub fn is_recovery(&self) -> bool {
        self.current == ComponentStatus::Operational
    }
}

#[derive(Event)]
pub struct DeployRecorded {
    pub deploy: StatusDeploy,
}

/// Somebody posted an incident, an update or a postmortem.
#[derive(Event)]
pub struct IncidentUpdated {
    pub incident: StatusIncident,
    pub action: IncidentAction,
    pub update: Option<StatusIncidentNote>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IncidentAction {
    Posted,
    Updated,
    Postmortem,
}

impl IncidentAction {
    pub fn key(self) -> &'static str {
        match self {
            Self::Posted => "posted",
            Self::Updated => "updated",
            Self::Postmortem => "postmortem",
        }
    }
}

/// The first check inside a maintenance window.
#[derive(Event)]
pub struct MaintenanceStarted {
    pub maintenance: StatusMaintenance,
}

/// The first check after a maintenance window.
#[derive(Event)]
pub struct MaintenanceEnded {
    pub maintenance: StatusMaintenance,
}

/// A new finding of the security monitor. It isn't sent again while the finding goes on.
#[derive(Event)]
pub struct SuspiciousActivityDetected {
    pub finding: StatusSecurityEvent,
}
