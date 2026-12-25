//! An application with components whose probes answer what the test asks for.

use std::time::Duration;

use laravel::cache;
use laravel::foundation::ApplicationBuilder;
use laravel::http::Request;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use system_status::models::{StatusComponent, StatusSecurityEvent};
use system_status::probes::ProbeResult;
use system_status::{
    ComponentStatus, RegistersSystemStatus, StatusConfig, StatusUser, SystemStatus, SystemStatusServiceProvider,
};

pub const OFFICE: [u8; 4] = [203, 0, 113, 7];

/// `x-role: manager`, `viewer` or `nobody`. Without it the visitor is a guest.
async fn status_user(request: &Request) -> laravel::Result<Option<StatusUser>> {
    let Some(role) = request.header("x-role") else {
        return Ok(None);
    };

    Ok(Some(StatusUser {
        key: format!("admin:{role}"),
        name: role.to_owned(),
        can_view: role != "nobody",
        can_manage: role == "manager",
        watched: true,
    }))
}

async fn answer(component: &'static str) -> laravel::Result<ProbeResult> {
    let wanted: Option<String> = cache::get(&format!("fake:{component}")).await?;

    match wanted.as_deref() {
        None | Some("ok") => Ok(ProbeResult::ok("Fine")),
        Some("degraded") => Ok(ProbeResult::degraded("Slow")),
        Some("skipped") => Ok(ProbeResult::skipped("Not set up")),
        Some("error") => Err(laravel::abort(500)),
        Some(_) => Ok(ProbeResult::outage("Down")),
    }
}

pub fn components(status: &mut SystemStatus) {
    status
        .group("platform", "Platform", |group| {
            group
                .component("database", "Database")
                .check("Fake", || answer("database"));
            group
                .component("queue", "Queue workers")
                .check("Fake", || answer("queue"))
                .depends_on("database");
        })
        .group("mobile_api", "Mobile app API", |group| {
            group
                .component("orders", "Orders")
                .routes(["api/orders*", "broken"])
                .sla(99.5);
            group.component("api_other", "Other API");
        })
        .group("backoffice", "Backoffice", |group| {
            group.component("bo_other", "Other backoffice");
        })
        .access(status_user);
}

/// With more settings.
pub fn with(change: impl Fn(&mut StatusConfig) + Send + Sync + 'static) -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(SystemStatusServiceProvider);
        })
        .with_config(move |config, _| {
            change(config.section_mut::<StatusConfig>());
        })
        .with_services(|app| components(app.system_status()))
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/", || async { "Home" });
                route.get("/broken", || async { Err::<&str, _>(laravel::abort(500)) });
                route.get("/files/{file}", || async { "A file" });
                route.post("/contact", || async { "Thanks" });
            });
            routing.api(|route| {
                route.get("/orders", || async { "Orders" });
            });
        })
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_NAME", "Shop"),
            ("DATABASE_URL", "sqlite::memory:"),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
            ("QUEUE_CONNECTION", "sync"),
            ("MAIL_MAILER", "log"),
        ])
        .refresh_database()
}

pub fn create() -> Application {
    with(|_| {}).create()
}

pub async fn probe_answers(component: &str, answer: &str) -> laravel::Result<()> {
    cache::put(&format!("fake:{component}"), answer, 365.days()).await
}

/// Runs `status:check` this many times, one minute apart.
pub async fn check(app: &Application, times: usize) {
    for _ in 0..times {
        app.command("status:check").await.assert_successful();
        app.travel(1.minutes());
    }
}

pub fn freeze(app: &Application) {
    app.travel_to("2026-12-15T10:00:00Z".parse::<Timestamp>().expect("a time"));
}

pub async fn status_of(component: &str) -> laravel::Result<ComponentStatus> {
    Ok(StatusComponent::query()
        .filter(StatusComponent::component.eq(component))
        .first_or_fail()
        .await?
        .status)
}

/// Judging runs after the response, so a test waits for its finding.
pub async fn finding(kind: &str) -> laravel::Result<StatusSecurityEvent> {
    for _ in 0..100 {
        if let Some(found) = findings(kind).await?.pop() {
            return Ok(found);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    panic!("no finding of the kind `{kind}`");
}

pub async fn findings(kind: &str) -> laravel::Result<Vec<StatusSecurityEvent>> {
    StatusSecurityEvent::query()
        .filter(StatusSecurityEvent::kind.eq(kind))
        .get()
        .await
}

/// Long enough for the judging that a test expects to find nothing.
pub async fn settle() {
    tokio::time::sleep(Duration::from_millis(250)).await;
}

/// The texts that went to Slack.
pub fn slack(http: &laravel::http::client::HttpFake) -> Vec<String> {
    http.sent()
        .iter()
        .filter(|request| request.url().contains("hooks.slack.test"))
        .map(|request| request.data()["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

pub fn with_slack() -> Application {
    with(|status| {
        status.alerts.channels = vec!["slack".into()];
        status.alerts.slack_webhook = Some("https://hooks.slack.test/abc".into());
    })
    .create()
}
