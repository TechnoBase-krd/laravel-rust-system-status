# Installation and setup

[← Back to README](../README.md) · [All docs](README.md)

---


## Requirements

| | |
| --- | --- |
| Rust | 1.99 or newer |
| Laravel for Rust | 0.5 with the `minijinja` feature (on by default) and one database driver |
| Database | PostgreSQL or SQLite. MySQL / MariaDB should work, but the tests don't run on it yet |
| Cache | any store. Several servers need a shared one (Redis, database) |
| Scheduler | `schedule:work`, or a cron entry that runs `schedule:run` every minute |
| Front end | nothing. The page's styles, script and icons are embedded in your program |

The crate's `redis` feature is on by default and only adds `RedisProbe`. Without Redis:

```toml
laravel-rust-system-status = { git = "https://github.com/TechnoBase-krd/laravel-rust-system-status", default-features = false }
```

The crate is imported as `system_status`.

## Integrating it into an application

### 1. Register the provider

```rust
Application::configure()
    .with_providers(|providers| {
        providers.add(SystemStatusServiceProvider);
    })
```

It adds the page at `/system-status`, its endpoints, the traffic middleware, the migrations, the
translations, the `status:…` commands, and the schedule: `status:check` every minute, `status:prune`
daily at 03:30, and the monthly report when somebody should get it.

Then create the tables: `cargo run -- migrate`.

### 2. Describe your components

```rust
.with_services(|app| watch(app.system_status()))
```

```rust
fn watch(status: &mut SystemStatus) {
    status
        .group("platform", "Platform", |group| {
            group.component("database", "Database").probe(DatabaseProbe::new());
            group
                .component("queue", "Queue workers")
                .probe(QueueHeartbeatProbe::new())
                .probe_every(5, FailedJobsProbe::new())
                .depends_on("database");
            group.component("scheduler", "Scheduler");     // decided by status:check itself
            group.component("storage", "Storage").probe_every(5, DiskSpaceProbe::new("storage"));
        })
        .group("mobile_api", "Mobile app API", |group| {
            group
                .component("api_catalogue", "Catalogue API")
                .probe_every(2, HttpEndpointProbe::json("/api/v1/categories"))
                .routes(["api/v1/categories*", "api/v1/products*"])
                .depends_on("database");
            group.component("api_auth", "Sign in to the app").routes(["api/v1/auth*"]).sla(99.9);
            group.component("api_other", "Other API");
        })
        .group("backoffice", "Backoffice", |group| {
            group.component("bo_orders", "Orders").routes(["orders*"]);
            group.component("bo_other", "Other pages");
        })
        .group("integrations", "Integrations", |group| {
            group.component("payments", "Payment gateway").probe_every(10, PaymentGatewayProbe);
            group.component("sms_otp", "SMS codes");       // reported with StatusSignal
        });
}
```

- The first text is the **key**. It is stored in the history, so keep it when you rename a component.
- The second text is the English **label**, which is translated like any other text.
- Several calls of `group` with the same key add to the same group, so each module of an application
  can declare its own components.
- Without any group the page shows a small default set.

How routes are matched:

- The patterns are addresses without the first slash. `*` matches anything.
- **The longest matching pattern wins**, so `api/v1/auth/social*` beats `api/v1/auth*`.
- Unmatched routes go to `StatusConfig::fallback`: `api/*` → `api_other`, everything else →
  `bo_other`. Declare those two components, or change the fallback.
- `StatusConfig::ignore_uris` are not counted at all (`/up`, assets, this page).

```sh
cargo run -- status:routes --fallback              # routes that matched no component
cargo run -- status:routes --component api_auth
```

### 3. Say who may open the page

Until you do, nobody can: `status:doctor` reports it as a problem.

```rust
status.access(status_user);

async fn status_user(request: &Request) -> laravel::Result<Option<StatusUser>> { /* .. */ }
```

See [Access](customization.md#access).

### 4. Add probes and signals for your integrations

For every external service with a **free, read-only** call (a "verify key" endpoint, a list of
cities), write a [probe](probes.md#writing-a-probe). Where a call costs money or has side effects (SMS,
payments, paid AI APIs), report the real calls with a [signal](probes.md#signals).

### 5. Translate the labels and link the page

Add your labels to `lang/ar.json`, `lang/ckb.json` and so on; the key is the English text. Then add a
link to `/system-status` in your menu. An Inertia `<Link>` works too: the page answers it with a full
page load.

Run `cargo run -- status:doctor`, then `cargo run -- status:check` once, and open the page.

## Local development

`schedule:work` starts your program again every minute. When the program is rebuilt while it runs, the
next start fails with *No such file or directory*, and you have to start `schedule:work` again. A
watcher such as nodemon does that by itself, as long as it watches everything that causes a rebuild.

In a local environment alerts are written to the log and not sent.

## Deployment

- **Scheduler.** `schedule:run` must run every minute, otherwise the page shows the scheduler red and
  nothing updates. Schedules run in UTC.
- **Several servers.** The scheduled commands run on one server only (`schedule_on_one_server`)
  through the cache's locks, so the cache must be shared. Point `heartbeat_store` and
  `security.store` at a shared store too. Traffic is counted in each program and added together in the
  database.
- **Queues.** List in `queues` only queues that always have a worker.
- **Firewall.** HTTP probes go through `APP_URL`. If Cloudflare or another firewall answers them with
  403, allow the user agent `SystemStatusProbe/1.0`, or set `STATUS_PROBE_BASE_URL` to reach the
  program directly.
- **Proxy.** Trust your proxy (`middleware.trust_proxies(..)`), or every request seems to come from it.
- **Deploys.** Open a [maintenance window](incidents.md#maintenance-windows) before the deploy and
  record it with [`status:deploy`](incidents.md#deploy-markers) after:

  ```sh
  ./my-app status:maintenance --all --minutes 10
  # … replace the program, migrate, restart …
  ./my-app status:deploy 1.8.2
  ./my-app status:maintenance --end all
  ```

- **Check.** `./my-app status:doctor` after the first deploy. It ends with an error when something is
  broken.
