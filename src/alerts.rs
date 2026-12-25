//! Sends alerts to Telegram, mail, Slack and Discord, and JSON events to webhooks. A channel that
//! fails is logged and never stops the caller.

use std::collections::{BTreeMap, HashMap};

use laravel::http::client;
use laravel::mail::{self, Message};
use laravel::prelude::Str as _;
use laravel::time::{SignedDuration, ToSpan};
use laravel::{Error, cache};
use serde_json::{Value, json};

use crate::config::{Flap, settings};
use crate::registry::SystemStatus;
use crate::support::{error, signature, time};

pub const CHANNELS: [&str; 4] = ["telegram", "mail", "slack", "discord"];
pub const SIGNATURE_HEADER: &str = "x-system-status-signature";
const FLAPPING: &str = "status:alerts:flapping";

/// What happened in each channel: `sent`, `skipped: ..` or `failed: ..`.
pub type Outcome = Vec<(String, String)>;

/// Sends a text to every configured channel.
pub async fn send(text: &str) {
    send_to(text, None, false).await;
}

pub async fn send_to(text: &str, channels: Option<&[String]>, force: bool) -> Outcome {
    let settings = settings();
    let channels = channels.unwrap_or(&settings.alerts.channels);
    if !force && !are_on() {
        tracing::info!("[system-status] {text}");

        return channels
            .iter()
            .map(|channel| {
                (
                    channel.clone(),
                    "skipped: alerts are off in this environment".to_owned(),
                )
            })
            .collect();
    }

    let message = format!("{} {text}", settings.alerts.prefix).trim().to_owned();
    let mut outcome = Outcome::new();
    for channel in channels {
        let sent = match channel.as_str() {
            "telegram" => telegram(&message).await,
            "mail" => email(&message).await,
            "slack" => post(settings.alerts.slack_webhook.as_deref(), json!({ "text": message })).await,
            "discord" => {
                let content: String = message.chars().take(2_000).collect();
                post(
                    settings.alerts.discord_webhook.as_deref(),
                    json!({ "content": content }),
                )
                .await
            }
            _ => Ok("skipped: unknown channel".into()),
        };
        let sent = sent.unwrap_or_else(|error| {
            let kind = error::name(&error);
            tracing::warn!(channel, kind, "a status alert could not be sent");

            format!("failed: {kind}")
        });
        outcome.push((channel.clone(), sent));
    }
    if !outcome.iter().any(|(_, sent)| sent == "sent") {
        tracing::info!("[system-status] {text}");
    }

    outcome
}

/// Posts an event to every webhook, signed when it has a secret.
pub async fn event(name: &str, data: Value, force: bool) -> Outcome {
    let settings = settings();
    if settings.alerts.webhooks.is_empty() || (!force && !are_on()) {
        return Outcome::new();
    }

    let body = json!({
        "event": name,
        "app": laravel::config().app.name,
        "sent_at": time::iso(time::now()),
        "data": data,
    })
    .to_string();
    let mut outcome = Outcome::new();
    for webhook in &settings.alerts.webhooks {
        let mut request = client::post(&webhook.url)
            .redact_url()
            .timeout(5.seconds())
            .user_agent(&settings.probe_user_agent)
            .body(body.clone(), "application/json");
        if let Some(secret) = &webhook.secret {
            let signature = signature::hmac(secret, &body);
            request = request.header(SIGNATURE_HEADER, format!("sha256={signature}"));
        }

        let sent = match request.send().await {
            Ok(response) if response.successful() => "sent".into(),
            Ok(response) => format!("failed: HTTP {}", response.status().as_u16()),
            Err(error) => {
                let kind = error::name(&Error::from(error));
                tracing::warn!(kind, "a status webhook could not be sent");

                format!("failed: {kind}")
            }
        };
        outcome.push((webhook.url.clone(), sent));
    }

    outcome
}

fn are_on() -> bool {
    let settings = settings();

    settings.enabled && settings.alerts.enabled && !laravel::config().app.env.is_local()
}

async fn telegram(message: &str) -> laravel::Result<String> {
    let settings = settings();
    let alerts = &settings.alerts;
    let (Some(token), Some(chat)) = (&alerts.telegram_bot_token, &alerts.telegram_chat_id) else {
        return Ok("skipped: bot token or chat id not set".into());
    };
    let text: String = message.chars().take(4_096).collect();
    let response = client::post(format!("{}/bot{token}/sendMessage", alerts.telegram_url))
        .redact_url()
        .timeout(5.seconds())
        .json(json!({ "chat_id": chat, "text": text }))
        .send()
        .await?;

    Ok(answer(&response))
}

async fn email(message: &str) -> laravel::Result<String> {
    let settings = settings();
    if settings.alerts.mail_to.is_empty() {
        return Ok("skipped: nobody to mail".into());
    }
    let subject = message.lines().next().unwrap_or(message).limit(150);

    mail::to(&settings.alerts.mail_to)
        .send(Message::new().subject(subject).text(message))
        .await?;

    Ok("sent".into())
}

async fn post(url: Option<&str>, payload: Value) -> laravel::Result<String> {
    let Some(url) = url else {
        return Ok("skipped: webhook URL not set".into());
    };
    let response = client::post(url)
        .redact_url()
        .timeout(5.seconds())
        .json(payload)
        .send()
        .await?;

    Ok(answer(&response))
}

fn answer(response: &client::Response) -> String {
    if response.successful() {
        return "sent".into();
    }

    format!("failed: HTTP {}", response.status().as_u16())
}

/// The status changes of one run, sent together at its end.
#[derive(Default)]
pub struct Batch(Vec<Change>);

struct Change {
    component: String,
    text: String,
    is_recovery: bool,
}

impl Batch {
    /// Holds an alert back until the end of the run, or for good while the component flaps.
    pub async fn change(&mut self, component: &str, label: &str, text: String, is_recovery: bool) {
        let flaps = flapping(component, label).await.unwrap_or_else(|error| {
            tracing::debug!(%error, "the flapping state could not be stored");
            false
        });
        if !flaps {
            self.0.push(Change {
                component: component.to_owned(),
                text,
                is_recovery,
            });
        }
    }

    /// `affected_by` maps a component to the failing one that it depends on. Its alert becomes a
    /// part of that one's, or is dropped when that one was reported before.
    pub async fn send(self, affected_by: &HashMap<String, String>, registry: &SystemStatus) {
        let mut also: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for change in &self.0 {
            if let Some(parent) = affected_by.get(&change.component) {
                also.entry(parent)
                    .or_default()
                    .push(registry.english_label(&change.component));
                tracing::info!("[system-status] (affected by {parent}) {}", change.text);
            }
        }

        for change in &self.0 {
            if affected_by.contains_key(&change.component) {
                continue;
            }
            let mut text = change.text.clone();
            if let Some(others) = also.get(change.component.as_str()) {
                let what = if change.is_recovery { "recovered" } else { "affected" };
                text += &format!(" Also {what}: {}.", others.join(", "));
            }
            send(&text).await;
        }
    }
}

fn flap() -> Option<Flap> {
    settings().alerts.flap.filter(|flap| flap.changes > 0).map(|flap| Flap {
        changes: flap.changes.max(2),
        minutes: flap.minutes.max(1),
    })
}

fn flap_key(component: &str) -> String {
    format!("{FLAPPING}:{component}")
}

/// After too many changes one alert says so, and later changes stay quiet until it is stable.
async fn flapping(component: &str, label: &str) -> laravel::Result<bool> {
    let Some(Flap { changes, minutes }) = flap() else {
        return Ok(false);
    };
    let (now, keep) = (time::now().as_second(), SignedDuration::from_mins(minutes * 2));
    let history_key = format!("status:alerts:changes:{component}");
    let mut history: Vec<i64> = cache::get(&history_key).await?.unwrap_or_default();
    history.retain(|at| *at > now - minutes * 60);
    history.push(now);
    cache::put(&history_key, &history, keep).await?;

    let key = flap_key(component);
    if cache::has(&key).await? {
        cache::put(&key, now, keep).await?;
        tracing::info!("[system-status] {label} is flapping; its alert is held back");

        return Ok(true);
    }
    if history.len() < changes {
        return Ok(false);
    }

    cache::put(&key, now, keep).await?;
    let mut list: Vec<String> = cache::get(FLAPPING).await?.unwrap_or_default();
    if !list.iter().any(|known| known == component) {
        list.push(component.to_owned());
    }
    cache::put(FLAPPING, list, 1.day()).await?;
    send(&format!(
        "⚠️ {label} is flapping: {} status changes in {minutes} min. Alerts for it are paused until it is stable for \
         {minutes} min.",
        history.len()
    ))
    .await;

    Ok(true)
}

/// The components that are stable again after they flapped.
pub async fn stable_again() -> laravel::Result<Vec<String>> {
    let Some(Flap { minutes, .. }) = flap() else {
        return Ok(Vec::new());
    };
    let list: Vec<String> = cache::get(FLAPPING).await?.unwrap_or_default();
    if list.is_empty() {
        return Ok(list);
    }

    let (mut still, mut stable) = (Vec::new(), Vec::new());
    for component in list {
        let last: Option<i64> = cache::get(&flap_key(&component)).await?;
        if last.is_some_and(|last| time::now().as_second() - last < minutes * 60) {
            still.push(component);
        } else {
            cache::forget(&flap_key(&component)).await?;
            stable.push(component);
        }
    }
    cache::put(FLAPPING, still, 1.day()).await?;

    Ok(stable)
}
