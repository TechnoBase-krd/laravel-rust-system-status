use laravel::testing::prelude::*;
use system_status::models::{StatusCheck, StatusIncident};

use crate::common::{check, create, freeze, probe_answers};

#[laravel::test(app = create)]
async fn the_routes_are_listed_with_their_component(app: Application) {
    app.command("status:routes")
        .await
        .assert_successful()
        .assert_output_contains("api/orders")
        .assert_output_contains("bo_other");
}

#[laravel::test(app = create)]
async fn old_rows_are_deleted(app: Application) -> laravel::Result<()> {
    freeze(&app);
    probe_answers("queue", "outage").await?;
    check(&app, 2).await;
    probe_answers("queue", "ok").await?;
    check(&app, 2).await;
    app.travel(100.days());
    app.command("status:prune").await.assert_successful();

    assert_eq!(StatusCheck::query().count().await?, 0);
    assert_eq!(StatusIncident::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = create)]
async fn the_doctor_names_what_is_wrong(app: Application) {
    app.command("status:doctor --no-http")
        .await
        .assert_output_contains("status:check has never run")
        .assert_output_contains("problem(s)");
}
