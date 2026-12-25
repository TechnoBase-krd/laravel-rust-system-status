//! Every setting of the package, with the same names and defaults as the PHP package.

use std::ops::Deref;
use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::time::tz::TimeZone;

/// The settings. Change them in `with_config`:
///
/// ```ignore
/// .with_config(|config, _| {
///     config.section_mut::<StatusConfig>().brand = "My application".into();
/// })
/// ```
#[derive(Debug, Clone)]
pub struct StatusConfig {
    /// `false` turns the whole package off. The page and its endpoints answer 404.
    pub enabled: bool,
    /// The URL of the page, without a slash.
    pub path: String,
    /// Times are stored in UTC and shown in this timezone.
    pub timezone: TimeZone,
    /// The name in the top bar and in the title.
    pub brand: String,
    /// Where the back button goes when there is no previous page.
    pub back_url: String,
    /// Where a guest is sent. Without it a guest gets 401.
    pub login_url: Option<String>,
    /// Languages that are shown right to left.
    pub rtl_locales: Vec<String>,
    /// Stylesheets added after the package's own, for branding, such as `/css/status.css`.
    pub extra_css: Vec<String>,
    pub incidents_per_page: i64,
    /// Seconds between two refreshes of the page, for the last hour and for the other ranges.
    pub refresh_seconds: Refresh,
    pub record_traffic: bool,
    pub schedule: bool,
    /// With several servers, run the scheduled commands on one of them only.
    pub schedule_on_one_server: bool,
    /// The cache store that keeps the outcome of the last runs. `None` is the default store.
    pub heartbeat_store: Option<String>,
    pub thresholds: Thresholds,
    /// Where the HTTP probes send their requests. `None` is `APP_URL`.
    pub probe_base_url: Option<String>,
    pub probe_verify_ssl: bool,
    pub probe_user_agent: String,
    /// Run the probes that are due together, not one after another.
    pub concurrent_probes: bool,
    pub alerts: Alerts,
    /// The monthly uptime target of components without their own.
    pub sla_target: Option<f64>,
    pub reports: Reports,
    pub api: Api,
    pub deploys: Deploys,
    pub security: Security,
    pub retention_days: Retention,
    /// The queues that get a heartbeat job every minute.
    pub queues: Vec<MonitoredQueue>,
    /// Routes that are never counted.
    pub ignore_uris: Vec<String>,
    /// The component of a route that no rule matches.
    pub fallback: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct Refresh {
    pub hour: u32,
    pub other: u32,
}

#[derive(Debug, Clone)]
pub struct Thresholds {
    pub window_minutes: i64,
    pub min_requests: i64,
    pub min_signals: i64,
    pub degraded_error_rate: f64,
    pub outage_error_rate: f64,
    pub slow_request_ms: i64,
    pub slow_probe_ms: i64,
    pub latency_degraded_p95_ms: Option<i64>,
    pub latency_outage_p95_ms: Option<i64>,
    /// A component changes status only after this many runs in a row agree.
    pub confirm_runs: i64,
    pub heartbeat_stale_minutes: i64,
    pub probe_timeout_seconds: u32,
}

#[derive(Debug, Clone)]
pub struct Alerts {
    pub enabled: bool,
    /// Any of `telegram`, `mail`, `slack` and `discord`.
    pub channels: Vec<String>,
    pub telegram_bot_token: Option<String>,
    pub telegram_chat_id: Option<String>,
    pub telegram_url: String,
    pub mail_to: Vec<String>,
    pub slack_webhook: Option<String>,
    pub discord_webhook: Option<String>,
    pub prefix: String,
    pub webhooks: Vec<Webhook>,
    /// `None` never holds back the alerts of a component that flaps.
    pub flap: Option<Flap>,
    /// Repeat "still down" every this many minutes.
    pub reminder_minutes: Option<i64>,
}

/// A URL that gets every event as JSON, signed when there is a secret.
#[derive(Debug, Clone)]
pub struct Webhook {
    pub url: String,
    pub secret: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct Flap {
    pub changes: usize,
    pub minutes: i64,
}

#[derive(Debug, Clone)]
pub struct Reports {
    /// Who gets last month's report on the 1st of the month.
    pub mail_to: Vec<String>,
    /// `csv`, `html` or `pdf`.
    pub format: String,
    /// The colour of the PDF's header.
    pub accent: String,
}

#[derive(Debug, Clone)]
pub struct Api {
    /// The endpoints are off without it.
    pub token: Option<String>,
    pub per_minute: u32,
}

#[derive(Debug, Clone)]
pub struct Deploys {
    /// The endpoint is off without it.
    pub token: Option<String>,
    /// An incident that starts within this many minutes after a deploy names it.
    pub incident_window_minutes: i64,
    pub announce: bool,
    pub compare: Compare,
}

#[derive(Debug, Clone)]
pub struct Compare {
    pub enabled: bool,
    pub after_minutes: i64,
    pub error_rate_increase: f64,
    pub p95_increase_percent: f64,
}

#[derive(Debug, Clone)]
pub struct Security {
    pub enabled: bool,
    /// The cache store of the counters. `None` is the default store.
    pub store: Option<String>,
    pub cooldown_minutes: i64,
    /// `None` is the same as `alerts.channels`.
    pub alert_channels: Option<Vec<String>>,
    /// Addresses and ranges that are never counted or blocked.
    pub ignore_ips: Vec<String>,
    pub block: Block,
    pub honeypot: Honeypot,
    pub requests: Vec<RequestRule>,
    pub records: Records,
    pub logins: Logins,
    pub signals: Vec<SignalRule>,
    pub actions: Vec<ActionRule>,
    pub watch_changes: WatchChanges,
    pub files: Files,
    /// Any reported action between these times alerts, such as `("23:00", "06:00")`.
    pub quiet_hours: Option<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct Block {
    pub enabled: bool,
    pub minutes: i64,
    pub types: Vec<String>,
    /// Also block after any critical finding.
    pub critical: bool,
    pub cloudflare_token: Option<String>,
    pub cloudflare_zone_id: Option<String>,
    pub cloudflare_url: String,
}

#[derive(Debug, Clone)]
pub struct Honeypot {
    pub enabled: bool,
    pub paths: Vec<String>,
    pub field: Option<String>,
    pub canaries: Vec<String>,
}

/// A pattern of requests from one address. Every condition that is set must match.
#[derive(Debug, Clone, Default)]
pub struct RequestRule {
    pub name: String,
    pub enabled: bool,
    pub statuses: Vec<u16>,
    pub paths: Vec<String>,
    pub contains: Vec<String>,
    pub user_agents: Vec<String>,
    pub max: i64,
    /// The same rule summed over all addresses.
    pub max_total: i64,
    pub minutes: i64,
    pub critical: Option<Critical>,
}

/// A response that says the attack may have worked.
#[derive(Debug, Clone)]
pub struct Critical {
    pub statuses: Vec<u16>,
    pub not_html: bool,
}

#[derive(Debug, Clone)]
pub struct Records {
    pub enabled: bool,
    pub max: i64,
    pub minutes: i64,
    pub only_authenticated: bool,
    /// URI patterns.
    pub ignore_routes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Logins {
    pub enabled: bool,
    pub failed: Limit,
    pub failed_per_account: Limit,
    pub new_country: bool,
    pub country_header: Option<String>,
    pub new_ip: bool,
    pub impossible_travel_minutes: Option<i64>,
    pub session_country_change: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Limit {
    pub max: i64,
    pub max_total: i64,
    pub minutes: i64,
}

#[derive(Debug, Clone)]
pub struct SignalRule {
    pub component: String,
    pub enabled: bool,
    pub max: i64,
    pub max_per_ip: i64,
    pub minutes: i64,
}

#[derive(Debug, Clone)]
pub struct ActionRule {
    pub action: String,
    pub enabled: bool,
    /// Every occurrence is a finding.
    pub alert: bool,
    pub max: i64,
    pub minutes: i64,
}

#[derive(Debug, Clone)]
pub struct WatchChanges {
    pub tokens: bool,
    pub roles: bool,
}

#[derive(Debug, Clone)]
pub struct Files {
    pub paths: Vec<String>,
    /// Also hash the running program itself.
    pub executable: bool,
    /// `None` hashes every file.
    pub extensions: Option<Vec<String>>,
    pub baseline: String,
    pub baseline_on_deploy: bool,
}

#[derive(Debug, Clone)]
pub struct Retention {
    pub checks: i64,
    pub route_buckets: i64,
    pub daily: i64,
    pub incidents: i64,
    pub security: i64,
}

#[derive(Debug, Clone)]
pub struct MonitoredQueue {
    /// `None` is the default connection.
    pub connection: Option<String>,
    pub queue: String,
}

fn strings<const N: usize>(values: [&str; N]) -> Vec<String> {
    values.map(str::to_owned).to_vec()
}

fn addresses(env: &Env, name: &str) -> Vec<String> {
    env.get::<String>(name)
        .unwrap_or_default()
        .split(',')
        .map(|address| address.trim().to_owned())
        .filter(|address| !address.is_empty())
        .collect()
}

impl StatusConfig {
    pub fn from_env(env: &Env, app_name: &str) -> Self {
        let on = |name: &str, default: bool| env.get::<bool>(name).unwrap_or(default);
        let text = |name: &str| env.get::<String>(name).filter(|value| !value.trim().is_empty());

        Self {
            enabled: on("SYSTEM_STATUS_ENABLED", true),
            path: "system-status".into(),
            timezone: text("APP_TIMEZONE")
                .and_then(|name| TimeZone::get(&name).ok())
                .unwrap_or(TimeZone::UTC),
            brand: app_name.to_owned(),
            back_url: "/".into(),
            login_url: Some("/login".into()),
            rtl_locales: strings(["ar", "ku", "ckb", "fa", "he", "ur"]),
            extra_css: Vec::new(),
            incidents_per_page: 10,
            refresh_seconds: Refresh { hour: 20, other: 60 },
            record_traffic: true,
            schedule: true,
            schedule_on_one_server: true,
            heartbeat_store: None,
            thresholds: Thresholds {
                window_minutes: 15,
                min_requests: 20,
                min_signals: 3,
                degraded_error_rate: 5.0,
                outage_error_rate: 25.0,
                slow_request_ms: 2_000,
                slow_probe_ms: 3_000,
                latency_degraded_p95_ms: None,
                latency_outage_p95_ms: None,
                confirm_runs: 2,
                heartbeat_stale_minutes: 3,
                probe_timeout_seconds: 10,
            },
            probe_base_url: text("STATUS_PROBE_BASE_URL"),
            probe_verify_ssl: on("STATUS_PROBE_VERIFY_SSL", true),
            probe_user_agent: "SystemStatusProbe/1.0".into(),
            concurrent_probes: true,
            alerts: Alerts {
                enabled: on("SYSTEM_STATUS_ALERTS_ENABLED", true),
                channels: strings(["telegram"]),
                telegram_bot_token: text("TELEGRAM_BOT_TOKEN"),
                telegram_chat_id: text("SYSTEM_STATUS_TELEGRAM_CHAT_ID"),
                telegram_url: text("TELEGRAM_URL").unwrap_or_else(|| "https://api.telegram.org".into()),
                mail_to: addresses(env, "SYSTEM_STATUS_ALERT_MAIL_TO"),
                slack_webhook: text("SYSTEM_STATUS_SLACK_WEBHOOK"),
                discord_webhook: text("SYSTEM_STATUS_DISCORD_WEBHOOK"),
                prefix: format!("[{app_name} status]"),
                webhooks: Vec::new(),
                flap: Some(Flap {
                    changes: 4,
                    minutes: 30,
                }),
                reminder_minutes: env.get("SYSTEM_STATUS_REMINDER_MINUTES"),
            },
            sla_target: None,
            reports: Reports {
                mail_to: addresses(env, "SYSTEM_STATUS_REPORT_MAIL_TO"),
                format: "csv".into(),
                accent: "#6F2E8F".into(),
            },
            api: Api {
                token: text("SYSTEM_STATUS_API_TOKEN"),
                per_minute: 60,
            },
            deploys: Deploys {
                token: text("SYSTEM_STATUS_DEPLOY_TOKEN"),
                incident_window_minutes: 30,
                announce: false,
                compare: Compare {
                    enabled: false,
                    after_minutes: 15,
                    error_rate_increase: 2.0,
                    p95_increase_percent: 50.0,
                },
            },
            security: Security {
                enabled: on("SYSTEM_STATUS_SECURITY_ENABLED", false),
                store: None,
                cooldown_minutes: 30,
                alert_channels: None,
                ignore_ips: Vec::new(),
                block: Block {
                    enabled: on("SYSTEM_STATUS_SECURITY_BLOCK", false),
                    minutes: 60,
                    types: strings([
                        "scanner",
                        "injection",
                        "scanner_tools",
                        "honeypot",
                        "honeypot_field",
                        "canary",
                    ]),
                    critical: true,
                    cloudflare_token: text("SYSTEM_STATUS_CLOUDFLARE_TOKEN"),
                    cloudflare_zone_id: text("SYSTEM_STATUS_CLOUDFLARE_ZONE_ID"),
                    cloudflare_url: "https://api.cloudflare.com/client/v4".into(),
                },
                honeypot: Honeypot {
                    enabled: on("SYSTEM_STATUS_SECURITY_HONEYPOT", true),
                    paths: Vec::new(),
                    field: Some("website_url".into()),
                    canaries: Vec::new(),
                },
                requests: crate::security::rules::defaults(&on),
                records: Records {
                    enabled: on("SYSTEM_STATUS_SECURITY_RECORDS", true),
                    max: 200,
                    minutes: 10,
                    only_authenticated: true,
                    ignore_routes: Vec::new(),
                },
                logins: Logins {
                    enabled: on("SYSTEM_STATUS_SECURITY_LOGINS", true),
                    failed: Limit {
                        max: 10,
                        max_total: 200,
                        minutes: 10,
                    },
                    failed_per_account: Limit {
                        max: 5,
                        max_total: 0,
                        minutes: 10,
                    },
                    new_country: true,
                    country_header: Some("CF-IPCountry".into()),
                    new_ip: false,
                    impossible_travel_minutes: Some(120),
                    session_country_change: true,
                },
                signals: Vec::new(),
                actions: vec![
                    ActionRule::always("roles.changed"),
                    ActionRule::limited("export", 10, 60),
                    ActionRule::limited("bulk_delete", 3, 60),
                ],
                watch_changes: WatchChanges {
                    tokens: false,
                    roles: true,
                },
                files: Files {
                    paths: strings(["public", "resources/views", "lang", "database"]),
                    executable: true,
                    extensions: None,
                    baseline: "storage/app/system-status/files.json".into(),
                    baseline_on_deploy: true,
                },
                quiet_hours: None,
            },
            retention_days: Retention {
                checks: 7,
                route_buckets: 7,
                daily: 90,
                incidents: 90,
                security: 90,
            },
            queues: vec![MonitoredQueue {
                connection: None,
                queue: "default".into(),
            }],
            ignore_uris: strings(["up", "vendor/*", "build/*", "system-status*"]),
            fallback: vec![("api/*".into(), "api_other".into()), ("*".into(), "bo_other".into())],
        }
    }

    pub fn security_enabled(&self) -> bool {
        self.enabled && self.security.enabled
    }

    pub fn block_enabled(&self) -> bool {
        self.security_enabled() && self.security.block.enabled
    }
}

impl ActionRule {
    /// Every occurrence is a finding.
    pub fn always(action: &str) -> Self {
        Self {
            action: action.into(),
            enabled: true,
            alert: true,
            max: 0,
            minutes: 0,
        }
    }

    /// More than `max` by one user within `minutes` is a finding.
    pub fn limited(action: &str, max: i64, minutes: i64) -> Self {
        Self {
            action: action.into(),
            enabled: true,
            alert: false,
            max,
            minutes,
        }
    }
}

/// The settings of the running application.
pub(crate) struct Settings(Arc<Config>);

impl Deref for Settings {
    type Target = StatusConfig;

    fn deref(&self) -> &StatusConfig {
        self.0.section::<StatusConfig>()
    }
}

#[track_caller]
pub(crate) fn settings() -> Settings {
    Settings(laravel::config())
}
