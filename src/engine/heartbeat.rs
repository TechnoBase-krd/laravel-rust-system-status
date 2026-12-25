//! The outcome of the last runs, in the cache and not in the database, so a run that fails
//! because the database is down is known too.

use laravel::Error;
use laravel::time::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::config::settings;
use crate::support::{error, store};

const KEY: &str = "system-status:heartbeat";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Heartbeat {
    pub last_success_at: Option<i64>,
    pub failing_since: Option<i64>,
    pub error: Option<String>,
}

pub async fn succeeded(at: Timestamp) {
    put(Heartbeat {
        last_success_at: Some(at.as_second()),
        ..Heartbeat::default()
    })
    .await;
}

pub async fn failed(error: &Error, at: Timestamp) {
    let before = get().await;

    put(Heartbeat {
        failing_since: before.failing_since.or(Some(at.as_second())),
        error: Some(error::name(error).into()),
        ..before
    })
    .await;
}

pub async fn get() -> Heartbeat {
    let read = async {
        store(settings().heartbeat_store.clone().as_deref())?
            .get::<Heartbeat>(KEY)
            .await
    };

    read.await.ok().flatten().unwrap_or_default()
}

async fn put(heartbeat: Heartbeat) {
    let written = async {
        store(settings().heartbeat_store.clone().as_deref())?
            .put(KEY, heartbeat, 365.days())
            .await
    };
    if let Err(error) = written.await {
        tracing::warn!(%error, "the outcome of the status checks could not be stored");
    }
}
