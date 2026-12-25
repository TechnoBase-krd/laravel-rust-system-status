use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("status_components", |table| {
            table.id();
            table.string("component").length(64).unique();
            table.string("status").length(32).default("operational");
            table.string("candidate_status").length(32).nullable();
            table.big_integer("candidate_runs").default(0);
            table.string("message").length(500).nullable();
            table.boolean("configured").default(true);
            table.string("affected_by").length(64).nullable();
            table.timestamp_tz("changed_at").nullable();
            table.timestamp_tz("checked_at").nullable();
            table.timestamps_tz();
        })
        .await?;

    tx.schema()
        .create("status_checks", |table| {
            table.id();
            table.string("component").length(64);
            table.string("probe").length(128);
            table.string("status").length(32).nullable();
            table.big_integer("response_ms").nullable();
            table.string("message").length(500).nullable();
            table.timestamp_tz("checked_at").index();
            table.index(["component", "probe", "checked_at"]);
        })
        .await?;

    tx.schema()
        .create("status_daily", |table| {
            table.id();
            table.string("component").length(64);
            table.date("day");
            table.big_integer("runs").default(0);
            table.big_integer("degraded_runs").default(0);
            table.big_integer("outage_runs").default(0);
            table.big_integer("maintenance_runs").default(0);
            table.unique(["component", "day"]);
        })
        .await?;

    tx.schema()
        .create("status_monthly", |table| {
            table.id();
            table.string("component").length(64);
            table.string("month").length(7);
            table.big_integer("runs").default(0);
            table.big_integer("degraded_runs").default(0);
            table.big_integer("outage_runs").default(0);
            table.big_integer("maintenance_runs").default(0);
            table.unique(["component", "month"]);
        })
        .await?;

    tx.schema()
        .create("status_route_buckets", |table| {
            table.id();
            table.string("component").length(64);
            table.string("route");
            table.timestamp_tz("bucket_at").index();
            table.big_integer("requests").default(0);
            table.big_integer("errors").default(0);
            table.big_integer("slow").default(0);
            table.big_integer("total_ms").default(0);
            for column in [
                "le_50", "le_100", "le_250", "le_500", "le_1000", "le_2500", "le_5000", "le_inf",
            ] {
                table.big_integer(column).default(0);
            }
            table.unique(["component", "route", "bucket_at"]);
        })
        .await?;

    tx.schema()
        .create("status_incidents", |table| {
            table.id();
            table.string("component").length(64);
            table.string("severity").length(32);
            table.string("title").length(200).nullable();
            table.string("message").length(500).nullable();
            table.string("source").length(16).default("auto");
            table.string("state").length(32).nullable();
            table.text("postmortem").nullable();
            table.string("created_by").length(191).nullable();
            table.string("affected_by").length(64).nullable();
            table.timestamp_tz("started_at").index();
            table.timestamp_tz("resolved_at").nullable();
            table.timestamp_tz("reminded_at").nullable();
            table.timestamps_tz();
            table.index(["component", "resolved_at"]);
        })
        .await?;

    tx.schema()
        .create("status_incident_updates", |table| {
            table.id();
            table
                .foreign_id("incident_id")
                .references("status_incidents")
                .cascade_on_delete();
            table.string("state").length(32);
            table.text("message");
            table.string("author").length(191).nullable();
            table.timestamp_tz("created_at");
            table.index(["incident_id", "created_at"]);
        })
        .await?;

    tx.schema()
        .create("status_maintenances", |table| {
            table.id();
            table.string("title").length(200);
            table.text("message").nullable();
            table.json("components");
            table.timestamp_tz("starts_at");
            table.timestamp_tz("ends_at");
            table.timestamp_tz("announced_at").nullable();
            table.timestamp_tz("ended_at").nullable();
            table.string("created_by").length(191).nullable();
            table.timestamps_tz();
            table.index(["starts_at", "ends_at"]);
        })
        .await?;

    tx.schema()
        .create("status_deploys", |table| {
            table.id();
            table.string("version").length(100);
            table.string("commit").length(64).nullable();
            table.string("note").length(500).nullable();
            table.string("deployed_by").length(191).nullable();
            table.timestamp_tz("deployed_at").index();
            table.timestamp_tz("compared_at").nullable();
            table.json("comparison").nullable();
            table.timestamps_tz();
        })
        .await?;

    Ok(())
}
