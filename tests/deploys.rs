use laravel::event;
use laravel::http::client;
use laravel::testing::prelude::*;
use system_status::events::DeployRecorded;
use system_status::models::StatusDeploy;

use crate::common::{check, create, freeze, probe_answers, slack, with, with_slack};

fn with_token() -> Application {
    with(|status| status.deploys.token = Some("deploy-me".into())).create()
}

#[laravel::test(app = create)]
async fn the_command_records_a_deploy(app: Application) -> laravel::Result<()> {
    let events = event::fake();
    app.command("status:deploy 1.8.2 --commit abc1234 --note Checkout --by Sam")
        .await
        .assert_successful();

    let deploy = StatusDeploy::query().first_or_fail().await?;
    assert_eq!(
        (deploy.version.as_str(), deploy.note.as_deref()),
        ("1.8.2", Some("Checkout"))
    );
    events.assert_dispatched::<DeployRecorded>();
    app.command("status:deploy --list")
        .await
        .assert_output_contains("1.8.2");

    Ok(())
}

#[laravel::test(app = with_token)]
async fn a_pipeline_records_a_deploy_with_the_token(app: Application) {
    let body = json!({ "version": "2.0", "commit": "abc1234" });
    app.post("/system-status/deploys")
        .json(body.clone())
        .await
        .assert_unauthorized();
    app.post("/system-status/deploys")
        .token("deploy-me")
        .json(body)
        .await
        .assert_created()
        .assert_json_path("data.version", "2.0");
    app.post("/system-status/deploys")
        .token("deploy-me")
        .json(json!({}))
        .await
        .assert_invalid(&["version"]);
}

#[laravel::test(app = with_slack)]
async fn an_outage_soon_after_a_deploy_names_it(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    freeze(&app);
    app.command("status:deploy 1.8.2 --commit abc1234")
        .await
        .assert_successful();
    app.travel(2.minutes());
    probe_answers("queue", "outage").await?;
    check(&app, 2).await;

    assert!(
        slack(&http).iter().any(|text| text.contains("1.8.2")),
        "{:?}",
        slack(&http)
    );
    app.get("/system-status/incidents")
        .header("x-role", "viewer")
        .await
        .assert_see("1.8.2");

    Ok(())
}
