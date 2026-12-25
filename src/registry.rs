//! What the page watches: groups of components, declared in the application's `src/app.rs`.

use std::future::Future;
use std::sync::{Arc, OnceLock};

use laravel::container::{Inject, Registrar};
use laravel::http::Request;
use laravel::prelude::Str as _;

use crate::access::{Access, AccessRule, StatusUser};
use crate::metrics::Metrics;
use crate::probes::{self, Check, Probe, ProbeResult};
use crate::support::pattern;
use crate::{config::settings, texts};

/// The groups, the components and who may see them.
#[derive(Default)]
pub struct SystemStatus {
    groups: Vec<Group>,
    defaults: OnceLock<Vec<Group>>,
    pub(crate) access: Option<Access>,
    pub(crate) metrics: Metrics,
}

pub struct Group {
    pub key: String,
    label: String,
    components: Vec<Component>,
}

pub struct Component {
    pub key: String,
    label: String,
    pub(crate) probes: Vec<Scheduled>,
    uris: Vec<String>,
    depends_on: Vec<String>,
    sla: Option<f64>,
    thresholds: ComponentThresholds,
}

/// A probe with how often it runs.
#[derive(Clone)]
pub(crate) struct Scheduled {
    pub probe: Arc<dyn Probe>,
    pub every: i64,
}

/// What a component overrides of the thresholds.
#[derive(Clone, Copy, Debug, Default)]
pub struct ComponentThresholds {
    pub min_requests: Option<i64>,
    pub min_signals: Option<i64>,
    pub degraded_error_rate: Option<f64>,
    pub outage_error_rate: Option<f64>,
    pub latency_degraded_p95_ms: Option<i64>,
    pub latency_outage_p95_ms: Option<i64>,
    pub confirm_runs: Option<i64>,
}

/// Adds `app.system_status()` inside `with_services`.
pub trait RegistersSystemStatus {
    fn system_status(&mut self) -> &mut SystemStatus;
}

impl RegistersSystemStatus for Registrar {
    fn system_status(&mut self) -> &mut SystemStatus {
        self.builder()
    }
}

pub(crate) async fn registry() -> laravel::Result<Inject<SystemStatus>> {
    laravel::resolve::<SystemStatus>().await
}

impl SystemStatus {
    /// Adds a group, or more components to one with the same key. The label is the English text,
    /// which is translated like any other.
    pub fn group(&mut self, key: &str, label: &str, components: impl FnOnce(&mut Group)) -> &mut Self {
        let index = self
            .groups
            .iter()
            .position(|group| group.key == key)
            .unwrap_or_else(|| {
                self.groups.push(Group {
                    key: key.into(),
                    label: label.into(),
                    components: Vec::new(),
                });
                self.groups.len() - 1
            });
        components(&mut self.groups[index]);

        self
    }

    /// Says who is asking, with an `async fn(&Request) -> laravel::Result<Option<StatusUser>>`.
    /// `None` is a guest. Without this nobody may open the page.
    ///
    /// It runs inside the `web` middleware, so the session and its user are there.
    pub fn access<F>(&mut self, user: F) -> &mut Self
    where
        F: for<'a> AccessRule<'a> + 'static,
    {
        self.access = Some(Arc::new(move |request| user.ask(request)));

        self
    }

    pub(crate) async fn user(&self, request: &Request) -> laravel::Result<Option<StatusUser>> {
        match &self.access {
            Some(access) => access(request).await,
            None => Ok(None),
        }
    }

    pub fn groups(&self) -> &[Group] {
        if self.groups.is_empty() {
            return self.defaults.get_or_init(defaults);
        }

        &self.groups
    }

    pub fn components(&self) -> impl Iterator<Item = &Component> {
        self.groups().iter().flat_map(|group| &group.components)
    }

    pub fn find(&self, component: &str) -> Option<&Component> {
        self.components().find(|known| known.key == component)
    }

    pub fn exists(&self, component: &str) -> bool {
        self.find(component).is_some()
    }

    /// The name of a component in the language of the visitor. One that was removed keeps its key.
    pub fn label(&self, component: &str) -> String {
        self.find(component)
            .map_or_else(|| component.headline(), |found| texts::translate(&found.label))
    }

    pub fn english_label(&self, component: &str) -> String {
        self.find(component)
            .map_or_else(|| component.headline(), |found| found.label.clone())
    }

    /// The component that a route counts for: the longest pattern that matches wins.
    pub fn component_of(&self, uri: &str) -> Option<String> {
        let settings = settings();
        let uri = match uri.trim_start_matches('/') {
            "" => "/",
            uri => uri,
        };
        if pattern::any(&settings.ignore_uris, uri) {
            return None;
        }

        let mut best: Option<(&str, usize)> = None;
        for component in self.components() {
            for rule in &component.uris {
                if pattern::is(rule, uri) && best.is_none_or(|(_, length)| rule.len() > length) {
                    best = Some((&component.key, rule.len()));
                }
            }
        }

        best.map(|(component, _)| component.to_owned()).or_else(|| {
            settings
                .fallback
                .iter()
                .find(|(rule, _)| pattern::is(rule, uri))
                .map(|(_, component)| component.clone())
        })
    }
}

impl Group {
    /// Adds a component. Without a probe its status comes from traffic and signals alone.
    pub fn component(&mut self, key: &str, label: &str) -> &mut Component {
        self.components.push(Component {
            key: key.into(),
            label: label.into(),
            probes: Vec::new(),
            uris: Vec::new(),
            depends_on: Vec::new(),
            sla: None,
            thresholds: ComponentThresholds::default(),
        });

        self.components.last_mut().expect("it was just added")
    }

    pub fn label(&self) -> String {
        texts::translate(&self.label)
    }

    pub(crate) fn english_label(&self) -> &str {
        &self.label
    }

    pub fn components(&self) -> &[Component] {
        &self.components
    }
}

impl Component {
    /// Runs a probe every minute.
    pub fn probe(&mut self, probe: impl Probe) -> &mut Self {
        self.probe_every(1, probe)
    }

    pub fn probe_every(&mut self, minutes: i64, probe: impl Probe) -> &mut Self {
        self.probes.push(Scheduled {
            probe: Arc::new(probe),
            every: minutes.max(1),
        });

        self
    }

    /// Runs a quick check of the application every minute.
    pub fn check<F, Fut>(&mut self, name: &str, run: F) -> &mut Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<ProbeResult>> + Send + 'static,
    {
        self.probe(Check { name: name.into(), run })
    }

    /// Counts the traffic of these routes, such as `system/categories*`. A 5xx is a failure.
    pub fn routes(&mut self, uris: impl IntoIterator<Item = &'static str>) -> &mut Self {
        self.uris
            .extend(uris.into_iter().map(|uri| uri.trim_start_matches('/').to_owned()));

        self
    }

    /// When that component fails too, this one shows "Affected by" and sends no alert of its own.
    pub fn depends_on(&mut self, component: &str) -> &mut Self {
        self.depends_on.push(component.into());

        self
    }

    /// The monthly uptime target in percent.
    pub fn sla(&mut self, percent: f64) -> &mut Self {
        self.sla = Some(percent);

        self
    }

    pub fn thresholds(&mut self, thresholds: ComponentThresholds) -> &mut Self {
        self.thresholds = thresholds;

        self
    }

    pub fn dependencies(&self) -> &[String] {
        &self.depends_on
    }

    pub fn target(&self) -> Option<f64> {
        self.sla.or(settings().sla_target)
    }

    pub(crate) fn limits(&self) -> Limits {
        let (own, settings) = (&self.thresholds, settings());
        let all = &settings.thresholds;

        Limits {
            min_requests: own.min_requests.unwrap_or(all.min_requests),
            min_signals: own.min_signals.unwrap_or(all.min_signals),
            degraded_error_rate: own.degraded_error_rate.unwrap_or(all.degraded_error_rate),
            outage_error_rate: own.outage_error_rate.unwrap_or(all.outage_error_rate),
            latency_degraded_p95_ms: own.latency_degraded_p95_ms.or(all.latency_degraded_p95_ms),
            latency_outage_p95_ms: own.latency_outage_p95_ms.or(all.latency_outage_p95_ms),
            confirm_runs: own.confirm_runs.unwrap_or(all.confirm_runs).max(1),
        }
    }
}

/// The thresholds of one component, with its own first.
pub(crate) struct Limits {
    pub min_requests: i64,
    pub min_signals: i64,
    pub degraded_error_rate: f64,
    pub outage_error_rate: f64,
    pub latency_degraded_p95_ms: Option<i64>,
    pub latency_outage_p95_ms: Option<i64>,
    pub confirm_runs: i64,
}

fn defaults() -> Vec<Group> {
    let mut status = SystemStatus::default();
    status
        .group("platform", "Platform", |group| {
            group
                .component("database", "Database")
                .probe(probes::DatabaseProbe::new());
            group.component("cache", "Cache").probe(probes::CacheProbe::new());
            group
                .component("queue", "Queue workers")
                .probe(probes::QueueHeartbeatProbe::new());
            group.component("scheduler", "Scheduler");
        })
        .group("mobile_api", "Mobile app API", |group| {
            group.component("api_other", "Other API");
        })
        .group("backoffice", "Backoffice", |group| {
            group.component("bo_other", "Other backoffice");
        });

    status.groups
}
