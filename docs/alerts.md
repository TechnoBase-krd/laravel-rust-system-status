# Alerts, API and events

[← Back to README](../README.md) · [All docs](README.md)

---

## Alerts

Status changes, posted incidents and their updates, flapping notices and reminders are sent to every
channel in `alerts.channels`. In a local environment (`APP_ENV=local`) they are written to the log and
not sent. `SYSTEM_STATUS_ALERTS_ENABLED=false` turns everything off.

### Channels

| Channel | Needs |
| --- | --- |
| `telegram` | `TELEGRAM_BOT_TOKEN` and `SYSTEM_STATUS_TELEGRAM_CHAT_ID` |
| `mail` | `SYSTEM_STATUS_ALERT_MAIL_TO=ops@example.com,cto@example.com`; uses the default mailer |
| `slack` | an incoming webhook in `SYSTEM_STATUS_SLACK_WEBHOOK` |
| `discord` | a webhook in `SYSTEM_STATUS_DISCORD_WEBHOOK` |

```rust
status.alerts.channels = vec!["telegram".into(), "slack".into()];
```

Example messages:

```
[Shop status] 🟠 Delivery courier: degraded. Courier API answered HTTP 502 on 4 of 12 calls
[Shop status] ✅ Delivery courier recovered after 1 h 5 min.
[Shop status] 🔴 Database: major outage. … Also affected: Catalogue API, Orders API.
[Shop status] 🔴 Still down: Payments for 2 h.
```

A channel that fails is logged and never stops the run. Alerts are always in English. Check the setup
with:

```sh
cargo run -- status:test-alert                     # every configured channel
cargo run -- status:test-alert --channel slack     # only Slack
cargo run -- status:test-alert --webhooks          # also POST a "test" event to the webhooks
cargo run -- status:test-alert --force             # also in a local environment
```

### Flap protection

A component that changes status 4 times within 30 minutes (`alerts.flap`) sends one "flapping" alert.
Its later changes stay quiet until it has been stable for 30 minutes; then one "stable again" message
follows. The page, incidents and events are not affected. `status.alerts.flap = None` turns this off.

### Reminders

With `SYSTEM_STATUS_REMINDER_MINUTES=60`, a major outage that is still open after an hour sends "Still
down: … for 1 h", and again every hour until it is resolved. Components in maintenance get none.

### Webhooks

Every event is posted as JSON to `alerts.webhooks`. Give each address a secret to sign the body:

```rust
status.alerts.webhooks.push(Webhook {
    url: "https://ops.example.com/hooks/status".into(),
    secret: env.get("SYSTEM_STATUS_WEBHOOK_SECRET"),      // `env` is the second argument of with_config
});
```

```json
{
  "event": "component.status_changed",
  "app": "Shop",
  "sent_at": "2026-10-24T10:15:00+03:00",
  "data": { "component": "payments", "label": "Payments", "previous": "operational",
            "current": "major_outage", "message": "…", "changed_at": "2026-10-24T10:15:00+03:00" }
}
```

Events: `component.status_changed`, `incident.posted`, `incident.updated`, `incident.postmortem`,
`maintenance.started`, `maintenance.ended`, `deploy.recorded`, `deploy.regression`,
`security.suspicious_activity` and `test`. Webhooks follow `alerts.enabled`, are not sent from a local
environment, and are not retried.

With a secret, the header `X-System-Status-Signature: sha256=<hmac>` holds the HMAC-SHA256 of the raw
body. The receiver computes the same value from the body it got, before parsing it, and compares the two
in constant time.

## External monitors

A central dashboard that watches many applications can read the same data as the page without a session:

1. **Read-only API.** Set a long random token, not the one for deploys:

   ```sh
   openssl rand -hex 32        # put it in .env as SYSTEM_STATUS_API_TOKEN
   curl -H "Authorization: Bearer $SYSTEM_STATUS_API_TOKEN" \
       "https://shop.example.com/system-status/api/summary?range=1h"
   ```

   | Endpoint | Returns |
   | --- | --- |
   | `GET /system-status/api/summary?range=1h\|24h\|7d\|90d` | `data`: the page's summary (`overall`, `groups` with their components, `incidents`, `maintenances`, `recent_deploys`, `security`). Another range answers 422 |
   | `GET /system-status/api/components/{key}` | `data`: the details of one component |
   | `GET /system-status/api/incidents?page=&per_page=` | incidents, open ones first; `meta` also has the pages |

   Every response has `meta` with `app`, `package_version` and `generated_at`. The token can also be sent
   as `X-System-Status-Token`. Without a configured token the API answers 404, and a wrong token gets
   401. It takes 60 requests per minute (`api.per_minute`).

2. **Webhooks** to the monitor, signed with a secret.
3. **Deploy markers** from the monitor's deploys: give it `SYSTEM_STATUS_DEPLOY_TOKEN` (see
   [Deploy markers](incidents.md#deploy-markers)).
4. **Who alerts.** When the monitor sends the alerts, empty `alerts.channels` and keep the webhooks. The
   monitor should also poll the API, to catch up after an event that didn't arrive.

`status:doctor` warns when the API token is shorter than 32 characters or equals the deploy token.

## Events

All of them are in `system_status::events`:

| Event | Fired when | Fields |
| --- | --- | --- |
| `ComponentStatusChanged` | a status change is confirmed | `component`, `label`, `previous`, `current`, `message`, `changed_at`, and `is_recovery()` |
| `IncidentUpdated` | somebody posts an incident, an update or a postmortem | `incident`, `action`, `update` |
| `MaintenanceStarted`, `MaintenanceEnded` | the first check inside or after a window | `maintenance` |
| `DeployRecorded` | a deploy is recorded | `deploy` |
| `SuspiciousActivityDetected` | the security monitor has a new finding | `finding` |

```rust
use laravel::event::{Event, listener};
use system_status::events::ComponentStatusChanged;

#[listener]
async fn tell_the_team(event: Event<ComponentStatusChanged>) -> laravel::Result<()> {
    if !event.is_recovery() {
        team::notify(&event.label, event.message.as_deref()).await?;
    }

    Ok(())
}
```

`current` and `previous` are a `ComponentStatus`: `Operational`, `Degraded`, `MajorOutage` or
`Maintenance`. Entering and leaving maintenance does not fire `ComponentStatusChanged`.

A listener that fails is logged and never stops the run. With `SYSTEM_STATUS_ALERTS_ENABLED=false` the
events still fire, so you can use only your own channel.
