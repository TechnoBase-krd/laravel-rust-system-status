mod api;
mod manage;
pub(crate) mod middleware;
mod pages;

use laravel::http::middleware::{PreventRequestForgery, Throttle};
use laravel::lang;
use laravel::routing::Router;
use serde_json::{Value, json};

use crate::config::StatusConfig;
use crate::config::settings;
use middleware::{can_manage, can_view, ensure_enabled, has_api_token};

/// What a mailed report needs, since it can't load the stylesheets.
pub(crate) const REPORT_CSS: &str = concat!(
    include_str!("../../public/layout.css"),
    include_str!("../../public/status.css"),
    include_str!("../../public/report.css"),
);

pub(crate) fn web(route: &mut Router, settings: &StatusConfig) {
    let prefix = format!("/{}", settings.path);
    route
        .prefix(&prefix)
        .middleware((ensure_enabled, can_view))
        .group(|route| {
            route.get("/", pages::index);
            route.get("/summary", pages::summary);
            route.get("/components/{component}", pages::component);
            route.get("/incidents", pages::incidents);
            route.get("/security/{event}", pages::finding);
            route.get("/reports/{file}", pages::report);

            route.middleware(can_manage).group(|route| {
                route.post("/incidents", manage::post_incident);
                route.post("/incidents/{incident}/updates", manage::update_incident);
                route.patch("/incidents/{incident}", manage::write_postmortem);
                route.post("/security/unblock", manage::unblock);
                route.post("/maintenances", manage::schedule_maintenance);
                route.delete("/maintenances/{maintenance}", manage::end_maintenance);
            });
        });
}

/// For machines: a token instead of a session.
pub(crate) fn machines(route: &mut Router, settings: &StatusConfig) {
    let prefix = format!("/{}", settings.path);
    route.prefix(&prefix).middleware(ensure_enabled).group(|route| {
        route
            .post("/deploys", api::record_deploy)
            .middleware(Throttle::per_minute(30).bucket("system-status-deploys"))
            .without_middleware::<PreventRequestForgery>();

        let limit = Throttle::per_minute(settings.api.per_minute.max(1)).bucket("system-status-api");
        route.prefix("/api").middleware((limit, has_api_token)).group(|route| {
            route.get("/summary", api::summary);
            route.get("/components/{component}", api::component);
            route.get("/incidents", api::incidents);
        });
    });
}

/// What the layout needs.
pub(crate) fn shell(title: &str) -> Value {
    let settings = settings();
    let locale = lang::locale();
    let language = locale.split(['-', '_']).next().unwrap_or_default();
    let is_rtl = settings.rtl_locales.iter().any(|known| known == language);

    json!({
        "title": title,
        "locale": locale.replace('_', "-"),
        "is_rtl": is_rtl,
        "brand": settings.brand,
        "back_url": laravel::url::to(&settings.back_url),
        "stylesheets": settings.extra_css,
    })
}
