use laravel::http::client;
use laravel::mail::{self, Message};
use laravel::testing::prelude::*;
use system_status::models::StatusComponent;
use system_status::{Flap, Webhook};

use crate::common::{check, freeze, probe_answers, slack, with, with_slack};

fn with_everything() -> Application {
    with(|status| {
        status.alerts.channels = vec!["mail".into(), "discord".into(), "telegram".into()];
        status.alerts.mail_to = vec!["ops@example.com".into()];
        status.alerts.discord_webhook = Some("https://discord.test/hook".into());
        status.alerts.webhooks = vec![Webhook {
            url: "https://hooks.test/status".into(),
            secret: Some("secret".into()),
        }];
        status.alerts.reminder_minutes = Some(5);
        status.alerts.flap = Some(Flap {
            changes: 4,
            minutes: 60,
        });
    })
    .create()
}

async fn affected_by(component: &str) -> laravel::Result<Option<String>> {
    Ok(StatusComponent::query()
        .filter(StatusComponent::component.eq(component))
        .first_or_fail()
        .await?
        .affected_by)
}

#[laravel::test(app = with_slack)]
async fn a_change_and_its_recovery_are_announced(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    freeze(&app);
    probe_answers("queue", "outage").await?;
    check(&app, 3).await;
    probe_answers("queue", "ok").await?;
    check(&app, 2).await;

    let texts = slack(&http);
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].contains("Queue workers: major outage"), "{}", texts[0]);
    assert!(texts[1].contains("Queue workers recovered"), "{}", texts[1]);
    assert_eq!(affected_by("queue").await?, None);

    Ok(())
}

#[laravel::test(app = with_slack)]
async fn a_failure_that_follows_from_another_is_folded_into_it(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    freeze(&app);
    probe_answers("database", "outage").await?;
    probe_answers("queue", "outage").await?;
    check(&app, 2).await;

    let texts = slack(&http);
    assert_eq!(texts.len(), 1, "{texts:?}");
    assert!(texts[0].contains("Database: major outage"));
    assert!(texts[0].contains("Also affected: Queue workers"));
    assert_eq!(affected_by("queue").await?.as_deref(), Some("database"));

    probe_answers("database", "ok").await?;
    check(&app, 2).await;
    let texts = slack(&http);
    assert!(
        texts
            .last()
            .is_some_and(|text| text.contains("Queue workers: still major outage after Database recovered")),
        "{texts:?}"
    );

    Ok(())
}

#[laravel::test(app = with_everything)]
async fn every_channel_and_webhook_gets_a_change(app: Application) -> laravel::Result<()> {
    let (http, mail) = (client::fake(), mail::fake());
    freeze(&app);
    probe_answers("queue", "outage").await?;
    check(&app, 2).await;

    http.assert_sent(|request| request.url().starts_with("https://discord.test/hook"));
    http.assert_sent(|request| {
        request.url() == "https://hooks.test/status"
            && request.header("x-system-status-signature").is_some()
            && request.data()["event"] == "component.status_changed"
    });
    assert_eq!(mail.sent::<Message>().len(), 1);

    Ok(())
}

#[laravel::test(app = with_everything)]
async fn a_long_outage_is_repeated(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let _mail = mail::fake();
    freeze(&app);
    probe_answers("queue", "outage").await?;
    check(&app, 9).await;

    http.assert_sent(|request| {
        request.data()["content"]
            .as_str()
            .is_some_and(|text| text.contains("Still down"))
    });

    Ok(())
}

#[laravel::test(app = with_everything)]
async fn a_test_alert_names_what_is_missing(app: Application) {
    let _http = client::fake();
    let _mail = mail::fake();

    app.command("status:test-alert --webhooks")
        .await
        .assert_successful()
        .assert_output_contains("discord")
        .assert_output_contains("webhook hooks.test")
        .assert_output_contains("skipped");
}
