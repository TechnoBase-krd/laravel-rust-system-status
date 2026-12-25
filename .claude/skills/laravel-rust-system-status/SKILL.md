---
name: laravel-rust-system-status
description: Working on the laravel-rust-system-status crate itself - its structure, what belongs in the crate and what in an application, parity with the PHP package technobase/laravel-system-status, settings, probes, the check engine, security monitor, migrations, SQL for three databases, translations, page views and styles, the skill that applications install, the demo, the tests and the docs. Use for any change in this repository.
---

# Maintaining laravel-rust-system-status

## What this crate is

A status page for applications built with Laravel for Rust, and the Rust edition of the PHP package
`technobase/laravel-system-status`. Package `laravel-rust-system-status`, imported as `system_status`,
MIT, in a public repository.

## Layout

| Path | Holds |
| --- | --- |
| `src/lib.rs` | what the crate exports. Everything else is private |
| `src/provider.rs` | the service provider: migrations, translations, views, assets, routes, middleware, the traffic tick, the schedule |
| `src/config.rs` | `StatusConfig`: every option, its `.env` variable and its default |
| `src/registry.rs` | `SystemStatus`, `Group`, `Component`: what the application declares; which component a route counts for |
| `src/access.rs` | `StatusUser` and the access function |
| `src/engine/` | one `status:check` run: `runner` (due probes), `evaluator` (what a run observes), `run` (confirmation, maintenance, dependencies, alerts), `recorder` (automatic incidents, reminders), `rollup` (daily and monthly history), `heartbeat` (outcome of the last runs) |
| `src/probes/` | the `Probe` trait, `ProbeResult` and the built-in probes |
| `src/metrics.rs`, `src/signal.rs` | traffic and signals, counted in memory and added to the database every 10 seconds |
| `src/services/` | incidents by hand, maintenance windows, deploys |
| `src/alerts.rs`, `src/events.rs` | channels, webhooks, flap protection; the events |
| `src/security/` | `requests` and `rules` (attack patterns), `logins`, `findings` (cooldown, storage, alert), `blocker` (auto-block, Cloudflare), `visitor` (who the current request is) |
| `src/reads/` | what the page shows: `summary`, `component`, `timeline`, `finding`, `report`, `pdf` |
| `src/http/` | `pages`, `manage` (writes), `api` (tokens), `middleware` |
| `src/commands/` | one file per `status:…` command |
| `src/texts/` | `english.rs`: every text by key, **sorted by key** (it is searched with a binary search) |
| `src/support/` | time, latency histogram, patterns, addresses, signatures, file hashes |
| `lang/{ar,ckb,ku}.json` | translations; the key is the English text |
| `resources/views/` | the page (MiniJinja), its dialogs and panels, the report |
| `public/` | styles, script and icons, embedded in the program |
| `resources/claude/SKILL.md` | the skill that applications install with `status:skill` |
| `examples/demo.rs` | the page with sample data |
| `tests/` | one file per topic, in one test binary (`tests/main.rs`) |
| `docs/`, `docs/screenshots/` | the guides behind the README |

## Rules

- **Generic only.** Nothing that belongs to one application: no project names, integrations or business
  logic. The repository is public.
- **Parity.** Options, `.env` names, commands, webhooks, API answers and tables keep the names of the PHP
  package. When it must differ, add a line to `docs/differences.md`.
- **Never guess a framework API** from PHP. The documentation of the installed version is in
  `~/.cargo/registry/src/*/laravel-rust-<version>/docs`.
- **Migrations.** Never change a released one; add a new one. They run on databases with data.
- **Databases.** PostgreSQL, SQLite and MySQL. A `SUM` of integers needs `CAST(.. AS BIGINT)`; avoid SQL
  that only one of them has.
- **Counting and watching never fail a request.** `metrics`, `signal`, `security` and event listeners log
  their errors and go on.
- **No secrets in messages.** Name the kind of an error (`support::error::name`), never its text: errors of
  HTTP clients contain the URL. Send requests with a token in the address through `redact_url()`.
- **Probes are read-only and free.** Their requests carry the header that keeps them out of the traffic and
  the security monitor.
- **Block here first, then at Cloudflare**, so an attacker is stopped even when Cloudflare is slow.
- **Alerts go through `alerts`**, never straight to a channel, so `enabled`, the local environment, flap
  protection and folding apply everywhere.
- **Every text is translated.** A new one goes into `src/texts/english.rs` in its sorted place and into
  `ar.json`, `ckb.json` and `ku.json`. Alerts, webhooks and the PDF stay English.
- **The page needs no Node and no CDN.** Plain JavaScript, logical CSS (`margin-inline-start`, never
  `margin-left`), colours from the `--sst-*` variables.
- **Few comments**, and only where the code can't say why.

## Checking a change

1. Every change comes with a test. Then `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.
   Plain `cargo check` fails: the framework needs a database driver, so add
   `--features database-sqlite`.
2. In tests, bind the HTTP fake to a variable (`let http = client::fake();`). Unbound, it ends at once and
   real requests go out.
3. Look at the page with the demo, in English and from right to left:

   ```sh
   cargo run --example demo -- migrate
   cargo run --example demo
   APP_LOCALE=ar cargo run --example demo -- serve --port 8001
   ```

   Check the four ranges, a component's details, the incident and maintenance panels, the report, and a
   width of 390 px.
4. After changing classes in `resources/views`, build `public/tailwind.css` with
   `node resources/css/build.mjs`.
5. In an application, use the working copy as a path dependency
   (`laravel-rust-system-status = { path = "../laravel-rust-system-status" }`), then run `migrate`,
   `status:doctor`, `status:routes --fallback` and `status:check`.

## Documentation

A change that people notice also changes, in the same commit:

- `CHANGELOG.md`, under *Unreleased*;
- the guide in `docs/` (options in `configuration.md`, commands, routes and tables in `reference.md`);
- `resources/claude/SKILL.md`, when an application would do something differently;
- the README, when it is a new feature;
- the screenshots, when the page looks different.

## Releasing

Every push to `main` releases itself once its tests pass, on GitHub and on crates.io. The commit messages
decide the version: `feat:` raises the minor one; `fix:` / `perf:` / `refactor:`, or a message without a type
that changes packaged files (`src`, `database`, `lang`, `public`, `resources`, `build.rs`, `Cargo.toml`), the
patch. `docs:` / `chore:` / `ci:` / `style:` / `test:` / `build:` alone release nothing. A breaking change is
`feat!:` or `fix!:` and gets a line on how to upgrade in the changelog. Keep the notes under a heading that
starts with `## Unreleased`; the workflow renames it. Never create or move `v*` tags by hand, and run
`git pull` after a release, because the workflow commits the new version. The details are in
`docs/contributing.md`.
