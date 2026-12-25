use laravel::console::{Console, command};
use serde_json::json;

use crate::alerts;
use crate::probes::host_of;

/// Send a test alert through each channel and show what happened.
#[command("status:test-alert")]
async fn test_alert(
    /// Only this channel: telegram, mail, slack or discord. May be repeated.
    #[arg(long)]
    channel: Vec<String>,
    /// Also send a test event to the webhooks.
    #[arg(long)]
    webhooks: bool,
    /// Send even when alerts are off or this is a local environment.
    #[arg(long)]
    force: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let app = &laravel::config().app;
    let text = format!(
        "🧪 Test alert from {} ({}). If you can read this, System Status alerts reach you.",
        app.name, app.env
    );
    let only = (!channel.is_empty()).then_some(channel.as_slice());
    let mut outcome = alerts::send_to(&text, only, force).await;
    if webhooks {
        let sent = alerts::event("test", json!({ "message": text }), force).await;
        outcome.extend(sent.into_iter().map(|(url, sent)| {
            let host = host_of(&url).unwrap_or_default();

            (format!("webhook {host}"), sent)
        }));
    }

    console.table(
        ["Channel", "Result"],
        outcome.iter().map(|(channel, sent)| [channel, sent]),
    );
    if !outcome.iter().any(|(_, sent)| sent == "sent") {
        console.warn("Nothing was sent. Set up a channel, or use `--force` in a local environment.");
    }

    Ok(u8::from(outcome.iter().any(|(_, sent)| sent.starts_with("failed"))))
}
