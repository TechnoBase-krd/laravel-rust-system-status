use laravel::abort;
use laravel::http::{Download, Request, Response};
use laravel::prelude::*;
use serde_json::{Value, json};

use super::middleware::Viewer;
use super::shell;
use crate::config::settings;
use crate::reads::summary::page_url;
use crate::reads::{self, Range, report};
use crate::registry::registry;
use crate::texts::{self, text};

#[laravel::query]
pub struct SummaryQuery {
    pub range: Option<Range>,
}

#[laravel::query]
pub struct PageQuery {
    pub page: Option<u64>,
    pub per_page: Option<u64>,
}

pub async fn index(request: Request) -> laravel::Result<Response> {
    // A link of an Inertia application opens this page in full...
    if request.header("x-inertia").is_some() {
        let response = StatusCode::CONFLICT.into_response();

        return Ok(response.with_header("x-inertia-location", page_url("")));
    }

    let (registry, settings) = (registry().await?, settings());
    let can_manage = Viewer::can_manage(&request);
    let choices: Vec<_> = registry
        .groups()
        .iter()
        .map(|group| {
            let components: Vec<_> = group
                .components()
                .iter()
                .map(|component| json!({ "key": component.key, "label": registry.label(&component.key) }))
                .collect();

            json!({ "label": group.label(), "components": components })
        })
        .collect();
    let when_allowed = |path: &str| if can_manage { page_url(path) } else { String::new() };

    Ok(view(
        "system-status::index",
        json!({
            "page": shell(&text("system_status")),
            "title": text("system_status"),
            "can_manage": can_manage,
            "groups": choices,
            "t": texts::translated(),
            "refresh": { "1h": settings.refresh_seconds.hour, "default": settings.refresh_seconds.other },
            "report_url": reads::summary::report_url(&this_month(), "html"),
            "urls": {
                "summary": page_url("/summary"),
                "component": page_url("/components/__component__"),
                "security": page_url("/security/__event__"),
                "incidents": page_url("/incidents"),
                "unblock": when_allowed("/security/unblock"),
                "maintenance": when_allowed("/maintenances"),
                "maintenance_end": when_allowed("/maintenances/__id__"),
                "incident": when_allowed("/incidents"),
                "incident_update": when_allowed("/incidents/__id__/updates"),
                "incident_edit": when_allowed("/incidents/__id__"),
            },
        }),
    )
    .into_response())
}

fn this_month() -> String {
    crate::engine::rollup::month_of(crate::support::time::today())
}

pub async fn summary(Query(query): Query<SummaryQuery>) -> laravel::Result<Json<Value>> {
    let summary = reads::summary::summary(query.range.unwrap_or_default()).await?;

    Ok(Json(json!({ "data": summary })))
}

pub async fn component(Params(component): Params<String>) -> laravel::Result<Json<Value>> {
    let component = reads::component::component(&component).await?;

    Ok(Json(json!({ "data": component })))
}

pub async fn incidents(Query(query): Query<PageQuery>) -> laravel::Result<Json<Value>> {
    let page = reads::summary::incidents(query.page.unwrap_or(1), query.per_page).await?;

    Ok(Json(page))
}

pub async fn finding(Params(event): Params<i64>, request: Request) -> laravel::Result<Json<Value>> {
    let finding = reads::finding::finding(event, Viewer::can_manage(&request)).await?;

    Ok(Json(json!({ "data": finding })))
}

/// `2026-12.html`, `.csv` or `.pdf`.
pub async fn report(Params(file): Params<String>) -> laravel::Result<Response> {
    let (month, format) = file.split_once('.').or_abort(404)?;
    let month = report::parse_month(month).or_abort(404)?;
    let report = report::report(month).await?;
    let name = format!("uptime-{}.{format}", report.month);

    match format {
        "html" => Ok(report.html(true)?.into_response()),
        "csv" => Ok(Download::new(name, report.csv()).into_response()),
        "pdf" => Ok(Download::new(name, report.pdf()).into_response()),
        _ => Err(abort(404)),
    }
}
