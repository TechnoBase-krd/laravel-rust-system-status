//! Counts requests and signals in memory and adds them to the database every few seconds, so a
//! request costs no query.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use laravel::db::{self, col, excluded, values};

use crate::registry::registry;
use crate::support::latency::Sums;
use crate::support::time;

/// The route of a signal.
pub(crate) const SIGNAL: &str = "(signal)";
const BUCKET_SECONDS: i64 = 300;
const CHUNK: usize = 200;

type Counts = HashMap<(String, String, i64), Sums>;

#[derive(Default)]
pub(crate) struct Metrics(Mutex<Counts>);

impl Metrics {
    /// `ms` is `None` for a signal, which has no response time.
    pub fn record(&self, component: &str, route: &str, failed: bool, ms: Option<i64>, slow: bool) {
        let bucket = time::now().as_second().div_euclid(BUCKET_SECONDS) * BUCKET_SECONDS;
        let route = route.chars().take(255).collect();
        let mut counts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let sums = counts.entry((component.to_owned(), route, bucket)).or_default();

        match ms {
            Some(ms) => sums.record(failed, slow, ms.max(0)),
            None => sums.count(failed),
        }
    }

    /// Moves the counts to the database. They stay here when it is down.
    pub async fn flush(&self) -> laravel::Result<usize> {
        let counts = std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner));
        let mut counts: Vec<_> = counts.into_iter().collect();
        let total = counts.len();

        while !counts.is_empty() {
            let rest = counts.split_off(counts.len().min(CHUNK));
            if let Err(error) = add(&counts).await {
                self.put_back(counts.into_iter().chain(rest));

                return Err(error);
            }
            counts = rest;
        }

        Ok(total)
    }

    fn put_back(&self, counts: impl Iterator<Item = ((String, String, i64), Sums)>) {
        let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for (key, sums) in counts {
            current.entry(key).or_default().add(&sums);
        }
    }
}

/// What the tick runs.
pub(crate) async fn flush() -> laravel::Result<()> {
    registry().await?.metrics.flush().await?;

    Ok(())
}

async fn add(counts: &[((String, String, i64), Sums)]) -> laravel::Result<()> {
    let rows: Vec<_> = counts
        .iter()
        .map(|((component, route, bucket), sums)| {
            let [le_50, le_100, le_250, le_500, le_1000, le_2500, le_5000, le_inf] = sums.latency().0;

            values! {
                component: component.as_str(), route: route.as_str(), bucket_at: time::from_unix(*bucket),
                requests: sums.requests, errors: sums.errors, slow: sums.slow, total_ms: sums.total_ms,
                le_50: le_50, le_100: le_100, le_250: le_250, le_500: le_500,
                le_1000: le_1000, le_2500: le_2500, le_5000: le_5000, le_inf: le_inf,
            }
        })
        .collect();

    db::table("status_route_buckets")
        .upsert(
            rows,
            ["component", "route", "bucket_at"],
            values! {
                requests: col("status_route_buckets.requests") + excluded("requests"),
                errors: col("status_route_buckets.errors") + excluded("errors"),
                slow: col("status_route_buckets.slow") + excluded("slow"),
                total_ms: col("status_route_buckets.total_ms") + excluded("total_ms"),
                le_50: col("status_route_buckets.le_50") + excluded("le_50"),
                le_100: col("status_route_buckets.le_100") + excluded("le_100"),
                le_250: col("status_route_buckets.le_250") + excluded("le_250"),
                le_500: col("status_route_buckets.le_500") + excluded("le_500"),
                le_1000: col("status_route_buckets.le_1000") + excluded("le_1000"),
                le_2500: col("status_route_buckets.le_2500") + excluded("le_2500"),
                le_5000: col("status_route_buckets.le_5000") + excluded("le_5000"),
                le_inf: col("status_route_buckets.le_inf") + excluded("le_inf"),
            },
        )
        .await?;

    Ok(())
}
