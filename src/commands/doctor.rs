use std::collections::BTreeSet;

use laravel::Application;
use laravel::console::{Console, command};
use laravel::db;
use laravel::http::client;
use laravel::time::{Timestamp, ToSpan};

use crate::alerts::CHANNELS;
use crate::config::settings;
use crate::engine::heartbeat;
use crate::probes::{ExposedFilesProbe, PROBE_HEADER, Probe as _, pending_migrations};
use crate::registry::registry;
use crate::support::{error, time};
use crate::{ComponentStatus, texts};

const TABLES: [&str; 12] = [
    "status_components",
    "status_checks",
    "status_daily",
    "status_monthly",
    "status_route_buckets",
    "status_incidents",
    "status_incident_updates",
    "status_maintenances",
    "status_deploys",
    "status_security_events",
    "status_security_logins",
    "status_security_blocks",
];

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Good,
    Warning,
    Problem,
}

#[derive(Default)]
struct Findings(Vec<(Mark, String, String)>);

impl Findings {
    fn good(&mut self, check: &str, result: impl Into<String>) {
        self.0.push((Mark::Good, check.into(), result.into()));
    }

    fn warn(&mut self, check: &str, result: impl Into<String>) {
        self.0.push((Mark::Warning, check.into(), result.into()));
    }

    fn problem(&mut self, check: &str, result: impl Into<String>) {
        self.0.push((Mark::Problem, check.into(), result.into()));
    }

    fn count(&self, mark: Mark) -> usize {
        self.0.iter().filter(|(known, ..)| *known == mark).count()
    }
}

/// Check the setup of System Status, and dangerous settings of the application.
#[command("status:doctor")]
async fn doctor(
    /// Skip the checks that send requests to `APP_URL`.
    #[arg(long)]
    no_http: bool,
    app: &Application,
    console: &mut Console,
) -> laravel::Result<u8> {
    let mut found = Findings::default();
    if !settings().enabled {
        found.warn(
            "Package",
            "Turned off (SYSTEM_STATUS_ENABLED=false): no counting, checks or alerts, and the page answers 404.",
        );
    }
    tables(&mut found).await;
    scheduler(&mut found).await;
    components(&mut found, app).await?;
    alerts(&mut found);
    tokens(&mut found);
    security(&mut found);
    application(&mut found, no_http).await;

    console.table(
        ["", "Check", "Result"],
        found.0.iter().map(|(mark, check, result)| {
            let mark = match mark {
                Mark::Good => "✓",
                Mark::Warning => "!",
                Mark::Problem => "✗",
            };

            [mark, check, result]
        }),
    );
    let (problems, warnings) = (found.count(Mark::Problem), found.count(Mark::Warning));
    console.line(format!("{problems} problem(s), {warnings} warning(s)."));

    Ok(u8::from(problems > 0))
}

async fn tables(found: &mut Findings) {
    let missing = async {
        let connection = db::default_connection()?;
        let mut missing = Vec::new();
        for table in TABLES {
            if !connection.schema().has_table(table).await? {
                missing.push(table);
            }
        }

        Ok::<_, laravel::Error>(missing)
    };
    match missing.await {
        Ok(missing) if missing.is_empty() => found.good("Database tables", "All the status tables exist."),
        Ok(missing) => found.problem(
            "Database tables",
            format!("Missing {}. Run the `migrate` command.", missing.join(", ")),
        ),
        Err(error) => found.problem(
            "Database tables",
            format!("The database can't be reached ({}).", error::name(&error)),
        ),
    }
}

async fn scheduler(found: &mut Findings) {
    let settings = settings();
    let last: laravel::Result<Option<Timestamp>> = db::table("status_components").max("checked_at").await;
    match last {
        Ok(Some(last)) => {
            let minutes = time::minutes_between(last, time::now());
            if minutes > settings.thresholds.heartbeat_stale_minutes {
                found.problem(
                    "Scheduler",
                    format!("status:check last ran {minutes} min ago. Is the scheduler running?"),
                );
            } else {
                found.good("Scheduler", format!("status:check ran {minutes} min ago."));
            }
        }
        Ok(None) => found.warn(
            "Scheduler",
            "status:check has never run. Start the scheduler (`schedule:work`, or cron for `schedule:run`).",
        ),
        Err(_) => {}
    }

    let beat = heartbeat::get().await;
    if let Some(since) = beat.failing_since {
        let since = time::minute(time::from_unix(since));
        let error = beat.error.unwrap_or_default();
        found.problem(
            "Last run",
            format!("status:check has been failing since {since} ({error}). Run it to see the error."),
        );
    }
    if !settings.schedule {
        found.warn(
            "Schedule",
            "It is off: schedule status:check every minute and status:prune every day yourself.",
        );
    }
}

async fn components(found: &mut Findings, app: &Application) -> laravel::Result<()> {
    let (registry, settings) = (registry().await?, settings());
    let mut routed: BTreeSet<String> = app
        .routes()
        .iter()
        .filter_map(|route| registry.component_of(&route.uri))
        .collect();
    routed.extend(settings.fallback.iter().map(|(_, component)| component.clone()));

    let silent: Vec<_> = registry
        .components()
        .filter(|component| component.key != "scheduler" && component.probes.is_empty())
        .filter(|component| !routed.contains(&component.key))
        .map(|component| component.key.as_str())
        .collect();
    if silent.is_empty() {
        let count = registry.components().count();
        found.good(
            "Component sources",
            format!("{count} components, each with a probe or a route."),
        );
    } else {
        let silent = silent.join(", ");
        found.warn(
            "Component sources",
            format!("No probe and no route: {silent}. They show nothing unless StatusSignal reports for them."),
        );
    }
    for (_, component) in &settings.fallback {
        if !registry.exists(component) {
            found.problem(
                "Fallback",
                format!("`{component}` is no component, so its traffic is never shown."),
            );
        }
    }
    for component in registry.components() {
        for dependency in component.dependencies() {
            if !registry.exists(dependency) {
                found.problem(
                    "Dependencies",
                    format!("{} depends on `{dependency}`, which is no component.", component.key),
                );
            }
        }
    }
    let probes: usize = registry.components().map(|component| component.probes.len()).sum();
    found.good("Probes", format!("{probes} probes."));
    if registry.access.is_none() {
        found.problem("Access", "No `access` rule: nobody can open the page.");
    }

    labels(
        found,
        &registry
            .components()
            .map(|component| registry.english_label(&component.key))
            .collect::<Vec<_>>(),
    );

    Ok(())
}

/// Which labels have no translation in the other languages of the application.
fn labels(found: &mut Findings, labels: &[String]) {
    for locale in ["ar", "ckb", "ku"] {
        let missing = texts::untranslated(labels, locale);
        // The package translates a few common labels itself, so they don't say that the application
        // has the language...
        let has_language = labels
            .iter()
            .any(|label| !missing.contains(&label.as_str()) && !texts::is_own(label, locale));
        if has_language && !missing.is_empty() {
            let missing = missing.join(", ");
            found.warn(&format!("Labels ({locale})"), format!("Shown in English: {missing}."));
        }
    }
}

fn alerts(found: &mut Findings) {
    let settings = settings();
    let alerts = &settings.alerts;
    if !alerts.enabled {
        found.warn("Alerts", "Turned off (SYSTEM_STATUS_ALERTS_ENABLED=false).");
        return;
    }
    let missing: Vec<_> = alerts
        .channels
        .iter()
        .filter_map(|channel| {
            let problem = match channel.as_str() {
                "telegram" if alerts.telegram_bot_token.is_none() || alerts.telegram_chat_id.is_none() => {
                    "the bot token or the chat id is not set"
                }
                "mail" if alerts.mail_to.is_empty() => "nobody to mail",
                "slack" if alerts.slack_webhook.is_none() => "the webhook is not set",
                "discord" if alerts.discord_webhook.is_none() => "the webhook is not set",
                known if CHANNELS.contains(&known) => return None,
                _ => "unknown channel",
            };

            Some(format!("{channel}: {problem}"))
        })
        .collect();

    let webhooks = alerts.webhooks.len();
    if !missing.is_empty() {
        let missing = missing.join("; ");
        found.warn("Alerts", format!("{missing}. Try them with status:test-alert."));
    } else if !alerts.channels.is_empty() {
        let channels = alerts.channels.join(", ");
        found.good(
            "Alerts",
            format!("Channels: {channels}. Try them with status:test-alert."),
        );
    } else if webhooks > 0 {
        found.good("Alerts", format!("No channels; events go to {webhooks} webhook(s)."));
    } else {
        found.warn("Alerts", "No channels and no webhooks: nobody hears about an outage.");
    }
}

fn tokens(found: &mut Findings) {
    let settings = settings();
    match &settings.api.token {
        None => found.good("Status API", "Off (SYSTEM_STATUS_API_TOKEN is not set)."),
        Some(token) if token.len() < 32 => {
            found.warn(
                "Status API",
                "Its token is shorter than 32 characters. Use a long random one.",
            );
        }
        Some(token) if settings.deploys.token.as_ref() == Some(token) => {
            found.warn(
                "Status API",
                "Its token is also the one for deploys. Give each its own.",
            );
        }
        Some(_) => found.good(
            "Status API",
            format!("On: GET /{}/api/summary with a bearer token.", settings.path),
        ),
    }
}

fn security(found: &mut Findings) {
    let settings = settings();
    if !settings.security_enabled() {
        found.warn(
            "Suspicious activity",
            "Off. SYSTEM_STATUS_SECURITY_ENABLED=true watches attacks, sign-ins, call volume and risky actions.",
        );
        return;
    }
    let store = settings.security.store.as_deref().unwrap_or("default");
    found.good(
        "Suspicious activity",
        format!("On, with counters in the {store} cache. Behind a proxy, trust it so the addresses are real."),
    );

    let block = &settings.security.block;
    if !block.enabled {
        found.warn(
            "Auto-block",
            "Off: attackers are reported and not stopped. SYSTEM_STATUS_SECURITY_BLOCK=true blocks them.",
        );
    } else if block.cloudflare_token.is_some() && block.cloudflare_zone_id.is_some() {
        found.good(
            "Auto-block",
            format!("On for {} min, also at Cloudflare.", block.minutes),
        );
    } else {
        found.good(
            "Auto-block",
            format!("On for {} min, in this application only.", block.minutes),
        );
    }
}

async fn application(found: &mut Findings, no_http: bool) {
    let config = laravel::config();
    let is_production = config.app.env.is_production();
    if config.app.key.as_deref().unwrap_or_default().is_empty() {
        found.problem(
            "APP_KEY",
            "Empty: sessions and encrypted values are not safe. Run `key:generate`.",
        );
    }
    if let Some(pending @ 1..) = pending_migrations().await {
        found.warn("Migrations", format!("{pending} pending migration(s). Run `migrate`."));
    }
    if !is_production {
        return;
    }

    if config.app.debug {
        found.problem("APP_DEBUG", "On in production: error pages show internals to visitors.");
    }
    if !config.app.url.starts_with("https://") {
        found.warn(
            "HTTPS",
            "APP_URL is not https://: passwords and cookies can be read on the way.",
        );
    } else if !no_http {
        hsts(found).await;
    }
    if !no_http
        && let Ok(exposed) = ExposedFilesProbe::new().run().await
        && exposed.status == Some(ComponentStatus::MajorOutage)
    {
        let message = exposed.message.unwrap_or_default();
        found.problem(
            "Exposed files",
            format!("{message}: delete them, or deny them in the web server."),
        );
    }
}

async fn hsts(found: &mut Findings) {
    let url = laravel::config().app.url.clone();
    let answer = client::get(url)
        .timeout(5.seconds())
        .header(PROBE_HEADER, "1")
        .send()
        .await;
    // The HTTP probes tell when the site can't be reached...
    if answer.is_ok_and(|answer| answer.header("strict-transport-security").is_none()) {
        found.warn(
            "HSTS",
            "No Strict-Transport-Security header: browsers may still try http first. Add it in the web server.",
        );
    }
}
