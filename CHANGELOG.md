# Changelog

## Unreleased (0.1.0)

The first version: the features of
[technobase/laravel-system-status](https://github.com/TechnoBase-krd/laravel-system-status) for Laravel for
Rust.

- The page `/system-status` with 1 hour, 24 hours, 7 days and 90 days, details per component, deploys and
  incidents, in English, Arabic and Central Kurdish.
- 19 built-in probes, quick checks, and the `Probe` trait for your own.
- Real traffic per route with error rates and p95, and `StatusSignal` for calls that can't be probed.
- Two-run confirmation, dependencies, maintenance windows, flap protection and reminders.
- Automatic incidents, and incidents by hand with a timeline and a postmortem. Any incident can be
  resolved by hand.
- Deploy markers from the command line or CI, with an optional comparison before and after.
- Alerts on Telegram, mail, Slack and Discord, signed webhooks, and events.
- A read-only status API with a token, for external monitors.
- Suspicious activity (off by default): attack patterns, sign-ins, signal budgets, risky actions,
  honeypots, auto-block with Cloudflare, and a switch for each check.
- Monthly uptime reports as a page, CSV and PDF, and by mail.
- `status:doctor`, `status:routes`, `status:test-alert`, `status:security` and more.
- `status:skill` installs a Claude Code skill in the application.
- A demo with sample data: `cargo run --example demo`.

What is not the same as in PHP is listed in [docs/differences.md](docs/differences.md).
