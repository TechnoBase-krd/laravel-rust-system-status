use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::db;
use laravel::foundation::ServiceProvider;
use laravel::time::ToSpan;

use crate::config::StatusConfig;
use crate::http::middleware::{mark_route, mark_user, watch};
use crate::registry::RegistersSystemStatus;
use crate::{http, metrics};

db::migrations!(fn migrations = "database/migrations");

/// Adds the page, the checks, the commands and the schedule.
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(SystemStatusServiceProvider);
/// })
/// ```
pub struct SystemStatusServiceProvider;

impl ServiceProvider for SystemStatusServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        let settings = StatusConfig::from_env(env, &config.app.name);
        config.set(settings);
    }

    fn register(&self, app: &mut Registrar) {
        let settings = app.config().section::<StatusConfig>().clone();
        app.system_status();
        app.discover(env!("CARGO_CRATE_NAME"));
        app.migrations().add(migrations());
        app.translations(laravel::embed!("lang"));
        app.views()
            .namespace("system-status", laravel::embed!("resources/views"));
        app.routing().assets("system-status", laravel::embed!("public"));
        app.routing().web({
            let settings = settings.clone();
            move |route| http::web(route, &settings)
        });
        app.routing().routes({
            let settings = settings.clone();
            move |route| http::machines(route, &settings)
        });
        if !settings.enabled {
            return;
        }

        app.middleware().append(watch);
        app.middleware().web(|web| {
            web.prepend(mark_route).append(mark_user);
        });
        app.middleware().api(|api| {
            api.prepend(mark_route).append(mark_user);
        });
        app.ticks()
            .every(10.seconds(), metrics::flush)
            .name("system-status:traffic")
            .when(|host| host.is_server())
            .run_on_shutdown();
        if settings.schedule {
            schedule(app, &settings);
        }
    }
}

/// In UTC, like every schedule.
fn schedule(app: &mut Registrar, settings: &StatusConfig) {
    let once = settings.schedule_on_one_server;
    let schedule = app.schedule();
    // The lock ends after 5 minutes, so a run that was killed can't stop the checks...
    let check = schedule
        .command("status:check")
        .every_minute()
        .without_overlapping_for(5.minutes());
    if once {
        check.on_one_runner();
    }
    let prune = schedule.command("status:prune").daily_at("03:30");
    if once {
        prune.on_one_runner();
    }
    if settings.block_enabled() {
        let expire = schedule.command("status:security --expire").every_five_minutes();
        if once {
            expire.on_one_runner();
        }
    }
    if !settings.reports.mail_to.is_empty() {
        let report = schedule
            .command("status:report --previous --send")
            .monthly_on(1, "08:00");
        if once {
            report.on_one_runner();
        }
    }
}
