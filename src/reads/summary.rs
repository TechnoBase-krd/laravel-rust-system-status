use std::collections::HashMap;

use laravel::time::civil::Date;
use serde_json::{Map, Value, json};

use super::{Range, finding, round, timeline};
use crate::ComponentStatus;
use crate::IncidentSource;
use crate::config::settings;
use crate::engine::heartbeat;
use crate::engine::rollup::{self, Runs};
use crate::models::{StatusComponent, StatusDeploy, StatusIncident, StatusMaintenance};
use crate::registry::{SystemStatus, registry};
use crate::support::time::{self, minutes, minutes_between};
use crate::texts::{text, text_with};

const DAYS: i64 = 90;

/// Everything the page shows for a range.
pub async fn summary(range: Range) -> laravel::Result<Value> {
    let (registry, settings, now) = (registry().await?, settings(), time::now());
    let states: HashMap<String, StatusComponent> = StatusComponent::query()
        .get()
        .await?
        .into_iter()
        .map(|state| (state.component.clone(), state))
        .collect();
    let windows = StatusMaintenance::active_by_component(now).await?;
    let is_quarter = range == Range::Quarter;
    let history = if is_quarter {
        rollup::history().await?
    } else {
        HashMap::new()
    };
    let keys: Vec<String> = registry.components().map(|component| component.key.clone()).collect();
    let mut bars = timeline::build(range, &keys).await?;

    // The heartbeat knows about runs that failed before they could store anything...
    let beat = heartbeat::get().await;
    let last_run = beat
        .last_success_at
        .map(time::from_unix)
        .or_else(|| states.values().filter_map(|state| state.checked_at).max());
    let is_stale = last_run.is_none_or(|at| at < now - minutes(settings.thresholds.heartbeat_stale_minutes));
    let failing_since = beat
        .failing_since
        .filter(|_| is_stale)
        .map(|at| time::minute(time::from_unix(at)));

    let (mut groups, mut statuses) = (Vec::new(), HashMap::new());
    for group in registry.groups() {
        let mut items = Vec::new();
        for component in group.components() {
            let key = &component.key;
            let state = states.get(key);
            let mut status = state.map_or(ComponentStatus::Operational, |state| state.status);
            let mut message = state.and_then(|state| state.message.clone());
            if key == "scheduler" && is_stale {
                status = ComponentStatus::MajorOutage;
                message = Some(match (&failing_since, last_run) {
                    (Some(since), _) => text_with(
                        "status_checks_failing_since",
                        &[
                            ("time", since.clone()),
                            ("error", beat.error.clone().unwrap_or_else(|| "?".into())),
                        ],
                    ),
                    (None, Some(at)) => text_with("status_checks_not_running_since", &[("time", time::minute(at))]),
                    (None, None) => text("status_checks_never_ran"),
                });
            }
            // A window that started after the last run already shows...
            if let Some(window) = windows.get(key).filter(|_| status == ComponentStatus::Operational) {
                status = ComponentStatus::Maintenance;
                message = Some(window.title.clone());
            }
            let is_configured = state.is_none_or(|state| state.configured);
            if is_configured {
                statuses.insert(key.clone(), status);
            }

            let (days, uptime) = if is_quarter {
                days(history.get(key))
            } else {
                bars.remove(key)
                    .map_or((Vec::new(), None), |bars| (bars.slots, bars.uptime))
            };
            let target = component.target();
            let affected_by = state.and_then(|state| state.affected_by.clone());
            items.push(json!({
                "key": key,
                "label": registry.label(key),
                "status": status,
                "status_label": if is_configured { status.label() } else { text("status_not_configured") },
                "configured": is_configured,
                "message": message,
                "changed_at": state.and_then(|state| state.changed_at).map(time::minute),
                "affected_by_label": affected_by.as_deref().map(|parent| registry.label(parent)),
                "affected_by": affected_by,
                "uptime": uptime,
                "sla_target": target,
                "sla_missed": is_quarter && target.zip(uptime).is_some_and(|(target, uptime)| uptime < target),
                "days": days,
            }));
        }
        groups.push(json!({ "key": group.key, "label": group.label(), "components": items }));
    }

    let mut incidents = incidents(1, None).await?;
    let open = StatusIncident::query()
        .filter(StatusIncident::resolved_at.is_null())
        .count()
        .await?;
    incidents["meta"]["open"] = json!(open);
    let (start, end) = timeline::bounds(range);

    Ok(json!({
        "overall": overall(&statuses),
        "last_run_at": last_run.map(time::second),
        "last_run_ago": last_run.map(time::ago),
        "stale": is_stale,
        "checks_failing": failing_since.map(|since| json!({ "since": since, "error": beat.error })),
        "range": {
            "key": range,
            "start_label": text(&format!("status_range_start_{}", range.key())),
            "uptime_label": text(&format!("status_range_uptime_{}", range.key())),
        },
        "groups": groups,
        "incidents": incidents["data"].take(),
        "incidents_meta": incidents["meta"].take(),
        "maintenances": maintenances(&registry).await?,
        "deploys": deploys(&registry, start, end, None).await?,
        "recent_deploys": recent_deploys(&registry).await?,
        "security": finding::panel(range).await?,
        "report_url": report_url(&rollup::month_of(time::today()), "html"),
    }))
}

pub fn report_url(month: &str, format: &str) -> String {
    page_url(&format!("/reports/{month}.{format}"))
}

pub fn page_url(rest: &str) -> String {
    laravel::url::to(&format!("/{}{rest}", settings().path))
}

/// The last 90 days, and the uptime over all of them.
fn days(history: Option<&HashMap<Date, Runs>>) -> (Vec<Value>, Option<f64>) {
    let (today, mut total) = (time::today(), Runs::default());
    let days = (1 - DAYS..=0)
        .map(|offset| {
            let date = time::plus_days(today, offset);
            let runs = history
                .and_then(|history| history.get(&date))
                .cloned()
                .unwrap_or_default();
            total.add(&runs);
            let mut day = Map::from_iter([
                ("label".to_owned(), json!(date.to_string())),
                ("level".to_owned(), json!(runs.level())),
                ("uptime".to_owned(), json!(runs.uptime().map(|uptime| round(uptime, 2)))),
            ]);
            // Zeros are left out to keep the answer small...
            for (name, minutes) in [
                ("outage_minutes", runs.outage_runs),
                ("degraded_minutes", runs.degraded_runs),
                ("maintenance_minutes", runs.maintenance_runs),
            ] {
                if minutes > 0 {
                    day.insert(name.into(), json!(minutes));
                }
            }

            Value::Object(day)
        })
        .collect();

    (days, total.uptime().map(|uptime| round(uptime, 2)))
}

fn overall(statuses: &HashMap<String, ComponentStatus>) -> Value {
    let count = |status| statuses.values().filter(|known| **known == status).count();
    let outages = count(ComponentStatus::MajorOutage);
    let is_database_down = statuses.get("database") == Some(&ComponentStatus::MajorOutage);
    let level = match () {
        () if is_database_down || outages >= 3 => "major",
        () if outages > 0 => "partial",
        () if count(ComponentStatus::Degraded) > 0 => "degraded",
        () if count(ComponentStatus::Maintenance) > 0 => "maintenance",
        () => "operational",
    };

    json!({ "level": level, "label": text(&format!("status_overall_{level}")) })
}

/// A page of incidents: open ones first, then the newest.
pub async fn incidents(page: u64, per_page: Option<u64>) -> laravel::Result<Value> {
    let registry = registry().await?;
    let configured = u64::try_from(settings().incidents_per_page).unwrap_or(10);
    let (page, per_page) = (page.max(1), per_page.unwrap_or(configured).clamp(1, 100));
    let total = StatusIncident::query().count().await?;
    let incidents = StatusIncident::query()
        .with(StatusIncident::updates)
        .order_by(laravel::db::raw!("CASE WHEN resolved_at IS NULL THEN 0 ELSE 1 END"))
        .order_by(StatusIncident::started_at.desc())
        .order_by(StatusIncident::id.desc())
        .limit(per_page)
        .offset((page - 1) * per_page)
        .get()
        .await?;
    let mut rows = Vec::new();
    for incident in &incidents {
        rows.push(incident_row(incident, &registry).await?);
    }

    Ok(json!({
        "data": rows,
        "meta": { "page": page, "per_page": per_page, "total": total, "has_more": page * per_page < total },
    }))
}

/// One incident with its timeline.
pub async fn incident(id: i64) -> laravel::Result<Value> {
    let incident = StatusIncident::query()
        .with(StatusIncident::updates)
        .filter(StatusIncident::id.eq(id))
        .first()
        .await?;

    incident_row(&super::or_404(incident)?, &*registry().await?).await
}

/// The updates of the incident must be loaded.
pub async fn incident_row(incident: &StatusIncident, registry: &SystemStatus) -> laravel::Result<Value> {
    let window = settings().deploys.incident_window_minutes;
    let deploy = match incident.source {
        IncidentSource::Auto => StatusDeploy::just_before(incident.started_at, window).await?,
        IncidentSource::Manual => None,
    };
    let mut updates: Vec<_> = incident.updates.iter().collect();
    updates.sort_by_key(|update| std::cmp::Reverse(update.id));
    let updates: Vec<_> = updates
        .into_iter()
        .map(|update| {
            json!({
                "state": update.state,
                "state_label": update.state.label(),
                "message": update.message,
                "author": update.author,
                "at": time::minute(update.created_at),
            })
        })
        .collect();
    let end = incident.resolved_at.unwrap_or_else(time::now);

    Ok(json!({
        "id": incident.id,
        "component": incident.component,
        "component_label": registry.label(&incident.component),
        "severity": incident.severity,
        "severity_label": incident.severity.label(),
        "title": incident.title,
        "source": incident.source,
        "state": incident.state,
        "state_label": incident.state.map(|state| state.label()),
        "postmortem": incident.postmortem,
        "created_by": incident.created_by,
        "updates": updates,
        "message": incident.message,
        "started_at": time::minute(incident.started_at),
        "resolved_at": incident.resolved_at.map(time::minute),
        "ongoing": incident.resolved_at.is_none(),
        "duration_minutes": minutes_between(incident.started_at, end).max(1),
        "deploy": deploy.map(|deploy| json!({
            "label": deploy.label(),
            "minutes": minutes_between(deploy.deployed_at, incident.started_at),
        })),
    }))
}

/// Active and planned windows.
async fn maintenances(registry: &SystemStatus) -> laravel::Result<Vec<Value>> {
    let windows = StatusMaintenance::query()
        .filter(StatusMaintenance::ends_at.gt(time::now()))
        .order_by(StatusMaintenance::starts_at)
        .limit(20)
        .get()
        .await?;

    Ok(windows.iter().map(|window| maintenance_row(window, registry)).collect())
}

pub fn maintenance_row(window: &StatusMaintenance, registry: &SystemStatus) -> Value {
    let components: Vec<_> = window
        .components
        .iter()
        .map(|key| json!({ "key": key, "label": registry.label(key) }))
        .collect();

    json!({
        "id": window.id,
        "title": window.title,
        "message": window.message,
        "components": components,
        "starts_at": time::minute(window.starts_at),
        "ends_at": time::minute(window.ends_at),
        "active": window.is_active(time::now()),
        "created_by": window.created_by,
    })
}

async fn recent_deploys(registry: &SystemStatus) -> laravel::Result<Vec<Value>> {
    let deploys = StatusDeploy::query()
        .order_by(StatusDeploy::deployed_at.desc())
        .order_by(StatusDeploy::id.desc())
        .limit(5)
        .get()
        .await?;

    Ok(deploys
        .iter()
        .map(|deploy| deploy_row(deploy, registry, None))
        .collect())
}

/// The deploys between two times, with their place on the bars. `only` keeps the comparison of one
/// component.
pub async fn deploys(registry: &SystemStatus, start: i64, end: i64, only: Option<&str>) -> laravel::Result<Vec<Value>> {
    let deploys = StatusDeploy::query()
        .filter(StatusDeploy::deployed_at.ge(time::from_unix(start)))
        .filter(StatusDeploy::deployed_at.lt(time::from_unix(end)))
        .order_by(StatusDeploy::deployed_at)
        .limit(100)
        .get()
        .await?;

    Ok(deploys
        .iter()
        .map(|deploy| {
            let mut row = deploy_row(deploy, registry, only);
            let from_start = (deploy.deployed_at.as_second() - start) as f64;
            row["position"] = json!(round(from_start / (end - start) as f64 * 100.0, 2));

            row
        })
        .collect())
}

fn deploy_row(deploy: &StatusDeploy, registry: &SystemStatus, only: Option<&str>) -> Value {
    // `null` isn't compared yet, and an empty list got no worse...
    let worse = deploy.compared_at.map(|_| {
        deploy
            .comparison
            .iter()
            .flat_map(|comparison| comparison.iter())
            .filter(|item| only.is_none_or(|only| item.component == only))
            .map(|item| {
                let mut row = json!(item);
                row["label"] = json!(registry.label(&item.component));

                row
            })
            .collect::<Vec<_>>()
    });

    json!({
        "id": deploy.id,
        "version": deploy.version,
        "label": deploy.label(),
        "commit": deploy.commit,
        "note": deploy.note,
        "deployed_by": deploy.deployed_by,
        "at": time::minute(deploy.deployed_at),
        "ago": time::ago(deploy.deployed_at),
        "worse": worse,
    })
}
