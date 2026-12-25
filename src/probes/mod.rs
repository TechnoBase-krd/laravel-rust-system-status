//! Read-only checks. `status:check` runs the ones that are due.

mod application;
mod data;
mod disk;
mod http;
mod network;
mod queue;
mod result;

use std::future::Future;
use std::pin::Pin;

pub use application::{CargoAuditProbe, SecurityConfigProbe, SecurityFilesProbe, WebShellProbe};
#[cfg(feature = "redis")]
pub use data::RedisProbe;
pub use data::{CacheProbe, DatabaseProbe};
pub use disk::DiskSpaceProbe;
pub use http::{CdnProbe, ExposedFilesProbe, HttpEndpointProbe, TelegramProbe};
pub use network::{DnsProbe, SslCertificateProbe, TcpPortProbe};
pub use queue::{FailedJobsProbe, QueueHeartbeatProbe, QueueSizeProbe, QueueWaitProbe};
pub use result::ProbeResult;

pub(crate) use application::pending_migrations;
pub(crate) use http::{PROBE_HEADER, host_of};

/// What `Probe::run` returns.
pub type Checking<'a> = Pin<Box<dyn Future<Output = laravel::Result<ProbeResult>> + Send + 'a>>;

/// A read-only check. It must not change data, send messages or call a paid API.
///
/// ```ignore
/// impl Probe for LicenceProbe {
///     fn name(&self) -> String {
///         "Licence".into()
///     }
///
///     fn run(&self) -> Checking<'_> {
///         Box::pin(async move { Ok(ProbeResult::ok("Valid until May")) })
///     }
/// }
/// ```
pub trait Probe: Send + Sync + 'static {
    fn name(&self) -> String;

    /// An error counts as a major outage.
    fn run(&self) -> Checking<'_>;
}

/// A check without its own type. See [`Component::check`](crate::Component::check).
pub(crate) struct Check<F> {
    pub name: String,
    pub run: F,
}

impl<F, Fut> Probe for Check<F>
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = laravel::Result<ProbeResult>> + Send + 'static,
{
    fn name(&self) -> String {
        self.name.clone()
    }

    fn run(&self) -> Checking<'_> {
        Box::pin((self.run)())
    }
}

/// The first five of a list, and how many more there are.
fn some_of(all: &[String]) -> String {
    let shown = all.iter().take(5).cloned().collect::<Vec<_>>().join(", ");

    match all.len().saturating_sub(5) {
        0 => shown,
        more => format!("{shown} (+{more})"),
    }
}
