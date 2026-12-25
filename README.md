# Laravel for Rust System Status

[![Tests](https://github.com/TechnoBase-krd/laravel-rust-system-status/actions/workflows/tests.yml/badge.svg)](https://github.com/TechnoBase-krd/laravel-rust-system-status/actions/workflows/tests.yml)
[![Latest release](https://img.shields.io/github/v/release/TechnoBase-krd/laravel-rust-system-status)](https://github.com/TechnoBase-krd/laravel-rust-system-status/releases)
[![crates.io](https://img.shields.io/crates/v/laravel-rust-system-status.svg)](https://crates.io/crates/laravel-rust-system-status)
[![Rust 1.99+](https://img.shields.io/badge/rust-1.99%2B-orange.svg)](Cargo.toml)
[![Laravel for Rust 0.5](https://img.shields.io/badge/laravel--rust-0.5-red.svg)](https://laravel.com/rust/docs)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**A self-hosted status page, uptime monitor and incident tracker for
[Laravel for Rust](https://laravel.com/rust/docs).** It shows whether every part of your application
works (database, cache, queues, APIs, dashboard pages, payment and delivery integrations), keeps
90 days of uptime history, opens incidents by itself and alerts you on Telegram, Slack, Discord,
mail or webhooks. Like githubstatus.com, but inside your own application.

It is the Rust edition of
[technobase/laravel-system-status](https://github.com/TechnoBase-krd/laravel-system-status), with the
same page, settings and commands. [What differs](docs/differences.md) is a short list.

![Status page with 24 hours of uptime history](docs/screenshots/range-24h.png)

## Features

- **Health checks (probes)**: database, cache, Redis, queues, HTTP endpoints, CDN, TLS certificate
  expiry, disk space, DNS, TCP ports, failed jobs, and your own integrations.
- **Real traffic monitoring**: every request is counted per route; 5xx error rates and slow p95
  response times change the status.
- **Signals**: one line around paid or side-effect calls (SMS, OTP, social login, AI APIs).
- **No false alarms**: two checks must agree, flapping is grouped, and a failure caused by a
  dependency is folded into one alert.
- **Incidents**: opened and resolved automatically, or posted by hand with a timeline and a
  postmortem.
- **Maintenance windows and deploy markers**: planned work raises no alert; incidents show "6 min
  after deploy v1.8.2".
- **Alerts**: Telegram, mail, Slack, Discord, signed webhooks and events in your own code.
- **External monitors**: a read-only API with a bearer token, so a central dashboard can watch many
  applications without a session.
- **Security monitoring** (opt-in): scanners, SQL injection and XSS attempts, brute-force logins,
  logins from new countries, honeypots, auto-block with Cloudflare.
- **SLA reports**: monthly uptime per component, as a page, CSV or PDF.
- **History**: 1 hour (live), 24 hours, 7 days and 90 days.
- **Languages**: English, Arabic and Central Kurdish, right to left included.
- **Nothing to install beside it**: the page, its styles and icons are inside your program. No Node,
  no CDN.

## Requirements

| | |
| --- | --- |
| Rust | 1.99 or newer |
| Laravel for Rust | 0.5, with its default features |
| Database | PostgreSQL, SQLite, or MySQL / MariaDB (the tests don't run on MySQL yet) |
| Scheduler | `schedule:work`, or cron with `schedule:run` every minute |

Redis is optional. Details are in [Installation](docs/installation.md#requirements).

## Quick start

**1. Add the crate** to `Cargo.toml`:

```toml
[dependencies]
laravel-rust-system-status = "0.1"
```

**2. Register it** in `src/app.rs`, say what it watches and who may open it:

```rust
use laravel::Application;
use laravel::http::Request;
use system_status::probes::{CacheProbe, DatabaseProbe, HttpEndpointProbe, QueueHeartbeatProbe};
use system_status::{RegistersSystemStatus, StatusUser, SystemStatus, SystemStatusServiceProvider};

pub fn configure() -> laravel::foundation::ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(SystemStatusServiceProvider);
        })
        .with_services(|app| watch(app.system_status()))
        // .. your routes, middleware and so on
}

fn watch(status: &mut SystemStatus) {
    status
        .group("platform", "Platform", |group| {
            group.component("database", "Database").probe(DatabaseProbe::new());
            group.component("cache", "Cache").probe(CacheProbe::new());
            group.component("queue", "Queue workers").probe(QueueHeartbeatProbe::new());
            group.component("scheduler", "Scheduler");
        })
        .group("mobile_api", "Mobile app API", |group| {
            group
                .component("api_orders", "Orders API")
                .probe_every(2, HttpEndpointProbe::json("/api/v1/health"))
                .routes(["api/v1/orders*"])      // real traffic on these routes counts too
                .depends_on("database")
                .sla(99.9);
            group.component("api_other", "Other API");
        })
        .group("backoffice", "Backoffice", |group| {
            group.component("bo_other", "Other pages");
        })
        .access(status_user);
}

/// `None` is a guest, who is sent to sign in.
async fn status_user(request: &Request) -> laravel::Result<Option<StatusUser>> {
    let Some(user) = request.user::<User>().await? else {
        return Ok(None);
    };

    Ok(Some(StatusUser {
        key: format!("user:{}", user.id),
        name: user.name.clone(),
        can_view: user.is_admin,
        can_manage: user.is_admin,
        watched: true,
    }))
}
```

**3. Create the tables and check the setup:**

```sh
cargo run -- migrate
cargo run -- status:doctor
```

Open **`/system-status`**. The crate registers the page, counts traffic and schedules `status:check`
every minute by itself; you only need the scheduler running (`cargo run -- schedule:work`).

**4. Choose the alert channels** (Telegram is the default) in `with_config`:

```rust
.with_config(|config, _| {
    let status = config.section_mut::<StatusConfig>();
    status.alerts.channels = vec!["slack".into()];   // any of telegram, mail, slack, discord
})
```

```sh
# .env: SYSTEM_STATUS_SLACK_WEBHOOK=https://hooks.slack.com/services/..
cargo run -- status:test-alert --force     # --force also sends from a local environment
```

The full walkthrough is in [Installation and setup](docs/installation.md).

## Try it without an application

```sh
git clone https://github.com/TechnoBase-krd/laravel-rust-system-status
cd laravel-rust-system-status
cargo run --example demo -- migrate
cargo run --example demo
```

Open http://127.0.0.1:8000/system-status. The demo has 90 days of sample data and no sign-in.
`APP_LOCALE=ar` shows it in Arabic. [examples/demo.rs](examples/demo.rs) is also a complete, small
integration to read.

## Screenshots

| Real time (1 hour) | 7 days |
| --- | --- |
| ![Uptime bars of the last hour](docs/screenshots/range-1h.png) | ![Uptime of 7 days](docs/screenshots/range-7d.png) |

| Component details | Ongoing problem |
| --- | --- |
| ![Requests, errors and response time of a component](docs/screenshots/detail.png) | ![A degraded component with its failing checks](docs/screenshots/detail-degraded.png) |

| Arabic (right to left) | Monthly report |
| --- | --- |
| ![Status page in Arabic](docs/screenshots/arabic-rtl.png) | ![Monthly uptime report](docs/screenshots/report.png) |

<details>
<summary>Phone, and the whole page with 90 days</summary>

<img src="docs/screenshots/mobile.png" alt="Status page on a phone" width="320">

![The whole status page](docs/screenshots/overview.png)

</details>

## Documentation

| Topic | |
| --- | --- |
| [How it works](docs/how-it-works.md) | how a component's status is decided |
| [Installation and setup](docs/installation.md) | requirements, integration steps, deployment |
| [Configuration reference](docs/configuration.md) | every option and `.env` variable |
| [Probes and signals](docs/probes.md) | built-in probes, custom probes, signals, latency, dependencies |
| [Incidents and maintenance](docs/incidents.md) | incidents, maintenance windows, deploy markers |
| [Alerts, API and events](docs/alerts.md) | channels, webhooks, the status API, events |
| [Security monitoring](docs/security.md) | suspicious activity, auto-block, security probes |
| [SLA reports](docs/reports.md) | monthly uptime reports |
| [Access, look and translations](docs/customization.md) | who may open the page, branding, languages, Claude Code skill |
| [Commands and tables](docs/reference.md) | every command, route and database table |
| [Troubleshooting](docs/troubleshooting.md) | common problems and fixes |
| [Differences from the PHP package](docs/differences.md) | for those who know the PHP package |
| [Upgrading and contributing](docs/contributing.md) | upgrades, releases, tests, the demo |

## Common commands

```sh
cargo run -- status:doctor                         # check the setup
cargo run -- status:check                          # run the checks now
cargo run -- status:routes --fallback              # routes that match no component
cargo run -- status:maintenance --all --minutes 15 # start a maintenance window
cargo run -- status:deploy 1.8.2                   # record a deploy
cargo run -- status:report --previous              # last month's uptime
cargo run -- status:skill                          # install the Claude Code skill
```

On a server, run the same commands with your built program: `./my-app status:doctor`.

## Claude Code

`cargo run -- status:skill` writes a [Claude Code](https://claude.com/claude-code) skill to
`.claude/skills/system-status`. It teaches the assistant how the page works in your application: where
components live, how to add a probe, a signal or a maintenance window, and the rules. See
[Claude Code skill](docs/customization.md#claude-code-skill).

## Upgrading

```sh
cargo update -p laravel-rust-system-status
cargo run -- migrate
```

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Issues and pull requests are welcome. Run `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and
`cargo test`, and use [Conventional Commits](https://www.conventionalcommits.org/). See
[Contributing](docs/contributing.md).

## License

MIT. See [LICENSE](LICENSE). The icons are a subset of Font Awesome Free (icons CC BY 4.0, font SIL OFL
1.1). Made by [TechnoBase](https://github.com/TechnoBase-krd).
