# Commands, routes and tables

[← Back to README](../README.md) · [All docs](README.md)

---

## Commands and schedule

Run them with `cargo run -- <command>`, or with your built program on a server.

| Command | When | What |
| --- | --- | --- |
| `status:check` | every minute | runs the due probes, judges every component, applies maintenance and dependencies, confirms changes, writes incidents, history and alerts, sends reminders and queue heartbeats |
| `status:prune` | daily at 03:30 UTC | deletes history older than `retention_days` |
| `status:report --previous --send` | on the 1st at 08:00 UTC, only with `reports.mail_to` | mails last month's report |
| `status:security --expire` | every 5 minutes, only with auto-block | ends old blocks, also at Cloudflare |
| `status:doctor` | by hand | checks the setup and dangerous settings, one line per check (`--no-http`). Fails when something is broken |
| `status:routes` | by hand | which component every route counts for (`--fallback`, `--component <key>`) |
| `status:maintenance` | by hand, deploy scripts | windows (`[components]`, `--all`, `--minutes 30`, `--start`, `--title`, `--message`, `--end <id\|all>`, `--list`) |
| `status:deploy` | deploy scripts | records a deploy (`[version]`, `--commit`, `--note`, `--by`, `--at`, `--list`) |
| `status:report` | by hand | monthly uptime (`--month 2026-12`, `--previous`, `--format table\|csv\|html\|pdf`, `--output`, `--mail`, `--send`) |
| `status:test-alert` | by hand | sends a test alert (`--channel`, `--webhooks`, `--force`) |
| `status:security` | by hand | findings (`--hours 24`, `--type`, `--ip`, `--limit 50`), blocks (`--blocked`, `--unblock <address>`), file baseline (`--baseline`) |
| `status:skill` | by hand | installs the Claude Code skill (`--path`, `--force`) |

Set `schedule` to `false` to schedule them yourself.

## Routes

Below `/system-status`, or your own `path`:

| Route | Who |
| --- | --- |
| `GET /`, `/summary`, `/components/{key}`, `/incidents`, `/security/{id}`, `/reports/{month}.{html\|csv\|pdf}` | `can_view` |
| `POST /incidents`, `POST /incidents/{id}/updates`, `PATCH /incidents/{id}` | `can_manage` |
| `POST /maintenances`, `DELETE /maintenances/{id}`, `POST /security/unblock` | `can_manage` |
| `GET /api/summary`, `/api/components/{key}`, `/api/incidents` | the token `SYSTEM_STATUS_API_TOKEN` |
| `POST /deploys` | the token `SYSTEM_STATUS_DEPLOY_TOKEN` |

The styles, script and icons are served from `/vendor/system-status`.

## Database tables

| Table | Holds | Kept |
| --- | --- | --- |
| `status_components` | current status, candidate status, message, last check | always |
| `status_checks` | one row per run of a probe | 7 days |
| `status_route_buckets` | requests, errors, slow requests and a histogram of response times per component, route and 5 minutes; signals use the route `(signal)` | 7 days |
| `status_daily` | runs and degraded / outage / maintenance runs per component and day | 90 days |
| `status_monthly` | the same per component and month, for the reports | always |
| `status_incidents` | automatic and posted incidents | 90 days after they are resolved |
| `status_incident_updates` | the timeline of each incident | with their incident |
| `status_maintenances` | maintenance windows | 90 days after they end |
| `status_deploys` | deploys and the comparison before and after | 90 days |
| `status_security_events` | findings of the security monitor | 90 days |
| `status_security_logins` | the addresses and countries each watched user signed in from | 90 days after the last sign-in |
| `status_security_blocks` | blocked addresses | a day after the block ends |

Requests are counted in memory and added to the database every 10 seconds, and once more when the server
stops, so a request costs no query. A server that is killed loses at most those seconds.
