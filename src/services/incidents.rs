//! Incidents that people post, their timeline and their postmortem.

use laravel::db;
use laravel::model::{create, update as change};
use serde_json::json;

use crate::alerts;
use crate::engine::listened;
use crate::events::{IncidentAction, IncidentUpdated};
use crate::models::{StatusIncident, StatusIncidentNote};
use crate::registry::registry;
use crate::support::cut;
use crate::support::time::{self, duration, minutes_between};
use crate::{ComponentStatus, IncidentSource, IncidentState};

/// An incident that somebody posts. It holds its component until it is resolved.
#[derive(Clone, Debug)]
pub struct NewIncident {
    pub component: String,
    pub severity: ComponentStatus,
    pub title: String,
    pub message: Option<String>,
    pub state: IncidentState,
    pub author: Option<String>,
}

pub async fn post(new: NewIncident) -> laravel::Result<StatusIncident> {
    let registry = registry().await?;
    if !registry.exists(&new.component) {
        return Err(laravel::abort_with(
            422,
            format!("Unknown component [{}].", new.component),
        ));
    }
    if !new.severity.is_problem() {
        return Err(laravel::abort_with(422, "An incident is degraded or a major outage."));
    }
    if new.state == IncidentState::Resolved {
        return Err(laravel::abort_with(422, "A new incident cannot start resolved."));
    }

    let now = time::now();
    let author = new.author.map(|author| cut(&author, 191));
    let title = cut(&new.title, 200);
    let message = new
        .message
        .filter(|message| !message.trim().is_empty())
        .map(|message| cut(&message, 500));
    let (incident, note) = db::transaction(async |_| {
        let incident = create!(StatusIncident {
            component: &new.component,
            severity: new.severity,
            title: &title,
            message: &message,
            source: IncidentSource::Manual,
            state: new.state,
            created_by: &author,
            started_at: now,
        })
        .await?;
        let note = create!(StatusIncidentNote {
            incident_id: incident.id,
            state: new.state,
            message: message.as_ref().unwrap_or(&title),
            author: &author,
            created_at: now,
        })
        .await?;

        Ok((incident, note))
    })
    .await?;

    let (icon, name) = (new.severity.icon(), registry.english_label(&new.component));
    let (state, message) = (new.state.english(), message.unwrap_or_default());
    alerts::send(format!("{icon} {name}: {title} ({state}). {message}").trim_end()).await;
    tell(&incident, IncidentAction::Posted, Some(note), &name).await;

    Ok(incident)
}

/// Adds a step. "Resolved" closes the incident, also an automatic one: a new one opens only when
/// the component changes to a problem again.
pub async fn update(
    mut incident: StatusIncident,
    state: IncidentState,
    message: &str,
    author: Option<String>,
) -> laravel::Result<StatusIncident> {
    if incident.resolved_at.is_some() {
        return Err(laravel::abort_with(422, "This incident is already resolved."));
    }

    let now = time::now();
    let author = author.map(|author| cut(&author, 191));
    let note = db::transaction(async |_| {
        let note = create!(StatusIncidentNote {
            incident_id: incident.id,
            state,
            message,
            author: &author,
            created_at: now,
        })
        .await?;
        let resolved_at = (state == IncidentState::Resolved).then_some(now);
        change!(incident { state, resolved_at }).await?;

        Ok(note)
    })
    .await?;

    let name = registry().await?.english_label(&incident.component);
    let text = if state == IncidentState::Resolved {
        let lasted = duration(minutes_between(incident.started_at, now));
        let title = incident.title.as_deref().unwrap_or("incident");

        format!("✅ {name}: {title} resolved after {lasted}. {message}")
    } else {
        format!("📝 {name} — {}: {message}", state.english())
    };
    alerts::send(&text).await;
    tell(&incident, IncidentAction::Updated, Some(note), &name).await;

    Ok(incident)
}

/// What caused a resolved incident and how it was fixed.
pub async fn postmortem(mut incident: StatusIncident, text: Option<String>) -> laravel::Result<StatusIncident> {
    if incident.resolved_at.is_none() {
        return Err(laravel::abort_with(
            422,
            "Write the cause and fix once the incident is resolved.",
        ));
    }

    let postmortem = text.filter(|text| !text.trim().is_empty());
    change!(incident { postmortem }).await?;
    let name = registry().await?.english_label(&incident.component);
    tell(&incident, IncidentAction::Postmortem, None, &name).await;

    Ok(incident)
}

async fn tell(incident: &StatusIncident, action: IncidentAction, update: Option<StatusIncidentNote>, name: &str) {
    let step = update
        .as_ref()
        .map(|update| json!({ "state": update.state, "message": update.message, "author": update.author }));
    let data = json!({
        "id": incident.id,
        "component": incident.component,
        "label": name,
        "severity": incident.severity,
        "title": incident.title,
        "state": incident.state,
        "source": incident.source,
        "started_at": time::iso(incident.started_at),
        "resolved_at": incident.resolved_at.map(time::iso),
        "update": step,
        "postmortem": incident.postmortem,
    });
    alerts::event(&format!("incident.{}", action.key()), data, false).await;

    let event = IncidentUpdated {
        incident: incident.clone(),
        action,
        update,
    };
    listened(event.dispatch().await);
}
