//! Runs the probes that are due and stores each result.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use laravel::model::create;
use laravel::time::{SignedDuration, Timestamp, ToSpan};
use laravel::{cache, task};

use crate::config::settings;
use crate::heartbeat_job::{StatusHeartbeat, first_dispatch_key};
use crate::models::StatusCheck;
use crate::probes::{Probe, ProbeResult};
use crate::registry::SystemStatus;
use crate::support::{cut, error};

const AT_ONCE: usize = 16;

struct Due {
    component: String,
    index: usize,
    key: String,
    probe: Arc<dyn Probe>,
}

/// The latest usable result of each probe, by component, and how many probes ran.
pub async fn run(
    registry: &SystemStatus,
    now: Timestamp,
) -> laravel::Result<(HashMap<String, Vec<ProbeResult>>, usize)> {
    let latest = latest(now).await?;
    let mut results: HashMap<String, Vec<(usize, ProbeResult)>> = HashMap::new();
    let mut due = Vec::new();

    for component in registry.components() {
        for (index, scheduled) in component.probes.iter().enumerate() {
            let key = cut(&format!("{index}|{}", scheduled.probe.name()), 128);
            let last = latest.get(&(component.key.clone(), key.clone()));
            let age = last.map(|last| now.as_second() - last.checked_at.as_second());
            let period = scheduled.every * 60;

            match (last, age) {
                (Some(last), Some(age)) if age < period - 15 => {
                    results.entry(component.key.clone()).or_default().push((
                        index,
                        ProbeResult {
                            status: last.status,
                            message: last.message.clone(),
                        },
                    ));
                }
                _ => due.push(Due {
                    component: component.key.clone(),
                    index,
                    key,
                    probe: Arc::clone(&scheduled.probe),
                }),
            }
        }
    }

    let at_once = if settings().concurrent_probes { AT_ONCE } else { 1 };
    let ran = task::map(due, at_once, async |due: Due| {
        let (result, ms) = run_one(&*due.probe).await;

        Ok::<_, laravel::Error>((due, result, ms))
    })
    .await?;
    let count = ran.len();

    for (due, result, ms) in ran {
        create!(StatusCheck {
            component: &due.component,
            probe: due.key,
            status: result.status,
            response_ms: ms,
            message: &result.message,
            checked_at: now,
        })
        .await?;
        results.entry(due.component).or_default().push((due.index, result));
    }

    let results = results
        .into_iter()
        .map(|(component, mut results)| {
            results.sort_by_key(|(index, _)| *index);

            (component, results.into_iter().map(|(_, result)| result).collect())
        })
        .collect();

    Ok((results, count))
}

/// A probe that hangs is stopped, so it can't hold up the others for long.
pub(crate) async fn run_one(probe: &dyn Probe) -> (ProbeResult, i64) {
    let started = Instant::now();
    let limit = SignedDuration::from_secs(i64::from(settings().thresholds.probe_timeout_seconds) * 6);
    let result = match task::timeout(limit, probe.run()).await {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => {
            tracing::debug!(%error, probe = probe.name(), "a status probe failed");

            ProbeResult::outage(format!("Check failed ({})", error::name(&error)))
        }
        Err(_) => ProbeResult::outage("Check failed (it took too long)"),
    };

    (result, i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX))
}

async fn latest(now: Timestamp) -> laravel::Result<HashMap<(String, String), StatusCheck>> {
    // A rare probe, such as one every 12 hours, is due again after its own time...
    let checks = StatusCheck::query()
        .filter(StatusCheck::checked_at.ge(now - SignedDuration::from_hours(48)))
        .filter(
            StatusCheck::id.is_in(
                StatusCheck::query()
                    .select_column(StatusCheck::id.max())
                    .group_by([StatusCheck::component, StatusCheck::probe]),
            ),
        )
        .get()
        .await?;

    Ok(checks
        .into_iter()
        .map(|check| ((check.component.clone(), check.probe.clone()), check))
        .collect())
}

pub async fn dispatch_heartbeats(now: Timestamp) {
    let queues = settings().queues.clone();
    for queue in queues {
        let dispatched = async {
            cache::add(&first_dispatch_key(&queue.queue), now.as_second(), 1.day()).await?;
            let job = StatusHeartbeat {
                queue: queue.queue.clone(),
                dispatched_at: now.as_second(),
            };
            let dispatch = job.dispatch().on_queue(&queue.queue);
            match &queue.connection {
                Some(connection) => dispatch.on_connection(connection).await?,
                None => dispatch.await?,
            };

            Ok::<_, laravel::Error>(())
        };
        if let Err(error) = dispatched.await {
            tracing::warn!(%error, queue = queue.queue, "the heartbeat job could not be dispatched");
        }
    }
}
