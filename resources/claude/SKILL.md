---
name: system-status
description: The System Status page provided by the laravel-rust-system-status crate (at /system-status by default) - the components declared with app.system_status(), how a status is decided (read-only probes, real per-route traffic and p95 latency, StatusSignal for paid or side-effect calls, incidents posted by hand), status:check with two-in-a-row confirmation, maintenance windows, deploy markers (status:deploy), suspicious activity (StatusSecurity, status:security), incidents with timelines and postmortems, alert channels (Telegram, mail, Slack, Discord, webhooks), depends_on, SLA targets and monthly reports, the read-only status API, the ComponentStatusChanged / IncidentUpdated / Maintenance* events, the status_* tables, status:doctor, translations and access. Use when adding a module, route group or integration, adding or changing a component, probe, route rule, signal, threshold, dependency, SLA or alert, when writing a deploy script or CI step, when a component shows an unexpected status, or when touching the status page.
---

# System Status (laravel-rust-system-status)

Installed into this application by `cargo run -- status:skill`. Fill in the last section, "This
application", with the project's own components and probes. `status:skill --force` updates the rest
after an upgrade and keeps that section.

## Purpose

Keep the status page truthful and cheap: every route and integration maps to a component, checks
never create data or cost money, and a status only changes when it is real.

## Where things are

| What | Where |
| --- | --- |
| Engine, page, tables, commands, built-in probes, translations | the crate `laravel-rust-system-status`, imported as `system_status` (never edit a copy in `~/.cargo`) |
| Components, their routes, probes, dependencies and SLA | the code that calls `app.system_status()` inside `with_services` |
| Who may open and manage the page | the function given to `status.access(..)` |
| Thresholds, alerts, reports, security, retention | `config.section_mut::<StatusConfig>()` inside `with_config` |
| Translations of the application's labels | the application's `lang/<locale>.json`; the key is the English label |
| Reactions to changes | listeners of the events in `system_status::events` |
| Risky actions, sign-ins, roles, tokens | calls of `StatusSecurity::..` in the application |
| Credentials and tokens | `.env` |

`.env`: `SYSTEM_STATUS_ENABLED`, `TELEGRAM_BOT_TOKEN`, `SYSTEM_STATUS_TELEGRAM_CHAT_ID`,
`SYSTEM_STATUS_ALERTS_ENABLED`, `SYSTEM_STATUS_ALERT_MAIL_TO`, `SYSTEM_STATUS_SLACK_WEBHOOK`,
`SYSTEM_STATUS_DISCORD_WEBHOOK`, `SYSTEM_STATUS_REMINDER_MINUTES`, `SYSTEM_STATUS_REPORT_MAIL_TO`,
`SYSTEM_STATUS_DEPLOY_TOKEN`, `SYSTEM_STATUS_API_TOKEN`, `SYSTEM_STATUS_SECURITY_ENABLED`,
`SYSTEM_STATUS_SECURITY_BLOCK`, `STATUS_PROBE_BASE_URL`, `STATUS_PROBE_VERIFY_SSL`.

## How a status is decided

The worst of these sources wins:

1. **Probes**: read-only checks that `status:check` runs every minute, or every n minutes with
   `probe_every`. `ProbeResult::skipped` means "not configured" and doesn't count. An `Err` counts
   as a major outage.
2. **Real traffic**: every request is counted per component and route. A 5xx is a failure, a 4xx is
   not. The longest pattern in `routes([..])` that matches wins; a route that no rule matches goes
   to `StatusConfig::fallback`. The p95 counts only when a latency threshold is set.
3. **Signals**: `StatusSignal::success` / `failure` around calls that can't be probed for free.
4. **Incidents posted by hand** hold the component at their severity until somebody resolves them.

Over the last `thresholds.window_minutes` (15): an error rate of 5 % is degraded and 25 % a major
outage, only with at least 20 requests (3 signals). A status changes only after `confirm_runs` (2)
runs in a row agree. The change opens or resolves an incident, sends one alert and fires
`ComponentStatusChanged`.

- **Maintenance window**: shows `Maintenance` at once. No incident, no alert, no
  `ComponentStatusChanged`, and the time doesn't count against uptime.
- **`depends_on`**: when the dependency fails too, the component shows "Affected by …" and its
  alert is folded into the dependency's.
- **Flap protection**: 4 changes in 30 minutes give one "flapping" alert, then quiet until stable.

The crate schedules `status:check` every minute and `status:prune` daily at 03:30 UTC. The
scheduler must run: `schedule:work` locally, cron with `schedule:run` on a server.

## Recipes

**New component**

```rust
status.group("integrations", "Integrations", |group| {
    group
        .component("payments", "Payments")
        .probe_every(10, PaymentGatewayProbe)
        .routes(["api/v1/payments*", "api/v1/webhooks/payments*"])
        .depends_on("database")
        .sla(99.9);
});
```

Then add the label "Payments" to every `lang/<locale>.json`, and run `status:routes --fallback` and
`status:doctor`.

**A quick check without a type**

```rust
group.component("search", "Search").check("Search index", || async {
    Ok(if search_answers().await { ProbeResult::ok("") } else { ProbeResult::outage("No answer") })
});
```

**New probe**

```rust
use system_status::probes::{Checking, Probe, ProbeResult};

pub struct PaymentGatewayProbe;

impl Probe for PaymentGatewayProbe {
    fn name(&self) -> String {
        "Payment gateway key".into()
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            if !payments::is_configured() {
                return Ok(ProbeResult::skipped("The payment gateway is not configured"));
            }

            Ok(match payments::verify_key().await {
                Ok(()) => ProbeResult::ok(""),
                Err(_) => ProbeResult::outage("The gateway refused the key"),
            })
        })
    }
}
```

**Built-in probes, before writing one** (`system_status::probes`)

```rust
DatabaseProbe::new()                          // or ::connection("reports")
CacheProbe::new()                             // or ::store("redis")
RedisProbe::new()                             // or ::connection("cache"); feature "redis"
HttpEndpointProbe::new("/login")              // or ::json("/api/v1/health")
QueueHeartbeatProbe::new()                    // every queue in StatusConfig::queues
FailedJobsProbe::new().window(60).limits(5, 50)
QueueSizeProbe::new("default").limits(100, 1_000)
QueueWaitProbe::new("default").limits(60, 300)
DiskSpaceProbe::new("storage").limits(15.0, 5.0)
SslCertificateProbe::new().warn_days(14)      // or ::host("shop.example.com")
DnsProbe::new("example.com")                  // or ::record("example.com", "MX")
TcpPortProbe::new("smtp.example.com", 587)
CdnProbe::new("https://cdn.example.com")
TelegramProbe::new()
SecurityConfigProbe::new().with_env_file()
ExposedFilesProbe::new()
WebShellProbe::new()
SecurityFilesProbe::new()                     // needs a baseline: status:deploy
CargoAuditProbe::new()                        // needs cargo-audit; run it rarely
```

**New signal**: report the outcome and return the same result, so the caller's behaviour stays.

```rust
let sent = gateway.send(&message).await;
match &sent {
    Ok(_) => StatusSignal::success("sms_otp").await,
    Err(_) => StatusSignal::failure("sms_otp", "The gateway refused").await,
}
sent
```

**Own thresholds of one component**

```rust
.thresholds(ComponentThresholds {
    degraded_error_rate: Some(2.0),
    latency_degraded_p95_ms: Some(1_500),
    ..ComponentThresholds::default()
})
```

**Deploy script**

```bash
./server status:maintenance --all --minutes 15
# … put the new program and its files in place, migrate, restart …
./server status:deploy 1.8.2 --note "New checkout"    # no version: read from git
./server status:maintenance --end all
```

From CI: `POST /system-status/deploys` with `Authorization: Bearer $SYSTEM_STATUS_DEPLOY_TOKEN` and
`version` (also `commit`, `note`, `deployed_by`, `deployed_at`).

**Central monitor**: `GET /system-status/api/summary`, `/api/components/{key}` and `/api/incidents`
with `Authorization: Bearer $SYSTEM_STATUS_API_TOKEN`. They answer 404 until the token is set.

**Incidents by hand**: *Report incident* on the page, or `services::incidents::post`. Any incident,
also an automatic one, can be resolved by hand. Closing one while its component still fails stops
the reminders; the component keeps its real status, and a new incident opens at its next change to
a problem.

**Suspicious activity** is off until `SYSTEM_STATUS_SECURITY_ENABLED=true`. Requests are watched by
themselves. The application reports the rest:

```rust
StatusSecurity::login(&user).await;                 // only for a user with `watched: true`
StatusSecurity::failed_login(&email).await;         // masked before it is stored
StatusSecurity::roles_attached(Some(&actor), "Sara", "Editor").await;
StatusSecurity::action("export", Some(&actor), json!({ "rows": 5_000 })).await;
```

A new action needs a rule in `security.actions`: `ActionRule::always("..")` or
`ActionRule::limited("..", max, minutes)`. Behind a proxy, trust it, or every request seems to come
from it. Unblock with `status:security --unblock 203.0.113.9`.

**Reacting in code**

```rust
#[listener]
async fn tell_the_team(event: Event<ComponentStatusChanged>) { /* .. */ }
```

A `match` on `ComponentStatus` must handle `Maintenance` too.

## Rules

- Probes are read-only and free: no POST to the application, no orders, payments, messages or codes,
  no paid API. Use a signal for those.
- No secrets and nothing personal in the messages of probes, signals and actions: no URL with a
  token, no raw error of an HTTP client. Write a short text.
- Component keys are stored in the history. Renaming one starts a new history; change the label
  instead.
- Opening the page to more people is a change of the `access` function. Never skip it.
- Planned work goes in a maintenance window. Turning alerts off hides real outages.
- Tokens and webhook secrets live in `.env`, never in code.
- A change of the engine or the page goes to the crate's repository.

## Commands

```bash
cargo run -- status:doctor                        # first: tables, scheduler, components, labels, alerts
cargo run -- status:check                         # one run
cargo run -- status:routes --fallback             # routes that no component names
cargo run -- status:maintenance --all --minutes 10    # also --list, --end <id|all>
cargo run -- status:test-alert --force            # --force sends from a local environment too
cargo run -- status:deploy 1.8.2                  # also --list
cargo run -- status:report --previous             # --format csv|html|pdf --output <file>, --send
cargo run -- status:security                      # findings; --blocked, --unblock <ip>, --baseline
cargo run -- status:prune                         # deletes old history
```

After changing components, probes, `depends_on` or labels, run `status:doctor`. After updating the
crate, run `migrate`.

## When something looks wrong

| What you see | Why |
| --- | --- |
| "Waiting for the first status check", or the scheduler is red | the scheduler isn't running |
| `schedule:work` ends with "No such file or directory" | the program was rebuilt while it ran; start it again |
| "No data" | no probe ran and no traffic came yet |
| "Not configured" | every probe of the component was skipped |
| Degraded although every check passes | an open incident posted by hand holds it |
| A posted or resolved incident doesn't change the status at once | it changes at the next checks |
| No alerts | a local environment, alerts turned off, or a channel without credentials: `status:test-alert` |
| 403, or no buttons | `can_view` or `can_manage` is false for that user |

## This application

<!-- List the groups and components, the application's own probes and signals, who may open the page,
     and anything special (proxies, firewalls, queues that only run in some environments). -->
