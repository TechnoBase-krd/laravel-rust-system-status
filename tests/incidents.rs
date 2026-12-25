use laravel::testing::prelude::*;
use system_status::models::{StatusIncident, StatusIncidentNote};
use system_status::{ComponentStatus, IncidentState};

use crate::common::{check, create, freeze, probe_answers, status_of};

async fn post(app: &Application) -> i64 {
    let posted = app
        .post("/system-status/incidents")
        .header("x-role", "manager")
        .json(json!({
            "component": "orders",
            "severity": "major_outage",
            "state": "investigating",
            "title": "Orders fail",
            "message": "We are looking.",
        }))
        .await;
    posted.assert_created();

    posted.json()["data"]["id"].as_i64().expect("an ID")
}

async fn update(app: &Application, id: i64, state: &str) -> laravel::testing::TestResponse {
    app.post(format!("/system-status/incidents/{id}/updates"))
        .header("x-role", "manager")
        .json(json!({ "state": state, "message": "News" }))
        .await
}

#[laravel::test(app = create)]
async fn a_posted_incident_holds_the_component_until_it_is_resolved(app: Application) -> laravel::Result<()> {
    freeze(&app);
    let id = post(&app).await;
    check(&app, 3).await;
    assert_eq!(status_of("orders").await?, ComponentStatus::MajorOutage);
    assert_eq!(StatusIncident::query().count().await?, 1);

    update(&app, id, "resolved").await.assert_created();
    check(&app, 2).await;
    assert_eq!(status_of("orders").await?, ComponentStatus::Operational);
    let incident = StatusIncident::find_or_fail(id).await?;
    assert_eq!(incident.state, Some(IncidentState::Resolved));
    assert_eq!(incident.created_by.as_deref(), Some("manager"));
    assert_eq!(StatusIncidentNote::query().count().await?, 2);

    update(&app, id, "monitoring").await.assert_invalid(&["state"]);

    Ok(())
}

#[laravel::test(app = create)]
async fn an_automatic_incident_can_be_resolved_by_hand(app: Application) -> laravel::Result<()> {
    freeze(&app);
    probe_answers("queue", "outage").await?;
    check(&app, 2).await;
    let incident = StatusIncident::query().first_or_fail().await?;

    update(&app, incident.id, "resolved").await.assert_created();
    assert!(StatusIncident::find_or_fail(incident.id).await?.resolved_at.is_some());

    Ok(())
}

#[laravel::test(app = create)]
async fn a_postmortem_is_for_resolved_incidents(app: Application) -> laravel::Result<()> {
    let id = post(&app).await;
    let write = async || {
        app.patch(format!("/system-status/incidents/{id}"))
            .header("x-role", "manager")
            .json(json!({ "postmortem": "The disk was full." }))
            .await
    };
    write().await.assert_invalid(&["postmortem"]);
    update(&app, id, "resolved").await.assert_created();
    write()
        .await
        .assert_ok()
        .assert_json_path("data.postmortem", "The disk was full.");

    Ok(())
}

#[laravel::test(app = create)]
async fn the_form_is_validated(app: Application) {
    app.post("/system-status/incidents")
        .header("x-role", "manager")
        .json(json!({ "component": "orders", "severity": "operational", "state": "resolved" }))
        .await
        .assert_invalid(&["severity", "state", "title"]);
    app.post("/system-status/incidents")
        .header("x-role", "manager")
        .json(json!({ "component": "nothing", "severity": "degraded", "title": "x" }))
        .await
        .assert_invalid(&["component"]);
}

#[laravel::test(app = create)]
async fn the_incidents_come_in_pages_with_the_open_ones_first(app: Application) -> laravel::Result<()> {
    freeze(&app);
    let first = post(&app).await;
    for _ in 0..11 {
        app.travel(1.minutes());
        let id = post(&app).await;
        update(&app, id, "resolved").await.assert_created();
    }

    let page = app.get("/system-status/incidents").header("x-role", "viewer").await;
    page.assert_ok()
        .assert_json_count_at("data", 10)
        .assert_json_path("data.0.id", first);
    app.get("/system-status/incidents?page=2")
        .header("x-role", "viewer")
        .await
        .assert_json_count_at("data", 2);

    Ok(())
}
