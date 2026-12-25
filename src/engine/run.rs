use std::collections::{HashMap, HashSet};

use laravel::Error;
use laravel::db::{self, values};
use laravel::model::{create, update};
use laravel::time::Timestamp;
use serde_json::json;

use super::evaluator::{self, Observed};
use super::recorder::{self, Transition};
use super::rollup::{self, Runs};
use super::{heartbeat, runner};
use crate::alerts::{self, Batch};
use crate::events::ComponentStatusChanged;
use crate::models::{StatusComponent, StatusMaintenance};
use crate::registry::{SystemStatus, registry};
use crate::services::{deploys, maintenance};
use crate::support::{cut, time};
use crate::{ComponentStatus, IncidentSource};

/// What a run did.
#[derive(Debug, Default)]
pub struct Report {
    pub flushed: usize,
    pub probes: usize,
    pub changes: Vec<String>,
}

pub async fn run() -> laravel::Result<Report> {
    let now = time::now();

    match check(now).await {
        Ok(report) => {
            heartbeat::succeeded(now).await;
            Ok(report)
        }
        Err(error) => {
            heartbeat::failed(&error, now).await;
            Err(error)
        }
    }
}

async fn check(now: Timestamp) -> laravel::Result<Report> {
    let registry = registry().await?;
    recorder::record_scheduler_gap(now).await?;
    let flushed = registry.metrics.flush().await?;
    let (probes, count) = runner::run(&registry, now).await?;
    runner::dispatch_heartbeats(now).await;

    let windows = maintenance::announce(now).await?;
    let traffic = evaluator::traffic(now).await?;
    let manual = evaluator::open_manual_incidents().await?;
    let mut observed = HashMap::new();
    for component in registry.components() {
        let key = &component.key;
        let probes = probes.get(key).map_or(&[][..], Vec::as_slice);
        let state = evaluator::evaluate(component, probes, traffic.get(key), manual.get(key)).await;
        observed.insert(key.clone(), state);
    }

    let mut run = Run {
        registry: &registry,
        now,
        observed,
        windows,
        applied: HashMap::new(),
        affected_by: HashMap::new(),
        batch: Batch::default(),
        changes: Vec::new(),
    };
    let mut daily = Vec::new();
    // Dependencies first, so a component sees what this run decided about them...
    for component in dependency_order(&registry) {
        let status = run.apply(&component).await?;
        daily.push((component.clone(), Runs::one(status)));
        run.applied.insert(component, status);
    }
    rollup::add(time::today(), &daily).await?;
    let Run {
        windows,
        affected_by,
        batch,
        changes,
        ..
    } = run;

    report("the reminders", recorder::remind(now, &windows, &registry).await);
    report("the comparison of deploys", deploys::compare_due(now, &registry).await);
    batch.send(&affected_by, &registry).await;
    report("the flapping state", tell_stable(&registry).await);

    Ok(Report {
        flushed,
        probes: count,
        changes,
    })
}

/// These never stop a run.
fn report(what: &str, result: laravel::Result<()>) {
    if let Err(error) = result {
        tracing::warn!(%error, "{what} of the status checks failed");
    }
}

async fn tell_stable(registry: &SystemStatus) -> laravel::Result<()> {
    for component in alerts::stable_again().await? {
        let state = StatusComponent::query()
            .filter(StatusComponent::component.eq(&component))
            .first()
            .await?;
        let words = state.map_or("removed", |state| state.status.words());
        let name = registry.english_label(&component);
        alerts::send(&format!("ℹ️ {name} is {words} — stable again, alerts resumed.")).await;
    }

    Ok(())
}

/// Every component after the ones it depends on. A circle is broken where it closes.
fn dependency_order(registry: &SystemStatus) -> Vec<String> {
    fn visit(component: &str, registry: &SystemStatus, seen: &mut HashSet<String>, ordered: &mut Vec<String>) {
        let Some(found) = registry.find(component) else { return };
        if !seen.insert(component.to_owned()) {
            return;
        }
        for dependency in found.dependencies() {
            visit(dependency, registry, seen, ordered);
        }
        ordered.push(component.to_owned());
    }

    let (mut seen, mut ordered) = (HashSet::new(), Vec::new());
    for component in registry.components() {
        visit(&component.key, registry, &mut seen, &mut ordered);
    }

    ordered
}

struct Run<'a> {
    registry: &'a SystemStatus,
    now: Timestamp,
    observed: HashMap<String, Observed>,
    windows: HashMap<String, StatusMaintenance>,
    applied: HashMap<String, ComponentStatus>,
    /// The failing components that depend on another failing one, with the root cause.
    affected_by: HashMap<String, String>,
    batch: Batch,
    changes: Vec<String>,
}

impl Run<'_> {
    async fn apply(&mut self, component: &str) -> laravel::Result<ComponentStatus> {
        let mut observed = self.observed[component].clone();
        if let Some(window) = self.windows.get(component).cloned() {
            return self.apply_maintenance(component, &window, observed.configured).await;
        }

        if let Some(root) = self.failing_dependency(component, observed.status) {
            let because = format!("Affected by {}", self.registry.english_label(&root));
            observed.message = Some(match observed.message {
                Some(message) => format!("{because} — {message}"),
                None => because,
            });
            self.affected_by.insert(component.to_owned(), root);
        }
        observed.message = observed.message.map(|message| cut(&message, 500));

        self.confirm(component, observed).await
    }

    /// The root cause when a failing component depends on one that fails too.
    fn failing_dependency(&self, component: &str, observed: ComponentStatus) -> Option<String> {
        if !observed.is_problem() {
            return None;
        }

        self.registry
            .find(component)?
            .dependencies()
            .iter()
            .filter(|dependency| *dependency != component && !self.windows.contains_key(*dependency))
            .find(|dependency| {
                let fails = |status: Option<ComponentStatus>| status.is_some_and(ComponentStatus::is_problem);

                fails(self.observed.get(*dependency).map(|observed| observed.status))
                    || fails(self.applied.get(*dependency).copied())
            })
            .map(|dependency| self.affected_by.get(dependency).unwrap_or(dependency).clone())
    }

    /// Changes a status once enough runs in a row agree.
    async fn confirm(&mut self, component: &str, observed: Observed) -> laravel::Result<ComponentStatus> {
        let mut state = self.state(component).await?;
        let affected_by = self.affected_by.get(component).cloned();
        let was_affected_by = state.affected_by.clone();
        let mut status = state.status;
        let mut changed_at = state.changed_at;

        // Leaving maintenance: a problem after the work is confirmed like any other change...
        if status == ComponentStatus::Maintenance {
            status = ComponentStatus::Operational;
            changed_at = Some(self.now);
            state.candidate_status = None;
            state.candidate_runs = 0;
            if observed.status == ComponentStatus::Operational {
                self.record(component, &observed, None).await?;
            }
        }

        if observed.status == status {
            update!(state {
                status,
                candidate_status: None,
                candidate_runs: 0,
                message: observed.message.clone(),
                configured: observed.configured,
                affected_by: affected_by.clone(),
                changed_at,
                checked_at: self.now,
            })
            .await?;
            if let (Some(before), None, true) = (was_affected_by, affected_by, status.is_problem()) {
                self.now_its_own_problem(component, &before, &observed).await?;
            }

            return Ok(status);
        }

        let runs = if state.candidate_status == Some(observed.status) {
            state.candidate_runs + 1
        } else {
            1
        };
        let confirm_runs = self
            .registry
            .find(component)
            .map_or(1, |found| found.limits().confirm_runs);
        if runs < confirm_runs {
            update!(state {
                status,
                candidate_status: observed.status,
                candidate_runs: runs,
                configured: observed.configured,
                affected_by,
                changed_at,
                checked_at: self.now,
            })
            .await?;

            return Ok(status);
        }

        update!(state {
            status: observed.status,
            candidate_status: None,
            candidate_runs: 0,
            message: observed.message.clone(),
            configured: observed.configured,
            affected_by: affected_by.clone(),
            changed_at: self.now,
            checked_at: self.now,
        })
        .await?;
        let (previous, current) = (status, observed.status);
        self.changes
            .push(format!("{component}: {} -> {}", previous.key(), current.key()));
        self.record(component, &observed, affected_by.as_deref()).await?;
        self.tell(component, previous, current, observed.message).await;

        Ok(current)
    }

    async fn state(&self, component: &str) -> laravel::Result<StatusComponent> {
        StatusComponent::first_or_create(
            StatusComponent::component.eq(component),
            create!(StatusComponent { .. }),
        )
        .await
    }

    async fn record(&mut self, component: &str, observed: &Observed, affected_by: Option<&str>) -> laravel::Result<()> {
        let change = Transition {
            component,
            current: observed.status,
            message: observed.message.as_deref(),
            affected_by,
            at: self.now,
        };

        recorder::record(change, self.registry, &mut self.batch).await
    }

    /// The component it depended on recovered, and this one didn't.
    async fn now_its_own_problem(&mut self, component: &str, before: &str, observed: &Observed) -> laravel::Result<()> {
        db::table("status_incidents")
            .filter(db::col("component").eq(component) & db::col("resolved_at").is_null())
            .filter(db::col("source").eq(IncidentSource::Auto))
            .update(values! { affected_by: None::<String> })
            .await?;
        let (name, before) = (
            self.registry.english_label(component),
            self.registry.english_label(before),
        );
        let (words, message) = (observed.status.words(), observed.message.as_deref().unwrap_or_default());
        let text = format!("🟠 {name}: still {words} after {before} recovered. {message}");
        self.batch
            .change(component, &name, text.trim_end().to_owned(), false)
            .await;

        Ok(())
    }

    /// Straight away: no confirmation, no incident, no alert and no event.
    async fn apply_maintenance(
        &self,
        component: &str,
        window: &StatusMaintenance,
        configured: bool,
    ) -> laravel::Result<ComponentStatus> {
        let mut state = self.state(component).await?;
        let changed_at = if state.status == ComponentStatus::Maintenance {
            state.changed_at
        } else {
            Some(self.now)
        };
        update!(state {
            status: ComponentStatus::Maintenance,
            message: window.title.clone(),
            configured,
            candidate_status: None,
            candidate_runs: 0,
            changed_at,
            checked_at: self.now,
        })
        .await?;

        Ok(ComponentStatus::Maintenance)
    }

    async fn tell(
        &self,
        component: &str,
        previous: ComponentStatus,
        current: ComponentStatus,
        message: Option<String>,
    ) {
        let label = self.registry.english_label(component);
        alerts::event(
            "component.status_changed",
            json!({
                "component": component,
                "label": label,
                "previous": previous,
                "current": current,
                "message": message,
                "changed_at": time::iso(self.now),
            }),
            false,
        )
        .await;
        let event = ComponentStatusChanged {
            component: component.to_owned(),
            label,
            previous,
            current,
            message,
            changed_at: self.now,
        };
        listened(event.dispatch().await);
    }
}

/// A listener that fails never stops the caller.
pub(crate) fn listened(result: Result<(), Error>) {
    if let Err(error) = result {
        tracing::warn!(%error, "a listener of System Status failed");
    }
}
