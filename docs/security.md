# Suspicious activity and security

[← Back to README](../README.md) · [All docs](README.md)

---

## Suspicious activity

Off by default. `SYSTEM_STATUS_SECURITY_ENABLED=true` watches for signs that someone attacks or misuses
the application. Each finding is stored, listed in a live *Suspicious activity (24 h)* panel on the page
and in `status:security`, sent to the alert channels, posted to webhooks as
`security.suspicious_activity`, and fires `SuspiciousActivityDetected`. The same finding (rule and
address or account) alerts once per `cooldown_minutes` (30); while it goes on, its hit count grows.

| What | Rule | Default |
| --- | --- | --- |
| Denied requests (401, 403, 419) from one address | `auth_errors` | more than 30 in 5 min |
| Rate-limited requests (429) from one address | `rate_limited` | more than 50 in 5 min |
| Scanner paths: secrets (`.env`, `.git/*`, `id_rsa`), logs, backups (`*.sql`, `*.bak`), WordPress, phpMyAdmin, web shells and known exploit paths | `scanner` | more than 3 in 10 min |
| Attack payloads in the URL: SQL injection, XSS, path traversal, file inclusion, command and template injection, Log4Shell, SSRF | `injection` | more than 2 in 10 min |
| Known attack tools by user agent (sqlmap, Nikto, Nuclei, …) | `scanner_tools` | more than 1 in 10 min |
| Not-found requests (404) from one address | `not_found` | more than 100 in 5 min |
| Failed sign-ins from one address / for one account | `logins.failed` / `logins.failed_per_account` | more than 10 / 5 in 10 min |
| A user signs in from a country they never used | `logins.new_country` | on (needs a country header) |
| A user signs in from an address they never used | `logins.new_ip` | off |
| One user opens many records of the same route | `records` | more than 200 in 10 min |
| Signals (SMS, codes) above a budget | `signals` | none set |
| Risky actions reported from code | `actions` | `roles.changed` always, `export` more than 10 / h, `bulk_delete` more than 3 / h |
| Any reported action in quiet hours | `quiet_hours` | off |

Several request rules also have a `max_total`: the same rule summed over all addresses, for botnets that
stay under the limit of one address.

### What the application reports

Requests are watched by the crate's own middleware, after the response, including addresses without a
route. The rest comes from your code, because every application signs people in its own way:

```rust
use system_status::StatusSecurity;

#[listener]
async fn watch_login(event: Event<LoggedIn<Admin>>) {
    StatusSecurity::login(&status_user(&event.user)).await;       // only with `watched: true`
}

#[listener]
async fn watch_failed_login(event: Event<LoginFailed<Admin>>) {
    StatusSecurity::failed_login(&event.login).await;             // masked: sa***@example.com
}
```

| Call | When |
| --- | --- |
| `StatusSecurity::login(&user)` | somebody signed in |
| `StatusSecurity::failed_login(account)` | a wrong password |
| `StatusSecurity::roles_attached(actor, target, items)` / `roles_detached(..)` | roles or permissions were given or taken (`watch_changes.roles`, on) |
| `StatusSecurity::token_created(actor, token_name, owner)` | a new API token (`watch_changes.tokens`, off) |
| `StatusSecurity::action("export", actor, details)` | any other risky action |

Nothing here ever fails its caller, and everything does nothing while the monitor is off. `actor` is an
`Option<&StatusUser>`; `None` is the system. Details must be short plain values without secrets or
personal data.

### Your own rules

```rust
let security = &mut status.security;
security.ignore_ips = vec!["203.0.113.0/24".into()];          // office, monitoring, own servers
security.requests.push(RequestRule {
    name: "admin_probing".into(),
    enabled: true,
    statuses: vec![403],
    paths: vec!["admin/*".into()],
    max: 10,
    minutes: 5,
    ..RequestRule::default()
});
security.signals.push(SignalRule {
    component: "sms_otp".into(),
    enabled: true,
    max: 500,
    max_per_ip: 10,
    minutes: 60,
});
security.actions.push(ActionRule::limited("refund", 5, 60));
security.quiet_hours = Some(("23:00".into(), "06:00".into()));
```

Every condition that a request rule sets must match: `statuses`, `paths`, `contains` (text in the decoded
URL) and `user_agents`. Upper and lower case are the same.

### Turning one check off

Each built-in check has its own switch, on by default:

| Check | `.env` |
| --- | --- |
| Denied requests | `SYSTEM_STATUS_SECURITY_AUTH_ERRORS=false` |
| Rate-limited requests | `SYSTEM_STATUS_SECURITY_RATE_LIMITED=false` |
| Scanner paths | `SYSTEM_STATUS_SECURITY_SCANNER=false` |
| Attack payloads | `SYSTEM_STATUS_SECURITY_INJECTION=false` |
| Attack tools | `SYSTEM_STATUS_SECURITY_SCANNER_TOOLS=false` |
| Many 404s | `SYSTEM_STATUS_SECURITY_NOT_FOUND=false` |
| Honeypots and canaries | `SYSTEM_STATUS_SECURITY_HONEYPOT=false` |
| Reading many records | `SYSTEM_STATUS_SECURITY_RECORDS=false` |
| All sign-in checks | `SYSTEM_STATUS_SECURITY_LOGINS=false` |

Your own rules have an `enabled` field too.

### Behind a proxy

Addresses come from `request.ip()`. Behind a load balancer or Cloudflare, trust the proxy
(`middleware.trust_proxies(..)`), or every request seems to come from it. The counters use the default
cache store (`security.store`); several servers need a shared one.

## Critical findings

Some findings mean that the attack may have **worked**, or that nobody but an attacker could have done
it. They are marked *Critical* and reported on the first hit:

| Finding | When |
| --- | --- |
| Scanned file served | a `scanner` path answered 200 or 206 with something other than an HTML page. Files that the web server serves without the application are not seen here; `ExposedFilesProbe` checks those |
| Attack payload broke the application | an `injection` payload made it answer 500: the input may reach a query or a command unchecked |
| Honeypot path, honeypot field, canary secret | see below |
| Impossible travel | a user signs in from another country within 120 minutes of a sign-in elsewhere |
| Session used from another country | a signed-in session changes its country: a stolen cookie |

A rule of your own can have `critical: Some(Critical { statuses: vec![200], not_html: true })`.

## Auto-block

Off by default. `SYSTEM_STATUS_SECURITY_BLOCK=true` answers 403 to an address for `block.minutes` (60)
after a finding of one of `block.types` (scanner, injection, attack tools, honeypots, canaries) or any
critical finding. A blocked request costs one cache read.

With `SYSTEM_STATUS_CLOUDFLARE_TOKEN` (permission *Zone > Firewall Services > Edit*) and
`SYSTEM_STATUS_CLOUDFLARE_ZONE_ID`, the address is also blocked at Cloudflare, and the rule is removed
when the block ends (`status:security --expire`, scheduled every 5 minutes).

Unblock with the **Unblock** button in a finding's details, or:

```sh
cargo run -- status:security --blocked
cargo run -- status:security --unblock 203.0.113.9
```

These are never blocked, so a wrong setting can't lock everyone out: `ignore_ips`, loopback and private
addresses, and an address that Cloudflare's `CF-Connecting-IP` header shows is not the visitor.

## Honeypots

Traps that nobody but an attacker touches. One hit is a critical finding.

```rust
status.security.honeypot.paths = vec!["/old-admin*".into()];        // linked nowhere
status.security.honeypot.field = Some("website_url".into());        // the default
status.security.honeypot.canaries = vec!["sk_live_51Hx…fake".into()];
```

- **Field**: `StatusSecurity::honeypot()?` renders a hidden field for a form in a template. People never
  see it; a bot that fills every field fills it too. In a React or Vue form, add a hidden input with the
  same name yourself.
- **Canary**: a fake secret that you leave where only someone digging through your pages would find it.
  Any request that carries it in its URL, headers or body is someone using what they found.

## Security probes

```rust
.group("security", "Security", |group| {
    group.component("exposed_files", "Exposed files").probe_every(15, ExposedFilesProbe::new());
    group.component("web_shells", "Web shells").probe_every(30, WebShellProbe::new());
    group.component("files", "Changed files").probe_every(15, SecurityFilesProbe::new());
    group.component("crates", "Crates").probe_every(720, CargoAuditProbe::new());
    group.component("settings", "Settings").probe_every(15, SecurityConfigProbe::new().with_env_file());
})
```

| Probe | Checks |
| --- | --- |
| `ExposedFilesProbe` | asks the site for `.env` and its backups, `.git`, logs and database dumps the way an attacker would: *major outage* when one answers with that kind of content. It never prints what it got |
| `WebShellProbe` | scripts and programs in `public` and `storage/app/public`, also when they hide behind another name: *major outage* |
| `SecurityFilesProbe` | files (`security.files`) and the program itself, compared with the last `status:deploy`: *major outage* when one is new or changed, *degraded* when one is gone. Save the baseline with every deploy or `status:security --baseline` |
| `CargoAuditProbe` | `cargo audit` for `Cargo.lock`: *major outage* for a serious advisory, else *degraded*. Skipped without cargo, [cargo-audit](https://crates.io/crates/cargo-audit) or `Cargo.lock`, so it is mostly for a machine that builds the program |
| `SecurityConfigProbe` | debug mode in production, an empty `APP_KEY` or a public `.env`: *major outage*; pending migrations: *degraded* |

Run `status:deploy` after the files of a deploy are in place, on each server.

In production, `status:doctor` also checks for exposed files, debug mode, an `APP_URL` without https and a
missing HSTS header. `--no-http` skips the checks that send requests.
