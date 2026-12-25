# Incidents, maintenance windows and deploys

[← Back to README](../README.md) · [All docs](README.md)

---

## Incidents

`status:check` opens, upgrades and resolves incidents by itself. You can also **post an incident by
hand** from the page (*Report incident*): choose the component, the severity (*degraded* or *major
outage*), a title, an optional message and the starting state.

- **An incident posted by hand holds its component** at its severity until someone resolves it, even
  when every check passes. It does not open a second, automatic incident for the same problem.
- **Timeline**: add updates with a state (*Investigating*, *Identified*, *Monitoring*, *Resolved*) and a
  message. Each update is shown with its author and time.
- **Any incident can be resolved by hand**, also an automatic one. Automatic incidents resolve by
  themselves when the checks recover. Closing one while its component still fails stops the "still
  down" reminders; the component keeps showing its real status, and a new incident opens only at its
  next change to a problem. To silence a component for a known period, schedule maintenance.
- **Postmortem**: on a resolved incident, write a *cause & fix* note.
- Posting an incident and every update sends an alert, fires `IncidentUpdated` and sends the
  `incident.posted`, `incident.updated` or `incident.postmortem` webhook.
- The component's status follows at the next checks: two runs must agree, as always.

Only users with `can_manage` may post (see [Access](customization.md#access)).

From code:

```rust
use system_status::services::incidents::{self, NewIncident};
use system_status::{ComponentStatus, IncidentState};

let incident = incidents::post(NewIncident {
    component: "payments".into(),
    severity: ComponentStatus::Degraded,
    title: "Some payments are late".into(),
    message: None,
    state: IncidentState::Investigating,
    author: Some("On-call".into()),
})
.await?;
incidents::update(incident, IncidentState::Resolved, "The gateway is back.", None).await?;
```

## Maintenance windows

Planned work should not page anyone. During a maintenance window the chosen components show a blue
**Maintenance** status, no incident is opened, no alert is sent, and the time does not count against
uptime.

Schedule one from the page (*Schedule maintenance*) or from the command line:

```sh
cargo run -- status:maintenance --all --minutes 10          # every component, now, 10 minutes
cargo run -- status:maintenance database queue --start "2026-10-25 02:00" --minutes 60 \
    --title "Database upgrade" --message "Expect short interruptions."
cargo run -- status:maintenance --list                      # active and upcoming windows
cargo run -- status:maintenance --end 12                    # end window 12 now
cargo run -- status:maintenance --end all                   # end every active window
```

`--start` is read in the page's timezone. Ending a window that has not started yet cancels it.

How it behaves:

- A window starts and ends on the next `status:check` run, so within a minute.
- When it ends, the component takes its observed status at once, without the two-run confirmation.
- Only traffic recorded after its end counts, so errors from the deploy itself never open an incident.
- Reminders and dependency folding skip components in maintenance.
- `MaintenanceStarted` and `MaintenanceEnded` fire, and the `maintenance.started` / `maintenance.ended`
  [webhooks](alerts.md#webhooks) are sent.

## Deploy markers

Record each deploy, and the page shows it as a line on the bars and the detail charts, with "Last
deploy" under the status and a *Recent deploys* list. An incident that starts within
`deploys.incident_window_minutes` (30) after a deploy says "6 min after deploy v1.8.2", on the page, in
the alert and in the monthly report.

At the end of the deploy script:

```sh
./my-app migrate --force
./my-app status:deploy 1.8.2 --note "New checkout"
```

Without a version it is read from git, so run it where the repository is, or pass the version. Other
options: `--commit`, `--by`, `--at "2026-10-25 14:05"`, and `--list` for the last deploys.

From CI, without SSH, set `SYSTEM_STATUS_DEPLOY_TOKEN` and POST to `/system-status/deploys`:

```sh
curl -X POST https://shop.example.com/system-status/deploys \
  -H "Authorization: Bearer $SYSTEM_STATUS_DEPLOY_TOKEN" \
  -d version=1.8.2 -d commit=$GITHUB_SHA -d deployed_by=$GITHUB_ACTOR
```

The endpoint answers 404 while no token is set, 401 for a wrong one, and takes 30 requests per minute.
Fields: `version` (required), `commit`, `note`, `deployed_by` and `deployed_at` (such as
`2026-10-25T14:05:00Z`).

### Comparing before and after

```rust
status.deploys.compare.enabled = true;               // off by default
status.deploys.compare.after_minutes = 15;
status.deploys.compare.error_rate_increase = 2.0;    // percentage points
status.deploys.compare.p95_increase_percent = 50.0;  // and at least 100 ms
```

`status:check` then compares each component's error rate and p95 in the minutes after a deploy with the
same time before it, and sends one alert when they got clearly worse ("⚠️ Worse in the 15 min after
deploy 1.8.2: Orders: errors 0.3% → 4.1%"). The marker turns red on those components. Listen to
`DeployRecorded` to react in code.
