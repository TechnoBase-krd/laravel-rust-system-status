//! The outcome of a call that a probe can't make without cost: an SMS, a payment, a paid API.

use laravel::cache;
use laravel::prelude::Str as _;
use laravel::time::ToSpan;
use serde::{Deserialize, Serialize};

use crate::config::settings;
use crate::metrics::SIGNAL;
use crate::registry::registry;
use crate::support::time;

/// Counts calls of a component. It never fails and never changes what the caller does.
///
/// ```ignore
/// match gateway.send(&message).await {
///     Ok(_) => StatusSignal::success("otp").await,
///     Err(_) => StatusSignal::failure("otp", "the gateway refused").await,
/// }
/// ```
pub struct StatusSignal;

#[derive(Serialize, Deserialize)]
pub(crate) struct LastFailure {
    pub reason: String,
    pub at: i64,
}

impl StatusSignal {
    pub async fn success(component: &str) {
        count(component, false).await;
    }

    /// The reason is shown on the page, so it must hold no secret and nothing personal.
    pub async fn failure(component: &str, reason: &str) {
        count(component, true).await;
        if !settings().enabled {
            return;
        }

        let last = LastFailure {
            reason: reason.limit(200),
            at: time::now().as_second(),
        };
        if let Err(error) = cache::put(&key(component), last, 1.day()).await {
            tracing::debug!(%error, "the reason of a failed call could not be stored");
        }
    }
}

async fn count(component: &str, failed: bool) {
    if !settings().enabled {
        return;
    }
    if let Ok(registry) = registry().await {
        registry.metrics.record(component, SIGNAL, failed, None, false);
        // A command ends before the next flush...
        if laravel::foundation::host().is_none()
            && let Err(error) = registry.metrics.flush().await
        {
            tracing::debug!(%error, "a signal could not be stored");
        }
    }
    crate::security::signal(component).await;
}

pub(crate) async fn last_failure(component: &str) -> Option<LastFailure> {
    cache::get(&key(component)).await.ok().flatten()
}

fn key(component: &str) -> String {
    format!("status:signal:{component}:last_failure")
}
