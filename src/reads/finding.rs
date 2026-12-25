use laravel::db::{self, col};
use laravel::prelude::Str as _;
use laravel::time::SignedDuration;
use serde_json::{Map, Value, json};

use super::{Range, or_404};
use crate::Severity;
use crate::config::settings;
use crate::models::StatusSecurityEvent;
use crate::security::blocker;
use crate::support::time;
use crate::texts::{self, text, text_with};

/// The findings of a range, or `None` while the monitor is off.
pub async fn panel(range: Range) -> laravel::Result<Option<Value>> {
    let settings = settings();
    if !settings.security_enabled() {
        return Ok(None);
    }
    let hours = match range {
        Range::Hour => 1,
        Range::Day => 24,
        Range::Week => 24 * 7,
        Range::Quarter => 24 * 90,
    };
    let since = time::now() - SignedDuration::from_hours(hours);
    let query = StatusSecurityEvent::query().filter(StatusSecurityEvent::last_seen_at.ge(since));
    let events = query
        .clone()
        .order_by(StatusSecurityEvent::last_seen_at.desc())
        .order_by(StatusSecurityEvent::id.desc())
        .limit(10)
        .get()
        .await?;
    let critical = query
        .clone()
        .filter(StatusSecurityEvent::severity.eq(Severity::Critical))
        .count()
        .await?;
    let blocked = if settings.block_enabled() {
        let active = db::table("status_security_blocks").filter(col("blocked_until").gt(time::now()));
        Some(active.count().await?)
    } else {
        None
    };

    Ok(Some(json!({
        "range": range,
        "range_label": text(&format!("status_security_range_{}", range.key())),
        "total": query.count().await?,
        "active": events.iter().filter(|event| is_active(event)).count(),
        "critical": critical,
        "blocked": blocked,
        "watching": rules(),
        "events": events.iter().map(row).collect::<Vec<_>>(),
    })))
}

/// How many rules are watching.
fn rules() -> usize {
    let settings = settings();
    let (security, logins) = (&settings.security, &settings.security.logins);
    let requests = security
        .requests
        .iter()
        .filter(|rule| rule.enabled && rule.max > 0)
        .count();
    let signs = [
        logins.failed.max > 0,
        logins.failed_per_account.max > 0,
        logins.new_country && logins.country_header.is_some(),
        logins.new_ip,
    ];
    let signs = if logins.enabled {
        signs.into_iter().filter(|on| *on).count()
    } else {
        0
    };
    let signals = security.signals.iter().filter(|rule| rule.enabled).count();
    let actions = security.actions.iter().filter(|rule| rule.enabled).count();

    requests + signs + signals + actions + usize::from(security.quiet_hours.is_some())
}

/// One finding for the dialog.
pub async fn finding(id: i64, can_manage: bool) -> laravel::Result<Value> {
    let event = or_404(StatusSecurityEvent::find(id).await?)?;
    let (mut same_ip, mut block) = (Vec::new(), None);
    if let Some(ip) = &event.ip {
        same_ip = StatusSecurityEvent::query()
            .filter(StatusSecurityEvent::ip.eq(ip) & StatusSecurityEvent::id.ne(event.id))
            .filter(StatusSecurityEvent::last_seen_at.ge(time::now() - time::days(7)))
            .order_by(StatusSecurityEvent::last_seen_at.desc())
            .limit(10)
            .get()
            .await?;
        block = blocker::find(ip).await?;
    }

    let (mut request, mut details) = (Map::new(), Map::new());
    for (name, value) in event.details.iter().flat_map(|details| details.iter()) {
        match name.as_str() {
            "blocked_until" => {}
            "method" | "status" | "path" => {
                request.insert(name.clone(), value.clone());
            }
            _ => {
                details.insert(name.clone(), json!(plain(value)));
            }
        }
    }
    let limit = event.max.zip(event.window_minutes).map(|(max, minutes)| {
        let values = [("max", max.to_string()), ("minutes", minutes.to_string())];

        text_with("status_security_limit", &values)
    });
    let seconds = event.last_seen_at.as_second() - event.detected_at.as_second();

    let mut finding = row(&event);
    let more = json!({
        "rule_label": rule_label(&event),
        "limit": limit,
        "country": event.country,
        "subject": event.subject,
        "first_seen": time::second(event.detected_at),
        "last_seen": time::second(event.last_seen_at),
        "duration": time::length(seconds),
        "request": request,
        "details": details,
        "same_ip": same_ip.iter().map(row).collect::<Vec<_>>(),
        "advice": advice(&event),
        "blocked_until": block.as_ref().map(|block| time::minute(block.blocked_until)),
        "can_unblock": block.is_some() && can_manage,
    });
    if let (Value::Object(finding), Value::Object(more)) = (&mut finding, more) {
        finding.extend(more);
    }

    Ok(finding)
}

fn row(event: &StatusSecurityEvent) -> Value {
    json!({
        "id": event.id,
        "category": event.category,
        "type": event.kind,
        "severity": event.severity,
        "rule": event.rule,
        "icon": event.icon(),
        "blocked": event.detail("blocked_until").is_some(),
        "text": event.describe(),
        "ip": event.ip,
        "hits": event.hits,
        "at": time::minute(event.detected_at),
        "ago": time::ago(event.last_seen_at),
        "active": is_active(event),
    })
}

/// Seen within the window of its rule, or the last ten minutes.
fn is_active(event: &StatusSecurityEvent) -> bool {
    let window = event.window_minutes.unwrap_or_default().max(10);

    event.last_seen_at >= time::now() - time::minutes(window)
}

fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(values) => values.iter().map(plain).collect::<Vec<_>>().join(", "),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn rule_label(event: &StatusSecurityEvent) -> String {
    let rule = event.rule.clone().unwrap_or_default();
    let mut key = format!("status_security_rule_{}", event.kind);
    if texts::find(&key).is_none() && event.kind.ends_with("_critical") {
        key = "status_security_rule_critical".into();
    }
    if texts::find(&key).is_some() {
        return text_with(&key, &[("rule", rule)]);
    }

    event
        .rule
        .as_deref()
        .unwrap_or(&event.kind)
        .replace('_', " ")
        .upper_first()
}

fn advice(event: &StatusSecurityEvent) -> String {
    let own = format!("status_security_advice_{}", event.kind);
    if texts::find(&own).is_some() {
        return text(&own);
    }
    if event.kind.ends_with("_critical") {
        return text("status_security_advice_critical");
    }

    text(&format!("status_security_advice_{}", event.category.key()))
}
