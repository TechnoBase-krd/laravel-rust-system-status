use std::net::IpAddr;

use laravel::http::Created;
use laravel::lang;
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::{ValidRequest, invalid};
use serde_json::{Value, json};

use super::middleware::Viewer;
use crate::models::{StatusIncident, StatusMaintenance};
use crate::reads::summary::{incident, maintenance_row};
use crate::registry::registry;
use crate::security::blocker;
use crate::services::incidents::{self, NewIncident};
use crate::services::maintenance::{self, NewMaintenance};
use crate::{ComponentStatus, IncidentState};

#[laravel::input]
#[validate(anyone)]
pub struct PostIncident {
    #[validate(required)]
    pub component: String,
    #[validate(required, one_of([ComponentStatus::Degraded, ComponentStatus::MajorOutage]))]
    pub severity: ComponentStatus,
    #[validate(one_of([IncidentState::Investigating, IncidentState::Identified, IncidentState::Monitoring]))]
    pub state: Option<IncidentState>,
    #[validate(required, max_length(200))]
    pub title: String,
    #[validate(max_length(500))]
    pub message: Option<String>,
}

#[laravel::input]
#[validate(anyone)]
pub struct UpdateIncident {
    #[validate(required)]
    pub state: IncidentState,
    #[validate(required, max_length(2_000))]
    pub message: String,
}

#[laravel::input]
#[validate(anyone)]
pub struct WritePostmortem {
    #[validate(max_length(10_000))]
    pub postmortem: Option<String>,
}

#[laravel::input]
#[validate(anyone)]
pub struct ScheduleMaintenance {
    #[validate(required, max_length(200))]
    pub title: String,
    #[validate(max_length(2_000))]
    pub message: Option<String>,
    #[validate(required, min_items(1))]
    pub components: Vec<String>,
    #[validate(required)]
    pub starts_at: Timestamp,
    #[validate(required, after(starts_at))]
    pub ends_at: Timestamp,
}

#[laravel::input]
#[validate(anyone)]
pub struct Unblock {
    #[validate(required, ip)]
    pub ip: String,
}

pub async fn post_incident(form: ValidRequest<PostIncident>) -> laravel::Result<Created<Value>> {
    let (form, request) = form.into_parts();
    if !registry().await?.exists(&form.component) {
        invalid!(component => lang::get!("The selected component is invalid."));
    }

    let posted = incidents::post(NewIncident {
        component: form.component,
        severity: form.severity,
        title: form.title,
        message: form.message,
        state: form.state.unwrap_or(IncidentState::Investigating),
        author: Viewer::name(&request),
    })
    .await?;

    Ok(Created(json!({ "data": incident(posted.id).await? })))
}

pub async fn update_incident(
    Params(id): Params<i64>,
    form: ValidRequest<UpdateIncident>,
) -> laravel::Result<Created<Value>> {
    let (form, request) = form.into_parts();
    let found = StatusIncident::find_or_fail(id).await?;
    if found.resolved_at.is_some() {
        invalid!(state => lang::get!("This incident is already resolved."));
    }
    incidents::update(found, form.state, &form.message, Viewer::name(&request)).await?;

    Ok(Created(json!({ "data": incident(id).await? })))
}

pub async fn write_postmortem(
    Params(id): Params<i64>,
    Valid(form): Valid<WritePostmortem>,
) -> laravel::Result<Json<Value>> {
    let found = StatusIncident::find_or_fail(id).await?;
    if found.resolved_at.is_none() {
        invalid!(postmortem => lang::get!("Write the cause and fix once the incident is resolved."));
    }
    incidents::postmortem(found, form.postmortem).await?;

    Ok(Json(json!({ "data": incident(id).await? })))
}

pub async fn schedule_maintenance(form: ValidRequest<ScheduleMaintenance>) -> laravel::Result<Created<Value>> {
    let (form, request) = form.into_parts();
    let registry = registry().await?;
    if !form.components.iter().all(|component| registry.exists(component)) {
        invalid!(components => lang::get!("The selected component is invalid."));
    }

    let window = maintenance::schedule(NewMaintenance {
        title: form.title,
        message: form.message,
        components: form.components,
        starts_at: form.starts_at,
        ends_at: form.ends_at,
        created_by: Viewer::name(&request),
    })
    .await?;

    Ok(Created(json!({ "data": maintenance_row(&window, &registry) })))
}

pub async fn end_maintenance(Params(id): Params<i64>) -> laravel::Result<Json<Value>> {
    maintenance::end(StatusMaintenance::find_or_fail(id).await?).await?;

    Ok(Json(json!({ "data": { "ended": true } })))
}

pub async fn unblock(Valid(form): Valid<Unblock>) -> laravel::Result<Json<Value>> {
    // As it was stored...
    let ip = form
        .ip
        .parse::<IpAddr>()
        .map_or(form.ip, |ip| ip.to_canonical().to_string());
    let unblocked = blocker::unblock(&ip).await?;

    Ok(Json(json!({ "data": { "ip": ip, "unblocked": unblocked } })))
}
