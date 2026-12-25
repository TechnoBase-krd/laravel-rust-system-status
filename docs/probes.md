# Probes, signals, latency and dependencies

[← Back to README](../README.md) · [All docs](README.md)

---

## Probes

### Built-in probes

All of them are in `system_status::probes`.

| Probe | Options | Checks |
| --- | --- | --- |
| `DatabaseProbe::new()` | `::connection("reports")` | `SELECT 1` on a database connection |
| `CacheProbe::new()` | `::store("redis")` | writes a value to a cache store and reads it back |
| `RedisProbe::new()` | `::connection("cache")` | `PING`. Needs the crate's `redis` feature (on by default) |
| `HttpEndpointProbe::new("/login")` | `::json("/api/v1/health")` | a GET request to the application; on failure it says whether the application or a proxy (e.g. Cloudflare) answered |
| `QueueHeartbeatProbe::new()` | – | a job was processed recently on every queue in `queues` |
| `FailedJobsProbe::new()` | `.window(60)`, `.limits(5, 50)` | jobs that failed in the last minutes: *degraded* from the first number, *major outage* from the second |
| `QueueSizeProbe::new("default")` | `.connection(..)`, `.limits(100, 1_000)` | jobs waiting in a queue |
| `QueueWaitProbe::new("default")` | `.connection(..)`, `.limits(60, 300)` | how many seconds the oldest job has waited |
| `DiskSpaceProbe::new("storage")` | `.limits(15.0, 5.0)` | free space in % on the disk that holds the path |
| `SslCertificateProbe::new()` | `::host("shop.example.com")`, `.port(443)`, `.warn_days(14)` | days until the TLS certificate expires; only the date is checked |
| `DnsProbe::new("example.com")` | `::record("example.com", "MX")` | the name has a record (`A`, `AAAA`, `CNAME`, `MX`, `TXT`, `NS`) |
| `TcpPortProbe::new("smtp.example.com", 587)` | – | a connection opens; slow = *degraded* |
| `CdnProbe::new("https://cdn.example.com")` | – | the file host answers |
| `TelegramProbe::new()` | – | the bot token works (`getMe`, which sends nothing) |
| `SecurityConfigProbe::new()` | `.with_env_file()` | debug mode in production, an empty `APP_KEY`, a public `.env`, pending migrations |
| `ExposedFilesProbe::new()` | `::at("https://…")` | secret files that anyone can download |
| `WebShellProbe::new()` | `::below(&["public"])`, `.allow(&["…"])` | scripts and programs where only uploads and assets belong |
| `SecurityFilesProbe::new()` | – | files that changed since the last deploy |
| `CargoAuditProbe::new()` | – | known advisories for the crates in `Cargo.lock` |

The last five are explained in [Security](security.md#security-probes).

```rust
group
    .component("queue", "Queue workers")
    .probe(QueueWaitProbe::new("emails").limits(120, 600))
    .probe_every(5, FailedJobsProbe::new());
group
    .component("tls", "Certificate")
    .probe_every(60, SslCertificateProbe::new().warn_days(21));
```

### A quick check without a type

```rust
group.component("search", "Search").check("Search index", || async {
    Ok(if search::answers().await {
        ProbeResult::ok("")
    } else {
        ProbeResult::outage("The search engine doesn't answer")
    })
});
```

### Writing a probe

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

            Ok(match payments::verify_key().await {        // free and read-only
                Ok(()) => ProbeResult::ok(""),
                Err(_) => ProbeResult::outage("The gateway refused the key"),
            })
        })
    }
}
```

Results: `ProbeResult::ok(message)`, `degraded(..)`, `outage(..)` and `skipped(..)`. An empty message is
no message. A probe that returns an `Err` counts as a major outage. A probe decides its own status, so
return `degraded` yourself when a service is slow.

The probes that are due run together (`concurrent_probes`), so ten slow endpoints take as long as the
slowest one.

Rules for probes:

- **Read-only and free.** Never create orders, payments, messages or codes, never call a paid API,
  never POST to the application. Use a signal for those.
- **No secrets in messages.** No URL with a token and no raw error of an HTTP client, which often
  contains the URL. Write a short text.
- Return `skipped` while the service is not configured, so it shows *Not configured* and not an outage.

## Signals

For calls that you cannot test for free, report each real call:

```rust
use system_status::StatusSignal;

let sent = gateway.send(&phone, &code).await;
match &sent {
    Ok(_) => StatusSignal::success("sms_otp").await,
    Err(_) => StatusSignal::failure("sms_otp", "The gateway refused").await,
}
sent        // the caller gets the same result as before
```

- Signals never fail and never change what the caller does.
- The status follows the error rate of the last 15 minutes, with at least 3 calls.
- The last reason is shown in the component's details, so it must hold no secret and nothing personal.

## Latency

Every request also lands in a histogram of response times, so the page knows the **p50** and **p95** per
component, route and hour. The component's details show a chart and the p95 of each route.

Slowness alone can change a status. Both limits are off by default:

```rust
status.thresholds.latency_degraded_p95_ms = Some(1_500);
status.thresholds.latency_outage_p95_ms = Some(5_000);
```

The p95 is taken over `thresholds.window_minutes` and needs `min_requests` requests. Set the limits per
component when one is slower by nature:

```rust
group
    .component("api_search", "Search API")
    .routes(["api/v1/search*"])
    .thresholds(ComponentThresholds {
        latency_degraded_p95_ms: Some(2_500),
        min_requests: Some(50),
        ..ComponentThresholds::default()
    });
```

## Dependencies

When the database is down, every API that uses it fails too. `depends_on` turns that into one problem
instead of ten:

```rust
group
    .component("api_orders", "Orders API")
    .routes(["api/v1/orders*"])
    .depends_on("database")
    .depends_on("cache");
```

When a component fails and one of its dependencies fails in the same run:

- it shows **Affected by Database** (with its own reason after it);
- its incident records the root cause;
- its alert is folded into the dependency's: "🔴 Database: major outage. … Also affected: Orders API.",
  and only the dependency's recovery is sent;
- if it still fails after the dependency recovered, it alerts on its own.

Chains work: the root cause is the first failing component up the chain. `status:doctor` reports
dependencies that are not components.
