use std::collections::BTreeMap;

use laravel::console::{Console, command};
use laravel::time::SignedDuration;

use crate::config::settings;
use crate::models::StatusSecurityEvent;
use crate::security::blocker;
use crate::support::{files, time};

/// List suspicious activity, manage blocked addresses and save the baseline of the files.
#[command("status:security")]
async fn security(
    /// How far back to look.
    #[arg(long, default_value_t = 24)]
    hours: i64,
    /// Only this kind, such as scanner, failed_logins, new_login_country or action.
    #[arg(long = "type")]
    kind: Option<String>,
    /// Only this address.
    #[arg(long)]
    ip: Option<String>,
    #[arg(long, default_value_t = 50)] limit: u64,
    /// List the blocked addresses.
    #[arg(long)]
    blocked: bool,
    /// Unblock this address, also at Cloudflare.
    #[arg(long)]
    unblock: Option<String>,
    /// End the blocks whose time is up. This is scheduled.
    #[arg(long)]
    expire: bool,
    /// Save the files as they are now as the baseline of `SecurityFilesProbe`.
    #[arg(long)]
    baseline: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    if baseline {
        let count = files::save_baseline().await?;
        let path = files::baseline_path();
        console.info(format!("Baseline saved: {count} files ({}).", path.display()));
        return Ok(());
    }
    if expire {
        console.line(format!("{} block(s) ended.", blocker::expire().await?));
        return Ok(());
    }
    if let Some(ip) = unblock {
        if blocker::unblock(&ip).await? {
            console.info(format!("{ip} is unblocked."));
        } else {
            console.warn(format!("{ip} was not blocked."));
        }
        return Ok(());
    }
    if blocked {
        let active = blocker::active().await?;
        if active.is_empty() {
            console.info("No address is blocked.");
            return Ok(());
        }
        console.table(
            ["Address", "Blocked until", "Reason", "Cloudflare"],
            active.iter().map(|block| {
                [
                    block.ip.clone(),
                    time::minute(block.blocked_until),
                    block.reason.clone().unwrap_or_default(),
                    if block.is_at_cloudflare() { "yes" } else { "" }.to_owned(),
                ]
            }),
        );
        return Ok(());
    }

    if !settings().security_enabled() {
        console.warn("The monitor is off (SYSTEM_STATUS_SECURITY_ENABLED=false). These are stored findings.");
    }
    let since = time::now() - SignedDuration::from_hours(hours.max(1));
    let mut query = StatusSecurityEvent::query().filter(StatusSecurityEvent::last_seen_at.ge(since));
    if let Some(kind) = kind {
        query = query.filter(StatusSecurityEvent::kind.eq(kind));
    }
    if let Some(ip) = ip {
        query = query.filter(StatusSecurityEvent::ip.eq(ip));
    }
    let events = query
        .order_by(StatusSecurityEvent::detected_at.desc())
        .order_by(StatusSecurityEvent::id.desc())
        .limit(limit.max(1))
        .get()
        .await?;
    if events.is_empty() {
        console.info(format!("No suspicious activity in the last {hours} h."));
        return Ok(());
    }

    console.table(
        ["", "Detected", "Last seen", "Rule", "What happened", "Hits", "Address"],
        events.iter().map(|event| {
            let rule = event
                .rule
                .as_ref()
                .filter(|rule| **rule != event.kind)
                .map(|rule| format!(":{rule}"))
                .unwrap_or_default();

            [
                if event.is_critical() { "CRITICAL" } else { "" }.to_owned(),
                time::minute(event.detected_at),
                time::clock(event.last_seen_at),
                format!("{}{rule}", event.kind),
                event.describe_in_english(),
                event.hits.to_string(),
                event.ip.clone().unwrap_or_default(),
            ]
        }),
    );
    let mut addresses = BTreeMap::<&String, usize>::new();
    for ip in events.iter().filter_map(|event| event.ip.as_ref()) {
        *addresses.entry(ip).or_default() += 1;
    }
    if addresses.len() > 1 {
        let mut most: Vec<_> = addresses.into_iter().collect();
        most.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let most: Vec<_> = most
            .iter()
            .take(5)
            .map(|(ip, count)| format!("{ip} ({count})"))
            .collect();
        console.line(format!("Most findings: {}", most.join(", ")));
    }

    Ok(())
}
