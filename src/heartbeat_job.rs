//! A job on every monitored queue proves that a worker takes jobs from it.

use laravel::cache;
use laravel::queue::{Queueable, job};
use laravel::time::ToSpan;
use serde::{Deserialize, Serialize};

use crate::support::time;

#[derive(Serialize, Deserialize, Queueable)]
pub struct StatusHeartbeat {
    pub queue: String,
    pub dispatched_at: i64,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Processed {
    pub processed_at: i64,
    pub wait_seconds: i64,
}

#[job(tries = 1)]
impl StatusHeartbeat {
    async fn handle(self) -> laravel::Result<()> {
        let now = time::now().as_second();
        let processed = Processed {
            processed_at: now,
            wait_seconds: (now - self.dispatched_at).max(0),
        };

        cache::put(&processed_key(&self.queue), processed, 1.day()).await
    }
}

pub(crate) fn processed_key(queue: &str) -> String {
    format!("status:queue:{queue}:processed")
}

pub(crate) fn first_dispatch_key(queue: &str) -> String {
    format!("status:queue:{queue}:first_dispatch")
}
