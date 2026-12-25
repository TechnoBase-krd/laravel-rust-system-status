use laravel::console::{Console, command};

use crate::config::settings;
use crate::engine;

/// Run the System Status checks: probes, traffic, incidents and alerts.
#[command("status:check")]
async fn check(console: &mut Console) -> laravel::Result<()> {
    if !settings().enabled {
        console.warn("System Status is turned off (SYSTEM_STATUS_ENABLED=false); nothing was checked.");
        return Ok(());
    }

    let report = engine::run().await?;
    console.info(format!(
        "Probes run: {}. Traffic buckets stored: {}.",
        report.probes, report.flushed
    ));
    for change in report.changes {
        console.line(format!("Status changed: {change}"));
    }

    Ok(())
}
