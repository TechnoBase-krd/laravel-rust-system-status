use laravel::prelude::Str as _;

use crate::ComponentStatus;

/// The outcome of one run. A skipped probe has no status and doesn't affect its component.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbeResult {
    pub status: Option<ComponentStatus>,
    pub message: Option<String>,
}

impl ProbeResult {
    /// All is well. An empty message is no message.
    pub fn ok(message: impl Into<String>) -> Self {
        Self::new(Some(ComponentStatus::Operational), message.into())
    }

    pub fn degraded(message: impl Into<String>) -> Self {
        Self::new(Some(ComponentStatus::Degraded), message.into())
    }

    pub fn outage(message: impl Into<String>) -> Self {
        Self::new(Some(ComponentStatus::MajorOutage), message.into())
    }

    /// Not set up here.
    pub fn skipped(message: impl Into<String>) -> Self {
        Self::new(None, message.into())
    }

    pub fn is_skipped(&self) -> bool {
        self.status.is_none()
    }

    /// The worst that applies: an outage from `outage_at`, degraded from `degraded_at`.
    pub(crate) fn above(count: i64, degraded_at: i64, outage_at: i64, message: String) -> Self {
        match count {
            _ if count >= outage_at => Self::outage(message),
            _ if count >= degraded_at => Self::degraded(message),
            _ => Self::ok(message),
        }
    }

    fn new(status: Option<ComponentStatus>, message: String) -> Self {
        let message = (!message.is_empty()).then(|| message.limit(480));

        Self { status, message }
    }
}
