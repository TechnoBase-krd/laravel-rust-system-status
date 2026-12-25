//! Deploys: a line on the charts, the start of a new file baseline, and a comparison of the
//! traffic before and after.

use std::collections::BTreeMap;

use laravel::db::{self, AssertSqlSafe, FromRow, Json, Row, col};
use laravel::model::{create, update};
use laravel::process::Process;
use laravel::time::{Timestamp, ToSpan};
use serde_json::{Value, json};

use crate::alerts;
use crate::config::settings;
use crate::engine::listened;
use crate::events::DeployRecorded;
use crate::metrics::SIGNAL;
use crate::models::{Regression, StatusDeploy};
use crate::registry::SystemStatus;
use crate::support::latency::{SUMS, Sums};
use crate::support::time::{self, minutes};
use crate::support::{cut, files};

#[derive(Clone, Debug, Default)]
pub struct NewDeploy {
    pub version: String,
    pub commit: Option<String>,
    pub note: Option<String>,
    pub deployed_by: Option<String>,
    /// `None` is now.
    pub deployed_at: Option<Timestamp>,
}

pub async fn record(new: NewDeploy) -> laravel::Result<StatusDeploy> {
    let version = new.version.trim();
    if version.is_empty() {
        return Err(laravel::abort_with(422, "The deploy needs a version."));
    }
    let text = |value: Option<String>, length| {
        value
            .map(|value| cut(value.trim(), length))
            .filter(|value| !value.is_empty())
    };

    let deploy = create!(StatusDeploy {
        version: cut(version, 100),
        commit: text(new.commit, 64),
        note: text(new.note, 500),
        deployed_by: text(new.deployed_by, 191),
        deployed_at: new.deployed_at.unwrap_or_else(time::now),
    })
    .await?;

    listened(DeployRecorded { deploy: deploy.clone() }.dispatch().await);
    alerts::event("deploy.recorded", payload(&deploy), false).await;
    if settings().security_enabled()
        && settings().security.files.baseline_on_deploy
        && let Err(error) = files::save_baseline().await
    {
        tracing::warn!(%error, "the file baseline could not be saved");
    }
    if settings().deploys.announce {
        let note = deploy
            .note
            .as_ref()
            .map(|note| format!(" — {note}"))
            .unwrap_or_default();
        alerts::send(&format!("🚀 Deployed {}{note}", deploy.label())).await;
    }

    Ok(deploy)
}

/// The version and the commit of the code here, from git.
pub async fn detect() -> (Option<String>, Option<String>) {
    let Some(commit) = git(&["rev-parse", "--short", "HEAD"]).await else {
        return (None, None);
    };
    let version = git(&["describe", "--tags", "--always"]).await;

    (version.or_else(|| Some(commit.clone())), Some(commit))
}

async fn git(arguments: &[&str]) -> Option<String> {
    let command: Vec<&str> = ["git"].iter().chain(arguments).copied().collect();
    let result = Process::new(command)
        .path(files::absolute(""))
        .timeout(5.seconds())
        .run()
        .await
        .ok()?;
    let output = result.output().trim().to_owned();

    (result.successful() && !output.is_empty()).then_some(output)
}

pub fn payload(deploy: &StatusDeploy) -> Value {
    json!({
        "id": deploy.id,
        "version": deploy.version,
        "commit": deploy.commit,
        "note": deploy.note,
        "deployed_by": deploy.deployed_by,
        "deployed_at": time::iso(deploy.deployed_at),
    })
}

/// Compares the deploys that are old enough, but none that is older than two hours more.
pub(crate) async fn compare_due(now: Timestamp, registry: &SystemStatus) -> laravel::Result<()> {
    if !settings().deploys.compare.enabled {
        return Ok(());
    }
    let after = settings().deploys.compare.after_minutes.max(5);
    let due = StatusDeploy::query()
        .filter(StatusDeploy::compared_at.is_null())
        .filter(StatusDeploy::deployed_at.le(now - minutes(after)))
        .filter(StatusDeploy::deployed_at.ge(now - minutes(after + 120)))
        .order_by(StatusDeploy::deployed_at)
        .get()
        .await?;
    for deploy in due {
        compare(deploy, after, now, registry).await?;
    }

    Ok(())
}

async fn compare(
    mut deploy: StatusDeploy,
    window: i64,
    now: Timestamp,
    registry: &SystemStatus,
) -> laravel::Result<()> {
    let at = deploy.deployed_at;
    let before = traffic(at - minutes(window), at).await?;
    let after = traffic(at, at + minutes(window)).await?;
    let mut worse = Vec::new();
    for (key, now) in &after {
        let Some(component) = registry.find(key) else { continue };
        let old = before.get(key).copied().unwrap_or_default();
        worse.extend(judge(key, &old, now, component.limits().min_requests));
    }

    update!(deploy {
        compared_at: now,
        comparison: Json(worse.clone())
    })
    .await?;
    if worse.is_empty() {
        return Ok(());
    }

    let lines: Vec<_> = worse.iter().map(|item| line(item, registry)).collect();
    alerts::send(&format!(
        "⚠️ Worse in the {window} min after deploy {}: {}.",
        deploy.label(),
        lines.join("; ")
    ))
    .await;
    let mut data = payload(&deploy);
    data["components"] = json!(worse);
    alerts::event("deploy.regression", data, false).await;

    Ok(())
}

fn judge(component: &str, before: &Sums, after: &Sums, minimum: i64) -> Option<Regression> {
    if after.requests < minimum {
        return None;
    }
    let settings = settings();
    let compare = &settings.deploys.compare;
    let tenth = |rate: f64| (rate * 10.0).round() / 10.0;
    let (rate_before, rate_after) = (tenth(before.error_rate()), tenth(after.error_rate()));
    let p95_after = after.latency().percentile(95.0);
    let p95_before = before.latency().percentile(95.0).filter(|_| before.requests >= minimum);

    let errors_worse = rate_after - rate_before >= compare.error_rate_increase;
    let slower = p95_before.zip(p95_after).is_some_and(|(before, after)| {
        after as f64 >= before as f64 * (1.0 + compare.p95_increase_percent / 100.0) && after - before >= 100
    });

    (errors_worse || slower).then(|| Regression {
        component: component.to_owned(),
        error_rate_before: rate_before,
        error_rate_after: rate_after,
        p95_before,
        p95_after,
        errors_worse,
        slower,
    })
}

fn line(item: &Regression, registry: &SystemStatus) -> String {
    let mut parts = Vec::new();
    if item.errors_worse {
        parts.push(format!(
            "errors {}% → {}%",
            item.error_rate_before, item.error_rate_after
        ));
    }
    if let (true, Some(before), Some(after)) = (item.slower, item.p95_before, item.p95_after) {
        parts.push(format!("p95 {before} → {after} ms"));
    }

    format!("{}: {}", registry.english_label(&item.component), parts.join(", "))
}

struct TrafficRow {
    component: String,
    sums: Sums,
}

impl FromRow for TrafficRow {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(Self {
            component: row.try_get("component")?,
            sums: Sums::from_row(row)?,
        })
    }
}

async fn traffic(from: Timestamp, to: Timestamp) -> laravel::Result<BTreeMap<String, Sums>> {
    let rows: Vec<TrafficRow> = db::table("status_route_buckets")
        .filter(col("bucket_at").ge(from) & col("bucket_at").lt(to))
        .filter(col("route").ne(SIGNAL))
        .select([db::raw!(AssertSqlSafe(format!("component, {SUMS}")))])
        .group_by(["component"])
        .get()
        .await?;

    Ok(rows.into_iter().map(|row| (row.component, row.sums)).collect())
}
