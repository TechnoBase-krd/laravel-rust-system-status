//! `status:..`

mod check;
mod deploy;
mod doctor;
mod maintenance;
mod prune;
mod report;
mod routes;
mod security;
mod skill;
mod test_alert;

use laravel::time::Timestamp;
use laravel::time::civil::DateTime;

use crate::config::settings;

/// `2026-12-25 02:00` in the timezone of the page.
fn parse_time(text: &str) -> laravel::Result<Timestamp> {
    let local: DateTime = text
        .trim()
        .parse()
        .map_err(|_| laravel::abort_with(422, format!("Write the time as `2026-12-25 02:00`, not `{text}`.")))?;

    Ok(local.to_zoned_datetime(settings().timezone.clone())?.timestamp())
}

fn or_dash<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| "—".into(), |value| value.to_string())
}
