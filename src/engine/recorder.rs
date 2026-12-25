//! The incidents that a run opens, upgrades and resolves, with their alerts.

use std::collections::HashMap;

use laravel::db;
use laravel::model::{create, update};
use laravel::time::Timestamp;

use super::rollup::{self, Runs};
use crate::alerts::{self, Batch};
use crate::config::settings;
use crate::models::{StatusDeploy, StatusIncident, StatusMaintenance};
use crate::registry::SystemStatus;
use crate::support::time::{self, clock, duration, minute, minutes, minutes_between};
use crate::{ComponentStatus, IncidentSource};

pub struct Transition<'a> {
    pub component: &'a str,
    pub current: ComponentStatus,
    pub message: Option<&'a str>,
    pub affected_by: Option<&'a str>,
    pub at: Timestamp,
}

pub async fn record(change: Transition<'_>, registry: &SystemStatus, batch: &mut Batch) -> laravel::Result<()> {
    let Transition {
        component,
        current,
        message,
        affected_by,
        at,
    } = change;
    let open = StatusIncident::query()
        .filter(StatusIncident::component.eq(component) & StatusIncident::resolved_at.is_null())
        .order_by(StatusIncident::started_at.desc())
        .get()
        .await?;
    let known = open
        .iter()
        .filter(|incident| incident.source == IncidentSource::Manual)
        .map(|incident| incident.severity.severity())
        .max();
    let automatic = open
        .into_iter()
        .find(|incident| incident.source == IncidentSource::Auto);
    let name = registry.english_label(component);

    if current == ComponentStatus::Operational {
        let Some(mut incident) = automatic else { return Ok(()) };
        update!(incident { resolved_at: at }).await?;
        let lasted = duration(minutes_between(incident.started_at, at));
        let text = format!("✅ {name} recovered after {lasted}.");
        if incident.affected_by.is_some() {
            // Its outage was a part of the other one's alert, and so is its recovery...
            tracing::info!("[system-status] {text}");
        } else {
            batch.change(component, &name, text, true).await;
        }

        return Ok(());
    }

    // People already know: somebody posted an incident that is at least as severe...
    if automatic.is_none() && known.is_some_and(|known| current.severity() <= known) {
        return Ok(());
    }

    let mut after_deploy = String::new();
    if let Some(mut incident) = automatic {
        if current.severity() > incident.severity.severity() {
            update!(incident {
                severity: current,
                message: message.map(str::to_owned)
            })
            .await?;
        }
    } else {
        create!(StatusIncident {
            component,
            severity: current,
            message: message.map(str::to_owned),
            started_at: at,
            affected_by: affected_by.map(str::to_owned),
        })
        .await?;
        if let Some(deploy) = StatusDeploy::just_before(at, settings().deploys.incident_window_minutes).await? {
            let after = minutes_between(deploy.deployed_at, at);
            after_deploy = format!(" ({after} min after deploy {})", deploy.label());
        }
    }

    let (icon, words) = (current.icon(), current.words());
    let text = format!("{icon} {name}: {words}. {}{after_deploy}", message.unwrap_or_default());
    batch.change(component, &name, text.trim_end().to_owned(), false).await;

    Ok(())
}

/// "Still down" for every major outage that is open for longer than `reminder_minutes`.
pub async fn remind(
    now: Timestamp,
    maintenance: &HashMap<String, StatusMaintenance>,
    registry: &SystemStatus,
) -> laravel::Result<()> {
    let Some(every) = settings().alerts.reminder_minutes.filter(|minutes| *minutes > 0) else {
        return Ok(());
    };
    let due = now - minutes(every);
    let incidents = StatusIncident::query()
        .filter(StatusIncident::resolved_at.is_null() & StatusIncident::severity.eq(ComponentStatus::MajorOutage))
        .filter(StatusIncident::started_at.le(due))
        .filter(StatusIncident::reminded_at.is_null() | StatusIncident::reminded_at.le(due))
        .get()
        .await?;

    for mut incident in incidents {
        update!(incident { reminded_at: now }).await?;
        if maintenance.contains_key(&incident.component) {
            continue;
        }
        let name = registry.english_label(&incident.component);
        let lasted = duration(minutes_between(incident.started_at, now));
        let what = incident.title.or(incident.message).unwrap_or_default();
        alerts::send(format!("🔴 Still down: {name} for {lasted}. {what}").trim_end()).await;
    }

    Ok(())
}

/// The scheduler can't report its own outage, so the first run after a gap records it.
pub async fn record_scheduler_gap(now: Timestamp) -> laravel::Result<()> {
    let last: Option<Timestamp> = db::table("status_components").max("checked_at").await?;
    let Some(last) = last else { return Ok(()) };
    let gap = minutes_between(last, now);
    if gap <= settings().thresholds.heartbeat_stale_minutes {
        return Ok(());
    }

    create!(StatusIncident {
        component: "scheduler",
        severity: ComponentStatus::MajorOutage,
        message: format!("No status checks ran for {gap} min (scheduler stopped or stuck)."),
        started_at: last,
        resolved_at: now,
    })
    .await?;
    let runs = Runs {
        runs: gap,
        outage_runs: gap,
        ..Runs::default()
    };
    rollup::add(time::today(), &[("scheduler".to_owned(), runs)]).await?;
    alerts::send(&format!(
        "⚠️ Scheduler: no status checks ran from {} to {} ({gap} min). Running again now.",
        minute(last),
        clock(now)
    ))
    .await;

    Ok(())
}
