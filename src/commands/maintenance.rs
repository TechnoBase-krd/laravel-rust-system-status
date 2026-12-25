use laravel::console::{Console, command};

use super::parse_time;
use crate::models::StatusMaintenance;
use crate::registry::registry;
use crate::services::maintenance::{self, NewMaintenance};
use crate::support::time;

/// Schedule, end or list maintenance windows. They raise no incidents and no alerts.
#[command("status:maintenance")]
async fn plan_maintenance(
    /// The keys of the components.
    components: Vec<String>,
    /// Cover every component.
    #[arg(long)]
    all: bool,
    /// The length of the window.
    #[arg(long, default_value_t = 30)]
    minutes: i64,
    /// When it starts, such as "2026-12-25 02:00". Now when it is left out.
    #[arg(long)]
    start: Option<String>,
    /// Shown on the page.
    #[arg(long, default_value = "Scheduled maintenance")]
    title: String,
    /// More details.
    #[arg(long)]
    message: Option<String>,
    /// End a window early: its ID, or "all" for every active one.
    #[arg(long)]
    end: Option<String>,
    /// List the active and planned windows.
    #[arg(long)]
    list: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    if list {
        return show(console).await;
    }
    if let Some(id) = end {
        return finish(&id, console).await;
    }

    let registry = registry().await?;
    let components = if all {
        registry.components().map(|component| component.key.clone()).collect()
    } else {
        components
    };
    if components.is_empty() {
        console.error("Name at least one component, or use `--all`.");
        return Ok(1);
    }
    if let Some(unknown) = components.iter().find(|component| !registry.exists(component)) {
        console.error(format!("Unknown component `{unknown}`."));
        return Ok(1);
    }

    let starts_at = start.as_deref().map_or_else(|| Ok(time::now()), parse_time)?;
    let window = maintenance::schedule(NewMaintenance {
        title,
        message,
        components,
        starts_at,
        ends_at: starts_at + time::minutes(minutes.max(1)),
        created_by: Some("console".into()),
    })
    .await?;
    console.info(format!(
        "Maintenance #{}: {} from {} to {}.",
        window.id,
        window.components.join(", "),
        time::minute(window.starts_at),
        time::minute(window.ends_at)
    ));

    Ok(0)
}

async fn finish(id: &str, console: &mut Console) -> laravel::Result<u8> {
    let now = time::now();
    let windows = if id == "all" {
        StatusMaintenance::query()
            .filter(StatusMaintenance::starts_at.le(now) & StatusMaintenance::ends_at.gt(now))
            .get()
            .await?
    } else {
        StatusMaintenance::find(id.parse::<i64>().unwrap_or_default())
            .await?
            .into_iter()
            .collect()
    };
    if windows.is_empty() {
        console.warn("No matching maintenance window.");
        return Ok(u8::from(id != "all"));
    }

    let ids: Vec<_> = windows.iter().map(|window| format!("#{}", window.id)).collect();
    for window in windows {
        maintenance::end(window).await?;
    }
    console.info(format!("Ended: {}.", ids.join(", ")));

    Ok(0)
}

async fn show(console: &mut Console) -> laravel::Result<u8> {
    let now = time::now();
    let windows = StatusMaintenance::query()
        .filter(StatusMaintenance::ends_at.gt(now))
        .order_by(StatusMaintenance::starts_at)
        .get()
        .await?;
    console.table(
        ["ID", "Title", "Components", "Starts", "Ends", "State"],
        windows.iter().map(|window| {
            [
                window.id.to_string(),
                window.title.clone(),
                window.components.join(", "),
                time::minute(window.starts_at),
                time::minute(window.ends_at),
                if window.is_active(now) { "active" } else { "planned" }.to_owned(),
            ]
        }),
    );

    Ok(0)
}
