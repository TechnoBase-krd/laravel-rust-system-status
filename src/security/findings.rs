//! Counts hits and turns a crossed limit into a finding: a row, an alert, a webhook event and a
//! Rust event. The same finding then only grows until the cooldown is over.

use std::net::IpAddr;

use laravel::db::{self, Json, col, values};
use laravel::model::{create, update};
use laravel::time::SignedDuration;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::blocker;
use super::visitor::Visitor;
use crate::config::settings;
use crate::engine::listened;
use crate::events::SuspiciousActivityDetected;
use crate::models::StatusSecurityEvent;
use crate::support::{cut, store, time};
use crate::{SecurityCategory, Severity, alerts};

const TOUCH: SignedDuration = SignedDuration::from_secs(60);

#[derive(Clone, Debug, Default)]
pub struct Finding {
    pub category: SecurityCategory,
    pub kind: String,
    pub rule: Option<String>,
    /// What makes it the same finding, such as the address.
    pub key: String,
    pub ip: Option<IpAddr>,
    pub subject: Option<String>,
    pub country: Option<String>,
    pub severity: Severity,
    pub hits: Option<i64>,
    pub window_minutes: Option<i64>,
    pub max: Option<i64>,
    pub details: Map<String, Value>,
}

impl Finding {
    pub fn new(category: SecurityCategory, kind: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            category,
            kind: kind.into(),
            key: key.into(),
            ..Self::default()
        }
    }

    pub fn critical(self) -> Self {
        Self {
            severity: Severity::Critical,
            ..self
        }
    }

    fn fingerprint(&self) -> String {
        fingerprint(&[&self.kind, self.rule.as_deref().unwrap_or_default(), &self.key])
    }
}

pub fn fingerprint(parts: &[&str]) -> String {
    hex::encode(&Sha256::digest(parts.join("\u{1f}"))[..20])
}

fn window(minutes: i64) -> i64 {
    time::now().as_second().div_euclid(minutes * 60)
}

/// Counts one. More than `max` within `minutes` reports the finding.
pub async fn hit(finding: Finding, max: i64, minutes: i64) -> laravel::Result<bool> {
    if max <= 0 || minutes <= 0 {
        return Ok(false);
    }
    let counter = format!("status:security:count:{}:{}", finding.fingerprint(), window(minutes));
    let hits = store(settings().security.store.clone().as_deref())?
        .increment_or_add(&counter, 1, time::minutes(minutes * 2))
        .await?;
    if hits <= max {
        return Ok(false);
    }

    report(Finding {
        hits: Some(hits),
        window_minutes: Some(minutes),
        max: Some(max),
        ..finding
    })
    .await
}

/// The same rule summed over all addresses: an attack that a botnet spreads.
pub async fn distributed(
    category: SecurityCategory,
    rule: &str,
    ip: IpAddr,
    max: i64,
    minutes: i64,
) -> laravel::Result<()> {
    if max <= 0 || minutes <= 0 {
        return Ok(());
    }
    let store = store(settings().security.store.clone().as_deref())?;
    let (prefix, keep) = (
        format!("status:security:total:{rule}:{}", window(minutes)),
        time::minutes(minutes * 2),
    );
    let hits = store.increment_or_add(&prefix, 1, keep).await?;
    let addresses = format!("{prefix}:ips");
    if store.add(&format!("{prefix}:ip:{ip}"), 1, keep).await? {
        store.increment_or_add(&addresses, 1, keep).await?;
    }
    if hits <= max {
        return Ok(());
    }

    let ips: i64 = store.get(&addresses).await?.unwrap_or_default();
    report(Finding {
        rule: Some(rule.to_owned()),
        hits: Some(hits),
        window_minutes: Some(minutes),
        max: Some(max),
        details: Map::from_iter([("ips".to_owned(), json!(ips))]),
        ..Finding::new(category, "distributed", rule)
    })
    .await?;

    Ok(())
}

/// Stores and announces a finding, or adds a hit to the one that goes on. Returns whether it is new.
pub async fn report(finding: Finding) -> laravel::Result<bool> {
    let settings = settings();
    let store = store(settings.security.store.as_deref())?;
    let key = format!("status:security:finding:{}", finding.fingerprint());
    let cooldown = time::minutes(settings.security.cooldown_minutes.max(1));
    if !store.add(&key, 0, cooldown).await? {
        touch(&key).await?;

        return Ok(false);
    }

    let now = time::now();
    let details = (!finding.details.is_empty()).then(|| Json(finding.details));
    let created = create!(StatusSecurityEvent {
        category: finding.category,
        kind: finding.kind,
        severity: finding.severity,
        rule: finding.rule.map(|rule| cut(&rule, 100)),
        ip: finding.ip.map(|ip| ip.to_canonical().to_string()),
        subject: finding.subject.map(|subject| cut(&subject, 191)),
        country: finding.country,
        hits: finding.hits.unwrap_or(1),
        window_minutes: finding.window_minutes,
        max: finding.max,
        details,
        detected_at: now,
        last_seen_at: now,
    })
    .await;
    let mut event = match created {
        Ok(event) => event,
        Err(error) => {
            // The next hit tries again...
            store.forget(&key).await?;
            return Err(error);
        }
    };
    store.put(&key, event.id, cooldown).await?;

    if blocker::should_block(&event, Visitor::current().as_ref()) {
        match blocker::block(&event).await {
            Ok(Some(until)) => {
                let mut details = event.details.take().map(|details| details.0).unwrap_or_default();
                details.insert("blocked_until".into(), json!(time::minute(until)));
                update!(event { details: Json(details) }).await?;
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "an address could not be blocked"),
        }
    }
    announce(event).await;

    Ok(true)
}

/// Hits of a finding that goes on are written once a minute.
async fn touch(key: &str) -> laravel::Result<()> {
    let store = store(settings().security.store.clone().as_deref())?;
    let extra = format!("{key}:extra");
    store.increment_or_add(&extra, 1, SignedDuration::from_hours(1)).await?;
    if !store.add(&format!("{key}:touch"), 1, TOUCH).await? {
        return Ok(());
    }

    let id: i64 = store.get(key).await?.unwrap_or_default();
    let hits: i64 = store.pull(&extra).await?.unwrap_or_default();
    if id > 0 && hits > 0 {
        db::table("status_security_events")
            .filter(col("id").eq(id))
            .update(values! { hits: col("hits") + hits, last_seen_at: time::now() })
            .await?;
    }

    Ok(())
}

async fn announce(event: StatusSecurityEvent) {
    let what = event.describe_in_english();
    let intro = if event.is_critical() {
        "🚨 CRITICAL — possible breach"
    } else {
        "🛡️ Suspicious activity"
    };
    let mut text = format!("{intro}: {what}.");
    if let (SecurityCategory::Request, Some(minutes), Some(max)) = (event.category, event.window_minutes, event.max) {
        let rule = event.rule.as_deref().unwrap_or(&event.kind);
        text += &format!(" Rule: {rule} (more than {max} in {minutes} min).");
    }
    if let Some(until) = event.detail("blocked_until") {
        text += &format!(" IP blocked until {until}.");
    }
    alerts::send_to(&text, settings().security.alert_channels.as_deref(), false).await;

    let data = json!({
        "id": event.id,
        "category": event.category,
        "type": event.kind,
        "severity": event.severity,
        "rule": event.rule,
        "ip": event.ip,
        "subject": event.subject,
        "country": event.country,
        "hits": event.hits,
        "window_minutes": event.window_minutes,
        "max": event.max,
        "details": event.details.as_ref().map(|details| &details.0),
        "text": what,
        "detected_at": time::iso(event.detected_at),
    });
    alerts::event("security.suspicious_activity", data, false).await;
    listened(SuspiciousActivityDetected { finding: event }.dispatch().await);
}
