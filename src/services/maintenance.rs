//! Planned work: its components show "Maintenance", raise no alert, and the time doesn't count.

use std::collections::HashMap;

use laravel::db::Json;
use laravel::model::{create, update};
use laravel::time::Timestamp;
use serde_json::{Value, json};

use crate::alerts;
use crate::engine::listened;
use crate::events::{MaintenanceEnded, MaintenanceStarted};
use crate::models::StatusMaintenance;
use crate::registry::registry;
use crate::support::{cut, time};

/// A window that somebody plans.
#[derive(Clone, Debug)]
pub struct NewMaintenance {
    pub title: String,
    pub message: Option<String>,
    pub components: Vec<String>,
    pub starts_at: Timestamp,
    pub ends_at: Timestamp,
    pub created_by: Option<String>,
}

pub async fn schedule(new: NewMaintenance) -> laravel::Result<StatusMaintenance> {
    let registry = registry().await?;
    let mut components: Vec<String> = Vec::new();
    for component in new.components {
        if !registry.exists(&component) {
            return Err(laravel::abort_with(422, format!("Unknown component [{component}].")));
        }
        if !components.contains(&component) {
            components.push(component);
        }
    }
    if components.is_empty() {
        return Err(laravel::abort_with(422, "Choose at least one component."));
    }
    if new.ends_at <= new.starts_at {
        return Err(laravel::abort_with(422, "The window must end after it starts."));
    }

    create!(StatusMaintenance {
        title: cut(&new.title, 200),
        message: new.message,
        components: Json(components),
        starts_at: new.starts_at,
        ends_at: new.ends_at,
        created_by: new.created_by.map(|name| cut(&name, 191)),
    })
    .await
}

/// Ends a window now. One that hasn't started is deleted.
pub async fn end(mut maintenance: StatusMaintenance) -> laravel::Result<()> {
    let now = time::now();
    if maintenance.starts_at > now {
        maintenance.delete().await?;
    } else if maintenance.ends_at > now {
        update!(maintenance { ends_at: now }).await?;
    }

    Ok(())
}

/// Tells about the windows that just started or ended. Returns the active ones by component.
pub(crate) async fn announce(now: Timestamp) -> laravel::Result<HashMap<String, StatusMaintenance>> {
    let started = StatusMaintenance::query()
        .filter(StatusMaintenance::starts_at.le(now) & StatusMaintenance::ends_at.gt(now))
        .filter(StatusMaintenance::announced_at.is_null())
        .get()
        .await?;
    for mut maintenance in started {
        update!(maintenance { announced_at: now }).await?;
        alerts::event("maintenance.started", payload(&maintenance), false).await;
        listened(MaintenanceStarted { maintenance }.dispatch().await);
    }

    let ended = StatusMaintenance::query()
        .filter(StatusMaintenance::ends_at.le(now) & StatusMaintenance::ended_at.is_null())
        .get()
        .await?;
    for mut maintenance in ended {
        let announced_at = maintenance.announced_at.unwrap_or(maintenance.starts_at);
        update!(maintenance {
            ended_at: now,
            announced_at
        })
        .await?;
        alerts::event("maintenance.ended", payload(&maintenance), false).await;
        listened(MaintenanceEnded { maintenance }.dispatch().await);
    }

    StatusMaintenance::active_by_component(now).await
}

fn payload(maintenance: &StatusMaintenance) -> Value {
    json!({
        "id": maintenance.id,
        "title": maintenance.title,
        "components": *maintenance.components,
        "starts_at": time::iso(maintenance.starts_at),
        "ends_at": time::iso(maintenance.ends_at),
    })
}
