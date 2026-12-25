# Differences from the PHP package

[← Back to README](../README.md) · [All docs](README.md)

---

The page, the way a status is decided, the options and their defaults, the `.env` names, the commands,
the webhooks, the status API and the tables follow
[technobase/laravel-system-status](https://github.com/TechnoBase-krd/laravel-system-status). These things
are different:

| | PHP | Rust |
| --- | --- | --- |
| Components | an array in `config/system-status.php` | code: `app.system_status()` |
| Route patterns | route names and addresses | addresses only |
| Labels | translation keys such as `status_component_payments` | the English text is the key |
| Access | roles, or a Gate | one function that returns a `StatusUser` |
| Layout | inside your Blade layout, or standalone | always its own page |
| Traffic counters | Redis | memory, added to the database every 10 seconds |
| Redis | required | optional |
| Checks of Laravel Horizon and spatie/laravel-health | `SpatieCheckProbe` | `DatabaseProbe`, `CacheProbe`, `RedisProbe` |
| Quick checks | `CallbackProbe` | `.check("Name", \|\| async { .. })` |
| Probes with one request | `ConcurrentProbe` | every probe runs concurrently |
| Signals | the component needs `'signal' => true` | any component |
| Sign-ins, roles, tokens | heard from Laravel, Spatie and Sanctum | your listeners call `StatusSecurity` |
| Package advisories | `ComposerAuditProbe` | `CargoAuditProbe` |
| PDF report | needs dompdf | built in, English only |
| Schedule | the application's timezone | UTC |
| Pulse card | yes | no: there is no Pulse for Rust |
| Wrong `range` in the API | falls back to 90 days | answers 422 |
| Claude Code skill | `vendor:publish --tag=system-status-skill` | `status:skill` |
