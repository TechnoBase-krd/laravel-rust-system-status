//! Blocks addresses for a while, here and optionally at Cloudflare. The middleware reads a cache
//! key, so a request costs one cache read.

use std::net::IpAddr;

use laravel::http::client;
use laravel::prelude::Str as _;
use laravel::time::{SignedDuration, Timestamp, ToSpan};
use laravel::{db, db::col, db::values};
use serde_json::json;

use super::visitor::Visitor;
use crate::config::settings;
use crate::models::StatusSecurityEvent;
use crate::support::{cut, ip, store, time};

#[derive(Clone, Debug, db::FromRow)]
pub struct Blocked {
    pub ip: String,
    pub reason: Option<String>,
    pub blocked_until: Timestamp,
    cloudflare_rule_id: Option<String>,
}

impl Blocked {
    pub fn is_at_cloudflare(&self) -> bool {
        self.cloudflare_rule_id.is_some()
    }
}

fn key(ip: &str) -> String {
    format!("status:security:blocked:{ip}")
}

pub fn should_block(event: &StatusSecurityEvent, visitor: Option<&Visitor>) -> bool {
    let settings = settings();
    let Some(ip) = event.ip.as_deref().and_then(|ip| ip.parse::<IpAddr>().ok()) else {
        return false;
    };
    if !settings.block_enabled() || is_protected(ip) || visitor.is_some_and(Visitor::is_a_proxy) {
        return false;
    }
    let block = &settings.security.block;

    block.types.contains(&event.kind) || (event.is_critical() && block.critical)
}

/// The ignored addresses and private ones, which are proxies and not visitors.
pub fn is_protected(ip: IpAddr) -> bool {
    ip::is_private(ip) || ip::in_any(ip, &settings().security.ignore_ips)
}

/// Blocks the address of a finding, or extends its block. Returns when it ends.
pub async fn block(event: &StatusSecurityEvent) -> laravel::Result<Option<Timestamp>> {
    let Some(ip) = &event.ip else { return Ok(None) };
    let settings = settings();
    let now = time::now();
    let length = time::minutes(settings.security.block.minutes.max(1));
    let until = now + length;
    let reason = cut(&event.kind, 191);

    // This server first: Cloudflare may be slow or down...
    store(settings.security.store.as_deref())?
        .put(&key(ip), until.as_second(), length)
        .await?;
    let extended = db::table("status_security_blocks")
        .filter(col("ip").eq(ip))
        .update(values! { blocked_until: until, event_id: event.id, reason: &reason, updated_at: now })
        .await?;
    if extended == 0 {
        let rule = cloudflare_block(ip, &event.describe_in_english()).await;
        db::table("status_security_blocks")
            .upsert(
                [values! {
                    ip: ip, event_id: event.id, reason: &reason, blocked_until: until,
                    cloudflare_rule_id: rule, created_at: now, updated_at: now,
                }],
                ["ip"],
                ["blocked_until"],
            )
            .await?;
    }

    Ok(Some(until))
}

/// How long the address is still blocked. A cache that is down blocks nobody.
pub async fn blocked_for(ip: IpAddr) -> Option<SignedDuration> {
    let settings = settings();
    if !settings.block_enabled() {
        return None;
    }
    let until: i64 = store(settings.security.store.as_deref())
        .ok()?
        .get(&key(&ip.to_canonical().to_string()))
        .await
        .ok()
        .flatten()?;
    let rest = until - time::now().as_second();

    (rest > 0).then(|| SignedDuration::from_secs(rest))
}

pub async fn unblock(ip: &str) -> laravel::Result<bool> {
    store(settings().security.store.clone().as_deref())?
        .forget(&key(ip))
        .await?;
    let blocks = db::table("status_security_blocks").filter(col("ip").eq(ip));
    let Some(blocked) = blocks.clone().first::<Blocked>().await? else {
        return Ok(false);
    };
    if let Some(rule) = &blocked.cloudflare_rule_id {
        cloudflare_unblock(rule).await;
    }
    blocks.delete().await?;

    Ok(true)
}

/// Removes the blocks that ended, with their Cloudflare rules.
pub async fn expire() -> laravel::Result<usize> {
    let ended: Vec<String> = db::table("status_security_blocks")
        .filter(col("blocked_until").le(time::now()))
        .pluck("ip")
        .await?;
    for ip in &ended {
        unblock(ip).await?;
    }

    Ok(ended.len())
}

pub async fn active() -> laravel::Result<Vec<Blocked>> {
    db::table("status_security_blocks")
        .filter(col("blocked_until").gt(time::now()))
        .order_by(col("blocked_until").desc())
        .get()
        .await
}

pub async fn find(ip: &str) -> laravel::Result<Option<Blocked>> {
    db::table("status_security_blocks")
        .filter(col("ip").eq(ip) & col("blocked_until").gt(time::now()))
        .first()
        .await
}

/// The URL of the rules and the token.
fn cloudflare() -> Option<(String, String)> {
    let settings = settings();
    let block = &settings.security.block;
    let (token, zone) = (block.cloudflare_token.clone()?, block.cloudflare_zone_id.as_ref()?);
    let base = &block.cloudflare_url;

    Some((format!("{base}/zones/{zone}/firewall/access_rules/rules"), token))
}

async fn cloudflare_block(ip: &str, why: &str) -> Option<String> {
    let (url, token) = cloudflare()?;
    let target = if ip.contains(':') { "ip6" } else { "ip" };
    let sent = client::post(url)
        .timeout(5.seconds())
        .token(token)
        .json(json!({
            "mode": "block",
            "configuration": { "target": target, "value": ip },
            "notes": format!("System Status: {why}").limit(400),
        }))
        .send()
        .await;

    match sent {
        Ok(response) if response.successful() => {
            let answer: serde_json::Value = response.json().ok()?;

            answer["result"]["id"].as_str().map(str::to_owned)
        }
        Ok(response) => {
            tracing::warn!(
                status = response.status().as_u16(),
                "Cloudflare did not block an address"
            );
            None
        }
        Err(error) => {
            tracing::warn!(%error, "Cloudflare could not be asked to block an address");
            None
        }
    }
}

async fn cloudflare_unblock(rule: &str) {
    let Some((url, token)) = cloudflare() else { return };
    let sent = client::delete(format!("{url}/{rule}"))
        .timeout(5.seconds())
        .token(token)
        .send()
        .await;
    if let Err(error) = sent {
        tracing::warn!(%error, "Cloudflare could not be asked to unblock an address");
    }
}
