use laravel::abort;
use laravel::http::{Created, Request};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::{ValidRequest, ValidatesRequest, invalid};
use serde_json::{Value, json};

use super::middleware::has_token;
use super::pages::PageQuery;
use crate::config::settings;
use crate::reads::{self, Range};
use crate::services::deploys::{self, NewDeploy};
use crate::support::time;

/// Whoever deploys, with the token of `deploys`.
#[laravel::input]
pub struct RecordDeploy {
    #[validate(required, max_length(100))]
    pub version: String,
    #[validate(max_length(64))]
    pub commit: Option<String>,
    #[validate(max_length(500))]
    pub note: Option<String>,
    #[validate(max_length(191))]
    pub deployed_by: Option<String>,
    pub deployed_at: Option<Timestamp>,
}

impl ValidatesRequest for RecordDeploy {
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        let settings = settings();
        let token = settings.deploys.token.as_deref().or_abort(404)?;
        if !has_token(request, token) {
            return Err(abort(401));
        }

        Ok(true)
    }
}

pub async fn record_deploy(form: ValidRequest<RecordDeploy>) -> laravel::Result<Created<Value>> {
    let (form, _) = form.into_parts();
    let deploy = deploys::record(NewDeploy {
        version: form.version,
        commit: form.commit,
        note: form.note,
        deployed_by: form.deployed_by,
        deployed_at: form.deployed_at,
    })
    .await?;

    Ok(Created(json!({ "data": deploys::payload(&deploy) })))
}

#[laravel::query]
pub struct RangeQuery {
    pub range: Option<String>,
}

/// A machine learns about a wrong range, where the page falls back to 90 days.
pub async fn summary(Query(query): Query<RangeQuery>) -> laravel::Result<Json<Value>> {
    let range = match query.range.as_deref() {
        None => Range::default(),
        Some(wanted) => match Range::ALL.into_iter().find(|range| range.key() == wanted) {
            Some(range) => range,
            None => invalid!(range => "The range is 1h, 24h, 7d or 90d."),
        },
    };
    let data = reads::summary::summary(range).await?;

    Ok(Json(json!({ "data": data, "meta": meta() })))
}

pub async fn component(Params(component): Params<String>) -> laravel::Result<Json<Value>> {
    let data = reads::component::component(&component).await?;

    Ok(Json(json!({ "data": data, "meta": meta() })))
}

pub async fn incidents(Query(query): Query<PageQuery>) -> laravel::Result<Json<Value>> {
    let mut page = reads::summary::incidents(query.page.unwrap_or(1), query.per_page).await?;
    if let (Value::Object(own), Value::Object(more)) = (&mut page["meta"], meta()) {
        own.extend(more);
    }

    Ok(Json(page))
}

fn meta() -> Value {
    json!({
        "app": laravel::config().app.name,
        "package_version": env!("CARGO_PKG_VERSION"),
        "generated_at": time::iso(time::now()),
    })
}
