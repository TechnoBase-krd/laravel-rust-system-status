//! Judges a finished request: honeypots, the rules of `security.requests`, one person who opens
//! many records, and a session that changes its country.

use std::net::IpAddr;

use laravel::http::Request;
use laravel::time::SignedDuration;
use serde_json::{Map, Value, json};

use super::findings::{self, Finding, fingerprint};
use super::visitor::{Seen, Visitor};
use crate::SecurityCategory;
use crate::config::{RequestRule, StatusConfig, settings};
use crate::support::{cut, pattern, store};

/// What stays of a request after the response was made.
#[derive(Clone, Debug)]
pub struct Facts {
    method: String,
    path: String,
    /// The decoded URL in lower case.
    url: String,
    agent: String,
    canaries: Vec<String>,
}

pub struct Answer {
    pub status: u16,
    pub is_html: bool,
}

impl Facts {
    pub fn of(request: &Request) -> Self {
        let target = request.uri().path_and_query().map_or("/", |target| target.as_str());
        let url = decode(&decode(target));
        let headers: Vec<_> = request
            .headers()
            .values()
            .map(|value| String::from_utf8_lossy(value.as_bytes()))
            .collect();
        let headers = headers.join("\n");

        Self {
            method: request.method().to_string(),
            path: decode(request.path()),
            canaries: canaries_in(&format!("{url}\n{headers}")),
            url: url.to_lowercase(),
            agent: request.header("user-agent").unwrap_or_default().to_lowercase(),
        }
    }
}

/// The canary secrets that a text holds.
pub fn canaries_in(text: &str) -> Vec<String> {
    let settings = settings();
    let honeypot = &settings.security.honeypot;
    if !honeypot.enabled {
        return Vec::new();
    }

    honeypot
        .canaries
        .iter()
        .filter(|canary| canary.chars().count() >= 8 && text.contains(canary.as_str()))
        .cloned()
        .collect()
}

pub async fn judge(facts: Facts, answer: Answer, visitor: &Visitor) -> laravel::Result<()> {
    let (settings, seen, ip) = (settings(), visitor.seen(), visitor.ip);
    let path = facts.path.trim_start_matches('/').to_lowercase();
    let details = Map::from_iter([
        ("status".to_owned(), json!(answer.status)),
        ("method".to_owned(), json!(facts.method)),
        (
            "path".to_owned(),
            json!(cut(&format!("/{}", facts.path.trim_start_matches('/')), 180)),
        ),
    ]);

    honeypots(&settings, &facts, &seen, ip, &path, &details).await?;
    for rule in settings.security.requests.iter().filter(|rule| rule.enabled) {
        apply(rule, &facts, &answer, ip, &path, &details).await?;
    }
    records(&settings, &facts, answer.status, &seen, ip).await?;
    session_country(&settings, &seen, visitor).await
}

/// One hit is critical.
async fn honeypots(
    settings: &StatusConfig,
    facts: &Facts,
    seen: &Seen,
    ip: IpAddr,
    path: &str,
    details: &Map<String, Value>,
) -> laravel::Result<()> {
    let honeypot = &settings.security.honeypot;
    if !honeypot.enabled {
        return Ok(());
    }
    let finding = |kind: &str, key: String, subject: String| Finding {
        ip: Some(ip),
        subject: Some(subject),
        details: details.clone(),
        ..Finding::new(SecurityCategory::Request, kind, key).critical()
    };

    let is_trap = honeypot
        .paths
        .iter()
        .any(|trap| pattern::is(&trap.trim_start_matches('/').to_lowercase(), path));
    if is_trap {
        findings::report(finding("honeypot", format!("{ip}|{path}"), format!("/{path}"))).await?;
    }
    if let (true, Some(field)) = (seen.field_filled, &honeypot.field) {
        findings::report(finding("honeypot_field", ip.to_string(), field.clone())).await?;
    }
    for canary in facts.canaries.iter().chain(&seen.canaries) {
        let key = format!("{ip}|{}", fingerprint(&[canary]));
        findings::report(finding("canary", key, format!("{}***", cut(canary, 4)))).await?;
    }

    Ok(())
}

async fn apply(
    rule: &RequestRule,
    facts: &Facts,
    answer: &Answer,
    ip: IpAddr,
    path: &str,
    details: &Map<String, Value>,
) -> laravel::Result<()> {
    let status = answer.status;
    let counts = rule.statuses.is_empty() || rule.statuses.contains(&status);
    // The critical statuses are looked at even when the rule's own would skip them...
    let critical = rule
        .critical
        .as_ref()
        .filter(|critical| critical.statuses.contains(&status));
    if !counts && critical.is_none() {
        return Ok(());
    }

    let mut subject = None;
    if !rule.paths.is_empty() {
        if !rule.paths.iter().any(|known| pattern::is(&known.to_lowercase(), path)) {
            return Ok(());
        }
        subject = Some(format!("/{path}"));
    }
    for (needles, text) in [(&rule.contains, &facts.url), (&rule.user_agents, &facts.agent)] {
        if needles.is_empty() {
            continue;
        }
        let Some(found) = first_in(text, needles) else {
            return Ok(());
        };
        subject = Some(found);
    }

    let finding = |kind: &str, key: String| Finding {
        rule: Some(rule.name.clone()),
        ip: Some(ip),
        subject: subject.as_deref().map(|subject| cut(subject, 180)),
        details: details.clone(),
        ..Finding::new(SecurityCategory::Request, kind, key)
    };
    // It may have worked: a file that scanners look for was served, or a payload broke the app...
    if critical.is_some_and(|critical| !critical.not_html || !answer.is_html) {
        let kind = format!("{}_critical", rule.name);
        findings::report(finding(&kind, format!("{ip}|{path}")).critical()).await?;
    }
    if !counts {
        return Ok(());
    }

    findings::hit(finding(&rule.name, ip.to_string()), rule.max, rule.minutes).await?;
    findings::distributed(SecurityCategory::Request, &rule.name, ip, rule.max_total, rule.minutes).await
}

/// Whether this route is one whose records are counted.
pub fn counts_records(settings: &StatusConfig, method: &str, uri: &str, params: usize) -> bool {
    let records = &settings.security.records;

    records.enabled
        && records.max > 0
        && records.minutes > 0
        && method == "GET"
        && params > 0
        && !pattern::any(&records.ignore_routes, uri)
}

/// Scraping, or a route that forgot to check who may see a record.
async fn records(settings: &StatusConfig, facts: &Facts, status: u16, seen: &Seen, ip: IpAddr) -> laravel::Result<()> {
    let rule = &settings.security.records;
    let Some(route) = &seen.matched else { return Ok(()) };
    if !(200..300).contains(&status) || !counts_records(settings, &facts.method, &route.uri, route.params.len()) {
        return Ok(());
    }
    let (actor, subject) = match &seen.user {
        Some(user) => (user.key.clone(), user_label(&user.name, &user.key)),
        None if rule.only_authenticated => return Ok(()),
        None => (format!("ip:{ip}"), ip.to_string()),
    };

    // Only a record that wasn't opened before in this window counts...
    let store = store(settings.security.store.as_deref())?;
    let window = crate::support::time::now().as_second() / (rule.minutes * 60);
    let params: Vec<&str> = route.params.iter().map(String::as_str).collect();
    let key = format!(
        "status:security:records:{}:{window}",
        fingerprint(&[&actor, &route.uri])
    );
    let keep = SignedDuration::from_mins(rule.minutes * 2);
    if !store.add(&format!("{key}:{}", fingerprint(&params)), 1, keep).await? {
        return Ok(());
    }
    let hits = store.increment_or_add(&key, 1, keep).await?;
    if hits > rule.max {
        findings::report(Finding {
            rule: Some(route.uri.clone()),
            ip: Some(ip),
            subject: Some(subject),
            hits: Some(hits),
            window_minutes: Some(rule.minutes),
            max: Some(rule.max),
            ..Finding::new(
                SecurityCategory::Request,
                "record_access",
                format!("{actor}\u{1f}{}", route.uri),
            )
        })
        .await?;
    }

    Ok(())
}

/// A session that moves to another country: its cookie may be stolen.
async fn session_country(settings: &StatusConfig, seen: &Seen, visitor: &Visitor) -> laravel::Result<()> {
    let logins = &settings.security.logins;
    let (true, Some(user), Some(session), Some(country)) = (
        logins.enabled && logins.session_country_change,
        &seen.user,
        &seen.session,
        &visitor.country,
    ) else {
        return Ok(());
    };

    let store = store(settings.security.store.as_deref())?;
    let key = format!("status:security:session:{}", fingerprint(&[session]));
    let Some(known) = store.get::<String>(&key).await? else {
        return store.put(&key, country, SignedDuration::from_hours(24)).await;
    };
    if known != *country {
        findings::report(Finding {
            ip: Some(visitor.ip),
            subject: Some(user_label(&user.name, &user.key)),
            country: Some(country.clone()),
            details: Map::from_iter([("session_country".to_owned(), json!(known))]),
            ..Finding::new(
                SecurityCategory::Login,
                "session_country_change",
                format!("{key}|{country}"),
            )
            .critical()
        })
        .await?;
    }

    Ok(())
}

/// "Sara #12"
pub fn user_label(name: &str, key: &str) -> String {
    let id = key.rsplit(':').next().unwrap_or(key);

    format!("{name} #{id}").trim().to_owned()
}

fn first_in(text: &str, needles: &[String]) -> Option<String> {
    needles
        .iter()
        .map(|needle| needle.to_lowercase())
        .find(|needle| !needle.is_empty() && text.contains(needle.as_str()))
}

/// `%27` and `+`, as a server reads them.
fn decode(text: &str) -> String {
    let hex = |byte: Option<&u8>| char::from(*byte?).to_digit(16);
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match (bytes[index], hex(bytes.get(index + 1)), hex(bytes.get(index + 2))) {
            (b'%', Some(high), Some(low)) => {
                decoded.push((high * 16 + low) as u8);
                index += 2;
            }
            (b'+', ..) => decoded.push(b' '),
            (byte, ..) => decoded.push(byte),
        }
        index += 1;
    }

    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::{decode, user_label};

    #[test]
    fn a_payload_is_decoded() {
        assert_eq!(decode("%27+or+1%3D1"), "' or 1=1");
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%zz"), "%zz");
        assert_eq!(user_label("Sara", "admin:12"), "Sara #12");
    }
}
