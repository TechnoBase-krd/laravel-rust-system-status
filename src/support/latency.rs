//! Response times as a fixed histogram, so percentiles can be summed across minutes and routes.

use laravel::db;

const BOUNDS: [i64; 7] = [50, 100, 250, 500, 1_000, 2_500, 5_000];
const OPEN_BUCKET_MS: i64 = 10_000;

/// How many requests fell into each bucket.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Histogram(pub [i64; 8]);

impl Histogram {
    pub fn index(ms: i64) -> usize {
        BOUNDS.iter().position(|bound| ms <= *bound).unwrap_or(BOUNDS.len())
    }

    pub fn add(&mut self, other: &Self) {
        for (count, more) in self.0.iter_mut().zip(other.0) {
            *count += more;
        }
    }

    /// The percentile in milliseconds, interpolated inside its bucket.
    pub fn percentile(&self, percent: f64) -> Option<i64> {
        let total: i64 = self.0.iter().sum();
        if total == 0 {
            return None;
        }

        let target = (percent / 100.0 * total as f64).max(1.0);
        let mut cumulative = 0;
        for (index, &count) in self.0.iter().enumerate() {
            if count > 0 && (cumulative + count) as f64 >= target {
                let lower = if index == 0 { 0 } else { BOUNDS[index - 1] };
                let upper = BOUNDS.get(index).copied().unwrap_or(OPEN_BUCKET_MS);
                let inside = (target - cumulative as f64) / count as f64;

                return Some((lower as f64 + (upper - lower) as f64 * inside).round() as i64);
            }
            cumulative += count;
        }

        Some(OPEN_BUCKET_MS)
    }
}

/// The sums of a group of rows in `status_route_buckets`.
#[derive(Clone, Copy, Debug, Default, db::FromRow)]
pub struct Sums {
    pub requests: i64,
    pub errors: i64,
    pub slow: i64,
    pub total_ms: i64,
    le_50: i64,
    le_100: i64,
    le_250: i64,
    le_500: i64,
    le_1000: i64,
    le_2500: i64,
    le_5000: i64,
    le_inf: i64,
}

/// The columns of `Sums`, for a query with a `GROUP BY`.
pub const SUMS: &str = "CAST(COALESCE(SUM(requests), 0) AS BIGINT) AS requests, \
    CAST(COALESCE(SUM(errors), 0) AS BIGINT) AS errors, \
    CAST(COALESCE(SUM(slow), 0) AS BIGINT) AS slow, \
    CAST(COALESCE(SUM(total_ms), 0) AS BIGINT) AS total_ms, \
    CAST(COALESCE(SUM(le_50), 0) AS BIGINT) AS le_50, \
    CAST(COALESCE(SUM(le_100), 0) AS BIGINT) AS le_100, \
    CAST(COALESCE(SUM(le_250), 0) AS BIGINT) AS le_250, \
    CAST(COALESCE(SUM(le_500), 0) AS BIGINT) AS le_500, \
    CAST(COALESCE(SUM(le_1000), 0) AS BIGINT) AS le_1000, \
    CAST(COALESCE(SUM(le_2500), 0) AS BIGINT) AS le_2500, \
    CAST(COALESCE(SUM(le_5000), 0) AS BIGINT) AS le_5000, \
    CAST(COALESCE(SUM(le_inf), 0) AS BIGINT) AS le_inf";

impl Sums {
    pub fn add(&mut self, other: &Self) {
        self.requests += other.requests;
        self.errors += other.errors;
        self.slow += other.slow;
        self.total_ms += other.total_ms;
        self.set(|histogram| histogram.add(&other.latency()));
    }

    pub fn latency(&self) -> Histogram {
        Histogram([
            self.le_50,
            self.le_100,
            self.le_250,
            self.le_500,
            self.le_1000,
            self.le_2500,
            self.le_5000,
            self.le_inf,
        ])
    }

    pub fn error_rate(&self) -> f64 {
        if self.requests == 0 {
            return 0.0;
        }

        self.errors as f64 / self.requests as f64 * 100.0
    }

    pub fn record(&mut self, failed: bool, slow: bool, ms: i64) {
        self.count(failed);
        self.slow += i64::from(slow);
        self.total_ms += ms;
        self.set(|histogram| histogram.0[Histogram::index(ms)] += 1);
    }

    /// A call without a duration.
    pub fn count(&mut self, failed: bool) {
        self.requests += 1;
        self.errors += i64::from(failed);
    }

    fn set(&mut self, change: impl FnOnce(&mut Histogram)) {
        let mut histogram = self.latency();
        change(&mut histogram);
        [
            self.le_50,
            self.le_100,
            self.le_250,
            self.le_500,
            self.le_1000,
            self.le_2500,
            self.le_5000,
            self.le_inf,
        ] = histogram.0;
    }
}

#[cfg(test)]
mod tests {
    use super::{Histogram, Sums};

    #[test]
    fn a_percentile_is_interpolated_inside_its_bucket() {
        assert_eq!(Histogram::default().percentile(95.0), None);
        assert_eq!(Histogram([100, 0, 0, 0, 0, 0, 0, 0]).percentile(50.0), Some(25));
        assert_eq!(Histogram([0, 0, 0, 0, 0, 0, 0, 4]).percentile(100.0), Some(10_000));
        assert_eq!(Histogram([90, 0, 0, 0, 10, 0, 0, 0]).percentile(95.0), Some(750));
    }

    #[test]
    fn a_request_lands_in_one_bucket() {
        let mut sums = Sums::default();
        sums.record(true, false, 120);
        sums.count(false);

        assert_eq!((sums.requests, sums.errors, sums.total_ms), (2, 1, 120));
        assert_eq!(sums.latency().0, [0, 0, 1, 0, 0, 0, 0, 0]);
    }
}
