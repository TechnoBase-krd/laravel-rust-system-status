use laravel::testing::prelude::*;

use crate::common::{create, with};

fn turned_off() -> Application {
    with(|status| status.enabled = false).create()
}

#[laravel::test(app = create)]
async fn a_guest_is_sent_to_the_login(app: Application) {
    app.get("/system-status").await.assert_redirect_to("/login");
    app.get("/system-status/summary")
        .header("accept", "application/json")
        .await
        .assert_unauthorized();
}

#[laravel::test(app = create)]
async fn only_somebody_who_may_view_opens_the_page(app: Application) {
    app.get("/system-status")
        .header("x-role", "nobody")
        .await
        .assert_forbidden();
    app.get("/system-status").header("x-role", "viewer").await.assert_ok();
}

#[laravel::test(app = create)]
async fn a_viewer_manages_nothing(app: Application) {
    for path in ["incidents", "maintenances", "security/unblock"] {
        app.post(format!("/system-status/{path}"))
            .header("x-role", "viewer")
            .json(json!({}))
            .await
            .assert_forbidden();
    }
    app.delete("/system-status/maintenances/1")
        .header("x-role", "viewer")
        .await
        .assert_forbidden();
}

#[laravel::test(app = turned_off)]
async fn a_package_that_is_off_answers_404(app: Application) {
    for path in ["", "/summary", "/incidents", "/api/summary", "/reports/2026-12.html"] {
        app.get(format!("/system-status{path}"))
            .header("x-role", "manager")
            .await
            .assert_not_found();
    }
    app.command("status:check")
        .await
        .assert_successful()
        .assert_error_output_contains("turned off");
}
