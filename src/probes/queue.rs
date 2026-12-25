use laravel::{cache, db, queue};

use super::{Checking, Probe, ProbeResult};
use crate::config::settings;
use crate::heartbeat_job::{Processed, first_dispatch_key, processed_key};
use crate::support::time;

const SLOW_WAIT_SECONDS: i64 = 60;

/// Whether the heartbeat job of each monitored queue ran recently.
#[derive(Default)]
pub struct QueueHeartbeatProbe;

impl QueueHeartbeatProbe {
    pub fn new() -> Self {
        Self
    }
}

impl Probe for QueueHeartbeatProbe {
    fn name(&self) -> String {
        "Queue heartbeat".into()
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let (now, stale) = (
                time::now().as_second(),
                settings().thresholds.heartbeat_stale_minutes * 60,
            );
            let queues = settings().queues.clone();
            let mut slow = Vec::new();

            for queue in queues {
                let name = queue.queue;
                let Some(processed) = cache::get::<Processed>(&processed_key(&name)).await? else {
                    let first = cache::get::<i64>(&first_dispatch_key(&name)).await?;
                    if first.is_some_and(|first| now - first > stale) {
                        return Ok(ProbeResult::outage(format!(
                            "Queue \"{name}\" has not processed any heartbeat job"
                        )));
                    }
                    continue;
                };

                let age = now - processed.processed_at;
                if age > stale {
                    let minutes = age / 60;

                    return Ok(ProbeResult::outage(format!(
                        "Queue \"{name}\" last processed a job {minutes} min ago"
                    )));
                }
                if processed.wait_seconds > SLOW_WAIT_SECONDS {
                    slow.push(format!("Queue \"{name}\": jobs wait {} s", processed.wait_seconds));
                }
            }

            Ok(if slow.is_empty() {
                ProbeResult::ok("")
            } else {
                ProbeResult::degraded(slow.join("; "))
            })
        })
    }
}

/// How many jobs wait in a queue.
pub struct QueueSizeProbe {
    connection: Option<String>,
    queue: String,
    degraded_at: i64,
    outage_at: i64,
}

impl QueueSizeProbe {
    pub fn new(queue: &str) -> Self {
        Self {
            connection: None,
            queue: queue.into(),
            degraded_at: 100,
            outage_at: 1_000,
        }
    }

    pub fn connection(mut self, name: &str) -> Self {
        self.connection = Some(name.into());

        self
    }

    pub fn limits(mut self, degraded_at: i64, outage_at: i64) -> Self {
        (self.degraded_at, self.outage_at) = (degraded_at, outage_at);

        self
    }
}

impl Probe for QueueSizeProbe {
    fn name(&self) -> String {
        format!("Queue size {}", self.queue)
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let Some(sizes) = sizes(self.connection.as_deref(), &self.queue).await? else {
                return Ok(ProbeResult::skipped("This queue driver does not count its jobs"));
            };
            let size = i64::try_from(sizes.total()).unwrap_or(i64::MAX);
            let message = format!("{size} jobs waiting in \"{}\"", self.queue);

            Ok(ProbeResult::above(size, self.degraded_at, self.outage_at, message))
        })
    }
}

/// How long the oldest job has waited in a queue.
pub struct QueueWaitProbe {
    connection: Option<String>,
    queue: String,
    degraded_seconds: i64,
    outage_seconds: i64,
}

impl QueueWaitProbe {
    pub fn new(queue: &str) -> Self {
        Self {
            connection: None,
            queue: queue.into(),
            degraded_seconds: 60,
            outage_seconds: 300,
        }
    }

    pub fn connection(mut self, name: &str) -> Self {
        self.connection = Some(name.into());

        self
    }

    pub fn limits(mut self, degraded_seconds: i64, outage_seconds: i64) -> Self {
        (self.degraded_seconds, self.outage_seconds) = (degraded_seconds, outage_seconds);

        self
    }
}

impl Probe for QueueWaitProbe {
    fn name(&self) -> String {
        format!("Queue wait {}", self.queue)
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let Some(sizes) = sizes(self.connection.as_deref(), &self.queue).await? else {
                return Ok(ProbeResult::skipped("This queue driver does not report job age"));
            };
            let Some(oldest) = sizes.oldest_pending else {
                return Ok(ProbeResult::ok("No jobs waiting"));
            };
            let wait = (time::now().as_second() - oldest.as_second()).max(0);
            let message = format!("The oldest job in \"{}\" has waited {wait} s", self.queue);

            Ok(ProbeResult::above(
                wait,
                self.degraded_seconds,
                self.outage_seconds,
                message,
            ))
        })
    }
}

/// How many jobs failed in the last minutes.
pub struct FailedJobsProbe {
    window_minutes: i64,
    degraded_at: i64,
    outage_at: i64,
}

impl Default for FailedJobsProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl FailedJobsProbe {
    pub fn new() -> Self {
        Self {
            window_minutes: 60,
            degraded_at: 5,
            outage_at: 50,
        }
    }

    pub fn window(mut self, minutes: i64) -> Self {
        self.window_minutes = minutes;

        self
    }

    pub fn limits(mut self, degraded_at: i64, outage_at: i64) -> Self {
        (self.degraded_at, self.outage_at) = (degraded_at, outage_at);

        self
    }
}

impl Probe for FailedJobsProbe {
    fn name(&self) -> String {
        format!("Failed jobs ({} min)", self.window_minutes)
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            const TABLE: &str = "failed_jobs";
            if !db::default_connection()?.schema().has_table(TABLE).await? {
                return Ok(ProbeResult::skipped(format!("No {TABLE} table")));
            }

            let since = time::now() - time::minutes(self.window_minutes);
            let count = db::table(TABLE).filter(db::col("failed_at").ge(since)).count().await?;
            let count = i64::try_from(count).unwrap_or(i64::MAX);
            let message = format!("{count} jobs failed in the last {} min", self.window_minutes);

            Ok(ProbeResult::above(count, self.degraded_at, self.outage_at, message))
        })
    }
}

async fn sizes(connection: Option<&str>, name: &str) -> laravel::Result<Option<queue::QueueSizes>> {
    let manager = queue::manager();
    let connection = connection.map_or_else(|| manager.default_connection().to_owned(), str::to_owned);

    manager.sizes(&connection, name).await
}
