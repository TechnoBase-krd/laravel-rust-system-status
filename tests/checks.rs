use laravel::db::values;
use laravel::event;
use laravel::testing::prelude::*;
use system_status::events::ComponentStatusChanged;
use system_status::models::{StatusComponent, StatusIncident};
use system_status::{ComponentStatus, StatusSignal};

use crate::common::{check, create, freeze, probe_answers, status_of, with};

fn watching_latency() -> Application {
    with(|status| {
        status.thresholds.latency_degraded_p95_ms = Some(500);
        status.thresholds.latency_outage_p95_ms = Some(5_000);
    })
    .create()
}

async fn traffic(component: &str, requests: i64, errors: i64, slow: bool) -> laravel::Result<()> {
    let at = laravel::now().timestamp() - laravel::time::SignedDuration::from_mins(3);
    let (le_100, le_1000) = if slow { (0, requests) } else { (requests, 0) };
    laravel::db::table("status_route_buckets")
        .insert(values! {
            component: component,
            route: "GET api/orders",
            bucket_at: at,
            requests: requests,
            errors: errors,
            total_ms: requests * 100,
            le_100: le_100,
            le_1000: le_1000,
        })
        .await?;

    Ok(())
}

#[laravel::test(app = create)]
async fn a_healthy_run_stores_every_component(app: Application) -> laravel::Result<()> {
    check(&app, 1).await;

    assert_eq!(StatusComponent::query().count().await?, 5);
    assert_eq!(status_of("database").await?, ComponentStatus::Operational);
    assert_eq!(StatusIncident::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_change_is_confirmed_by_two_runs(app: Application) -> laravel::Result<()> {
    freeze(&app);
    check(&app, 1).await;
    probe_answers("database", "outage").await?;

    check(&app, 1).await;
    assert_eq!(status_of("database").await?, ComponentStatus::Operational);

    let events = event::fake();
    check(&app, 1).await;
    assert_eq!(status_of("database").await?, ComponentStatus::MajorOutage);
    events.assert_dispatched_where::<ComponentStatusChanged>(|change| {
        change.component == "database" && change.current == ComponentStatus::MajorOutage
    });

    Ok(())
}

#[laravel::test(app = create)]
async fn a_single_bad_run_is_ignored(app: Application) -> laravel::Result<()> {
    freeze(&app);
    probe_answers("database", "outage").await?;
    check(&app, 1).await;
    probe_answers("database", "ok").await?;
    check(&app, 2).await;

    assert_eq!(status_of("database").await?, ComponentStatus::Operational);
    assert_eq!(StatusIncident::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = create)]
async fn an_incident_opens_gets_worse_and_ends(app: Application) -> laravel::Result<()> {
    freeze(&app);
    probe_answers("queue", "degraded").await?;
    check(&app, 2).await;
    let incident = StatusIncident::query().first_or_fail().await?;
    assert_eq!(incident.severity, ComponentStatus::Degraded);
    assert_eq!(incident.message.as_deref(), Some("Slow"));

    probe_answers("queue", "outage").await?;
    check(&app, 2).await;
    let incident = StatusIncident::find_or_fail(incident.id).await?;
    assert_eq!(incident.severity, ComponentStatus::MajorOutage);

    probe_answers("queue", "ok").await?;
    check(&app, 2).await;
    let incident = StatusIncident::find_or_fail(incident.id).await?;
    assert!(incident.resolved_at.is_some());
    assert_eq!(StatusIncident::query().count().await?, 1);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_probe_that_fails_is_an_outage_and_a_skipped_one_is_not_configured(app: Application) -> laravel::Result<()> {
    freeze(&app);
    probe_answers("database", "error").await?;
    probe_answers("queue", "skipped").await?;
    check(&app, 2).await;

    assert_eq!(status_of("database").await?, ComponentStatus::MajorOutage);
    let queue = StatusComponent::query()
        .filter(StatusComponent::component.eq("queue"))
        .first_or_fail()
        .await?;
    assert!(!queue.configured);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_error_rate_of_the_routes_decides(app: Application) -> laravel::Result<()> {
    freeze(&app);
    traffic("orders", 100, 10, false).await?;
    traffic("api_other", 5, 5, false).await?;
    check(&app, 2).await;

    assert_eq!(status_of("orders").await?, ComponentStatus::Degraded);
    // Too few requests to judge...
    assert_eq!(status_of("api_other").await?, ComponentStatus::Operational);

    Ok(())
}

#[laravel::test(app = create)]
async fn slowness_counts_only_with_a_threshold(app: Application) -> laravel::Result<()> {
    freeze(&app);
    traffic("orders", 100, 0, true).await?;
    check(&app, 2).await;

    assert_eq!(status_of("orders").await?, ComponentStatus::Operational);

    Ok(())
}

#[laravel::test(app = watching_latency)]
async fn a_slow_component_is_degraded(app: Application) -> laravel::Result<()> {
    freeze(&app);
    traffic("orders", 100, 0, true).await?;
    check(&app, 2).await;

    assert_eq!(status_of("orders").await?, ComponentStatus::Degraded);

    Ok(())
}

#[laravel::test(app = create)]
async fn requests_are_counted_without_the_page_itself(app: Application) -> laravel::Result<()> {
    app.get("/api/orders").await.assert_ok();
    app.get("/broken").await.assert_internal_server_error();
    app.get("/system-status").header("x-role", "viewer").await.assert_ok();
    app.get("/missing").await.assert_not_found();
    app.tick("system-status:traffic").await?;

    let rows: Vec<(String, i64, i64)> = laravel::db::table("status_route_buckets")
        .select(["route", "requests", "errors"])
        .order_by("route")
        .get()
        .await?;
    assert_eq!(rows, [("GET /api/orders".into(), 1, 0), ("GET /broken".into(), 1, 1)]);

    Ok(())
}

#[laravel::test(app = create)]
async fn signals_of_the_application_count(app: Application) -> laravel::Result<()> {
    freeze(&app);
    for _ in 0..4 {
        StatusSignal::failure("api_other", "The provider said no").await;
    }
    StatusSignal::success("api_other").await;
    check(&app, 2).await;

    assert_eq!(status_of("api_other").await?, ComponentStatus::MajorOutage);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_scheduler_that_stood_still_leaves_a_resolved_incident(app: Application) -> laravel::Result<()> {
    freeze(&app);
    check(&app, 1).await;
    app.travel(30.minutes());
    check(&app, 1).await;

    let incident = StatusIncident::query().first_or_fail().await?;
    assert_eq!(incident.component, "scheduler");
    assert!(incident.resolved_at.is_some());

    Ok(())
}
