use std::collections::BTreeMap;

use laravel::db::{self, AssertSqlSafe, FromRow, Row, col};
use laravel::time::Timestamp;
use serde_json::{Value, json};

use super::{or_404, round, summary};
use crate::ComponentStatus;
use crate::metrics::SIGNAL;
use crate::models::{StatusCheck, StatusComponent, StatusIncident};
use crate::registry::registry;
use crate::signal;
use crate::support::latency::{SUMS, Sums};
use crate::support::time;
use crate::texts::text;

const HOUR: i64 = 3_600;

struct Bucket {
    at: Timestamp,
    sums: Sums,
}

impl FromRow for Bucket {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(Self {
            at: row.try_get("bucket_at")?,
            sums: Sums::from_row(row)?,
        })
    }
}

struct Route {
    route: String,
    sums: Sums,
}

impl FromRow for Route {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(Self {
            route: row.try_get("route")?,
            sums: Sums::from_row(row)?,
        })
    }
}

/// The last 24 hours of one component.
pub async fn component(key: &str) -> laravel::Result<Value> {
    let registry = registry().await?;
    let found = or_404(registry.find(key))?;
    let now = time::now();
    let since = now - time::days(1);
    let state = StatusComponent::query()
        .filter(StatusComponent::component.eq(key))
        .first()
        .await?;
    let status = state
        .as_ref()
        .map_or(ComponentStatus::Operational, |state| state.status);

    let traffic = db::table("status_route_buckets")
        .filter(col("component").eq(key) & col("route").ne(SIGNAL))
        .filter(col("bucket_at").ge(since));
    let buckets: Vec<Bucket> = traffic
        .clone()
        .select([db::raw!(AssertSqlSafe(format!("bucket_at, {SUMS}")))])
        .group_by(["bucket_at"])
        .get()
        .await?;
    let (mut by_hour, mut all) = (BTreeMap::<i64, Sums>::new(), Sums::default());
    for bucket in &buckets {
        let hour = bucket.at.as_second().div_euclid(HOUR);
        by_hour.entry(hour).or_default().add(&bucket.sums);
        all.add(&bucket.sums);
    }
    // Every hour, so one without traffic is a gap in the chart...
    let last_hour = now.as_second().div_euclid(HOUR);
    let hourly: Vec<_> = (last_hour - 23..=last_hour)
        .map(|hour| {
            let sums = by_hour.get(&hour).copied().unwrap_or_default();

            json!({
                "hour": time::minute(time::from_unix(hour * HOUR)),
                "requests": sums.requests,
                "errors": sums.errors,
                "p50": sums.latency().percentile(50.0),
                "p95": sums.latency().percentile(95.0),
            })
        })
        .collect();

    let mut routes: Vec<Route> = traffic
        .select([db::raw!(AssertSqlSafe(format!("route, {SUMS}")))])
        .group_by(["route"])
        .get()
        .await?;
    routes.sort_by_key(|route| std::cmp::Reverse((route.sums.errors, average(&route.sums))));
    let routes: Vec<_> = routes
        .iter()
        .take(20)
        .map(|Route { route, sums }| {
            json!({
                "route": route,
                "requests": sums.requests,
                "errors": sums.errors,
                "error_rate": round(sums.error_rate(), 1),
                "slow": sums.slow,
                "avg_ms": average(sums),
                "p95_ms": sums.latency().percentile(95.0),
            })
        })
        .collect();

    let signals: Option<Sums> = db::table("status_route_buckets")
        .filter(col("component").eq(key) & col("route").eq(SIGNAL))
        .filter(col("bucket_at").ge(since))
        .select([db::raw!(AssertSqlSafe(SUMS.to_owned()))])
        .first()
        .await?;
    let signals = signals.unwrap_or_default();
    let last_failure = signal::last_failure(key)
        .await
        .map(|last| json!({ "reason": last.reason, "at": time::minute(time::from_unix(last.at)) }));

    let checks = StatusCheck::query()
        .filter(StatusCheck::component.eq(key))
        .order_by(StatusCheck::checked_at.desc())
        .order_by(StatusCheck::id.desc())
        .limit(20)
        .get()
        .await?;
    let checks: Vec<_> = checks
        .iter()
        .map(|check| {
            json!({
                "probe": check.probe.split_once('|').map_or(&*check.probe, |(_, name)| name),
                "status": check.status.map_or("skipped", ComponentStatus::key),
                "status_label": check.status.map_or_else(|| text("status_not_configured"), ComponentStatus::label),
                "message": check.message,
                "response_ms": check.response_ms,
                "checked_at": time::second(check.checked_at),
            })
        })
        .collect();

    let mut incidents = Vec::new();
    let latest = StatusIncident::query()
        .with(StatusIncident::updates)
        .filter(StatusIncident::component.eq(key))
        .order_by(StatusIncident::started_at.desc())
        .limit(10)
        .get()
        .await?;
    for incident in &latest {
        incidents.push(summary::incident_row(incident, &registry).await?);
    }
    let (start, end) = ((last_hour - 23) * HOUR, (last_hour + 1) * HOUR);

    Ok(json!({
        "key": key,
        "label": registry.label(key),
        "status": status,
        "status_label": status.label(),
        "message": state.and_then(|state| state.message),
        "hourly": hourly,
        "deploys": summary::deploys(&registry, start, end, Some(key)).await?,
        "latency": {
            "p50": all.latency().percentile(50.0),
            "p95": all.latency().percentile(95.0),
            "degraded_p95_ms": found.limits().latency_degraded_p95_ms,
        },
        "routes": routes,
        "signal": { "calls": signals.requests, "failures": signals.errors, "last_failure": last_failure },
        "checks": checks,
        "incidents": incidents,
    }))
}

fn average(sums: &Sums) -> i64 {
    if sums.requests == 0 {
        0
    } else {
        (sums.total_ms as f64 / sums.requests as f64).round() as i64
    }
}
