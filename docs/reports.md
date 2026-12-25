# SLA and uptime reports

[← Back to README](../README.md) · [All docs](README.md)

---

Give components a monthly uptime target:

```rust
status.sla_target = Some(99.5);                                         // in with_config: every component
group.component("payments", "Payment gateway").sla(99.9);               // this one
```

Uptime is the share of checked minutes without a major outage. Degraded minutes count as up; maintenance
minutes are left out. The 90-day view marks components below their target.

## The report page

The *Monthly report* button opens `/system-status/reports/2026-12.html`: uptime, target, outage and
maintenance minutes and incidents per component, day by day, printable, with links to the other months.
The same report is there as `.csv` and `.pdf`. It follows the page's access rule.

![Monthly uptime report](screenshots/report.png)

## The command

```sh
cargo run -- status:report                                   # this month, as a table
cargo run -- status:report --previous                        # last month
cargo run -- status:report --month 2026-09 --format csv --output uptime-2026-09.csv
cargo run -- status:report --previous --format pdf --mail ceo@example.com
cargo run -- status:report --previous --send                 # to reports.mail_to
```

## The monthly mail

With `SYSTEM_STATUS_REPORT_MAIL_TO=ceo@example.com`, last month's report is mailed on the 1st of each
month at 08:00 UTC, attached in `reports.format` (`csv`, `html` or `pdf`).

The PDF is always in English, because its built-in font has no Arabic letters. The page and the HTML file
are translated.

The report reads the `status_monthly` table, which is never pruned.
