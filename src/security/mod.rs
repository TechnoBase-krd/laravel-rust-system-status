//! Watches for suspicious activity: attack patterns, sign-ins, call volume and risky actions.
//! Nothing here ever fails its caller.

pub(crate) mod blocker;
mod findings;
mod logins;
pub(crate) mod requests;
pub(crate) mod rules;
pub(crate) mod visitor;

use std::net::IpAddr;

use laravel::prelude::{Str as _, view};
use laravel::view::Html;
use serde_json::{Map, Value, json};

use crate::config::settings;
use crate::support::{cut, ip, time};
use crate::{SecurityCategory, StatusUser};
use findings::Finding;
use requests::user_label;
use visitor::Visitor;

/// What the application tells the monitor. Everything here does nothing while
/// `SYSTEM_STATUS_SECURITY_ENABLED` is off.
pub struct StatusSecurity;

impl StatusSecurity {
    /// The hidden field for a form in a template. Nothing while the honeypot is off.
    pub fn honeypot() -> laravel::Result<Html> {
        let honeypot = &settings().security.honeypot;
        let field = honeypot.field.as_deref().filter(|_| honeypot.enabled);
        let id = laravel::str::random(6).to_lowercase();

        Ok(Html::raw(
            view("system-status::honeypot", json!({ "field": field, "id": id }))
                .render()?
                .to_string(),
        ))
    }

    /// A risky action, judged by the rules of `security.actions`. `None` is the system.
    ///
    /// ```ignore
    /// StatusSecurity::action("orders.exported", Some(&user), json!({ "rows": 5_000 })).await;
    /// ```
    pub async fn action(action: &str, actor: Option<&StatusUser>, details: Value) {
        logged(act(action, actor, details, false).await);
    }

    /// Somebody signed in. Only for a user with `watched`.
    pub async fn login(user: &StatusUser) {
        logged(logins::login(user).await);
    }

    /// A wrong password. The account is masked before it is stored.
    pub async fn failed_login(account: &str) {
        logged(logins::failed(account).await);
    }

    /// Somebody made an API token.
    pub async fn token_created(actor: Option<&StatusUser>, token: &str, owner: &str) {
        if settings().security.watch_changes.tokens {
            let details = json!({ "token": token, "for": owner });
            logged(act("token.created", actor, details, true).await);
        }
    }

    /// Somebody gave roles or permissions to a user or a role.
    pub async fn roles_attached(actor: Option<&StatusUser>, target: &str, items: &str) {
        Self::roles_changed("roles.attached", actor, target, items).await;
    }

    pub async fn roles_detached(actor: Option<&StatusUser>, target: &str, items: &str) {
        Self::roles_changed("roles.detached", actor, target, items).await;
    }

    async fn roles_changed(action: &str, actor: Option<&StatusUser>, target: &str, items: &str) {
        if settings().security.watch_changes.roles && !items.is_empty() {
            let details = json!({ "target": target, "items": items });
            logged(act(action, actor, details, true).await);
        }
    }
}

fn logged(result: laravel::Result<()>) {
    if let Err(error) = result {
        tracing::debug!(%error, "suspicious activity could not be recorded");
    }
}

pub(crate) fn is_ignored(address: IpAddr) -> bool {
    ip::in_any(address, &settings().security.ignore_ips)
}

fn current_ip() -> Option<IpAddr> {
    Visitor::current().map(|visitor| visitor.ip)
}

/// A call of `StatusSignal`: somebody may be burning a budget for messages.
pub(crate) async fn signal(component: &str) {
    let settings = settings();
    let rule = settings
        .security
        .signals
        .iter()
        .find(|rule| rule.component == component && rule.enabled);
    let Some(rule) = rule.filter(|_| settings.security_enabled()) else {
        return;
    };
    let finding = |kind: &str, key: String| Finding {
        rule: Some(component.to_owned()),
        ..Finding::new(SecurityCategory::Signal, kind, key)
    };

    logged(
        async {
            findings::hit(finding("signal_volume", component.to_owned()), rule.max, rule.minutes).await?;
            if let Some(ip) = current_ip().filter(|ip| !is_ignored(*ip)) {
                let finding = Finding {
                    ip: Some(ip),
                    ..finding("signal_volume_ip", format!("{component}:{ip}"))
                };
                findings::hit(finding, rule.max_per_ip, rule.minutes).await?;
            }

            Ok(())
        }
        .await,
    );
}

async fn act(action: &str, actor: Option<&StatusUser>, details: Value, always: bool) -> laravel::Result<()> {
    let settings = settings();
    let rule = settings.security.actions.iter().find(|rule| rule.action == action);
    // A rule that is off silences the action, also in the quiet hours...
    if !settings.security_enabled() || rule.is_some_and(|rule| !rule.enabled) {
        return Ok(());
    }

    let key = actor.map_or("system", |actor| &actor.key);
    let finding = |kind: &str, key: String| Finding {
        rule: Some(action.to_owned()),
        ip: current_ip(),
        subject: Some(actor.map_or_else(|| "system".into(), |actor| user_label(&actor.name, &actor.key))),
        details: clean(&details),
        ..Finding::new(SecurityCategory::Action, kind, key)
    };
    if always || rule.is_some_and(|rule| rule.alert) {
        // Each one is its own finding...
        let each = format!("{key}:{}", time::now().as_nanosecond());
        findings::report(finding("action", each)).await?;

        return Ok(());
    }
    if let Some(rule) = rule
        && findings::hit(finding("action_volume", key.to_owned()), rule.max, rule.minutes).await?
    {
        return Ok(());
    }
    if in_quiet_hours() {
        findings::report(finding("action_quiet", key.to_owned())).await?;
    }

    Ok(())
}

fn in_quiet_hours() -> bool {
    let settings = settings();
    let Some((from, to)) = &settings.security.quiet_hours else {
        return false;
    };
    let now = time::clock(time::now());

    if from <= to {
        now >= *from && now < *to
    } else {
        now >= *from || now < *to
    }
}

/// Plain values only, at most ten, and no long text.
fn clean(details: &Value) -> Map<String, Value> {
    let Value::Object(details) = details else {
        return Map::new();
    };

    details
        .iter()
        .take(10)
        .filter(|(_, value)| !value.is_array() && !value.is_object())
        .map(|(key, value)| {
            let value = value
                .as_str()
                .map_or_else(|| value.clone(), |text| json!(text.limit(200)));

            (cut(key, 40), value)
        })
        .collect()
}
