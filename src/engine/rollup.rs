//! Runs per component and day for the 90-day bars, and per month for the report.

use std::collections::HashMap;

use laravel::db::{self, FromRow, Row, col, excluded, values};
use laravel::time::civil::Date;

use crate::ComponentStatus;
use crate::support::time;

#[derive(Clone, Debug, Default, db::FromRow)]
pub struct Runs {
    pub runs: i64,
    pub degraded_runs: i64,
    pub outage_runs: i64,
    pub maintenance_runs: i64,
}

/// The runs of one component on one day.
#[derive(Clone, Debug)]
pub struct Day {
    pub component: String,
    pub day: Date,
    pub counts: Runs,
}

impl FromRow for Day {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(Self {
            component: row.try_get("component")?,
            day: row.try_get("day")?,
            counts: Runs::from_row(row)?,
        })
    }
}

impl Runs {
    pub fn one(status: ComponentStatus) -> Self {
        let is = |other| i64::from(status == other);

        Self {
            runs: 1,
            degraded_runs: is(ComponentStatus::Degraded),
            outage_runs: is(ComponentStatus::MajorOutage),
            maintenance_runs: is(ComponentStatus::Maintenance),
        }
    }

    pub fn add(&mut self, other: &Self) {
        self.runs += other.runs;
        self.degraded_runs += other.degraded_runs;
        self.outage_runs += other.outage_runs;
        self.maintenance_runs += other.maintenance_runs;
    }

    /// The share of the checked time without an outage. Maintenance doesn't count.
    pub fn uptime(&self) -> Option<f64> {
        let counted = self.runs - self.maintenance_runs;

        match (self.runs, counted) {
            (0, _) => None,
            (_, ..=0) => Some(100.0),
            _ => Some((counted - self.outage_runs) as f64 / counted as f64 * 100.0),
        }
    }

    pub fn level(&self) -> &'static str {
        match self {
            Self { runs: 0, .. } => "none",
            Self { outage_runs: 30.., .. } => "major",
            Self { outage_runs: 1.., .. } => "partial",
            Self { degraded_runs: 1.., .. } => "degraded",
            Self {
                maintenance_runs: 1.., ..
            } => "maintenance",
            _ => "ok",
        }
    }
}

pub async fn add(day: Date, components: &[(String, Runs)]) -> laravel::Result<()> {
    if components.is_empty() {
        return Ok(());
    }

    let daily: Vec<_> = components
        .iter()
        .map(|(component, runs)| {
            values! {
                component: component.as_str(), day: day, runs: runs.runs, degraded_runs: runs.degraded_runs,
                outage_runs: runs.outage_runs, maintenance_runs: runs.maintenance_runs,
            }
        })
        .collect();
    db::table("status_daily")
        .upsert(
            daily,
            ["component", "day"],
            values! {
                runs: col("status_daily.runs") + excluded("runs"),
                degraded_runs: col("status_daily.degraded_runs") + excluded("degraded_runs"),
                outage_runs: col("status_daily.outage_runs") + excluded("outage_runs"),
                maintenance_runs: col("status_daily.maintenance_runs") + excluded("maintenance_runs"),
            },
        )
        .await?;

    let month = month_of(day);
    let monthly: Vec<_> = components
        .iter()
        .map(|(component, runs)| {
            values! {
                component: component.as_str(), month: month.as_str(), runs: runs.runs,
                degraded_runs: runs.degraded_runs, outage_runs: runs.outage_runs,
                maintenance_runs: runs.maintenance_runs,
            }
        })
        .collect();
    db::table("status_monthly")
        .upsert(
            monthly,
            ["component", "month"],
            values! {
                runs: col("status_monthly.runs") + excluded("runs"),
                degraded_runs: col("status_monthly.degraded_runs") + excluded("degraded_runs"),
                outage_runs: col("status_monthly.outage_runs") + excluded("outage_runs"),
                maintenance_runs: col("status_monthly.maintenance_runs") + excluded("maintenance_runs"),
            },
        )
        .await?;

    Ok(())
}

/// The days from `from` until before `to`, by component and day.
pub async fn between(from: Date, to: Date) -> laravel::Result<HashMap<String, HashMap<Date, Runs>>> {
    let days: Vec<Day> = db::table("status_daily")
        .select([
            "component",
            "day",
            "runs",
            "degraded_runs",
            "outage_runs",
            "maintenance_runs",
        ])
        .filter(col("day").ge(from) & col("day").lt(to))
        .get()
        .await?;

    let mut by_component: HashMap<String, HashMap<Date, Runs>> = HashMap::new();
    for day in days {
        by_component
            .entry(day.component)
            .or_default()
            .insert(day.day, day.counts);
    }

    Ok(by_component)
}

/// The last 90 days.
pub async fn history() -> laravel::Result<HashMap<String, HashMap<Date, Runs>>> {
    let today = time::today();

    between(time::plus_days(today, -89), time::plus_days(today, 1)).await
}

pub fn month_of(day: Date) -> String {
    format!("{:04}-{:02}", day.year(), day.month())
}

#[cfg(test)]
mod tests {
    use super::Runs;

    #[test]
    fn maintenance_does_not_count_against_uptime() {
        let runs = |runs, outage_runs, maintenance_runs| Runs {
            runs,
            outage_runs,
            maintenance_runs,
            degraded_runs: 0,
        };

        assert_eq!(Runs::default().uptime(), None);
        assert_eq!(runs(100, 10, 0).uptime(), Some(90.0));
        assert_eq!(runs(100, 10, 80).uptime(), Some(50.0));
        assert_eq!(runs(5, 0, 5).uptime(), Some(100.0));
        assert_eq!(runs(100, 30, 0).level(), "major");
        assert_eq!(runs(100, 0, 1).level(), "maintenance");
    }
}
