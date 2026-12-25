use std::time::Instant;

use laravel::http::{Method, Next, Request, Response, middleware};
use laravel::prelude::*;
use laravel::{abort, task};
use serde_json::Value;

use crate::StatusUser;
use crate::config::settings;
use crate::probes::PROBE_HEADER;
use crate::registry::registry;
use crate::security::requests::{self, Answer, Facts};
use crate::security::visitor::{Matched, Visitor};
use crate::security::{blocker, is_ignored};
use crate::support::signature;

const BODY: usize = 65_536;

/// Global: answers blocked addresses, and counts and judges every request once it has its
/// response.
#[middleware]
pub async fn watch(request: Request, next: Next) -> laravel::Result<Response> {
    let settings = settings();
    if !settings.enabled {
        return Ok(next.run(request).await);
    }
    let visitor = Visitor::of(&request);
    if let Some(rest) = blocker::blocked_for(visitor.ip).await {
        let response = (StatusCode::FORBIDDEN, "Access denied.").into_response();

        return Ok(response
            .with_header("retry-after", rest.as_secs().max(1).to_string())
            .with_header("cache-control", "no-store"));
    }

    let started = Instant::now();
    let method = request.method().to_string();
    let is_probe = request.header(PROBE_HEADER).is_some();
    let is_judged = settings.security_enabled() && !is_ignored(visitor.ip) && !signature::is_valid(&request);
    let facts = is_judged.then(|| Facts::of(&request));
    let response = visitor.clone().scope(next.run(request)).await;

    let status = response.status().as_u16();
    if let (true, false, Some(route)) = (settings.record_traffic, is_probe, visitor.seen().matched) {
        let registry = registry().await?;
        if let Some(component) = registry.component_of(&route.uri) {
            let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
            let slow = ms >= settings.thresholds.slow_request_ms;
            registry.metrics.record(
                &component,
                &format!("{method} {}", route.uri),
                status >= 500,
                Some(ms),
                slow,
            );
        }
    }
    if let Some(facts) = facts {
        let is_html = response
            .headers()
            .get("content-type")
            .and_then(|kind| kind.to_str().ok())
            .is_some_and(|kind| kind.to_lowercase().contains("text/html"));
        let answer = Answer { status, is_html };
        // The visitor doesn't wait for it...
        let judged = task::background(async move {
            let current = visitor.clone();
            if let Err(error) = current.scope(requests::judge(facts, answer, &visitor)).await {
                tracing::debug!(%error, "a request could not be judged");
            }

            Ok(())
        });
        if let Err(error) = judged {
            tracing::debug!(%error, "a request could not be judged");
        }
    }

    Ok(response)
}

/// First in `web` and `api`, where the route is known.
#[middleware]
pub async fn mark_route(request: Request, next: Next) -> Response {
    if let (Some(visitor), Some(route)) = (Visitor::current(), request.current_route()) {
        let matched = Matched {
            uri: route.uri().to_owned(),
            params: route.params().iter().map(|(_, value)| value.clone()).collect(),
        };
        visitor.note(|seen| seen.matched = Some(matched));
    }

    next.run(request).await
}

/// Last in `web` and `api`, where the session and the form are known.
#[middleware]
pub async fn mark_user(mut request: Request, next: Next) -> laravel::Result<Response> {
    let settings = settings();
    let Some(visitor) = Visitor::current().filter(|visitor| settings.security_enabled() && !is_ignored(visitor.ip))
    else {
        return Ok(next.run(request).await);
    };

    let honeypot = &settings.security.honeypot;
    let has_traps = honeypot.enabled && (honeypot.field.is_some() || !honeypot.canaries.is_empty());
    if has_traps && request.method() != Method::GET && request.method() != Method::HEAD {
        request.load_input().await?;
        let filled = match (&honeypot.field, request.parse::<serde_json::Map<String, Value>>()) {
            (Some(field), Ok(input)) => input
                .get(field)
                .is_some_and(|value| !value.is_null() && value.as_str().is_none_or(|text| !text.trim().is_empty())),
            _ => false,
        };
        let canaries = request
            .content()
            .map(|body| requests::canaries_in(&String::from_utf8_lossy(&body[..body.len().min(BODY)])))
            .unwrap_or_default();
        visitor.note(|seen| {
            seen.field_filled = filled;
            seen.canaries = canaries;
        });
    }

    let session = request.session().ok().map(laravel::session::Session::id);
    let watches_country = settings.security.logins.enabled && settings.security.logins.session_country_change;
    let wants_country = watches_country && visitor.country.is_some() && session.is_some();
    let counts_records = visitor.seen().matched.is_some_and(|route| {
        requests::counts_records(&settings, request.method().as_str(), &route.uri, route.params.len())
    });
    if wants_country || counts_records {
        // A guard that the route doesn't have is no reason to fail...
        let user = registry().await?.user(&request).await.unwrap_or_default();
        visitor.note(|seen| {
            seen.user = user;
            seen.session = session;
        });
    }

    Ok(next.run(request).await)
}

/// The page answers 404 while the package is off.
#[middleware]
pub async fn ensure_enabled(request: Request, next: Next) -> laravel::Result<Response> {
    if !settings().enabled {
        return Err(abort(404));
    }

    Ok(next.run(request).await)
}

/// The user that `can_view` let in.
#[derive(Clone)]
pub struct Viewer(StatusUser);

impl Viewer {
    pub fn can_manage(request: &Request) -> bool {
        request.extension::<Self>().is_some_and(|viewer| viewer.0.can_manage)
    }

    pub fn name(request: &Request) -> Option<String> {
        request.extension::<Self>().map(|viewer| viewer.0.name.clone())
    }
}

#[middleware]
pub async fn can_view(mut request: Request, next: Next) -> laravel::Result<Response> {
    let Some(user) = registry().await?.user(&request).await? else {
        let settings = settings();
        return match &settings.login_url {
            Some(login) if !request.wants_json() => Ok(Redirect::to(login).into_response()),
            _ => Err(abort(401)),
        };
    };
    if !user.can_view {
        return Err(abort(403));
    }
    request.extensions_mut().insert(Viewer(user));

    Ok(next.run(request).await)
}

/// Runs after `can_view`.
#[middleware]
pub async fn can_manage(request: Request, next: Next) -> laravel::Result<Response> {
    if !Viewer::can_manage(&request) {
        return Err(abort(403));
    }

    Ok(next.run(request).await)
}

#[middleware]
pub async fn has_api_token(request: Request, next: Next) -> laravel::Result<Response> {
    let settings = settings();
    let token = settings.api.token.as_deref().or_abort(404)?;
    if !has_token(&request, token) {
        return Err(abort(401));
    }

    Ok(next.run(request).await)
}

/// `Authorization: Bearer ..` or `X-System-Status-Token: ..`
pub fn has_token(request: &Request, token: &str) -> bool {
    let given = request
        .bearer_token()
        .or_else(|| request.header("x-system-status-token"));

    !token.is_empty() && given.is_some_and(|given| signature::same(given, token))
}
