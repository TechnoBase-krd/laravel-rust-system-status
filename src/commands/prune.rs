use laravel::console::{Console, command};
use laravel::db::{self, col};

use crate::config::settings;
use crate::support::time::{self, days};

/// Delete history that is older than `retention_days`.
#[command("status:prune")]
async fn prune(console: &mut Console) -> laravel::Result<()> {
    let (now, keep) = (time::now(), settings().retention_days.clone());
    let old_incidents = col("resolved_at").lt(now - days(keep.incidents));

    // The steps go with their incident...
    let incidents = db::table("status_incidents")
        .select(["id"])
        .filter(old_incidents.clone());
    let steps = db::table("status_incident_updates")
        .filter(col("incident_id").is_in(incidents))
        .delete()
        .await?;
    let first_day = time::plus_days(time::today(), -keep.daily);
    let deleted = [
        ("status_incident_updates", steps),
        ("status_incidents", delete("status_incidents", old_incidents).await?),
        ("status_daily", delete("status_daily", col("day").lt(first_day)).await?),
        (
            "status_checks",
            before("status_checks", "checked_at", keep.checks).await?,
        ),
        (
            "status_route_buckets",
            before("status_route_buckets", "bucket_at", keep.route_buckets).await?,
        ),
        (
            "status_maintenances",
            before("status_maintenances", "ends_at", keep.incidents).await?,
        ),
        (
            "status_deploys",
            before("status_deploys", "deployed_at", keep.incidents).await?,
        ),
        (
            "status_security_events",
            before("status_security_events", "last_seen_at", keep.security).await?,
        ),
        (
            "status_security_logins",
            before("status_security_logins", "last_seen_at", keep.security).await?,
        ),
        (
            "status_security_blocks",
            before("status_security_blocks", "blocked_until", 1).await?,
        ),
    ];
    for (table, count) in deleted {
        console.line(format!("{table}: {count} rows deleted"));
    }

    Ok(())
}

async fn before(table: &str, column: &str, kept: i64) -> laravel::Result<u64> {
    delete(table, col(column).lt(time::now() - days(kept))).await
}

async fn delete(table: &str, condition: db::Condition) -> laravel::Result<u64> {
    db::table(table).filter(condition).delete().await
}
