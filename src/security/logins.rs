//! Failed sign-ins, and sign-ins from a new country or address.

use std::collections::BTreeSet;

use laravel::db::{self, col, excluded, values};
use laravel::prelude::Str as _;
use laravel::time::Timestamp;
use serde_json::{Map, json};

use super::findings::{self, Finding};
use super::requests::user_label;
use super::visitor::Visitor;
use super::{current_ip, is_ignored};
use crate::config::settings;
use crate::support::time::{self, minutes, minutes_between};
use crate::{SecurityCategory, StatusUser};

const LOGIN: SecurityCategory = SecurityCategory::Login;

pub async fn failed(account: &str) -> laravel::Result<()> {
    let settings = settings();
    let logins = &settings.security.logins;
    let ip = current_ip();
    if !settings.security_enabled() || !logins.enabled || ip.is_some_and(is_ignored) {
        return Ok(());
    }

    if let Some(ip) = ip {
        let (limit, kind) = (&logins.failed, "failed_logins");
        let finding = Finding {
            ip: Some(ip),
            ..Finding::new(LOGIN, kind, ip.to_string())
        };
        findings::hit(finding, limit.max, limit.minutes).await?;
        findings::distributed(LOGIN, kind, ip, limit.max_total, limit.minutes).await?;
    }
    let account = account.trim().to_lowercase();
    if !account.is_empty() {
        let limit = &logins.failed_per_account;
        let finding = Finding {
            ip,
            subject: Some(mask(&account)),
            ..Finding::new(LOGIN, "failed_logins_account", account)
        };
        findings::hit(finding, limit.max, limit.minutes).await?;
    }

    Ok(())
}

#[derive(db::FromRow)]
struct Known {
    ip: String,
    country: Option<String>,
    last_seen_at: Timestamp,
}

/// Remembers the address and the country, and reports a new one.
pub async fn login(user: &StatusUser) -> laravel::Result<()> {
    let settings = settings();
    let logins = &settings.security.logins;
    let Some(visitor) = Visitor::current().filter(|visitor| !is_ignored(visitor.ip)) else {
        return Ok(());
    };
    let is_off = !settings.security_enabled() || !logins.enabled || !(logins.new_country || logins.new_ip);
    if is_off || !user.watched {
        return Ok(());
    }

    let (kind, id) = user.key.rsplit_once(':').unwrap_or(("user", &user.key));
    let (ip, country, now) = (visitor.ip.to_string(), visitor.country, time::now());
    let known: Vec<Known> = db::table("status_security_logins")
        .filter(col("user_type").eq(kind) & col("user_id").eq(id))
        .order_by(col("last_seen_at").desc())
        .get()
        .await?;
    let finding = |what: &str, key: String| Finding {
        ip: Some(visitor.ip),
        subject: Some(user_label(&user.name, &user.key)),
        country: country.clone(),
        ..Finding::new(LOGIN, what, format!("{}:{key}", user.key))
    };

    if let (Some(travel), Some(country)) = (logins.impossible_travel_minutes, &country)
        && let Some((recent, from)) = known.iter().find_map(|login| {
            let from = login.country.as_ref().filter(|from| *from != country)?;

            (login.last_seen_at >= now - minutes(travel)).then_some((login, from))
        })
    {
        findings::report(Finding {
            details: Map::from_iter([
                ("from_country".to_owned(), json!(from)),
                ("from_ip".to_owned(), json!(recent.ip)),
                ("minutes".to_owned(), json!(minutes_between(recent.last_seen_at, now))),
            ]),
            ..finding("impossible_travel", format!("{from}:{country}")).critical()
        })
        .await?;
    }
    if logins.new_ip && !known.is_empty() && !known.iter().any(|login| login.ip == ip) {
        findings::report(finding("new_login_ip", ip.clone())).await?;
    }
    let countries: BTreeSet<&String> = known.iter().filter_map(|login| login.country.as_ref()).collect();
    if let Some(country) = &country
        && logins.new_country
        && !countries.is_empty()
        && !countries.contains(country)
    {
        findings::report(Finding {
            details: Map::from_iter([("known_countries".to_owned(), json!(countries))]),
            ..finding("new_login_country", country.clone())
        })
        .await?;
    }

    db::table("status_security_logins")
        .upsert(
            [values! {
                user_type: kind, user_id: id, ip: &ip, country: &country, first_seen_at: now, last_seen_at: now,
            }],
            ["user_type", "user_id", "ip"],
            values! {
                last_seen_at: excluded("last_seen_at"),
                country: db::raw!("coalesce(excluded.country, status_security_logins.country)"),
            },
        )
        .await?;

    Ok(())
}

/// "sa***@example.com": enough to recognise an account, not to read it.
fn mask(account: &str) -> String {
    if let Some((local, domain)) = account.split_once('@') {
        return format!("{}***@{}", start(local, 2), start(domain, 60));
    }
    let length = account.chars().count();
    if length > 6 {
        let end: String = account.chars().skip(length - 2).collect();

        return format!("{}***{end}", start(account, 2));
    }

    format!("{}***", start(account, 1))
}

fn start(text: &str, length: usize) -> String {
    text.squish().chars().take(length).collect()
}

#[cfg(test)]
mod tests {
    use super::mask;

    #[test]
    fn an_account_is_masked() {
        assert_eq!(mask("sara@example.com"), "sa***@example.com");
        assert_eq!(mask("07501234567"), "07***67");
        assert_eq!(mask("sara"), "s***");
    }
}
