use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

use laravel::db::{self, Migrations};
use laravel::process::Process;
use laravel::task;
use regex::Regex;
use serde_json::Value;

use super::{Checking, Probe, ProbeResult, http, some_of};
use crate::support::files;

/// Dangerous settings: debug mode in production, no `APP_KEY`, a public `.env`, and migrations
/// that haven't run.
#[derive(Default)]
pub struct SecurityConfigProbe {
    check_env_file: bool,
}

impl SecurityConfigProbe {
    pub fn new() -> Self {
        Self::default()
    }

    /// Also asks the web server for `/.env`.
    pub fn with_env_file(mut self) -> Self {
        self.check_env_file = true;

        self
    }
}

impl Probe for SecurityConfigProbe {
    fn name(&self) -> String {
        "Security configuration".into()
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let config = laravel::config();
            let mut problems = Vec::new();
            if config.app.debug && config.app.env.is_production() {
                problems.push("APP_DEBUG is on in production".to_owned());
            }
            if config.app.key.as_deref().unwrap_or_default().is_empty() {
                problems.push("APP_KEY is empty".to_owned());
            }
            if self.check_env_file
                && let Some(url) = env_file_exposed().await
            {
                problems.push(format!(".env is readable at {url}"));
            }
            let is_outage = !problems.is_empty();
            if let Some(pending @ 1..) = pending_migrations().await {
                problems.push(format!("{pending} pending migration(s)"));
            }

            Ok(match problems.join("; ") {
                message if is_outage => ProbeResult::outage(message),
                message if !message.is_empty() => ProbeResult::degraded(message),
                _ => ProbeResult::ok("No dangerous settings found"),
            })
        })
    }
}

static NAMES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d{4}_\d\d_\d\d_\d{6}_\w+").expect("the pattern is valid"));

/// How many migrations haven't run, or `None` when that can't be read.
pub(crate) async fn pending_migrations() -> Option<usize> {
    let migrations = laravel::resolve::<Migrations>().await.ok()?;
    let ran: Vec<String> = db::table("migrations").pluck("migration").await.ok()?;
    // The framework has no public list of the names, but prints them...
    let registered = format!("{migrations:?}");
    let names: BTreeSet<&str> = NAMES.find_iter(&registered).map(|name| name.as_str()).collect();

    Some(
        names
            .into_iter()
            .filter(|name| !ran.iter().any(|ran| ran == name))
            .count(),
    )
}

pub(crate) async fn env_file_exposed() -> Option<String> {
    http::exposed_env(None).await
}

/// Files that were added or changed since the last deploy, which nobody but a deploy should do.
#[derive(Default)]
pub struct SecurityFilesProbe;

impl SecurityFilesProbe {
    pub fn new() -> Self {
        Self
    }
}

impl Probe for SecurityFilesProbe {
    fn name(&self) -> String {
        "Files since the last deploy".into()
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let Some(difference) = files::compare().await? else {
                return Ok(ProbeResult::skipped(
                    "No baseline yet: run status:deploy or status:security --baseline",
                ));
            };

            let part = |files: &[String], what: &str| {
                (!files.is_empty()).then(|| format!("{} {what}: {}.", files.len(), some_of(files)))
            };
            let changed: Vec<_> = [part(&difference.added, "new"), part(&difference.changed, "changed")]
                .into_iter()
                .flatten()
                .collect();

            Ok(if !changed.is_empty() {
                ProbeResult::outage(changed.join(" "))
            } else if let Some(removed) = part(&difference.removed, "removed") {
                ProbeResult::degraded(removed)
            } else {
                ProbeResult::ok("No file changed since the last deploy")
            })
        })
    }
}

/// Programs and scripts where only uploads and assets belong.
pub struct WebShellProbe {
    paths: Vec<String>,
    allow: Vec<String>,
}

const MAX_FILES: usize = 20_000;
const SCRIPTS: [&str; 17] = [
    "php", "phtml", "phar", "php3", "php4", "php5", "php7", "pht", "phps", "shtml", "cgi", "pl", "jsp", "asp", "aspx",
    "sh", "py",
];

impl Default for WebShellProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl WebShellProbe {
    pub fn new() -> Self {
        Self::below(&["public", "storage/app/public"])
    }

    pub fn below(paths: &[&str]) -> Self {
        Self {
            paths: paths.iter().map(|path| (*path).into()).collect(),
            allow: Vec::new(),
        }
    }

    /// Files that belong there.
    pub fn allow(mut self, files: &[&str]) -> Self {
        self.allow.extend(files.iter().map(|file| (*file).into()));

        self
    }
}

impl Probe for WebShellProbe {
    fn name(&self) -> String {
        "Web shells in public and upload folders".into()
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let root = laravel::config().app.base_path.clone();
            let folders: Vec<_> = self.paths.iter().map(|path| files::absolute(path)).collect();
            let allow = self.allow.clone();
            let (checked, found) = task::spawn_blocking(move || {
                let scripts = SCRIPTS.map(str::to_owned);
                let all: Vec<_> = folders
                    .iter()
                    .flat_map(|folder| files::below(folder, MAX_FILES))
                    .take(MAX_FILES)
                    .collect();
                let found: Vec<String> = all
                    .iter()
                    .filter(|path| files::has_extension(path, &scripts) || hides_code(path))
                    .map(|path| path.strip_prefix(&root).unwrap_or(path).to_string_lossy().into_owned())
                    .filter(|path| !allow.contains(path))
                    .collect();

                (all.len(), found)
            })
            .await?;

            Ok(if found.is_empty() {
                ProbeResult::ok(format!("No executable files ({checked} checked)"))
            } else {
                ProbeResult::outage(format!(
                    "{} executable file(s) where none belong: {}",
                    found.len(),
                    some_of(&found)
                ))
            })
        })
    }
}

/// A script or a program in the first bytes of a file with another name.
fn hides_code(path: &Path) -> bool {
    let mut head = Vec::new();
    let Ok(file) = fs::File::open(path) else { return false };
    if file.take(1_024).read_to_end(&mut head).is_err() {
        return false;
    }

    head.starts_with(b"#!")
        || head.starts_with(b"\x7fELF")
        || [&b"<?php"[..], b"<?="]
            .iter()
            .any(|code| head.windows(code.len()).any(|bytes| bytes == *code))
}

/// Known security advisories for the crates in `Cargo.lock`, from `cargo audit`. Run it rarely,
/// such as `probe_every(720, ..)`.
#[derive(Default)]
pub struct CargoAuditProbe;

impl CargoAuditProbe {
    pub fn new() -> Self {
        Self
    }
}

impl Probe for CargoAuditProbe {
    fn name(&self) -> String {
        "Cargo security advisories".into()
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            if !files::absolute("Cargo.lock").is_file() {
                return Ok(ProbeResult::skipped("Cargo.lock not found"));
            }
            let Ok(output) = Process::new(["cargo", "audit", "--json"])
                .path(files::absolute(""))
                .timeout(laravel::time::SignedDuration::from_secs(60))
                .run()
                .await
            else {
                return Ok(ProbeResult::skipped("cargo audit could not run"));
            };
            let Ok(report) = serde_json::from_str::<Value>(&output.output()) else {
                return Ok(ProbeResult::skipped("cargo audit is not installed"));
            };

            Ok(judge(&report))
        })
    }
}

fn judge(report: &Value) -> ProbeResult {
    let Some(found) = report["vulnerabilities"]["list"].as_array() else {
        return ProbeResult::skipped("cargo audit gave no result");
    };
    if found.is_empty() {
        return ProbeResult::ok("No known advisories");
    }

    let crates: BTreeSet<String> = found
        .iter()
        .filter_map(|item| item["package"]["name"].as_str().map(str::to_owned))
        .collect();
    let serious = found
        .iter()
        .filter(|item| item["advisory"]["cvss"].as_str().is_some_and(is_serious))
        .count();
    let crates: Vec<_> = crates.into_iter().collect();
    let count = found.len();
    let mut message = format!("{count} advisories in {}", some_of(&crates));

    if serious > 0 {
        message += &format!(" ({serious} high or critical). Run cargo audit.");
        ProbeResult::outage(message)
    } else {
        ProbeResult::degraded(message + ". Run cargo audit.")
    }
}

/// Whether a CVSS vector says that confidentiality, integrity or availability is lost remotely.
fn is_serious(vector: &str) -> bool {
    vector.contains("AV:N")
        && ["/C:H", "/I:H", "/A:H", "/VC:H", "/VI:H", "/VA:H"]
            .iter()
            .any(|part| vector.contains(part))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::judge;
    use crate::ComponentStatus;

    #[test]
    fn an_advisory_is_judged_by_its_vector() {
        let report = |vector: &str| {
            json!({ "vulnerabilities": { "list": [
                { "package": { "name": "openssl" }, "advisory": { "cvss": vector } },
            ] } })
        };

        let serious = judge(&report("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:N/A:N"));
        assert_eq!(serious.status, Some(ComponentStatus::MajorOutage));
        let mild = judge(&report("CVSS:3.1/AV:L/AC:H/PR:N/UI:N/S:U/C:L/I:N/A:N"));
        assert_eq!(mild.status, Some(ComponentStatus::Degraded));
        assert!(judge(&json!({})).is_skipped());
    }
}
