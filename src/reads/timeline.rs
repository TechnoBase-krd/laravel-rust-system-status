//! The bars of the last hour, day and week, rebuilt from incidents, checks and traffic.

use std::collections::{BTreeSet, HashMap};

use laravel::db::{self, col};
use laravel::time::Timestamp;
use serde_json::{Map, Value, json};

use super::{Range, round};
use crate::ComponentStatus;
use crate::metrics::SIGNAL;
use crate::models::{StatusCheck, StatusIncident, StatusMaintenance};
use crate::support::time;

/// The slots of one component and its uptime.
pub struct Bars {
    pub slots: Vec<Value>,
    pub uptime: Option<f64>,
}

/// The length of a slot in seconds, and how many there are.
fn slots(range: Range) -> Option<(i64, i64)> {
    match range {
        Range::Hour => Some((60, 60)),
        Range::Day => Some((900, 96)),
        Range::Week => Some((7_200, 84)),
        Range::Quarter => None,
    }
}

/// Where the bars start and end, in Unix seconds.
pub fn bounds(range: Range) -> (i64, i64) {
    let Some((size, count)) = slots(range) else {
        let today = time::today();
        let at = |days| time::start_of(time::plus_days(today, days)).as_second();

        return (at(-89), at(1));
    };
    let end = (time::now().as_second().div_euclid(size) + 1) * size;

    (end - count * size, end)
}

struct Span {
    from: i64,
    to: i64,
    is_major: bool,
}

impl Span {
    fn inside(&self, from: i64, to: i64) -> i64 {
        (self.to.min(to) - self.from.max(from)).max(0)
    }
}

#[derive(db::FromRow)]
struct Traffic {
    component: String,
    bucket_at: Timestamp,
    requests: i64,
    errors: i64,
}

pub async fn build(range: Range, components: &[String]) -> laravel::Result<HashMap<String, Bars>> {
    let Some((size, _)) = slots(range) else {
        return Ok(HashMap::new());
    };
    let (start, end) = bounds(range);
    let now = time::now().as_second();
    let runs = runs(start, size).await?;
    let incidents = incidents(start, end, now).await?;
    let maintenance = maintenance(start, end).await?;
    // Traffic is stored in buckets of five minutes...
    let traffic = if size >= 300 {
        traffic(start, size).await?
    } else {
        HashMap::new()
    };

    let mut bars = HashMap::new();
    for component in components {
        let none = Vec::new();
        let (incidents, windows) = (
            incidents.get(component).unwrap_or(&none),
            maintenance.get(component).unwrap_or(&none),
        );
        let (mut slots, mut covered, mut outage) = (Vec::new(), 0, 0);
        for (index, from) in (start..end).step_by(size as usize).enumerate() {
            let index = index as i64;
            let to = (from + size).min(now);
            let span = (to - from).max(1);
            let sum = |spans: &[Span], is_major| {
                let seconds: i64 = spans
                    .iter()
                    .filter(|span| span.is_major == is_major)
                    .map(|span| span.inside(from, to))
                    .sum();

                seconds.min((to - from).max(0))
            };
            let (major, degraded, planned) = (sum(incidents, true), sum(incidents, false), sum(windows, false));
            // Maintenance doesn't count against uptime...
            let counted = (span - planned).max(0);
            let level = match () {
                () if !runs.contains(&index) && major + degraded + planned == 0 => "none",
                () if major * 2 >= span => "major",
                () if major > 0 => "partial",
                () if degraded > 0 => "degraded",
                () if planned > 0 => "maintenance",
                () => "ok",
            };
            let down = major.min(counted);
            let uptime = match level {
                "none" => None,
                _ if counted == 0 => Some(100.0),
                _ => Some(round((counted - down) as f64 / counted as f64 * 100.0, 2)),
            };
            if level != "none" {
                covered += counted;
                outage += down;
            }

            let mut slot = Map::from_iter([
                ("label".to_owned(), json!(label(from, from + size, size))),
                ("level".to_owned(), json!(level)),
                ("uptime".to_owned(), json!(uptime)),
            ]);
            for (name, seconds) in [
                ("outage_minutes", major),
                ("degraded_minutes", degraded),
                ("maintenance_minutes", planned),
            ] {
                if seconds > 0 {
                    slot.insert(name.into(), json!((seconds + 59) / 60));
                }
            }
            if let Some((requests, errors)) = traffic.get(&(component.clone(), index)) {
                slot.insert("requests".into(), json!(requests));
                slot.insert("errors".into(), json!(errors));
            }
            slots.push(Value::Object(slot));
        }
        let uptime = (covered > 0).then(|| round((covered - outage) as f64 / covered as f64 * 100.0, 2));
        bars.insert(component.clone(), Bars { slots, uptime });
    }

    Ok(bars)
}

/// The slots in which the checks ran. The first component runs its probes every minute.
async fn runs(start: i64, size: i64) -> laravel::Result<BTreeSet<i64>> {
    let checked: Vec<Timestamp> = StatusCheck::query()
        .filter(StatusCheck::checked_at.ge(time::from_unix(start)))
        .pluck(StatusCheck::checked_at)
        .await?;

    Ok(checked.into_iter().map(|at| (at.as_second() - start) / size).collect())
}

async fn incidents(start: i64, end: i64, now: i64) -> laravel::Result<HashMap<String, Vec<Span>>> {
    let incidents = StatusIncident::query()
        .filter(StatusIncident::started_at.lt(time::from_unix(end)))
        .filter(StatusIncident::resolved_at.is_null() | StatusIncident::resolved_at.gt(time::from_unix(start)))
        .get()
        .await?;
    let mut spans: HashMap<String, Vec<Span>> = HashMap::new();
    for incident in incidents {
        spans.entry(incident.component).or_default().push(Span {
            from: incident.started_at.as_second(),
            to: incident.resolved_at.map_or(now, |at| at.as_second()),
            is_major: incident.severity == ComponentStatus::MajorOutage,
        });
    }

    Ok(spans)
}

async fn maintenance(start: i64, end: i64) -> laravel::Result<HashMap<String, Vec<Span>>> {
    let windows = StatusMaintenance::query()
        .filter(StatusMaintenance::starts_at.lt(time::from_unix(end)))
        .filter(StatusMaintenance::ends_at.gt(time::from_unix(start)))
        .get()
        .await?;
    let mut spans: HashMap<String, Vec<Span>> = HashMap::new();
    for window in &windows {
        for component in window.components.iter() {
            spans.entry(component.clone()).or_default().push(Span {
                from: window.starts_at.as_second(),
                to: window.ends_at.as_second(),
                is_major: false,
            });
        }
    }

    Ok(spans)
}

async fn traffic(start: i64, size: i64) -> laravel::Result<HashMap<(String, i64), (i64, i64)>> {
    let rows: Vec<Traffic> = db::table("status_route_buckets")
        .filter(col("bucket_at").ge(time::from_unix(start)) & col("route").ne(SIGNAL))
        .select([db::raw!(
            "component, bucket_at, CAST(SUM(requests) AS BIGINT) AS requests, CAST(SUM(errors) AS BIGINT) AS errors"
        )])
        .group_by(["component", "bucket_at"])
        .get()
        .await?;
    let mut traffic: HashMap<(String, i64), (i64, i64)> = HashMap::new();
    for row in rows {
        let slot = traffic
            .entry((row.component, (row.bucket_at.as_second() - start) / size))
            .or_default();
        slot.0 += row.requests;
        slot.1 += row.errors;
    }

    Ok(traffic)
}

fn label(from: i64, to: i64, size: i64) -> String {
    let from = time::minute(time::from_unix(from));
    if size <= 60 {
        return from;
    }

    format!("{from} – {}", time::clock(time::from_unix(to)))
}
