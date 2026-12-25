use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("status_security_events", |table| {
            table.id();
            table.string("category").length(20);
            table.string("type").length(64);
            table.string("severity").length(10).default("warning");
            table.string("rule").length(100).nullable();
            table.string("ip").length(45).nullable().index();
            table.string("subject").length(191).nullable();
            table.string("country").length(2).nullable();
            table.big_integer("hits").default(1);
            table.big_integer("window_minutes").nullable();
            table.big_integer("max").nullable();
            table.json("details").nullable();
            table.timestamp_tz("detected_at").index();
            table.timestamp_tz("last_seen_at");
            table.timestamps_tz();
            table.index(["type", "detected_at"]);
        })
        .await?;

    tx.schema()
        .create("status_security_logins", |table| {
            table.id();
            table.string("user_type").length(191);
            table.string("user_id").length(64);
            table.string("ip").length(45);
            table.string("country").length(2).nullable();
            table.timestamp_tz("first_seen_at");
            table.timestamp_tz("last_seen_at").index();
            table.unique(["user_type", "user_id", "ip"]);
        })
        .await?;

    tx.schema()
        .create("status_security_blocks", |table| {
            table.id();
            table.string("ip").length(45).unique();
            table.big_integer("event_id").nullable();
            table.string("reason").length(191).nullable();
            table.timestamp_tz("blocked_until").index();
            table.string("cloudflare_rule_id").length(64).nullable();
            table.timestamps_tz();
        })
        .await?;

    Ok(())
}
