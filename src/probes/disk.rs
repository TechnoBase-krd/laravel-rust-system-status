use laravel::task;

use super::{Checking, Probe, ProbeResult};
use crate::support::files;

/// Free space on the disk that holds a path.
pub struct DiskSpaceProbe {
    path: String,
    degraded_below: f64,
    outage_below: f64,
}

impl Default for DiskSpaceProbe {
    fn default() -> Self {
        Self::new("storage")
    }
}

impl DiskSpaceProbe {
    pub fn new(path: &str) -> Self {
        Self {
            path: path.into(),
            degraded_below: 15.0,
            outage_below: 5.0,
        }
    }

    /// The percentages of free space below which the disk is degraded and down.
    pub fn limits(mut self, degraded_below: f64, outage_below: f64) -> Self {
        (self.degraded_below, self.outage_below) = (degraded_below, outage_below);

        self
    }
}

impl Probe for DiskSpaceProbe {
    fn name(&self) -> String {
        format!("Disk space {}", self.path)
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let path = files::absolute(&self.path);
            let space =
                task::spawn_blocking(move || Some((fs4::available_space(&path).ok()?, fs4::total_space(&path).ok()?)))
                    .await?;
            let Some((free, total @ 1..)) = space else {
                return Ok(ProbeResult::skipped(format!(
                    "Disk space of {} cannot be read",
                    self.path
                )));
            };

            let percent = free as f64 / total as f64 * 100.0;
            let message = format!("{percent:.1}% free ({} of {})", size(free), size(total));

            Ok(match percent {
                _ if percent < self.outage_below => ProbeResult::outage(format!("Disk almost full: {message}")),
                _ if percent < self.degraded_below => ProbeResult::degraded(format!("Disk space low: {message}")),
                _ => ProbeResult::ok(message),
            })
        })
    }
}

fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1_048_576.0;

    if megabytes >= 1_024.0 {
        format!("{:.1} GB", megabytes / 1_024.0)
    } else {
        format!("{megabytes:.0} MB")
    }
}
