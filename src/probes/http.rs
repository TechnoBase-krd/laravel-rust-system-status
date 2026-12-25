use std::sync::LazyLock;
use std::time::Instant;

use laravel::http::client::{self, PendingRequest, Response, reqwest};
use laravel::task;
use laravel::time::{SignedDuration, ToSpan};
use regex::Regex;

use super::{Checking, Probe, ProbeResult};
use crate::config::settings;
use crate::support::signature;

/// Marks the package's own requests, which are never counted as traffic.
pub(crate) const PROBE_HEADER: &str = "x-status-probe";

/// Opens one of the application's own public pages the way a visitor does.
pub struct HttpEndpointProbe {
    path: String,
    json: bool,
}

impl HttpEndpointProbe {
    /// A page of the website.
    pub fn new(path: &str) -> Self {
        Self {
            path: format!("/{}", path.trim_start_matches('/')),
            json: false,
        }
    }

    /// An endpoint of the API.
    pub fn json(path: &str) -> Self {
        Self {
            json: true,
            ..Self::new(path)
        }
    }
}

impl Probe for HttpEndpointProbe {
    fn name(&self) -> String {
        format!("GET {}", self.path)
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let base = base_url();
            let mut request = own_request(&format!("{base}{}", self.path))
                .timeout(patience())
                .accept(if self.json { "application/json" } else { "text/html" })
                .header("accept-language", "en");
            // Reaching the application directly: keep the public host for the web server...
            if settings().probe_base_url.is_some()
                && let Some(host) = host_of(&laravel::config().app.url)
            {
                request = request.header("host", host);
            }

            let started = Instant::now();
            let response = match request.send().await {
                Ok(response) => response,
                Err(client::Error::Connection(_)) => {
                    return Ok(ProbeResult::outage(format!("Could not connect to {base}{}", self.path)));
                }
                Err(_) => return Ok(ProbeResult::outage("Check failed (request failed)")),
            };
            if !response.successful() {
                let status = response.status().as_u16();

                return Ok(ProbeResult::outage(format!(
                    "{} returned HTTP {status}{}",
                    self.path,
                    origin(&response)
                )));
            }

            let elapsed = started.elapsed();
            if elapsed.as_millis() >= u128::try_from(settings().thresholds.slow_probe_ms).unwrap_or(u128::MAX) {
                return Ok(ProbeResult::degraded(format!(
                    "{} is slow ({:.1} s)",
                    self.path,
                    elapsed.as_secs_f64()
                )));
            }

            Ok(ProbeResult::ok(""))
        })
    }
}

/// Whether a CDN or another file host answers.
pub struct CdnProbe {
    url: String,
}

impl CdnProbe {
    pub fn new(url: &str) -> Self {
        Self { url: url.into() }
    }
}

impl Probe for CdnProbe {
    fn name(&self) -> String {
        format!("CDN {}", host_of(&self.url).unwrap_or_default())
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            if self.url.is_empty() {
                return Ok(ProbeResult::skipped("CDN URL is not configured"));
            }

            let request = client::head(&self.url).timeout(patience());

            Ok(match request.send().await {
                Ok(response) if response.server_error() => {
                    ProbeResult::outage(format!("The CDN returned HTTP {}", response.status().as_u16()))
                }
                Ok(_) => ProbeResult::ok(""),
                Err(_) => ProbeResult::outage("Could not connect to the CDN"),
            })
        })
    }
}

/// Asks Telegram who the bot is, which is free and sends nothing.
#[derive(Default)]
pub struct TelegramProbe;

impl TelegramProbe {
    pub fn new() -> Self {
        Self
    }
}

impl Probe for TelegramProbe {
    fn name(&self) -> String {
        "Telegram getMe".into()
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let settings = settings();
            let Some(token) = &settings.alerts.telegram_bot_token else {
                return Ok(ProbeResult::skipped("Telegram is not configured"));
            };
            let request = client::get(format!("{}/bot{token}/getMe", settings.alerts.telegram_url))
                .redact_url()
                .timeout(patience());

            Ok(match request.send().await {
                Ok(response) if response.status().as_u16() == 401 => {
                    ProbeResult::outage("Telegram rejected the bot token")
                }
                Ok(response) if response.successful() => ProbeResult::ok(""),
                Ok(response) => {
                    ProbeResult::outage(format!("The Telegram API returned HTTP {}", response.status().as_u16()))
                }
                Err(_) => ProbeResult::outage("Could not connect to the Telegram API"),
            })
        })
    }
}

/// Secret files that anyone can download: `.env`, `.git`, logs and database dumps.
///
/// The web server can serve such a file without asking the application, so nothing else would
/// notice. A path counts only when the answer looks like that kind of file.
#[derive(Default)]
pub struct ExposedFilesProbe {
    base_url: Option<String>,
}

impl ExposedFilesProbe {
    pub fn new() -> Self {
        Self::default()
    }

    /// Another address of the application than `APP_URL`.
    pub fn at(base_url: &str) -> Self {
        Self {
            base_url: Some(base_url.trim_end_matches('/').into()),
        }
    }
}

static ENV: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*[A-Z][A-Z0-9_]*\s*="));
static SQL: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)\b(CREATE TABLE|INSERT INTO|DROP TABLE)\b"));
static GIT: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*\[core\]|^ref: refs/"));
static LOG: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\[?\d{4}-\d\d-\d\d[ T][\d:.]+"));
static TOOL: LazyLock<Regex> = LazyLock::new(|| pattern(r"PHP Version|phpinfo\(\)|Adminer"));
static CARGO: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\[package\]"));

const EXPOSED: [(&str, &LazyLock<Regex>); 19] = [
    (".env", &ENV),
    (".env.backup", &ENV),
    (".env.bak", &ENV),
    (".env.old", &ENV),
    (".env.save", &ENV),
    (".env.production", &ENV),
    (".git/config", &GIT),
    (".git/HEAD", &GIT),
    ("storage/logs/laravel.log", &LOG),
    ("laravel.log", &LOG),
    ("backup.sql", &SQL),
    ("database.sql", &SQL),
    ("dump.sql", &SQL),
    ("db.sql", &SQL),
    ("Cargo.toml", &CARGO),
    ("Cargo.lock", &CARGO),
    ("phpinfo.php", &TOOL),
    ("info.php", &TOOL),
    ("adminer.php", &TOOL),
];

/// How long a probe waits for an answer.
fn patience() -> SignedDuration {
    SignedDuration::from_secs(settings().thresholds.probe_timeout_seconds.into())
}

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is valid")
}

impl Probe for ExposedFilesProbe {
    fn name(&self) -> String {
        "Exposed files".into()
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let base = self.base_url.clone().unwrap_or_else(base_url);
            let answers = task::map(EXPOSED, 6, async |(path, pattern)| {
                let answer = secret_request(&base, path).send().await;

                Ok::<_, laravel::Error>(answer.ok().map(|answer| (path, looks_like(&answer, pattern))))
            })
            .await?;

            let reached: Vec<_> = answers.into_iter().flatten().collect();
            let exposed: Vec<_> = reached
                .iter()
                .filter(|(_, exposed)| *exposed)
                .map(|(path, _)| format!("/{path}"))
                .collect();

            Ok(if !exposed.is_empty() {
                ProbeResult::outage(format!("Anyone can download {}", exposed.join(", ")))
            } else if reached.is_empty() {
                ProbeResult::degraded(format!("Could not reach {base}"))
            } else {
                ProbeResult::ok(format!("{} secret file paths checked, none exposed", reached.len()))
            })
        })
    }
}

/// Whether anyone can read the `.env` file, with its address.
pub(super) async fn exposed_env(base_url: Option<&str>) -> Option<String> {
    let base = base_url.map_or_else(self::base_url, str::to_owned);
    let answer = secret_request(&base, ".env").send().await.ok()?;

    looks_like(&answer, &ENV).then(|| format!("{base}/.env"))
}

fn secret_request(base: &str, path: &str) -> PendingRequest {
    let request = own_request(&format!("{base}/{path}"))
        .timeout(5.seconds())
        .configure_transport(|transport| transport.redirect(reqwest::redirect::Policy::none()));

    // Signed, so the security monitor doesn't take the server for a scanner...
    match signature::sign(&format!("/{path}")) {
        Some(signature) => request.header(signature::HEADER, signature),
        None => request,
    }
}

fn looks_like(answer: &Response, pattern: &Regex) -> bool {
    let bytes = answer.bytes();

    answer.successful() && pattern.is_match(&String::from_utf8_lossy(&bytes[..bytes.len().min(8_192)]))
}

fn own_request(url: &str) -> PendingRequest {
    let settings = settings();
    let request = client::get(url)
        .user_agent(&settings.probe_user_agent)
        .header(PROBE_HEADER, "1");

    if settings.probe_verify_ssl {
        request
    } else {
        request.configure_transport(|transport| transport.danger_accept_invalid_certs(true))
    }
}

/// Where the probes reach the application.
pub(super) fn base_url() -> String {
    let base = settings()
        .probe_base_url
        .clone()
        .unwrap_or_else(|| laravel::config().app.url.clone());

    base.trim_end_matches('/').to_owned()
}

pub(crate) fn host_of(url: &str) -> Option<String> {
    let url = url.parse::<reqwest::Url>().ok()?;

    url.host_str().map(str::to_owned)
}

/// Who answered: a firewall in front of the application, or the application itself.
fn origin(response: &Response) -> String {
    let server = response.header("server").unwrap_or_default().to_lowercase();

    if response.header("cf-ray").is_some() || server.contains("cloudflare") {
        return " (blocked or answered by Cloudflare, not the app)".into();
    }
    if response.header("x-request-id").is_some() || response.header("set-cookie").is_some() {
        return " (answered by the app)".into();
    }

    if server.is_empty() {
        String::new()
    } else {
        format!(" (answered by {server})")
    }
}
