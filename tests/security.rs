use laravel::http::client;
use laravel::testing::prelude::*;
use system_status::models::StatusSecurityEvent;
use system_status::{StatusConfig, StatusSecurity, StatusUser};

use crate::common::{OFFICE, create, finding, findings, settle, slack, with};

fn on(status: &mut StatusConfig) {
    status.security.enabled = true;
    status.alerts.channels = vec!["slack".into()];
    status.alerts.slack_webhook = Some("https://hooks.slack.test/abc".into());
}

fn watching() -> Application {
    with(on).create()
}

fn blocking() -> Application {
    with(|status| {
        on(status);
        status.security.block.enabled = true;
        status.security.honeypot.paths = vec!["old-admin".into()];
        status.security.block.cloudflare_token = Some("token".into());
        status.security.block.cloudflare_zone_id = Some("zone".into());
    })
    .create()
}

fn sam(role: &str) -> StatusUser {
    StatusUser {
        key: "admin:1".into(),
        name: role.into(),
        can_view: true,
        can_manage: true,
        watched: true,
    }
}

#[laravel::test(app = create)]
async fn nothing_is_watched_while_the_monitor_is_off(app: Application) -> laravel::Result<()> {
    for _ in 0..5 {
        app.get("/.env").with_ip(OFFICE).await;
    }
    settle().await;

    assert_eq!(StatusSecurityEvent::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = watching)]
async fn a_scanner_is_reported_once(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    for path in [
        "/.env",
        "/wp-login.php",
        "/.git/config",
        "/WP-Admin/setup.php",
        "/phpmyadmin/",
    ] {
        app.get(path).with_ip(OFFICE).await.assert_not_found();
        settle().await;
    }

    let found = finding("scanner").await?;
    assert_eq!(found.ip.as_deref(), Some("203.0.113.7"));
    assert_eq!(findings("scanner").await?.len(), 1);
    assert_eq!(slack(&http).len(), 1, "{:?}", slack(&http));

    Ok(())
}

#[laravel::test(app = watching)]
async fn attack_code_in_an_encoded_url_is_found(app: Application) -> laravel::Result<()> {
    let _http = client::fake();
    for _ in 0..4 {
        app.get("/?q=1%27%20UNION%20SELECT%20password%20FROM%20users")
            .with_ip(OFFICE)
            .await;
    }
    finding("injection").await?;

    Ok(())
}

#[laravel::test(app = watching)]
async fn normal_visitors_and_private_addresses_are_left_alone(app: Application) -> laravel::Result<()> {
    let _http = client::fake();
    for _ in 0..10 {
        app.get("/").with_ip(OFFICE).await.assert_ok();
        app.get("/api/orders?q=select+a+shirt")
            .with_ip(OFFICE)
            .await
            .assert_ok();
    }
    settle().await;

    assert_eq!(StatusSecurityEvent::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = blocking)]
async fn a_trap_blocks_the_address_also_at_cloudflare(app: Application) -> laravel::Result<()> {
    let http = client::fake().with(
        "api.cloudflare.com/*",
        json!({ "success": true, "result": { "id": "rule-1" } }),
    );
    app.get("/old-admin").with_ip(OFFICE).await;
    assert!(finding("honeypot").await?.is_critical());
    settle().await;

    app.get("/").with_ip(OFFICE).await.assert_forbidden();
    app.get("/").with_ip([198, 51, 100, 1]).await.assert_ok();
    http.assert_sent(|request| request.url().contains("api.cloudflare.com"));
    app.command("status:security --blocked")
        .await
        .assert_output_contains("203.0.113.7");

    app.post("/system-status/security/unblock")
        .header("x-role", "manager")
        .json(json!({ "ip": "203.0.113.7" }))
        .await
        .assert_ok()
        .assert_json_path("data.unblocked", true);
    app.get("/").with_ip(OFFICE).await.assert_ok();

    Ok(())
}

#[laravel::test(app = blocking)]
async fn a_block_ends_and_never_hits_a_private_address(app: Application) -> laravel::Result<()> {
    let _http = client::fake();
    app.get("/old-admin").with_ip([10, 0, 0, 5]).await;
    app.get("/old-admin").with_ip(OFFICE).await;
    finding("honeypot").await?;
    settle().await;

    app.get("/").with_ip([10, 0, 0, 5]).await.assert_ok();
    app.get("/").with_ip(OFFICE).await.assert_forbidden();
    app.travel(61.minutes());
    app.get("/").with_ip(OFFICE).await.assert_ok();

    Ok(())
}

#[laravel::test(app = watching)]
async fn the_hidden_field_catches_a_bot(app: Application) -> laravel::Result<()> {
    let _http = client::fake();
    let field = StatusSecurity::honeypot()?.to_string();
    assert!(field.contains(r#"name="website_url""#), "{field}");

    app.post("/contact")
        .with_ip(OFFICE)
        .form([("name", "Sam"), ("website_url", "")])
        .await
        .assert_ok();
    settle().await;
    assert!(findings("honeypot_field").await?.is_empty());

    app.post("/contact")
        .with_ip(OFFICE)
        .form([("name", "Bot"), ("website_url", "https://spam.test")])
        .await
        .assert_ok();
    finding("honeypot_field").await?;

    Ok(())
}

#[laravel::test(app = watching)]
async fn failed_logins_are_counted_without_the_account_in_full(_app: Application) -> laravel::Result<()> {
    let _http = client::fake();
    for _ in 0..6 {
        StatusSecurity::failed_login("samantha@example.com").await;
    }
    let found = finding("failed_logins_account").await?;
    assert!(!format!("{found:?}").contains("samantha@example.com"));

    Ok(())
}

#[laravel::test(app = watching)]
async fn risky_actions_are_reported(_app: Application) -> laravel::Result<()> {
    let _http = client::fake();
    let admin = sam("Sam");
    StatusSecurity::roles_attached(Some(&admin), "Alex", "Super Admin").await;
    for _ in 0..11 {
        StatusSecurity::action("export", Some(&admin), json!({})).await;
    }

    let found = StatusSecurityEvent::query().get().await?;
    let texts: Vec<_> = found.iter().map(StatusSecurityEvent::describe).collect();
    assert_eq!(found.len(), 2, "{texts:?}");

    Ok(())
}

#[laravel::test(app = watching)]
async fn a_finding_opens_with_its_advice(app: Application) -> laravel::Result<()> {
    let _http = client::fake();
    for _ in 0..6 {
        app.get("/.env").with_ip(OFFICE).await;
    }
    let found = finding("scanner").await?;

    app.get("/system-status/summary?range=24h")
        .header("x-role", "viewer")
        .await
        .assert_json_path("data.security.total", 1);
    app.get(format!("/system-status/security/{}", found.id))
        .header("x-role", "viewer")
        .await
        .assert_ok()
        .assert_json_path("data.ip", "203.0.113.7")
        .assert_json_path_where("data.advice", |advice: String| !advice.is_empty());
    app.command("status:security").await.assert_output_contains("scanner");

    Ok(())
}
