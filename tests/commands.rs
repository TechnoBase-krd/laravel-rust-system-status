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

#[laravel::test(app = create)]
async fn the_doctor_ignores_a_language_that_the_application_does_not_have(app: Application) {
    app.command("status:doctor --no-http")
        .await
        .assert_output_missing("Labels (");
}

#[laravel::test(app = create)]
async fn the_skill_is_installed_once(app: Application) -> laravel::Result<()> {
    let folder = std::env::temp_dir().join(format!("system-status-skill-{}", std::process::id()));
    let install = format!("status:skill --path {}", folder.display());

    app.command(&install).await.assert_successful();
    let skill = std::fs::read_to_string(folder.join("system-status/SKILL.md"))?;
    assert!(skill.starts_with("---\nname: system-status\n"));
    app.command(&install).await.assert_failed();
    app.command(&format!("{install} --force")).await.assert_successful();

    std::fs::remove_dir_all(folder)?;

    Ok(())
}
