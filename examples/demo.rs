//! The page with sample data, without signing in:
//!
//! ```sh
//! cargo run --example demo -- migrate
//! cargo run --example demo                    # http://127.0.0.1:8000/system-status
//! cargo run --example demo -- schedule:work   # beside it, for live checks
//! ```
//!
//! `APP_LOCALE=ar` or `ckb` shows it from right to left. Delete `target/demo.sqlite` to start again.

use std::process::ExitCode;

use laravel::Application;
use laravel::db::{self, values};
use laravel::http::Request;
use laravel::time::{Dates, Timestamp, ToSpan, ZonedDateTime};
use system_status::probes::{CacheProbe, DatabaseProbe, DiskSpaceProbe, ProbeResult};
use system_status::{RegistersSystemStatus, StatusConfig, StatusUser, SystemStatus, SystemStatusServiceProvider};

const DATABASE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/target/demo.sqlite");

const COMPONENTS: [&str; 12] = [
    "database",
    "cache",
    "queue",
    "scheduler",
    "storage",
    "api_auth",
    "api_catalogue",
    "api_orders",
    "bo_orders",
    "bo_reports",
    "payments",
    "courier",
];

/// The component, how many days ago, when in that day, how long in minutes, and the reason.
const PROBLEMS: [(&str, i64, i64, i64, &str, &str); 7] = [
    (
        "payments",
        71,
        540,
        95,
        "major_outage",
        "The payment gateway didn't answer",
    ),
    ("queue", 52, 820, 40, "degraded", "12 jobs failed in the last 60 min"),
    ("api_orders", 38, 610, 130, "degraded", "7.4% of 1,204 requests failed"),
    ("courier", 21, 700, 210, "major_outage", "Courier API answered HTTP 502"),
    ("bo_reports", 12, 480, 75, "degraded", "The p95 response time is 4.8 s"),
    ("api_orders", 4, 660, 55, "major_outage", "31% of 890 requests failed"),
    (
        "courier",
        1,
        380,
        160,
        "degraded",
        "Courier API answered HTTP 502 on 4 of 12 calls",
    ),
];

fn main() -> ExitCode {
    let database = format!("sqlite://{DATABASE}?mode=rwc");

    Application::configure()
        .with_envs([
            ("APP_NAME", "Shop"),
            ("APP_ENV", "local"),
            ("APP_KEY", "base64:ZGVtb2RlbW9kZW1vZGVtb2RlbW9kZW1vZGVtb2RlbW8="),
            ("DATABASE_URL", database.as_str()),
            ("CACHE_STORE", "database"),
            ("SESSION_DRIVER", "memory"),
            ("QUEUE_CONNECTION", "sync"),
            ("MAIL_MAILER", "log"),
        ])
        .with_providers(|providers| {
            providers.add(SystemStatusServiceProvider);
        })
        .with_config(|config, _| {
            let status = config.section_mut::<StatusConfig>();
            status.sla_target = Some(99.5);
            status.alerts.channels = Vec::new();
        })
        .with_services(|app| declare(app.system_status()))
        .booted(async |_| fill().await)
        .run()
}

/// Everybody is a manager here. An application answers with its signed-in user.
async fn visitor(_: &Request) -> laravel::Result<Option<StatusUser>> {
    Ok(Some(StatusUser {
        key: "demo".into(),
        name: "Demo".into(),
        can_view: true,
        can_manage: true,
        watched: false,
    }))
}

fn declare(status: &mut SystemStatus) {
    status
        .group("platform", "Platform", |group| {
            group.component("database", "Database").probe(DatabaseProbe::new());
            group.component("cache", "Cache").probe(CacheProbe::new());
            group.component("queue", "Queue workers").check("Workers", working);
            group.component("scheduler", "Scheduler");
            group
                .component("storage", "Storage")
                .probe_every(5, DiskSpaceProbe::new("target"));
        })
        .group("mobile_api", "Mobile app API", |group| {
            group
                .component("api_auth", "Sign in to the app")
                .check("Health", working)
                .routes(["api/v1/auth*"]);
            group
                .component("api_catalogue", "Catalogue API")
                .check("Health", working)
                .routes(["api/v1/products*"]);
            group
                .component("api_orders", "Orders API")
                .check("Health", working)
                .routes(["api/v1/orders*"])
                .sla(99.9)
                .depends_on("database");
        })
        .group("backoffice", "Backoffice", |group| {
            group.component("bo_orders", "Orders").routes(["orders*"]);
            group.component("bo_reports", "Reports").routes(["reports*"]);
        })
        .group("integrations", "Integrations", |group| {
            group.component("payments", "Payment gateway").check("Key", working);
            group
                .component("courier", "Delivery courier")
                .check("Cities", slow)
                .routes(["api/v1/webhooks/courier*"]);
        })
        .access(visitor);
}

async fn working() -> laravel::Result<ProbeResult> {
    Ok(ProbeResult::ok(""))
}

async fn slow() -> laravel::Result<ProbeResult> {
    Ok(ProbeResult::degraded("Courier API answered HTTP 502 on 4 of 12 calls"))
}

/// 90 days of history, once.
async fn fill() -> laravel::Result<()> {
    if !db::default_connection()?.schema().has_table("status_deploys").await?
        || db::table("status_daily").count().await? > 0
    {
        return Ok(());
    }

    let now = Timestamp::now();
    current(now).await?;
    days(now).await?;
    checks(now).await?;
    traffic(now).await?;
    incidents(now).await?;
    deploys(now).await
}

async fn current(now: Timestamp) -> laravel::Result<()> {
    let rows: Vec<_> = COMPONENTS
        .iter()
        .map(|component| {
            let is_slow = *component == "courier";
            values! {
                component: *component,
                status: if is_slow { "degraded" } else { "operational" },
                message: is_slow.then_some("Courier API answered HTTP 502 on 4 of 12 calls"),
                configured: true,
                changed_at: now - 45.minutes(),
                checked_at: now,
                created_at: now,
                updated_at: now,
            }
        })
        .collect();
    db::table("status_components").insert(rows).await?;

    Ok(())
}

/// How many minutes of a day a component was degraded and down.
fn minutes_of(component: &str, days_ago: i64) -> (i64, i64) {
    PROBLEMS
        .iter()
        .filter(|(broken, day, ..)| *broken == component && *day == days_ago)
        .fold((0, 0), |(degraded, down), (_, _, _, minutes, severity, _)| {
            if *severity == "degraded" {
                (degraded + minutes, down)
            } else {
                (degraded, down + minutes)
            }
        })
}

async fn days(now: Timestamp) -> laravel::Result<()> {
    let today = now.to_zoned_datetime(laravel::time::tz::TimeZone::UTC);
    let mut months = std::collections::BTreeMap::<(String, String), (i64, i64, i64)>::new();
    let mut rows = Vec::new();
    for days_ago in 0..90 {
        let day = today.checked_sub(days_ago.days())?;
        let runs = if days_ago == 0 {
            minute_of_day(&today).max(1)
        } else {
            1_440
        };
        for component in COMPONENTS {
            let (degraded, down) = minutes_of(component, days_ago);
            let (degraded, down) = (degraded.min(runs), down.min(runs));
            rows.push(values! {
                component: component,
                day: day.date(),
                runs: runs,
                degraded_runs: degraded,
                outage_runs: down,
                maintenance_runs: 0,
            });
            let month = months.entry((component.to_owned(), day.format("%Y-%m"))).or_default();
            *month = (month.0 + runs, month.1 + degraded, month.2 + down);
        }
    }
    insert("status_daily", rows).await?;

    let rows = months
        .into_iter()
        .map(|((component, month), (runs, degraded, down))| {
            values! {
                component: component,
                month: month,
                runs: runs,
                degraded_runs: degraded,
                outage_runs: down,
                maintenance_runs: 0,
            }
        })
        .collect();

    insert("status_monthly", rows).await
}

fn minute_of_day(at: &ZonedDateTime) -> i64 {
    i64::from(at.hour()) * 60 + i64::from(at.minute())
}

/// Every quarter of an hour of the last week for the bars, and every minute of the last hour.
async fn checks(now: Timestamp) -> laravel::Result<()> {
    const RECENT: [(&str, &str, &str, Option<&str>); 5] = [
        ("cache", "Cache default", "operational", None),
        ("queue", "Workers", "operational", None),
        ("api_orders", "Health", "operational", None),
        ("payments", "Key", "operational", None),
        (
            "courier",
            "Cities",
            "degraded",
            Some("Courier API answered HTTP 502 on 4 of 12 calls"),
        ),
    ];
    let check = |minutes: i64, component: &str, probe: &str, status: &str, message: Option<&str>| {
        values! {
            component: component,
            probe: probe,
            status: status,
            response_ms: 2 + noise(minutes, 60),
            message: message,
            checked_at: now - minutes.minutes(),
        }
    };
    let mut rows = Vec::new();
    for minutes in (0..60).chain((60..7 * 1_440).step_by(15)) {
        rows.push(check(minutes, "database", "Database default", "operational", None));
    }
    for minutes in 0..45 {
        for (component, probe, status, message) in RECENT {
            rows.push(check(minutes, component, probe, status, message));
        }
    }

    insert("status_checks", rows).await
}

async fn traffic(now: Timestamp) -> laravel::Result<()> {
    const ROUTES: [(&str, &str, i64); 8] = [
        ("api_auth", "POST api/v1/auth/login", 14),
        ("api_catalogue", "GET api/v1/products", 90),
        ("api_catalogue", "GET api/v1/products/{product}", 60),
        ("api_orders", "GET api/v1/orders", 26),
        ("api_orders", "POST api/v1/orders", 9),
        ("bo_orders", "GET orders", 12),
        ("bo_reports", "GET reports/sales", 3),
        ("courier", "POST api/v1/webhooks/courier", 4),
    ];
    let last = now.as_second().div_euclid(300) * 300;
    let mut rows = Vec::new();
    for step in 0..7 * 288 {
        let at = last - step * 300;
        for (index, (component, route, usual)) in ROUTES.into_iter().enumerate() {
            let requests = usual + noise(step * 7 + index as i64, usual);
            // The courier has failed for 45 minutes...
            let often = if component == "courier" && step < 9 { 2 } else { 40 };
            let errors = i64::from(noise(step * 11 + index as i64, often) == 0);
            let (fast, medium) = (requests * 6 / 10, requests * 3 / 10);
            let slow = i64::from(requests > 20 && noise(step, 6) == 0);
            let rest = requests - fast - medium - slow;
            rows.push(values! {
                component: component,
                route: route,
                bucket_at: Timestamp::from_second(at)?,
                requests: requests,
                errors: errors,
                slow: slow,
                total_ms: fast * 35 + medium * 80 + rest * 180 + slow * 2_200,
                le_50: fast,
                le_100: medium,
                le_250: rest,
                le_2500: slow,
            });
        }
    }

    insert("status_route_buckets", rows).await
}

async fn incidents(now: Timestamp) -> laravel::Result<()> {
    let midnight = now.as_second().div_euclid(86_400) * 86_400;
    for (component, days_ago, minute, length, severity, message) in PROBLEMS {
        let started = Timestamp::from_second(midnight - days_ago * 86_400 + minute * 60)?;
        db::table("status_incidents")
            .insert(values! {
                component: component,
                severity: severity,
                message: message,
                source: "auto",
                started_at: started,
                resolved_at: started + length.minutes(),
                created_at: started,
                updated_at: started,
            })
            .await?;
    }

    let started = now - 45.minutes();
    let id = db::table("status_incidents")
        .insert_get_id(
            values! {
                component: "courier",
                severity: "degraded",
                title: "Some delivery prices are late",
                message: "The courier answers slowly. Orders are not affected.",
                source: "manual",
                state: "identified",
                created_by: "Demo",
                started_at: started,
                created_at: started,
                updated_at: started,
            },
            "id",
        )
        .await?;
    for (minutes, state, message) in [
        (
            45,
            "investigating",
            "The courier answers slowly. Orders are not affected.",
        ),
        (20, "identified", "The courier confirmed a problem in their network."),
    ] {
        db::table("status_incident_updates")
            .insert(values! {
                incident_id: id,
                state: state,
                message: message,
                author: "Demo",
                created_at: now - minutes.minutes(),
            })
            .await?;
    }

    Ok(())
}

async fn deploys(now: Timestamp) -> laravel::Result<()> {
    for (hours, version, commit, note) in [
        (3, "1.8.2", "a1b2c3d", "New checkout"),
        (50, "1.8.1", "9f8e7d6", "Faster product search"),
        (120, "1.8.0", "4c5b6a7", "Gift cards"),
    ] {
        let at = now - hours.hours();
        db::table("status_deploys")
            .insert(values! {
                version: version,
                commit: commit,
                note: note,
                deployed_by: "Demo",
                deployed_at: at,
                created_at: at,
                updated_at: at,
            })
            .await?;
    }

    Ok(())
}

async fn insert(table: &str, rows: Vec<db::Values>) -> laravel::Result<()> {
    for rows in rows.chunks(200) {
        db::table(table).insert(rows.to_vec()).await?;
    }

    Ok(())
}

/// A number below `limit` that is the same on every start.
fn noise(seed: i64, limit: i64) -> i64 {
    let mixed = seed.wrapping_add(1).wrapping_mul(0x5851_F42D_4C95_7F2D_u64 as i64);

    (mixed ^ (mixed >> 29)).rem_euclid(limit.max(1))
}
