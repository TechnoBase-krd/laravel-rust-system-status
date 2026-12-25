# Configuration reference

[← Back to README](../README.md) · [All docs](README.md)

---


Every option is a field of `StatusConfig`. Change them in `with_config`:

```rust
.with_config(|config, _| {
    let status = config.section_mut::<StatusConfig>();
    status.brand = "Shop".into();
    status.sla_target = Some(99.5);
    status.thresholds.latency_degraded_p95_ms = Some(1_500);
})
```

## `.env`

| Variable | Sets |
| --- | --- |
| `SYSTEM_STATUS_ENABLED` | `enabled` (`true`) |
| `APP_TIMEZONE` | `timezone` (UTC) |
| `STATUS_PROBE_BASE_URL`, `STATUS_PROBE_VERIFY_SSL` | `probe_base_url`, `probe_verify_ssl` |
| `SYSTEM_STATUS_ALERTS_ENABLED` | `alerts.enabled` (`true`) |
| `TELEGRAM_BOT_TOKEN`, `SYSTEM_STATUS_TELEGRAM_CHAT_ID`, `TELEGRAM_URL` | the Telegram channel |
| `SYSTEM_STATUS_ALERT_MAIL_TO` | `alerts.mail_to`, separated by commas |
| `SYSTEM_STATUS_SLACK_WEBHOOK`, `SYSTEM_STATUS_DISCORD_WEBHOOK` | the Slack and Discord channels |
| `SYSTEM_STATUS_REMINDER_MINUTES` | `alerts.reminder_minutes` |
| `SYSTEM_STATUS_REPORT_MAIL_TO` | `reports.mail_to`, separated by commas |
| `SYSTEM_STATUS_API_TOKEN` | `api.token` |
| `SYSTEM_STATUS_DEPLOY_TOKEN` | `deploys.token` |
| `SYSTEM_STATUS_SECURITY_ENABLED`, `SYSTEM_STATUS_SECURITY_BLOCK` | `security.enabled`, `security.block.enabled` (both `false`) |
| `SYSTEM_STATUS_SECURITY_<CHECK>` | one check of the [security monitor](security.md#turning-one-check-off) |
| `SYSTEM_STATUS_CLOUDFLARE_TOKEN`, `SYSTEM_STATUS_CLOUDFLARE_ZONE_ID` | blocking at Cloudflare |

## `StatusConfig`

| Field | Default | What it does |
| --- | --- | --- |
| `enabled` | `true` | `false` turns the whole package off: no counting, checks or alerts, and every route answers 404. Migrations and commands stay |
| `path` | `system-status` | address of the page, without a slash |
| `timezone` | `APP_TIMEZONE` or UTC | how times are shown. They are stored in UTC |
| `brand` | `APP_NAME` | name in the top bar and the title |
| `back_url` | `/` | where the back button goes without a previous page |
| `login_url` | `/login` | where a guest is sent; `None` answers 401 |
| `rtl_locales` | `ar`, `ku`, `ckb`, `fa`, `he`, `ur` | languages shown right to left |
| `extra_css` | none | addresses of stylesheets added after the package's own |
| `incidents_per_page` | `10` | *Past incidents* at first and per *Show more* |
| `refresh_seconds` | `hour: 20`, `other: 60` | seconds between two refreshes of the page |
| `record_traffic` | `true` | count every request |
| `schedule` | `true` | schedule the commands |
| `schedule_on_one_server` | `true` | run them on one server only |
| `heartbeat_store` | default store | cache store that keeps the outcome of the last runs |
| `probe_base_url` | `APP_URL` | where HTTP probes send their requests; the host of `APP_URL` is kept |
| `probe_verify_ssl` | `true` | `false` only for an internal address |
| `probe_user_agent` | `SystemStatusProbe/1.0` | user agent of HTTP probes and webhooks |
| `concurrent_probes` | `true` | run the due probes together |
| `sla_target` | none | monthly uptime target in % of components without their own |
| `queues` | `default` on the default connection | queues that get a heartbeat job every run |
| `ignore_uris` | `up`, `vendor/*`, `build/*`, `system-status*` | addresses that are never counted |
| `fallback` | `api/*` → `api_other`, `*` → `bo_other` | component of unmatched routes |

### `thresholds`

| Field | Default | What it does |
| --- | --- | --- |
| `window_minutes` | `15` | window for error rates and the p95 |
| `min_requests`, `min_signals` | `20`, `3` | with fewer, traffic and signals don't count |
| `degraded_error_rate`, `outage_error_rate` | `5.0`, `25.0` | % of failures |
| `slow_request_ms` | `2000` | a slower request counts as slow |
| `slow_probe_ms` | `3000` | a slower HTTP or TCP probe is *degraded* |
| `latency_degraded_p95_ms`, `latency_outage_p95_ms` | none | p95 limits of a component's routes |
| `confirm_runs` | `2` | runs in a row that must agree |
| `heartbeat_stale_minutes` | `3` | older heartbeats of the scheduler and queues are an outage |
| `probe_timeout_seconds` | `10` | timeout of HTTP, TLS and TCP probes |

### `alerts`

| Field | Default | What it does |
| --- | --- | --- |
| `enabled` | `true` | `false` sends nothing; events still fire |
| `channels` | `telegram` | any of `telegram`, `mail`, `slack`, `discord` |
| `telegram_bot_token`, `telegram_chat_id`, `telegram_url` | from `.env` | the Telegram bot |
| `mail_to`, `slack_webhook`, `discord_webhook` | from `.env` | the other channels |
| `prefix` | `[APP_NAME status]` | first words of every alert |
| `webhooks` | none | `Webhook { url, secret }`, see [Webhooks](alerts.md#webhooks) |
| `flap` | 4 changes in 30 min | `None` turns flap protection off |
| `reminder_minutes` | none | repeat "still down" every this many minutes |

### `reports`, `api` and `deploys`

| Field | Default | What it does |
| --- | --- | --- |
| `reports.mail_to` | none | who gets last month's report on the 1st |
| `reports.format` | `csv` | `csv`, `html` or `pdf` |
| `reports.accent` | `#6F2E8F` | colour of the PDF's header |
| `api.token` | none | turns the [status API](alerts.md#external-monitors) on |
| `api.per_minute` | `60` | requests per minute |
| `deploys.token` | none | turns `POST /system-status/deploys` on |
| `deploys.incident_window_minutes` | `30` | an incident this soon after a deploy names it |
| `deploys.announce` | `false` | also send "🚀 Deployed 1.8.2" |
| `deploys.compare` | off | see [Deploy markers](incidents.md#deploy-markers) |

### `security`

See [Suspicious activity and security](security.md).

### `retention_days`

| Field | Days | Covers |
| --- | --- | --- |
| `checks` | 7 | probe runs |
| `route_buckets` | 7 | traffic |
| `daily` | 90 | the 90-day history |
| `incidents` | 90 | resolved incidents, ended maintenance windows, deploys |
| `security` | 90 | findings and known logins |

## A component

| Method | Meaning |
| --- | --- |
| `.probe(probe)` | runs it every minute |
| `.probe_every(5, probe)` | runs it every 5 minutes |
| `.check("Name", \|\| async { .. })` | a quick check without a type |
| `.routes(["api/v1/orders*"])` | counts the traffic of these addresses |
| `.depends_on("database")` | see [Dependencies](probes.md#dependencies). May be repeated |
| `.sla(99.9)` | monthly uptime target in %; wins over `sla_target` |
| `.thresholds(ComponentThresholds { .. })` | overrides thresholds for this component |

`ComponentThresholds` can override `min_requests`, `min_signals`, `degraded_error_rate`,
`outage_error_rate`, `latency_degraded_p95_ms`, `latency_outage_p95_ms` and `confirm_runs`.
