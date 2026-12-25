use laravel::testing::prelude::*;

use crate::common::{create, with};

fn with_token() -> Application {
    with(|status| {
        status.api.token = Some("read-me".into());
        status.deploys.token = Some("deploy-me".into());
    })
    .create()
}

#[laravel::test(app = create)]
async fn the_api_is_off_without_a_token(app: Application) {
    app.get("/system-status/api/summary")
        .token("x")
        .await
        .assert_not_found();
}

#[laravel::test(app = with_token)]
async fn the_api_needs_its_own_token(app: Application) {
    app.get("/system-status/api/summary").await.assert_unauthorized();
    app.get("/system-status/api/summary")
        .token("deploy-me")
        .await
        .assert_unauthorized();
    app.get("/system-status/api/summary")
        .token("read-me")
        .await
        .assert_ok()
        .assert_json_path("data.overall.level", "operational")
        .assert_json_structure(json!({ "data": {}, "meta": {} }));
    app.get("/system-status/api/summary?range=5y")
        .token("read-me")
        .header("accept", "application/json")
        .await
        .assert_invalid(&["range"]);
    app.get("/system-status/api/incidents")
        .header("x-system-status-token", "read-me")
        .await
        .assert_ok();
}

#[laravel::test(app = with_token)]
async fn the_api_shows_one_component(app: Application) {
    app.get("/system-status/api/components/orders")
        .token("read-me")
        .await
        .assert_ok()
        .assert_json_path("data.key", "orders");
    app.get("/system-status/api/components/missing")
        .token("read-me")
        .await
        .assert_not_found();
}

#[laravel::test(app = with_token)]
async fn the_token_opens_nothing_else(app: Application) {
    app.get("/system-status/summary")
        .token("read-me")
        .header("accept", "application/json")
        .await
        .assert_unauthorized();
    app.post("/system-status/deploys")
        .token("read-me")
        .json(json!({ "version": "1.0" }))
        .await
        .assert_unauthorized();
}
