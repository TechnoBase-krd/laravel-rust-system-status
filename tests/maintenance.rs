use laravel::http::client;
use laravel::testing::prelude::*;
use system_status::ComponentStatus;
use system_status::models::{StatusIncident, StatusMaintenance};

use crate::common::{check, create, freeze, probe_answers, slack, status_of, with_slack};

#[laravel::test(app = with_slack)]
async fn a_window_hides_the_failure_and_counts_as_no_downtime(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    freeze(&app);
    app.command("status:maintenance database --minutes 5")
        .await
        .assert_successful();
    probe_answers("database", "outage").await?;
    check(&app, 3).await;

    assert_eq!(status_of("database").await?, ComponentStatus::Maintenance);
    assert_eq!(StatusIncident::query().count().await?, 0);
    assert!(!slack(&http).iter().any(|text| text.contains("major outage")));
    app.get("/system-status/summary")
        .header("x-role", "viewer")
        .await
        .assert_json_path("data.overall.level", "maintenance")
        .assert_json_count_at("data.maintenances", 1);

    // It is still down when the window ends...
    check(&app, 5).await;
    assert_eq!(status_of("database").await?, ComponentStatus::MajorOutage);
    assert_eq!(StatusIncident::query().count().await?, 1);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_manager_plans_and_ends_a_window(app: Application) -> laravel::Result<()> {
    freeze(&app);
    let planned = app
        .post("/system-status/maintenances")
        .header("x-role", "manager")
        .json(json!({
            "title": "New disks",
            "components": ["database", "queue"],
            "starts_at": "2026-12-15T09:59:00Z",
            "ends_at": "2026-12-15T11:00:00Z",
        }))
        .await;
    planned.assert_created();
    let window = StatusMaintenance::query().first_or_fail().await?;
    assert_eq!(window.created_by.as_deref(), Some("manager"));

    app.delete(format!("/system-status/maintenances/{}", window.id))
        .header("x-role", "manager")
        .await
        .assert_ok();
    check(&app, 1).await;
    assert_eq!(status_of("database").await?, ComponentStatus::Operational);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_window_that_has_not_started_is_cancelled(app: Application) -> laravel::Result<()> {
    app.command("status:maintenance --all --start '2099-01-01 02:00'")
        .await
        .assert_successful();
    app.command("status:maintenance --list")
        .await
        .assert_output_contains("2099-01-01 02:00");
    let window = StatusMaintenance::query().first_or_fail().await?;
    app.command(&format!("status:maintenance --end {}", window.id))
        .await
        .assert_successful();

    assert_eq!(StatusMaintenance::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_form_is_validated(app: Application) {
    app.post("/system-status/maintenances")
        .header("x-role", "manager")
        .json(json!({
            "title": "",
            "components": [],
            "starts_at": "2026-12-15T11:00:00Z",
            "ends_at": "2026-12-15T10:00:00Z",
        }))
        .await
        .assert_invalid(&["title", "components", "ends_at"]);
}
