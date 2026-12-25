use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::texts;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ComponentStatus {
    #[default]
    Operational,
    Degraded,
    MajorOutage,
    /// Planned work. Never the worst status, never an incident or an alert.
    Maintenance,
}

impl ComponentStatus {
    pub fn key(self) -> &'static str {
        match self {
            Self::Operational => "operational",
            Self::Degraded => "degraded",
            Self::MajorOutage => "major_outage",
            Self::Maintenance => "maintenance",
        }
    }

    pub fn label(self) -> String {
        texts::text(&format!("status_{}", self.key()))
    }

    pub fn severity(self) -> i32 {
        match self {
            Self::Operational | Self::Maintenance => 0,
            Self::Degraded => 1,
            Self::MajorOutage => 2,
        }
    }

    pub fn is_problem(self) -> bool {
        self.severity() > 0
    }

    pub fn worst(statuses: impl IntoIterator<Item = Self>) -> Self {
        statuses.into_iter().fold(Self::Operational, |worst, status| {
            if status.severity() > worst.severity() {
                status
            } else {
                worst
            }
        })
    }

    /// In an alert, which is always in English.
    pub(crate) fn words(self) -> &'static str {
        match self {
            Self::Operational => "operational",
            Self::Degraded => "degraded",
            Self::MajorOutage => "major outage",
            Self::Maintenance => "maintenance",
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        if self == Self::MajorOutage { "🔴" } else { "🟠" }
    }
}

/// The steps of an incident.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum IncidentState {
    Investigating,
    Identified,
    Monitoring,
    Resolved,
}

impl IncidentState {
    pub fn key(self) -> &'static str {
        match self {
            Self::Investigating => "investigating",
            Self::Identified => "identified",
            Self::Monitoring => "monitoring",
            Self::Resolved => "resolved",
        }
    }

    pub fn label(self) -> String {
        texts::text(&format!("status_state_{}", self.key()))
    }

    pub(crate) fn english(self) -> String {
        texts::english(&format!("status_state_{}", self.key()), &[])
    }
}

/// Who opened an incident.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum IncidentSource {
    #[default]
    Auto,
    Manual,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SecurityCategory {
    #[default]
    Request,
    Login,
    Signal,
    Action,
}

impl SecurityCategory {
    pub fn key(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Login => "login",
            Self::Signal => "signal",
            Self::Action => "action",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    #[default]
    Warning,
    /// The attack may have worked.
    Critical,
}
