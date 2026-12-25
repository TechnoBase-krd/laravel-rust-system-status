//! What one run observes, before it is confirmed: the worst of the probes, the error rate and the
//! p95 of the routes, the signals and an open incident that somebody posted.

use std::collections::HashMap;

use laravel::db::{self, AssertSqlSafe, FromRow, Row, col};
use laravel::time::Timestamp;

use crate::ComponentStatus;
use crate::IncidentSource;
use crate::config::settings;
use crate::metrics::SIGNAL;
use crate::models::{StatusIncident, StatusMaintenance};
use crate::probes::ProbeResult;
use crate::registry::{Component, Limits};
use crate::signal;
use crate::support::latency::{SUMS, Sums};
use crate::support::time::minutes;

#[derive(Clone, Copy, Debug, Default)]
pub struct Traffic {
    pub routes: Sums,
    pub signals: Sums,
}

#[derive(Clone, Debug)]
pub struct Observed {
    pub status: ComponentStatus,
    pub message: Option<String>,
    pub configured: bool,
}

type Source = (ComponentStatus, Option<String>);

const FINE: Source = (ComponentStatus::Operational, None);

pub async fn evaluate(
    component: &Component,
    probes: &[ProbeResult],
    traffic: Option<&Traffic>,
    manual: Option<&StatusIncident>,
) -> Observed {
    let limits = component.limits();
    let mut sources: Vec<Source> = Vec::new();
    // An open incident that somebody posted holds the component until it is resolved...
    if let Some(manual) = manual {
        sources.push((manual.severity, manual.title.clone().or(manual.message.clone())));
    }
    sources.extend(
        probes
            .iter()
            .filter_map(|result| Some((result.status?, result.message.clone()))),
    );
    let configured = component.probes.is_empty() || !sources.is_empty() || probes.len() < component.probes.len();

    if let Some(traffic) = traffic {
        sources.push(rate(
            &traffic.routes,
            limits.min_requests,
            &limits,
            |errors, total, window| format!("{errors} of {total} requests failed (5xx) in the last {window} min"),
        ));
        sources.push(latency(&traffic.routes, &limits));

        let mut signals = rate(
            &traffic.signals,
            limits.min_signals,
            &limits,
            |errors, total, window| format!("{errors} of {total} calls failed in the last {window} min"),
        );
        if let (true, Some(message), Some(last)) = (
            signals.0.is_problem(),
            &mut signals.1,
            signal::last_failure(&component.key).await,
        ) {
            *message += &format!(" — last: {}", last.reason);
        }
        sources.push(signals);
    }

    let status = ComponentStatus::worst(sources.iter().map(|(status, _)| *status));
    let message = sources
        .into_iter()
        .find(|(source, _)| *source == status && status != ComponentStatus::Operational)
        .and_then(|(_, message)| message);

    Observed {
        status,
        message,
        configured,
    }
}

fn rate(sums: &Sums, minimum: i64, limits: &Limits, text: impl Fn(i64, i64, i64) -> String) -> Source {
    if sums.requests < minimum || sums.errors == 0 {
        return FINE;
    }

    let rate = sums.error_rate();
    let status = if rate >= limits.outage_error_rate {
        ComponentStatus::MajorOutage
    } else if rate >= limits.degraded_error_rate {
        ComponentStatus::Degraded
    } else {
        return FINE;
    };
    let text = text(sums.errors, sums.requests, settings().thresholds.window_minutes);

    (status, Some(format!("{text} ({rate:.0}%)")))
}

/// Slowness without errors, when the component has a limit for it.
fn latency(sums: &Sums, limits: &Limits) -> Source {
    let Some(p95) = sums
        .latency()
        .percentile(95.0)
        .filter(|_| sums.requests >= limits.min_requests)
    else {
        return FINE;
    };

    let window = settings().thresholds.window_minutes;
    for (limit, status) in [
        (limits.latency_outage_p95_ms, ComponentStatus::MajorOutage),
        (limits.latency_degraded_p95_ms, ComponentStatus::Degraded),
    ] {
        if let Some(limit) = limit.filter(|limit| p95 > *limit) {
            let message = format!("p95 response time {p95} ms in the last {window} min (limit {limit} ms)");

            return (status, Some(message));
        }
    }

    FINE
}

struct TrafficRow {
    component: String,
    is_signal: i64,
    sums: Sums,
}

impl FromRow for TrafficRow {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(Self {
            component: row.try_get("component")?,
            is_signal: row.try_get("is_signal")?,
            sums: Sums::from_row(row)?,
        })
    }
}

/// The requests and signals of each component over the window.
pub async fn traffic(now: Timestamp) -> laravel::Result<HashMap<String, Traffic>> {
    let since = now - minutes(settings().thresholds.window_minutes);
    let mut traffic: HashMap<String, Traffic> = HashMap::new();
    for row in rows(since, None).await? {
        put(&mut traffic, &row);
    }

    // Errors of the work itself must not count once a maintenance window is over...
    for (component, ended_at) in recently_ended(since, now).await? {
        traffic.remove(&component);
        for row in rows(ended_at, Some(&component)).await? {
            put(&mut traffic, &row);
        }
    }

    Ok(traffic)
}

fn put(traffic: &mut HashMap<String, Traffic>, row: &TrafficRow) {
    let entry = traffic.entry(row.component.clone()).or_default();
    if row.is_signal == 1 {
        entry.signals = row.sums;
    } else {
        entry.routes = row.sums;
    }
}

async fn rows(since: Timestamp, component: Option<&str>) -> laravel::Result<Vec<TrafficRow>> {
    let mut query = db::table("status_route_buckets").filter(col("bucket_at").ge(since));
    if let Some(component) = component {
        query = query.filter(col("component").eq(component));
    }

    query
        .select([db::raw!(AssertSqlSafe(format!(
            "component, CAST(CASE WHEN route = '{SIGNAL}' THEN 1 ELSE 0 END AS BIGINT) AS is_signal, {SUMS}"
        )))])
        .group_by([
            db::raw!("component"),
            db::raw!(AssertSqlSafe(format!("CASE WHEN route = '{SIGNAL}' THEN 1 ELSE 0 END"))),
        ])
        .get()
        .await
}

/// When the last maintenance of each component ended, inside the window.
async fn recently_ended(since: Timestamp, now: Timestamp) -> laravel::Result<HashMap<String, Timestamp>> {
    let windows = StatusMaintenance::query()
        .filter(StatusMaintenance::ends_at.gt(since) & StatusMaintenance::ends_at.le(now))
        .order_by(StatusMaintenance::ends_at)
        .get()
        .await?;

    Ok(windows
        .iter()
        .flat_map(|window| {
            window
                .components
                .iter()
                .map(|component| (component.clone(), window.ends_at))
        })
        .collect())
}

/// The most severe open incident that somebody posted, by component.
pub async fn open_manual_incidents() -> laravel::Result<HashMap<String, StatusIncident>> {
    let mut incidents = StatusIncident::query()
        .filter(StatusIncident::resolved_at.is_null() & StatusIncident::source.eq(IncidentSource::Manual))
        .get()
        .await?;
    // The last one of a component stays in the map...
    incidents.sort_by_key(|incident| incident.severity.severity());

    Ok(incidents
        .into_iter()
        .map(|incident| (incident.component.clone(), incident))
        .collect())
}
