# Troubleshooting

[← Back to README](../README.md) · [All docs](README.md)

---

Start with `cargo run -- status:doctor`. It checks the tables, the scheduler, components without a source,
unknown `fallback` and `depends_on` keys, the access rule, missing translations of labels, alert channels
without credentials, tokens and dangerous settings. It ends with an error when something is broken.

| What you see | Why | Fix |
| --- | --- | --- |
| "Waiting for the first status check" | `status:check` never ran | run it once; start the scheduler |
| Scheduler red | no run for more than `heartbeat_stale_minutes` | check the scheduler or cron |
| `schedule:work` ends with "No such file or directory" | the program was rebuilt while it ran | start it again, or let a watcher do it |
| "Status checks have been failing since …" | `status:check` runs but fails | run it by hand to see the error; often a missing migration |
| Probes, incidents or alerts doubled | several servers run the scheduler without a shared cache | use a shared cache store |
| Queue red, "heartbeat not processed" | no worker on a queue in `queues` | start the worker or remove the queue |
| An HTTP probe says that Cloudflare answered | the firewall blocks the probe | allow the user agent or set `STATUS_PROBE_BASE_URL` |
| "No data" | no probe ran and no traffic came yet | wait a run, or add a source to the component |
| "Not configured" | every probe of the component was skipped | configure the integration, or accept it |
| Degraded although every check passes | an open incident posted by hand holds it | resolve the incident |
| A posted or resolved incident doesn't change the status at once | two runs must agree | wait two minutes |
| "Maintenance" | it is in a maintenance window | `status:maintenance --list`, then `--end <id>` |
| A label is in English on a translated page | your application has no translation for it | add it to `lang/<locale>.json` |
| Every visitor gets 403, or nobody can open the page | there is no `access` rule, or `can_view` is false | see [Access](customization.md#access) |
| No *Report incident* or *Schedule maintenance* button | `can_manage` is false | change the access function |
| No alerts | a local environment, `SYSTEM_STATUS_ALERTS_ENABLED=false`, or a channel without credentials | `status:test-alert` shows the result per channel |
| "… is flapping" and then silence | flap protection | wait until it is stable, fix the cause, or change `alerts.flap` |
| The report shows "—" for earlier months | nothing was recorded then | nothing to do |
| Routes counted for `api_other` / `bo_other` | no pattern matches them | `status:routes --fallback`, then add `.routes([..])` |
| Every finding of the security monitor has the same address | the proxy is not trusted | `middleware.trust_proxies(..)` |
| `/system-status/api/summary` answers 404 | no token is set, by design | set `SYSTEM_STATUS_API_TOKEN` |
