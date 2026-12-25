use std::collections::HashMap;

use laravel::db::{self, FromRow, Row, col};
use laravel::prelude::*;
use laravel::time::civil::Date;
use laravel::view::View;
use serde::Serialize;
use serde_json::json;

use super::summary::{page_url, report_url};
use super::{pdf, round};
use crate::config::settings;
use crate::engine::rollup::{self, Runs};
use crate::models::{StatusDeploy, StatusIncident};
use crate::registry::registry;
use crate::support::time::{self, duration, minutes, minutes_between};
use crate::texts::{self, text, translate};
use crate::{ComponentStatus, IncidentSource};

/// The uptime of every component in one month against its target.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub app: String,
    pub month: String,
    pub month_label: String,
    pub month_english: String,
    pub generated_at: String,
    pub average_uptime: Option<f64>,
    pub missed: usize,
    pub with_target: usize,
    pub outage_minutes: i64,
    pub maintenance_minutes: i64,
    pub incident_count: usize,
    pub deploy_count: usize,
    pub incidents_after_deploy: usize,
    pub components: Vec<Line>,
    pub incidents: Vec<Incident>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Line {
    pub key: String,
    pub label: String,
    pub english: String,
    pub group: String,
    pub group_label: String,
    pub group_english: String,
    pub uptime: Option<f64>,
    pub target: Option<f64>,
    /// `None` without a target or a check.
    pub met: Option<bool>,
    pub outage_minutes: i64,
    pub degraded_minutes: i64,
    pub maintenance_minutes: i64,
    pub checked_minutes: i64,
    pub incidents: usize,
    pub days: Vec<Day>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Day {
    pub day: i8,
    pub level: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct Incident {
    pub component: String,
    pub english: String,
    pub severity: ComponentStatus,
    pub severity_label: String,
    pub title: Option<String>,
    pub started_at: String,
    pub resolved_at: Option<String>,
    pub duration: String,
    pub postmortem: Option<String>,
    pub affected_by: Option<String>,
    pub after_deploy: Option<String>,
}

struct Month {
    component: String,
    runs: Runs,
}

impl FromRow for Month {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(Self {
            component: row.try_get("component")?,
            runs: Runs::from_row(row)?,
        })
    }
}

/// The first day of a month such as `2026-12`.
pub fn parse_month(month: &str) -> Option<Date> {
    let is_plain = month.len() == 7 && month.bytes().all(|byte| byte.is_ascii_digit() || byte == b'-');

    is_plain.then(|| format!("{month}-01").parse().ok()).flatten()
}

pub fn month_after(month: Date) -> Date {
    time::plus_days(month, i64::from(month.days_in_month()))
}

pub fn month_before(month: Date) -> Date {
    let last = time::plus_days(month, -1);

    time::plus_days(last, 1 - i64::from(last.day()))
}

pub async fn report(month: Date) -> laravel::Result<Report> {
    let (registry, now) = (registry().await?, time::now());
    let (next, today) = (month_after(month), time::today());
    let (start, end) = (time::start_of(month), time::start_of(next));
    let key = rollup::month_of(month);
    let rows: Vec<Month> = db::table("status_monthly")
        .select(["component", "runs", "degraded_runs", "outage_runs", "maintenance_runs"])
        .filter(col("month").eq(&key))
        .get()
        .await?;
    let mut runs: HashMap<String, Runs> = rows.into_iter().map(|row| (row.component, row.runs)).collect();
    let daily = rollup::between(month, next).await?;
    let incidents = StatusIncident::query()
        .filter(StatusIncident::started_at.ge(start) & StatusIncident::started_at.lt(end))
        .order_by(StatusIncident::started_at)
        .get()
        .await?;
    let window = minutes(settings().deploys.incident_window_minutes);
    let deploys = StatusDeploy::query()
        .filter(StatusDeploy::deployed_at.ge(start - window) & StatusDeploy::deployed_at.lt(end))
        .order_by(StatusDeploy::deployed_at)
        .get()
        .await?;
    let after_deploy = |incident: &StatusIncident| {
        let started = incident.started_at;
        let deploy = deploys
            .iter()
            .rfind(|deploy| deploy.deployed_at <= started && deploy.deployed_at >= started - window)?;

        (incident.source == IncidentSource::Auto).then(|| deploy.label())
    };

    let mut lines = Vec::new();
    for group in registry.groups() {
        for component in group.components() {
            let runs = runs.remove(&component.key).unwrap_or_default();
            let uptime = runs.uptime().map(|uptime| round(uptime, 3));
            let target = component.target();
            let days = (0..i64::from(month.days_in_month()))
                .map(|offset| {
                    let date = time::plus_days(month, offset);
                    let known = daily.get(&component.key).and_then(|days| days.get(&date));
                    let level = if date > today {
                        "future"
                    } else {
                        known.map_or("none", Runs::level)
                    };

                    Day { day: date.day(), level }
                })
                .collect();
            lines.push(Line {
                key: component.key.clone(),
                label: registry.label(&component.key),
                english: registry.english_label(&component.key),
                group: group.key.clone(),
                group_label: group.label(),
                group_english: group.english_label().to_owned(),
                uptime,
                target,
                met: uptime.zip(target).map(|(uptime, target)| uptime >= target),
                outage_minutes: runs.outage_runs,
                degraded_minutes: runs.degraded_runs,
                maintenance_minutes: runs.maintenance_runs,
                checked_minutes: runs.runs,
                incidents: incidents
                    .iter()
                    .filter(|incident| incident.component == component.key)
                    .count(),
                days,
            });
        }
    }

    let measured: Vec<f64> = lines.iter().filter_map(|line| line.uptime).collect();
    let average = (!measured.is_empty()).then(|| measured.iter().sum::<f64>() / measured.len() as f64);
    let month_english = month.strftime("%B %Y").to_string();

    Ok(Report {
        app: laravel::config().app.name.clone(),
        month: key,
        month_label: format!("{} {}", translate(&month.strftime("%B").to_string()), month.year()),
        month_english,
        generated_at: time::minute(now),
        average_uptime: average.map(|average| round(average, 3)),
        missed: lines.iter().filter(|line| line.met == Some(false)).count(),
        with_target: lines.iter().filter(|line| line.met.is_some()).count(),
        outage_minutes: lines.iter().map(|line| line.outage_minutes).sum(),
        maintenance_minutes: lines.iter().map(|line| line.maintenance_minutes).sum(),
        incident_count: incidents.len(),
        deploy_count: deploys.iter().filter(|deploy| deploy.deployed_at >= start).count(),
        incidents_after_deploy: incidents
            .iter()
            .filter(|incident| after_deploy(incident).is_some())
            .count(),
        components: lines,
        incidents: incidents
            .iter()
            .map(|incident| Incident {
                component: registry.label(&incident.component),
                english: registry.english_label(&incident.component),
                severity: incident.severity,
                severity_label: incident.severity.label(),
                title: incident.title.clone().or_else(|| incident.message.clone()),
                started_at: time::minute(incident.started_at),
                resolved_at: incident.resolved_at.map(time::minute),
                duration: duration(minutes_between(
                    incident.started_at,
                    incident.resolved_at.unwrap_or(now),
                )),
                postmortem: incident.postmortem.clone(),
                affected_by: incident.affected_by.as_deref().map(|parent| registry.label(parent)),
                after_deploy: after_deploy(incident),
            })
            .collect(),
    })
}

impl Report {
    pub fn csv(&self) -> String {
        let number = |value: Option<f64>| value.map(|value| value.to_string()).unwrap_or_default();
        let mut csv = String::from(
            "month,group,component,uptime_percent,sla_target,sla_met,outage_minutes,degraded_minutes,\
             maintenance_minutes,checked_minutes,incidents\n",
        );
        for line in &self.components {
            let met = line.met.map_or("", |met| if met { "yes" } else { "no" });
            let cells = [
                self.month.clone(),
                quoted(&line.group),
                quoted(&line.key),
                number(line.uptime),
                number(line.target),
                met.to_owned(),
                line.outage_minutes.to_string(),
                line.degraded_minutes.to_string(),
                line.maintenance_minutes.to_string(),
                line.checked_minutes.to_string(),
                line.incidents.to_string(),
            ];
            csv += &cells.join(",");
            csv.push('\n');
        }

        csv
    }

    /// In English: the fonts that every PDF reader has don't cover Arabic and Kurdish.
    pub fn pdf(&self) -> Vec<u8> {
        pdf::render(self)
    }

    /// The page. A mail gets it without the links.
    pub fn html(&self, with_links: bool) -> laravel::Result<View> {
        let month = parse_month(&self.month).or_abort(404)?;
        let next = month_after(month);
        let groups: Vec<_> = self
            .components
            .chunk_by(|one, other| one.group == other.group)
            .map(|lines| {
                let rows: Vec<_> = lines.iter().map(shown).collect();

                json!({ "label": lines[0].group_label, "rows": rows })
            })
            .collect();
        let links = with_links.then(|| {
            json!({
                "previous": report_url(&rollup::month_of(month_before(month)), "html"),
                "next": (next <= time::today()).then(|| report_url(&rollup::month_of(next), "html")),
                "csv": report_url(&self.month, "csv"),
                "pdf": report_url(&self.month, "pdf"),
                "template": report_url("0000-00", "html"),
            })
        });
        let sla = if self.missed > 0 {
            "bad"
        } else if self.with_target > 0 {
            "ok"
        } else {
            "muted"
        };

        Ok(view(
            "system-status::report",
            json!({
                "page": crate::http::shell(&text("status_report_title")),
                "title": format!("{} · {}", text("status_report_title"), self.month_label),
                "t": texts::translated(),
                "inline": !with_links,
                "css": if with_links { "" } else { crate::http::REPORT_CSS },
                "report": self,
                "groups": groups,
                "links": links,
                "current": rollup::month_of(time::today()),
                "average": percent(self.average_uptime),
                "average_tone": tone(self.average_uptime, None),
                "sla_tone": sla,
                "met": self.with_target - self.missed,
                "downtime": long(self.outage_minutes),
                "maintenance": if self.maintenance_minutes > 0 {
                    texts::text_with(
                        "status_report_maintenance_sub",
                        &[("duration", long(self.maintenance_minutes))],
                    )
                } else {
                    String::new()
                },
                "components_count": texts::text_with(
                    "status_report_components_count",
                    &[("count", self.components.len().to_string())],
                ),
                "deploys": texts::text_with(
                    "status_report_deploys",
                    &[
                        ("count", self.deploy_count.to_string()),
                        ("after", self.incidents_after_deploy.to_string()),
                    ],
                ),
                "generated": texts::text_with("status_report_generated", &[("time", self.generated_at.clone())]),
                "home": page_url(""),
            }),
        ))
    }
}

fn shown(line: &Line) -> serde_json::Value {
    let width = |value: Option<f64>| value.map(|value| ((value - 95.0) / 5.0 * 100.0).clamp(2.0, 100.0));

    json!({
        "line": line,
        "tone": tone(line.uptime, line.target),
        "uptime": percent(line.uptime),
        "target": percent(line.target),
        // The bar shows 95% to 100%, where the differences are...
        "width": width(line.uptime).unwrap_or_default(),
        "target_at": width(line.target),
        "outage": long(line.outage_minutes),
        "maintenance": long(line.maintenance_minutes),
    })
}

pub(super) fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |value| format!("{}%", round(value, 3)))
}

pub(super) fn long(minutes: i64) -> String {
    if minutes > 0 { duration(minutes) } else { "—".into() }
}

pub(super) fn tone(uptime: Option<f64>, target: Option<f64>) -> &'static str {
    let (good, fair) = target.map_or((99.9, 99.0), |target| (target, target - 0.5));

    match uptime {
        None => "muted",
        Some(uptime) if uptime >= good => "ok",
        Some(uptime) if uptime >= fair => "warn",
        Some(_) => "bad",
    }
}

fn quoted(text: &str) -> String {
    if text.contains([',', '"', '\n']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}
