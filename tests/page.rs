use laravel::testing::prelude::*;

use crate::common::{check, create, freeze, probe_answers, with};

fn in_kurdish() -> Application {
    with(|_| {}).with_env("APP_LOCALE", "ckb").create()
}

#[laravel::test(app = create)]
async fn the_page_shows_the_components_and_the_forms_of_a_manager(app: Application) {
    app.get("/system-status")
        .header("x-role", "manager")
        .await
        .assert_ok()
        .assert_see("System Status")
        .assert_see_html(r#"dir="ltr""#)
        .assert_see_html(r#"data-can-manage="1""#)
        .assert_see_html(r#"<option value="queue">Queue workers</option>"#)
        .assert_see_html(r#"id="sstPostmortem"#)
        .assert_see_html("/vendor/system-status/status.js?id=");
}

#[laravel::test(app = create)]
async fn a_link_of_an_inertia_application_opens_the_page_in_full(app: Application) {
    app.get("/system-status")
        .header("x-role", "viewer")
        .header("x-inertia", "true")
        .await
        .assert_status(409)
        .assert_header("x-inertia-location", "http://localhost/system-status");
}

#[laravel::test(app = create)]
async fn a_viewer_gets_no_forms(app: Application) {
    app.get("/system-status")
        .header("x-role", "viewer")
        .await
        .assert_see_html(r#"data-can-manage="0""#)
        .assert_dont_see_html("sstIncidentForm")
        .assert_dont_see_html("data-csrf");
}

#[laravel::test(app = create)]
async fn every_id_of_the_page_is_used_once(app: Application) {
    let page = app.get("/system-status").header("x-role", "manager").await;
    let page = page.text();
    let mut ids: Vec<_> = page
        .split(" id=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    let all = ids.len();
    ids.sort_unstable();
    ids.dedup();

    assert!(all > 50);
    assert_eq!(ids.len(), all);
}

#[laravel::test(app = in_kurdish)]
async fn the_page_reads_right_to_left_in_kurdish(app: Application) {
    app.get("/system-status")
        .header("x-role", "manager")
        .await
        .assert_ok()
        .assert_see_html(r#"<html lang="ckb" dir="rtl">"#)
        .assert_see("سیستەم");
}

#[laravel::test(app = create)]
async fn every_asset_of_the_page_is_served(app: Application) {
    for file in [
        "status.css",
        "status.js",
        "layout.css",
        "layout.js",
        "tailwind.css",
        "report.css",
        "report.js",
        "icons.css",
        "icons.woff2",
    ] {
        app.get(format!("/vendor/system-status/{file}")).await.assert_ok();
    }
}

#[laravel::test(app = create)]
async fn the_summary_answers_for_every_range(app: Application) -> laravel::Result<()> {
    freeze(&app);
    check(&app, 2).await;

    for (range, bars) in [("1h", 60), ("24h", 96), ("7d", 84), ("90d", 90)] {
        let summary = app
            .get(format!("/system-status/summary?range={range}"))
            .header("x-role", "viewer")
            .await;
        summary
            .assert_ok()
            .assert_json_path("data.range.key", range)
            .assert_json_path("data.overall.level", "operational")
            .assert_json_count_at("data.groups", 3);
        let shown = summary.json()["data"]["groups"][0]["components"][0]["days"]
            .as_array()
            .map(Vec::len);
        assert_eq!(shown, Some(bars), "{range}");
    }
    // An old bookmark shows the default...
    app.get("/system-status/summary?range=5y")
        .header("x-role", "viewer")
        .await
        .assert_json_path("data.range.key", "90d");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_component_opens_with_its_checks_and_traffic(app: Application) -> laravel::Result<()> {
    freeze(&app);
    probe_answers("queue", "degraded").await?;
    check(&app, 2).await;
    for _ in 0..3 {
        app.get("/api/orders").await.assert_ok();
    }
    app.tick("system-status:traffic").await?;

    let queue = app
        .get("/system-status/components/queue")
        .header("x-role", "viewer")
        .await;
    queue
        .assert_ok()
        .assert_json_path("data.status", "degraded")
        .assert_json_fragment(json!({ "message": "Slow" }));
    let orders = app
        .get("/system-status/components/orders")
        .header("x-role", "viewer")
        .await;
    orders.assert_ok().assert_json_fragment(json!({ "requests": 3 }));
    app.get("/system-status/components/missing")
        .header("x-role", "viewer")
        .await
        .assert_not_found();

    Ok(())
}
